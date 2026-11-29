//! Request firing.
//!
//! Resolves `{{var}}` templates against the currently-selected env, pulls
//! secret values from the vault at fire-time (never earlier — so keychain
//! prompts happen only when actually needed), sends via reqwest, and returns
//! a JSON-serializable `FiredResponse` for the frontend to render.

use crate::model::*;
use crate::vault::{self, VaultData};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::time::Instant;

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct FiredResponse {
    pub status: u16,
    pub status_text: String,
    pub latency_ms: u64,
    pub headers: Vec<(String, String)>,
    pub body: String,
    pub is_json: bool,
    pub final_url: String,
    #[serde(default)]
    pub sent_at: u64,
    #[serde(default)]
    pub environment: String,
    #[serde(default)]
    pub method: String,
    #[serde(default)]
    pub request_url: String,
    #[serde(default)]
    pub body_note: Option<String>,
    #[serde(default)]
    pub warning: Option<String>,
}

pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

pub fn request_vars(env: Option<&Env>, vault_data: Option<&VaultData>) -> HashMap<String, String> {
    let mut vars = env
        .map(|env| resolve_env_vars(env, vault_data))
        .unwrap_or_default();
    if let Some(data) = vault_data {
        for (key, value) in &data.secrets {
            if let Some(name) = key.strip_prefix("requests/") {
                vars.insert(name.to_string(), value.clone());
            }
        }
    }
    vars
}

pub fn as_curl(
    request: &reqwest::Request,
    include_credentials: bool,
    secrets: &[String],
) -> String {
    fn quote(s: &str) -> String {
        format!("'{}'", s.replace('\'', "'\\''"))
    }
    let protect = |text: &str| {
        if include_credentials {
            return text.to_string();
        }
        let mut out = text.to_string();
        let mut secrets = secrets.to_vec();
        secrets.sort_by_key(|s| std::cmp::Reverse(s.len()));
        for secret in secrets.iter().filter(|s| !s.is_empty()) {
            out = out.replace(secret, "REDACTED");
            let encoded: String = url::form_urlencoded::byte_serialize(secret.as_bytes()).collect();
            out = out.replace(&encoded, "REDACTED");
        }
        out
    };
    let mut lines = vec![format!(
        "curl --request {} {}",
        request.method(),
        quote(&if include_credentials {
            request.url().to_string()
        } else {
            crate::credentials::redacted_url(request.url(), secrets)
        })
    )];
    for (name, value) in request.headers() {
        let value = value.to_str().unwrap_or_default();
        let value = if !include_credentials && crate::credentials::sensitive_name(name.as_str()) {
            "REDACTED".to_string()
        } else {
            protect(value)
        };
        lines.push(format!("  --header {}", quote(&format!("{name}: {value}"))));
    }
    if let Some(body) = request.body().and_then(|body| body.as_bytes()) {
        lines.push(format!(
            "  --data-raw {}",
            quote(&protect(&String::from_utf8_lossy(body)))
        ));
    }
    lines.join(" \\\n")
}

/// Merge non-secret env values with secret values pulled from the vault.
/// Non-secret vars come from the yml directly; secret vars come from vault
/// keyed under `<envName>/<varName>`. Missing secrets simply don't appear in
/// the output map — substitution then leaves `{{name}}` intact.
pub fn resolve_env_vars(env: &Env, vault_data: Option<&VaultData>) -> HashMap<String, String> {
    let mut out = HashMap::with_capacity(env.variables.len());
    for v in &env.variables {
        if v.secret {
            if let Some(data) = vault_data {
                if let Some(val) = vault::get_from(data, &env.name, &v.name) {
                    out.insert(v.name.clone(), val);
                    continue;
                }
            }
            continue;
        }
        if !v.value.is_empty() {
            out.insert(v.name.clone(), v.value.clone());
        }
    }
    out
}

