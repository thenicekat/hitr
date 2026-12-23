//! Fixed-host Streamable HTTP. Each endpoint gets its own MCP session and ID sequence.
use super::{
    github,
    oauth::{Credentials, AUTH},
    stream, VaultState, INVALID,
};
use crate::mcp::{filter_value, MAX_BODY_BYTES};
use reqwest::{header, StatusCode};
use rmcp::model::Tool;
use secrecy::ExposeSecret;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StateLock};
use std::time::Duration;

const VERSION: &str = "2025-06-18";
pub(super) const NETWORK: &str =
    "Couldn’t reach the plugin server. Check your connection and try again.";
const DISCOVERY_LIMIT: usize = 2 * 1024 * 1024;

pub(super) struct Client {
    http: reqwest::Client,
    pub(super) tokens: Arc<tokio::sync::Mutex<Credentials>>,
    pub(super) url: &'static str,
    version: StateLock<&'static str>,
    session: StateLock<Option<header::HeaderValue>>,
    next_id: AtomicU64,
    #[cfg(test)]
    endpoint: Option<String>,
}

impl Client {
    pub(super) fn http() -> Result<reqwest::Client, &'static str> {
        reqwest::Client::builder()
            .no_proxy()
            .https_only(true)
            .retry(reqwest::retry::never())
            .redirect(reqwest::redirect::Policy::none())
            .user_agent(concat!("HITR/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(6))
            .timeout(Duration::from_secs(30))
            .build()
            .map_err(|_| NETWORK)
    }
    fn with_tokens(
        http: reqwest::Client,
        tokens: Arc<tokio::sync::Mutex<Credentials>>,
        url: &'static str,
    ) -> Self {
        Self {
            http,
            tokens,
            url,
            next_id: AtomicU64::new(1),
            version: StateLock::new(VERSION),
            session: StateLock::default(),
            #[cfg(test)]
            endpoint: None,
        }
    }
    pub(super) fn github(http: reqwest::Client, tokens: impl Into<Credentials>) -> (Self, Self) {
        let tokens = Arc::new(tokio::sync::Mutex::new(tokens.into()));
        (
            Self::with_tokens(http.clone(), tokens.clone(), github::READ_ONLY),
            Self::with_tokens(http, tokens, github::ALL),
        )
    }

    pub(super) fn hosted(
        http: reqwest::Client,
        credentials: Credentials,
        url: &'static str,
    ) -> Self {
        Self::with_tokens(http, Arc::new(tokio::sync::Mutex::new(credentials)), url)
    }

    pub(super) fn reconnect(&self) -> Self {
        Self::with_tokens(self.http.clone(), self.tokens.clone(), self.url)
    }

    // The four Google endpoints share one delegated grant, never a session ID.
    pub(super) fn workspace(&self) -> [Self; 4] {
        [
            super::hosted::DRIVE,
            "https://docsmcp.googleapis.com/mcp/v1self",
            "https://sheetsmcp.googleapis.com/mcp/v1self",
            "https://slidesmcp.googleapis.com/mcp/v1self",
        ]
        .map(|url| Self::with_tokens(self.http.clone(), self.tokens.clone(), url))
    }
    /// Reuse the authenticated account and connection pool, never the old MCP session IDs.
    pub(super) fn reopen(&self) -> (Self, Self) {
        (
            Self::with_tokens(self.http.clone(), self.tokens.clone(), github::READ_ONLY),
            Self::with_tokens(self.http.clone(), self.tokens.clone(), github::ALL),
        )
    }

    async fn rpc(&self, method: &str, params: Value) -> Result<Value, &'static str> {
        let mut message = json!({"jsonrpc":"2.0", "method":method, "params":params});
        let notification = method == "notifications/initialized";
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        if !notification {
            message["id"] = json!(id);
        }
        let url = self.url;
        #[cfg(test)]
        let url = self.endpoint.as_deref().unwrap_or(url);
        let (token, secrets) = {
            let mut credentials = self.tokens.lock().await;
            (
                credentials.current(&self.http).await?,
                credentials.secrets(),
            )
        };
        let mut request = self
            .http
            .post(url)
            .header(header::ACCEPT, "application/json, text/event-stream")
            .bearer_auth(token.expose_secret())
            .json(&message);
        if method != "initialize" {
            request = request.header("MCP-Protocol-Version", *self.version.lock().unwrap());
        }
        if let Some(session) = self.session.lock().unwrap().as_ref() {
            request = request.header("Mcp-Session-Id", session.clone());
        }
        let response = request.send().await.map_err(|_| NETWORK)?;
        match response.status() {
            StatusCode::UNAUTHORIZED => return Err(AUTH),
            StatusCode::FORBIDDEN => {
                return Err("Access denied. Check account and organization permissions.")
            }
            StatusCode::NOT_FOUND if self.session.lock().unwrap().is_some() => {
                return Err(super::STALE)
            }
            StatusCode::TOO_MANY_REQUESTS => {
                self.tokens.lock().await.retry_at = super::api::retry_at(&response);
                return Err(super::api::RATE);
            }
            StatusCode::ACCEPTED | StatusCode::NO_CONTENT | StatusCode::OK if notification => {
                return Ok(Value::Null)
            }
            StatusCode::OK if !notification => (),
            _ => return Err("The plugin server couldn’t complete the request. Try again later."),
        }
        if let Some(value) = response.headers().get("mcp-session-id") {
            if value.is_empty()
                || value.len() > 4096
                || !value.as_bytes().iter().all(u8::is_ascii_graphic)
            {
                return Err(INVALID);
            }
            let mut session = self.session.lock().unwrap();
            if method == "initialize" {
                let mut id = value.clone();
                id.set_sensitive(true);
                *session = Some(id);
            } else if session.as_ref() != Some(value) {
                return Err(INVALID);
            }
        }
        let limit = if method == "tools/list" {
            DISCOVERY_LIMIT
        } else {
            MAX_BODY_BYTES
        };
        let mut reply = stream::read(response, limit, id).await?;
        if reply["jsonrpc"] != "2.0"
            || reply["id"] != id
            || !reply["result"].is_object()
            || reply.get("error").is_some()
            || reply["result"]["isError"] == true
        {
            return Err(INVALID);
        }
        // Also check discovery responses before exposing server-provided schemas.
        filter_value(&reply, &secrets).ok_or("Hitr withheld a sensitive plugin result.")?;
        Ok(reply["result"].take())
    }

