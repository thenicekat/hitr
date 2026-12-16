//! Desktop PKCE authorization. Only the provider token endpoint receives client credentials.
use super::oauth::{self, Credentials};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use secrecy::{ExposeSecret, SecretString};
use sha2::{Digest, Sha256};
use std::time::Duration;
use tauri_plugin_opener::OpenerExt;
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::TcpListener,
    time::timeout,
};
use url::Url;

pub(super) const REDIRECT: &str = "http://localhost:47831/oauth/callback";
const FAILED: &str =
    "Sign-in failed. Check the public client ID, localhost redirect and consent settings.";
const DENIED: &str = "Authorization declined or blocked by your organization.";
pub(super) struct Flow {
    pub authorize: String,
    pub endpoint: String,
    pub client_id: String,
    pub scopes: String,
    pub slack: bool,
    pub options: oauth::TokenOptions,
    pub issuer: Option<String>,
}

fn random() -> Result<SecretString, &'static str> {
    let mut buf = zeroize::Zeroizing::new([0u8; 32]);
    getrandom::fill(&mut *buf).map_err(|_| FAILED)?;
    Ok(URL_SAFE_NO_PAD.encode(*buf).into())
}

fn challenge(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

fn parse(request: &str, state: &str) -> Option<Result<SecretString, &'static str>> {
    let target = request.strip_prefix("GET ")?.split_once(" HTTP/1.")?.0;
    if !target.starts_with("/oauth/callback?") {
        return None;
    }
    let url = Url::parse(&format!("http://localhost{target}")).ok()?;
    let mut states = url.query_pairs().filter(|(k, _)| k == "state");
    if states.next()?.1 != state || states.next().is_some() {
        return None;
    }
    if url.query_pairs().any(|(k, _)| k == "error") {
        return Some(Err(DENIED));
    }
    let mut codes = url.query_pairs().filter(|(k, _)| k == "code");
    let code = codes.next()?.1;
    if code.is_empty() || codes.next().is_some() {
        return None;
    }
    Some(Ok(code.into_owned().into()))
}

fn issuer_matches(line: &str, issuer: &str) -> bool {
    let Some(target) = line.split_whitespace().nth(1) else {
        return false;
    };
    let Ok(url) = Url::parse(&format!("http://localhost{target}")) else {
        return false;
    };
    let mut values = url.query_pairs().filter(|(k, _)| k == "iss");
    values.next().is_some_and(|(_, v)| v == issuer) && values.next().is_none()
}

async fn callback(
    listener: TcpListener,
    state: &str,
    issuer: Option<&str>,
) -> Result<SecretString, &'static str> {
    use tokio::io::AsyncReadExt;
    loop {
        let (mut stream, _) = listener.accept().await.map_err(|_| FAILED)?;
        let mut line = String::new();
        let mut reader = BufReader::new((&mut stream).take(16384));
        if !matches!(
            timeout(Duration::from_secs(2), reader.read_line(&mut line)).await,
            Ok(Ok(_))
        ) || !line.ends_with("\r\n")
        {
            continue;
        }
        let Some(result) = parse(&line, state) else {
            continue;
        };
        if result.is_ok() && issuer.is_some_and(|i| !issuer_matches(&line, i)) {
            return Err(FAILED);
        }
        let _=stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\n\r\nReturn to HITR to check your connection.").await;
        return result;
    }
}