/// Strip `//` line comments and `/*…*/` block comments from a JSON string,
/// leaving strings intact. Comments inside string literals are preserved.
/// State machine: track "inside-string" vs "inside-comment" flags, respect
/// backslash escapes inside strings.
pub fn strip_json_comments(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(s.len());
    let mut i = 0;
    let mut in_str = false;
    let mut escape = false;
    while i < bytes.len() {
        let c = bytes[i];
        if in_str {
            out.push(c);
            if escape {
                escape = false;
            } else if c == b'\\' {
                escape = true;
            } else if c == b'"' {
                in_str = false;
            }
            i += 1;
            continue;
        }
        if c == b'"' {
            in_str = true;
            out.push(b'"');
            i += 1;
            continue;
        }
        if c == b'/' && i + 1 < bytes.len() {
            match bytes[i + 1] {
                b'/' => {
                    // line comment: skip until newline (keep the newline)
                    let mut j = i + 2;
                    while j < bytes.len() && bytes[j] != b'\n' {
                        j += 1;
                    }
                    i = j;
                    continue;
                }
                b'*' => {
                    let mut j = i + 2;
                    while j + 1 < bytes.len() && !(bytes[j] == b'*' && bytes[j + 1] == b'/') {
                        j += 1;
                    }
                    i = (j + 2).min(bytes.len());
                    continue;
                }
                _ => {}
            }
        }
        out.push(c);
        i += 1;
    }
    String::from_utf8(out).expect("removing ASCII comments preserves UTF-8")
}

/// Replace `{{name}}` occurrences in `s` with values from `vars`. Returns
/// the substituted string plus the list of var names that were unresolved
/// (so the caller can surface them in an error message).
///
/// Unresolved vars are left as literal `{{name}}` in the output — visible
/// so the user sees what's missing.
pub fn substitute(s: &str, vars: &HashMap<String, String>) -> (String, Vec<String>) {
    let mut out = String::with_capacity(s.len());
    let mut missing = Vec::new();
    let mut rest = s;
    while let Some(open) = rest.find("{{") {
        out.push_str(&rest[..open]);
        let after = &rest[open + 2..];
        if let Some(close) = after.find("}}") {
            let key = after[..close].trim();
            if let Some(v) = vars.get(key) {
                out.push_str(v);
            } else {
                missing.push(key.to_string());
                out.push_str("{{");
                out.push_str(&after[..close]);
                out.push_str("}}");
            }
            rest = &after[close + 2..];
        } else {
            out.push_str(&rest[open..]);
            rest = "";
            break;
        }
    }
    out.push_str(rest);
    (out, missing)
}

/// Fire a request. Substitutes vars, adds bearer auth if `bearerToken` is
/// present in the env and the request lacks an `Authorization` header,
/// follows up to 5 redirects, pretty-prints JSON responses, returns
/// status/latency/headers/body wrapped in a `FiredResponse`.
///
/// Fails early with a specific message if the URL contains any unresolved
/// `{{var}}` — reqwest's own "builder error" is opaque and unhelpful.
pub async fn fire(
    req: &Request,
    env: Option<&Env>,
    vault_data: Option<&VaultData>,
) -> Result<FiredResponse, String> {
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::limited(5))
        .timeout(std::time::Duration::from_secs(30))
        .connect_timeout(std::time::Duration::from_secs(10))
        .build()
        .map_err(|e| e.to_string())?;
    let request = prepare(&client, req, env, vault_data, RequestMode::Desktop)?;
    let started = Instant::now();
    let sent_at = now_ms();
    let request_url = request.url().to_string();
    let mut resp = client.execute(request).await.map_err(network_error)?;
    let status = resp.status().as_u16();
    let status_text = resp.status().canonical_reason().unwrap_or("").to_string();
    let final_url = resp.url().to_string();
    let headers: Vec<(String, String)> = resp
        .headers()
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_str().unwrap_or("").to_string()))
        .collect();
    let is_json = headers
        .iter()
        .any(|(k, v)| k.eq_ignore_ascii_case("content-type") && v.contains("json"));
    const MAX_BODY: usize = 5 * 1024 * 1024;
    let mut bytes = Vec::new();
    let mut body_note = None;
    while let Some(chunk) = resp.chunk().await.map_err(network_error)? {
        let available = MAX_BODY.saturating_sub(bytes.len());
        bytes.extend_from_slice(&chunk[..chunk.len().min(available)]);
        if chunk.len() > available {
            body_note = Some("Response preview limited to 5 MB.".into());
            break;
        }
    }
    let text = match String::from_utf8(bytes) {
        Ok(text) => text,
        Err(error) if body_note.is_some() && error.utf8_error().error_len().is_none() => {
            String::from_utf8_lossy(&error.as_bytes()[..error.utf8_error().valid_up_to()])
                .into_owned()
        }
        Err(error) => {
            body_note = Some(format!(
                "Binary response ({} bytes received). Text preview unavailable.",
                error.as_bytes().len()
            ));
            String::new()
        }
    };
    let body = if is_json {
        serde_json::from_str::<serde_json::Value>(&text)
            .and_then(|v| serde_json::to_string_pretty(&v))
            .unwrap_or(text)
    } else {
        text
    };
    let latency_ms = started.elapsed().as_millis() as u64;
    Ok(FiredResponse {
        status,
        status_text,
        latency_ms,
        headers,
        body,
        is_json,
        final_url,
        sent_at,
        environment: env
            .map(|env| env.name.clone())
            .unwrap_or_else(|| "No environment".into()),
        method: req.http.method.clone(),
        request_url,
        body_note,
        warning: None,
    })
}