    pub(super) async fn verify(&self) -> Result<Vec<Tool>, &'static str> {
        // Only retry a transient discovery failure,
        // never authentication failures or an approved tool call.
        match self.discover().await {
            Err(NETWORK) if matches!(self.url, github::READ_ONLY | github::ALL) => {
                self.session.lock().unwrap().take();
                self.discover().await
            }
            result => result,
        }
    }

    async fn discover(&self) -> Result<Vec<Tool>, &'static str> {
        let preferred = if matches!(self.url, github::ALL | github::READ_ONLY) {
            VERSION
        } else {
            "2025-11-25"
        };
        let init = self
            .rpc(
                "initialize",
                json!({
                    "protocolVersion":preferred, "capabilities":{},
                    "clientInfo":{"name":"hitr", "version":env!("CARGO_PKG_VERSION")}
                }),
            )
            .await?;
        *self.version.lock().unwrap() = match init["protocolVersion"].as_str() {
            Some("2025-11-25") => "2025-11-25",
            Some(VERSION) => VERSION,
            Some("2025-03-26") => "2025-03-26",
            _ => return Err("This server requires a different MCP version."),
        };
        if !init["capabilities"]["tools"].is_object() {
            return Err(INVALID);
        }
        self.rpc("notifications/initialized", json!({})).await?;
        let mut tools = Vec::new();
        let mut params = json!({});
        let mut remaining = DISCOVERY_LIMIT;
        for _ in 0..16 {
            let mut list = self.rpc("tools/list", params).await?;
            remaining = remaining
                .checked_sub(list.to_string().len())
                .ok_or(INVALID)?;
            for entry in list
                .get_mut("tools")
                .and_then(Value::as_array_mut)
                .ok_or(INVALID)?
            {
                let name = entry["name"].as_str().ok_or(INVALID)?;
                if name.is_empty()
                    || name.len() > 128
                    || !name
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
                    || tools.len() >= 256
                    || tools.iter().any(|t: &Tool| t.name == name)
                {
                    return Err(INVALID);
                }
                let description = entry["description"].as_str().unwrap_or(name).to_owned();
                let name = name.to_owned();
                let schema = entry
                    .get_mut("inputSchema")
                    .and_then(Value::as_object_mut)
                    .filter(|v| v.get("type").and_then(Value::as_str) == Some("object"))
                    .ok_or(INVALID)?;
                let mut tool = Tool::new(name, description, std::mem::take(schema));
                let hints = &entry["annotations"];
                if hints["readOnlyHint"] == true && hints["destructiveHint"] != true {
                    tool.annotations = Some(rmcp::model::ToolAnnotations::new().read_only(true));
                }
                tools.push(tool);
            }
            match list.get("nextCursor") {
                None | Some(Value::Null) if !tools.is_empty() => return Ok(tools),
                Some(Value::String(cursor)) if !cursor.is_empty() && cursor.len() <= 4096 => {
                    params = json!({"cursor":cursor})
                }
                _ => return Err(INVALID),
            }
        }
        Err(INVALID)
    }

    pub(super) async fn guard(
        &self,
        value: &Value,
        vault: &VaultState,
    ) -> Result<(), &'static str> {
        super::oauth::guard(value, vault, self.tokens.lock().await.secrets())
    }

    pub(super) async fn call(
        &self,
        params: Value,
        vault: &VaultState,
    ) -> Result<Value, &'static str> {
        let mut result = self.rpc("tools/call", params).await?;
        // Only forward tool data. Don't pass through server UI or resource metadata.
        let mut content = Vec::new();
        for item in result
            .get_mut("content")
            .and_then(Value::as_array_mut)
            .ok_or(INVALID)?
        {
            let resource = item["type"] == "resource";
            let source = if resource {
                item.get_mut("resource")
            } else if item["type"] == "text" {
                Some(item)
            } else {
                None
            };
            let Some(Value::String(text)) = source.and_then(|v| v.get_mut("text")) else {
                return Err("HITR only shares text and structured data from plugins.");
            };
            if let Ok(value) = serde_json::from_str::<Value>(text) {
                self.guard(&value, vault).await?;
            }
            let mut block = json!({"type":"text"});
            block["text"] = Value::String(std::mem::take(text));
            content.push(block);
        }
        let mut output = json!({});
        output["content"] = Value::Array(content);
        if result["structuredContent"].is_object() {
            output["structuredContent"] = result["structuredContent"].take();
        }
        self.guard(&output, vault).await?;
        Ok(output)
    }
}