impl Flow {
    pub(super) fn url(&self, state: &str, verifier: &str) -> Result<Url, &'static str> {
        let mut url = Url::parse(&self.authorize).map_err(|_| FAILED)?;
        url.query_pairs_mut().extend_pairs([
            ("client_id", self.client_id.as_str()),
            ("redirect_uri", REDIRECT),
            ("response_type", "code"),
            ("state", state),
            ("code_challenge_method", "S256"),
            ("code_challenge", &challenge(verifier)),
        ]);
        if !self.scopes.is_empty() {
            url.query_pairs_mut()
                .append_pair("scope", if self.slack { "" } else { &self.scopes });
        }
        if let Some(resource) = &self.options.resource {
            url.query_pairs_mut().append_pair("resource", resource);
        }
        if self.options.secret.is_some() {
            url.query_pairs_mut().append_pair("access_type", "offline");
        }
        if self.slack {
            url.query_pairs_mut()
                .append_pair("user_scope", &self.scopes);
        }
        Ok(url)
    }

    pub async fn login(
        self,
        app: &tauri::AppHandle,
        http: &reqwest::Client,
    ) -> Result<Credentials, &'static str> {
        let listener = TcpListener::bind(("127.0.0.1", 47831)).await.map_err(|_| {
            "Local sign-in port 47831 is busy. Finish another sign-in and try again."
        })?;
        let (state, verifier) = (random()?, random()?);
        let url = self.url(state.expose_secret(), verifier.expose_secret())?;
        app.opener()
            .open_url(url.to_string(), None::<&str>)
            .map_err(|_| "Couldn’t open your browser.")?;
        let code = timeout(
            Duration::from_secs(300),
            callback(listener, state.expose_secret(), self.issuer.as_deref()),
        )
        .await
        .map_err(|_| "Sign-in timed out. Connect again.")??;
        self.exchange(http, code.expose_secret(), verifier.expose_secret())
            .await
    }

    pub(super) async fn exchange(
        self,
        http: &reqwest::Client,
        code: &str,
        verifier: &str,
    ) -> Result<Credentials, &'static str> {
        let mut fields = vec![
            ("client_id", self.client_id.as_str()),
            ("redirect_uri", REDIRECT),
            ("grant_type", "authorization_code"),
            ("code", code),
            ("code_verifier", verifier),
        ];
        self.options.apply(&mut fields);
        let response = http
            .post(&self.endpoint)
            .form(&fields)
            .send()
            .await
            .map_err(|_| super::client::NETWORK)?;
        let mut body = oauth::json_response(response, FAILED).await?;
        if self.slack {
            if body["ok"] != true {
                return Err(FAILED);
            }
            body = body["authed_user"].take();
        }
        let mut credentials = Credentials::oauth(body, self.client_id, self.endpoint)?;
        credentials.options = self.options;
        Ok(credentials)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn callback_issuer_is_bound_to_the_selected_authorization_server() {
        let issuer = "https://id.example.invalid";
        let matches =
            |query: &str| issuer_matches(&format!("GET /oauth/callback?{query} HTTP/1.1"), issuer);
        assert!(matches("iss=https%3A%2F%2Fid.example.invalid"));
        assert!(!matches("code=sample"));
        assert!(!matches("iss=https://other.example.invalid"));
        assert!(!matches(
            "iss=https://id.example.invalid&iss=https://id.example.invalid"
        ));
    }

    #[tokio::test]
    async fn outlook_rotation_is_serialized_and_lost_scopes_fail_closed() {
        use super::super::{outlook, BrowserOptions};
        use crate::mcp::tests::https_server;
        let (base, cert, server) = https_server(|_| {
            ["Mail.Read User.Read", "Mail.Read User.Read", "User.Read"]
                .into_iter()
                .enumerate()
                .map(|(i, scope)| {
                    let body = serde_json::json!({
                        "access_token":format!("fresh-{i}"),"token_type":"Bearer",
                        "refresh_token":format!("rotation-{i}"),"scope":scope,"expires_in":3600
                    })
                    .to_string();
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    )
                })
                .collect()
        });
        let http = reqwest::Client::builder()
            .no_proxy()
            .add_root_certificate(cert)
            .build()
            .unwrap();
        let mut flow = outlook::flow(
            super::super::Provider::OutlookEmail,
            BrowserOptions {
                client_id: "00000000-0000-4000-8000-000000000000".into(),
                ..Default::default()
            },
        )
        .unwrap();
        let url = flow.url("state", "verifier").unwrap();
        assert_eq!(url.host_str(), Some("login.microsoftonline.com"));
        assert!(url
            .query_pairs()
            .any(|(k, v)| k == "scope" && v.contains("offline_access")));
        assert!(!url.as_str().contains("user_scope"));
        flow.endpoint = base;
        let c = tokio::sync::Mutex::new(
            flow.exchange(&http, "fake-code", "fake-verifier")
                .await
                .unwrap(),
        );
        c.lock().await.expire();
        let read = || async { c.lock().await.current(&http).await.unwrap() };
        let (first, second) = tokio::join!(read(), read());
        assert_eq!(first.expose_secret(), "fresh-1");
        assert_eq!(second.expose_secret(), "fresh-1");
        c.lock().await.expire();
        assert!(c.lock().await.current(&http).await.is_err());
        let requests = server.join().unwrap();
        assert_eq!(requests.len(), 3);
        assert!(requests[2].contains("refresh_token=rotation-1"));
        assert!(!requests.iter().any(|r| r.contains("client_secret")));
    }

    #[tokio::test]
    async fn slack_exchange_rotation_and_callback() {
        use crate::mcp::tests::https_server;
        let (base, cert, server) = https_server(|_| {
            [r#"{"ok":true,"authed_user":{"access_token":"start","refresh_token":"rotate","expires_in":3600,"scope":"channels:read"}}"#,
             r#"{"ok":true,"access_token":"next","refresh_token":"second","expires_in":3600}"#,
             r#"{"ok":false,"error":"invalid_refresh_token"}"#].into_iter().map(|body|format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len())).collect()
        });
        let http = reqwest::Client::builder()
            .no_proxy()
            .add_root_certificate(cert)
            .build()
            .unwrap();
        let mut flow = super::super::slack::flow("1.2".into(), false).unwrap();
        let url = flow.url("state", "fixture-verifier").unwrap();
        assert!(!url.as_str().contains("fixture-verifier"));
        assert!(url.as_str().contains("user_scope=channels"));
        flow.endpoint = base;
        let mut c = flow
            .exchange(&http, "fixture-code", "fixture-verifier")
            .await
            .unwrap();
        assert_eq!(c.current(&http).await.unwrap().expose_secret(), "start");
        c.expire();
        assert_eq!(c.current(&http).await.unwrap().expose_secret(), "next");
        c.expire();
        assert!(c.current(&http).await.is_err());
        let req = server.join().unwrap();
        assert!(req[0].contains("code_verifier=fixture-verifier"));
        assert!(!req[0].contains("client_secret"));
        assert!(req[1].contains("refresh_token=rotate"));
        assert!(req[2].contains("refresh_token=second"));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let task = tokio::spawn(callback(listener, "nonce", None));
        for state in ["invalid", "nonce"] {
            let mut socket = tokio::net::TcpStream::connect(addr).await.unwrap();
            socket
                .write_all(
                    format!("GET /oauth/callback?state={state}&code=demo HTTP/1.1\r\n\r\n")
                        .as_bytes(),
                )
                .await
                .unwrap();
        }
        assert_eq!(
            timeout(Duration::from_secs(3), task)
                .await
                .unwrap()
                .unwrap()
                .unwrap()
                .expose_secret(),
            "demo"
        );
    }

    #[test]
    fn slack_s256_and_state() {
        assert_eq!(
            challenge("secretpassword"),
            "ldMBaaWcQYtSATMV_IG8mf3wp7A6EW80arYoSW80ntU"
        );
        for q in [
            "state=b&code=c",
            "state=a&state=a&code=c",
            "state=a",
            "state=a&code=c&code=d",
        ] {
            assert!(parse(&format!("GET /oauth/callback?{q} HTTP/1.1"), "a").is_none());
        }
        assert!(parse(
            "GET /oauth/callback?state=a&error=access_denied HTTP/1.1",
            "a"
        )
        .unwrap()
        .is_err());
        assert_eq!(
            parse("GET /oauth/callback?state=a&code=123 HTTP/1.1", "a")
                .unwrap()
                .unwrap()
                .expose_secret(),
            "123"
        );
    }
}