fn network_error(error: reqwest::Error) -> String {
    if error.is_timeout() {
        "Request timed out after 30 seconds. Check the server and try again.".into()
    } else if error.is_connect() {
        "Could not connect. Check the address, network, and whether the server is running.".into()
    } else {
        format!("Could not complete the request: {}", error.without_url())
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum RequestMode {
    Desktop,
    Mcp,
}

/// In MCP mode the environment base URL restricts where credentials can be sent.
pub fn prepare(
    client: &reqwest::Client,
    req: &Request,
    env: Option<&Env>,
    vault_data: Option<&VaultData>,
    mode: RequestMode,
) -> Result<reqwest::Request, String> {
    let vars = request_vars(env, vault_data);
    let mut all_missing = std::collections::BTreeSet::new();

    let (url, miss) = substitute(&req.http.url, &vars);
    for m in miss {
        all_missing.insert(m);
    }

    if url.contains("{{") {
        return Err(format!(
            "Missing variables: {}. Set their values in environment settings or unlock saved credentials.",
            all_missing.iter().cloned().collect::<Vec<_>>().join(", ")
        ));
    }

    let method = req.http.method.to_uppercase();

    let m = reqwest::Method::from_bytes(method.as_bytes()).map_err(|e| e.to_string())?;
    let mut parsed =
        reqwest::Url::parse(&url).map_err(|_| "Enter a complete HTTP or HTTPS URL.".to_string())?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err("Use an HTTP or HTTPS URL.".into());
    }
    if mode == RequestMode::Mcp {
        if parsed.scheme() != "https"
            || !parsed.username().is_empty()
            || parsed.password().is_some()
        {
            return Err("MCP requires an HTTPS URL without embedded credentials.".into());
        }
        if env.is_some_and(|env| env.variables.iter().any(|var| var.name == "baseUrl")) {
            let base = vars
                .get("baseUrl")
                .and_then(|url| reqwest::Url::parse(url).ok())
                .ok_or("Could not resolve the environment’s baseUrl.")?;
            if parsed.origin() != base.origin() {
                return Err("Request does not match the environment’s HTTPS origin.".into());
            }
        }
        if req
            .http
            .headers
            .iter()
            .any(|header| header.enabled != Some(false) && header.name.eq_ignore_ascii_case("host"))
            || req.http.auth_config.as_ref().is_some_and(|auth| {
                auth.mode == "api_key"
                    && matches!(auth.r#in.as_str(), "" | "header")
                    && auth.key.eq_ignore_ascii_case("host")
            })
        {
            return Err("MCP requests cannot override the Host header.".into());
        }
    }
    // Append enabled params from the params tab. Existing query keys in the
    // URL are left alone; params tab rows are added, so URL wins on conflict.
    // Substitute {{var}} in each key/value first.
    let existing_query: std::collections::HashSet<String> = parsed
        .query_pairs()
        .map(|(name, _)| name.into_owned())
        .collect();
    for p in &req.http.params {
        if p.enabled == Some(false) {
            continue;
        }
        if p.name.is_empty() || existing_query.contains(&p.name) {
            continue;
        }
        let (k, mk) = substitute(&p.name, &vars);
        let (v, mv) = substitute(&p.value, &vars);
        for m in mk {
            all_missing.insert(m);
        }
        for m in mv {
            all_missing.insert(m);
        }
        parsed.query_pairs_mut().append_pair(&k, &v);
    }
    // api_key-in-query must be appended before parsed is consumed by request()
    let auth_mode = req
        .http
        .auth_config
        .as_ref()
        .map(|a| a.mode.as_str())
        .unwrap_or("inherit");
    if auth_mode == "api_key" {
        if let Some(ac) = &req.http.auth_config {
            if ac.r#in == "query" {
                let (val, missing) = substitute(&ac.token, &vars);
                all_missing.extend(missing);
                let key = ac.key.as_str();
                if !key.is_empty() && !val.is_empty() {
                    parsed.query_pairs_mut().append_pair(key, &val);
                }
            }
        }
    }

    let mut rb = client.request(m, parsed);

    for h in &req.http.headers {
        if h.enabled == Some(false) {
            continue;
        }
        let (val, miss) = substitute(&h.value, &vars);
        for m in miss {
            all_missing.insert(m);
        }
        rb = rb.header(&h.name, val);
    }
    // Apply auth. Explicit auth_config wins; fall back to legacy env bearerToken.
    let has_auth_header = req
        .http
        .headers
        .iter()
        .any(|h| h.enabled != Some(false) && h.name.eq_ignore_ascii_case("authorization"));
    match auth_mode {
        "none" => {}
        "bearer" => {
            if !has_auth_header {
                if let Some(ac) = &req.http.auth_config {
                    let (tok, missing) = substitute(&ac.token, &vars);
                    all_missing.extend(missing);
                    if !tok.is_empty() {
                        rb = rb.header("Authorization", format!("Bearer {}", tok));
                    }
                }
            }
        }
        "api_key" => {
            if let Some(ac) = &req.http.auth_config {
                // header placement only — query was handled above
                if ac.r#in == "header" || ac.r#in.is_empty() {
                    let (val, missing) = substitute(&ac.token, &vars);
                    all_missing.extend(missing);
                    let key = ac.key.as_str();
                    if !key.is_empty() && !val.is_empty() {
                        rb = rb.header(key, val);
                    }
                }
            }
        }
        "basic" => {
            if !has_auth_header {
                if let Some(ac) = &req.http.auth_config {
                    let (user, missing) = substitute(&ac.key, &vars);
                    all_missing.extend(missing);
                    let (pass, missing) = substitute(&ac.token, &vars);
                    all_missing.extend(missing);
                    if !user.is_empty() {
                        let pass_opt: Option<&str> =
                            if pass.is_empty() { None } else { Some(&pass) };
                        rb = rb.basic_auth(&user, pass_opt);
                    }
                }
            }
        }
        // "inherit" or anything else — fall back to env bearerToken
        _ => {
            if !has_auth_header {
                if let Some(bearer) = vars.get("bearerToken") {
                    rb = rb.header("Authorization", format!("Bearer {}", bearer));
                } else if env.is_some_and(|env| {
                    env.variables
                        .iter()
                        .any(|v| v.name == "bearerToken" && v.secret)
                }) {
                    all_missing.insert("bearerToken".to_string());
                }
            }
        }
    }

    if let Some(body_type) = req.http.body.r#type.as_deref() {
        // Bruno's on-disk yml stores the body under `body.data` regardless of
        // type. Some newer variants use `body.json` / `body.text`. Take
        // whichever field is populated.
        let raw = match body_type {
            "json" => req.http.body.json_template().unwrap_or_default().to_owned(),
            "text" => req
                .http
                .body
                .text
                .clone()
                .filter(|s| !s.is_empty())
                .or_else(|| req.http.body.data.clone())
                .unwrap_or_default(),
            _ => req.http.body.data.clone().unwrap_or_default(),
        };
        if !raw.is_empty() {
            let cleaned = if body_type == "json" {
                strip_json_comments(&raw)
            } else {
                raw
            };
            let (sub, miss) = substitute(&cleaned, &vars);
            for m in miss {
                all_missing.insert(m);
            }
            let has_ct =
                req.http.headers.iter().any(|h| {
                    h.enabled != Some(false) && h.name.eq_ignore_ascii_case("content-type")
                });
            if body_type == "json" && !has_ct {
                rb = rb.header("Content-Type", "application/json");
            }
            rb = rb.body(sub);
        }
    }

    if !all_missing.is_empty() {
        return Err(format!(
            "Missing variables: {}. Set their values in environment settings or unlock saved credentials.",
            all_missing.into_iter().collect::<Vec<_>>().join(", ")
        ));
    }
    rb.build().map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comments_preserve_unicode_and_strings() {
        let body = "{\"message\":\"世界 🌍 // preserved\", /* note */ \"n\": 1 // comment\n}";
        let parsed: serde_json::Value = serde_json::from_str(&strip_json_comments(body)).unwrap();
        assert_eq!(parsed["message"], "世界 🌍 // preserved");
        assert_eq!(parsed["n"], 1);
    }

    #[tokio::test]
    async fn unresolved_values_fail_before_request() {
        let mut req = Request::default();
        req.http.method = "POST".into();
        req.http.url = "http://127.0.0.1:1/".into();
        req.http.headers.push(KV {
            name: "x-test".into(),
            value: "{{header}}".into(),
            ..Default::default()
        });
        req.http.params.push(KV {
            name: "filter".into(),
            value: "{{query}}".into(),
            ..Default::default()
        });
        req.http.body = Body {
            r#type: Some("json".into()),
            data: Some("{\"v\":\"{{body}}\"}".into()),
            ..Default::default()
        };
        req.http.auth_config = Some(AuthConfig {
            mode: "bearer".into(),
            token: "{{token}}".into(),
            ..Default::default()
        });
        let error = fire(&req, None, None).await.unwrap_err();
        for name in ["header", "query", "body", "token"] {
            assert!(error.contains(name), "missing {name} in {error}");
        }
    }

    #[test]
    fn locked_secret_never_falls_back_to_yaml_value() {
        let env = Env {
            name: "dev".into(),
            variables: vec![EnvVar {
                name: "token".into(),
                value: "stale".into(),
                secret: true,
            }],
            ..Default::default()
        };
        assert!(!resolve_env_vars(&env, None).contains_key("token"));
    }
}