#[cfg(test)]
impl Client {
    pub(super) fn new(token: &str) -> Result<Self, &'static str> {
        Ok(Self::with_tokens(
            reqwest::Client::new(),
            Arc::new(tokio::sync::Mutex::new(
                super::oauth::Tokens::new(token, None)?.into(),
            )),
            github::ALL,
        ))
    }
    pub(super) fn fixture(url: String, cert: reqwest::Certificate) -> Self {
        let mut client = Self::new("test-credential").unwrap();
        client.http = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .add_root_certificate(cert)
            .build()
            .unwrap();
        client.endpoint = Some(url);
        client
    }
}

#[cfg(test)]
mod session_tests {
    use super::*;
    use crate::mcp::{plugins::STALE, tests::https_server};

    #[tokio::test]
    async fn missing_transport_session_is_not_an_auth_failure_or_a_replayed_call() {
        let (url, cert, requests) = https_server(|_| {
            vec!["HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".into()]
        });
        let client = Client::fixture(url, cert);
        *client.session.lock().unwrap() = Some(header::HeaderValue::from_static("expired-session"));
        assert_eq!(client.rpc("tools/call", json!({})).await, Err(STALE));
        assert_eq!(requests.join().unwrap().len(), 1);
        assert!(client.reconnect().session.lock().unwrap().is_none());
    }
}
