//! Native adapters publish bounded, typed MCP tools without a second server process.
//! Only adapter code chooses methods, paths and request bodies.
use super::{
    catalog::Transport,
    client::NETWORK,
    oauth::{Credentials, AUTH, WITHHELD},
    *,
};
use crate::mcp::{filter_value, MAX_BODY_BYTES};
use reqwest::{RequestBuilder, StatusCode};
use secrecy::ExposeSecret;

pub(super) const DENIED: &str = "Access denied. Check the app scopes and resource permissions.";
pub(super) const RATE: &str = "Rate limited. Wait before trying again.";
pub(super) const INPUT: &str = "Check the required tool arguments and their formats.";
const LARGE: &str = "Too much data. Narrow the query or time range.";

pub(super) const NO_TOOLS: &str =
    "No supported tools for these permissions. Check the setup instructions and reconnect.";

pub(super) fn retry_at(response: &reqwest::Response) -> Option<Instant> {
    let secs = response
        .headers()
        .get("retry-after")?
        .to_str()
        .ok()?
        .parse::<u64>()
        .ok()?;
    Instant::now().checked_add(std::time::Duration::from_secs(secs))
}

pub(super) struct Api {
    pub provider: Provider,
    pub base: String,
    pub http: reqwest::Client,
    pub credentials: tokio::sync::Mutex<Credentials>,
}

pub(super) struct Spec {
    pub name: &'static str,
    pub description: &'static str,
    pub permission: &'static str,
    pub required: &'static [&'static str],
    pub optional: &'static [&'static str],
    pub kind: ToolKind,
}

impl Spec {
    fn tool(&self) -> Tool {
        let fields = self
            .required
            .iter()
            .chain(self.optional)
            .map(|k| {
                (
                    k.to_string(),
                    json!({"type":"string","minLength":1,"maxLength":4096}),
                )
            })
            .collect::<serde_json::Map<_, _>>();
        let schema = json!({"type":"object","properties":fields,"required":self.required,"additionalProperties":false});
        Tool::new(
            self.name,
            self.description,
            schema.as_object().unwrap().clone(),
        )
    }

    fn validate(&self, args: &Value) -> Result<(), &'static str> {
        let map = args.as_object().ok_or(INPUT)?;
        if self.required.iter().any(|k| !map.contains_key(*k))
            || map.iter().any(|(k, v)| {
                !(self.required.contains(&k.as_str()) || self.optional.contains(&k.as_str()))
                    || !v.as_str().is_some_and(|s| {
                        !s.trim().is_empty() && s.len() <= 4096 && !s.contains('\0')
                    })
            })
        {
            return Err(INPUT);
        }
        Ok(())
    }
}

pub(super) fn field<'a>(args: &'a Value, key: &str) -> Result<&'a str, &'static str> {
    args[key].as_str().ok_or(INPUT)
}

impl Api {
    pub fn session(
        self: &Arc<Self>,
        account: String,
        specs: impl Iterator<Item = &'static Spec>,
    ) -> Result<Session, &'static str> {
        let mut session = Session {
            account: Some(account),
            ..Session::default()
        };
        for spec in specs {
            session.add(
                self.provider,
                spec.tool(),
                spec.kind,
                Transport::Api(self.clone()),
            );
        }
        if session.routes.is_empty() {
            return Err(NO_TOOLS);
        }
        Ok(session)
    }

    pub async fn discover(self: &Arc<Self>) -> Result<Session, &'static str> {
        match self.provider {
            Provider::OutlookEmail | Provider::OutlookCalendar => outlook::discover(self).await,
            Provider::Slack => slack::discover(self).await,
            Provider::Grafana => grafana::discover(self).await,
            _ => Err(INVALID),
        }
    }

    pub async fn guard(&self, value: &Value, vault: &VaultState) -> Result<(), &'static str> {
        let secrets = self.credentials.lock().await.secrets();
        oauth::guard(value, vault, secrets)
    }

    pub async fn send(&self, request: RequestBuilder) -> Result<Value, &'static str> {
        Ok(self.send_scoped(request).await?.0)
    }

    pub async fn send_scoped(
        &self,
        request: RequestBuilder,
    ) -> Result<(Value, String), &'static str> {
        let (token, secrets) = {
            let mut credentials = self.credentials.lock().await;
            (
                credentials.current(&self.http).await?,
                credentials.secrets(),
            )
        };
        let request = request.bearer_auth(token.expose_secret());
        let mut response = request.send().await.map_err(|_| NETWORK)?;
        match response.status() {
            StatusCode::UNAUTHORIZED => return Err(AUTH),
            StatusCode::FORBIDDEN => return Err(DENIED),
            StatusCode::TOO_MANY_REQUESTS => {
                self.credentials.lock().await.retry_at = retry_at(&response);
                return Err(RATE);
            }
            StatusCode::NOT_FOUND => {
                return Err(
                    "Resource unavailable. Check the instance URL, identifier and permissions.",
                )
            }
            StatusCode::BAD_REQUEST => return Err(INPUT),
            status if status.is_redirection() => {
                return Err("Redirect blocked. Use the final HTTPS service URL.")
            }
            status if status.is_success() => (),
            _ => {
                return Err(
                    "Provider request failed. Check the destination before retrying a write.",
                )
            }
        }
        let scopes = response
            .headers()
            .get("x-oauth-scopes")
            .and_then(|h| h.to_str().ok())
            .unwrap_or_default()
            .to_owned();
        let mut bytes = zeroize::Zeroizing::new(Vec::new());
        while let Some(chunk) = response.chunk().await.map_err(|_| NETWORK)? {
            if bytes.len() + chunk.len() > MAX_BODY_BYTES {
                return Err(LARGE);
            }
            bytes.extend_from_slice(&chunk);
        }
        let value: Value = serde_json::from_slice(&bytes).map_err(|_| INVALID)?;
        if !(value.is_object() || value.is_array()) {
            return Err(INVALID);
        }
        filter_value(&value, &secrets).ok_or(WITHHELD)?;
        Ok((value, scopes))
    }

    pub async fn call(&self, params: Value, vault: &VaultState) -> Result<Value, &'static str> {
        let specs = match self.provider {
            Provider::OutlookEmail | Provider::OutlookCalendar => outlook::tools(self.provider),
            Provider::Slack => slack::TOOLS,
            Provider::Grafana => grafana::TOOLS,
            _ => return Err(INVALID),
        };
        let spec = specs
            .iter()
            .find(|s| params["name"] == s.name)
            .ok_or(INPUT)?;
        let args = &params["arguments"];
        spec.validate(args)?;
        let value = match self.provider {
            Provider::OutlookEmail | Provider::OutlookCalendar => {
                outlook::call(self, spec.name, args).await?
            }
            Provider::Slack => slack::call(self, spec.name, args).await?,
            Provider::Grafana => grafana::call(self, spec.name, args).await?,
            _ => return Err(INVALID),
        };
        self.guard(&value, vault).await?;
        let output = json!({"content":[{"type":"text","text":value.to_string()}]});
        if output.to_string().len() > MAX_BODY_BYTES {
            return Err(LARGE);
        }
        Ok(output)
    }
}