#[cfg(test)]
mod consumer_tests {
    use super::*;
    fn request() -> Request {
        let mut req = Request::default();
        req.http.method = "POST".into();
        req.http.url = "https://example.test/items".into();
        req
    }
    #[test]
    fn curl_and_wire_share_query_auth_json_and_comment_handling() {
        let mut req = request();
        req.http.params.push(KV {
            name: "q".into(),
            value: "a b&c".into(),
            enabled: Some(true),
            ..Default::default()
        });
        req.http.body = Body {
            r#type: Some("json".into()),
            data: Some("{\"n\":1 /* remove */}".into()),
            ..Default::default()
        };
        req.http.auth_config = Some(AuthConfig {
            mode: "bearer".into(),
            token: "fixture-secret".into(),
            ..Default::default()
        });
        let wire = prepare(
            &reqwest::Client::new(),
            &req,
            None,
            None,
            RequestMode::Desktop,
        )
        .unwrap();
        let curl = as_curl(&wire, true, &[]);
        assert!(curl.contains(wire.url().as_str()));
        assert!(curl.contains("Bearer fixture-secret"));
        assert!(curl.contains("application/json"));
        assert!(!curl.contains("remove"));
        let redacted = as_curl(&wire, false, &["fixture-secret".into()]);
        assert!(!redacted.contains("fixture-secret"));
        let imported = crate::curl::parse_curl(&curl).unwrap();
        let copied_wire = prepare(
            &reqwest::Client::new(),
            &imported,
            None,
            None,
            RequestMode::Desktop,
        )
        .unwrap();
        assert_eq!(wire.method(), copied_wire.method());
        assert_eq!(wire.url(), copied_wire.url());
        assert_eq!(wire.headers(), copied_wire.headers());
        assert_eq!(
            wire.body().unwrap().as_bytes(),
            copied_wire.body().unwrap().as_bytes()
        );
    }
    #[test]
    fn api_key_defaults_to_header_and_query_requires_explicit_placement() {
        let mut req = request();
        req.http.auth_config = Some(AuthConfig {
            mode: "api_key".into(),
            key: "X-API-Key".into(),
            token: "fixture-key".into(),
            ..Default::default()
        });
        let wire = prepare(
            &reqwest::Client::new(),
            &req,
            None,
            None,
            RequestMode::Desktop,
        )
        .unwrap();
        assert_eq!(wire.headers()["X-API-Key"], "fixture-key");
        assert_eq!(wire.url().query(), None);
        req.http.auth_config.as_mut().unwrap().r#in = "query".into();
        let wire = prepare(
            &reqwest::Client::new(),
            &req,
            None,
            None,
            RequestMode::Desktop,
        )
        .unwrap();
        assert!(!wire.headers().contains_key("X-API-Key"));
        assert!(wire
            .url()
            .query_pairs()
            .any(|(name, value)| name == "X-API-Key" && value == "fixture-key"));
    }
    #[tokio::test]
    async fn captures_context_and_handles_binary_responses() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = [0; 2048];
            stream.read(&mut request).await.unwrap();
            stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nContent-Type: application/octet-stream\r\nConnection: close\r\n\r\n\xff\xfe").await.unwrap();
        });
        let mut req = request();
        req.http.url = url;
        let result = fire(&req, None, None).await.unwrap();
        server.await.unwrap();
        assert_eq!(result.method, "POST");
        assert!(result.sent_at > 0);
        assert!(result.body.is_empty());
        assert!(result.body_note.unwrap().contains("Binary"));
    }
}
