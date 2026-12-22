//! Keep credential values in the vault; collections contain references only.
use crate::{
    model::Request,
    vault::{self, VaultData},
};
use sha2::{Digest, Sha256};
static SECRET_SEQUENCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub fn sensitive_name(name: &str) -> bool {
    let name: String = name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect();
    matches!(
        name.as_str(),
        "authorization"
            | "proxyauthorization"
            | "cookie"
            | "setcookie"
            | "password"
            | "passwd"
            | "secret"
            | "clientsecret"
            | "token"
            | "accesstoken"
            | "refreshtoken"
            | "apikey"
            | "xapikey"
            | "key"
    ) || name.ends_with("token")
        || name.ends_with("secret")
}

fn sensitive_query(name: &str, value: &str) -> bool {
    // GitHub's secret-scanning API uses this flag to suppress secrets in responses.
    if name == "hide_secret" && matches!(value, "true" | "false") {
        return false;
    }
    sensitive_name(name)
}

pub fn protect(req: &mut Request, data: &mut VaultData) -> bool {
    let mut changed = false;
    let path = req.path.clone();
    let mut protect_value = |location: &str, value: &mut String| {
        if value.is_empty() || value.contains("{{") {
            return;
        }
        let sequence = SECRET_SEQUENCE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let digest = hex::encode(Sha256::digest(
            format!("{path}:{location}:{}:{sequence}", crate::http::now_ms()).as_bytes(),
        ));
        let name = format!("hitr_secret_{}", &digest[..20]);
        vault::set_in(data, "requests", &name, value);
        *value = format!("{{{{{name}}}}}");
        changed = true;
    };
    if let Some(auth) = &mut req.http.auth_config {
        // A request can still hold an entered secret after switching auth modes.
        protect_value("auth", &mut auth.token);
    }
    for (i, header) in req.http.headers.iter_mut().enumerate() {
        if sensitive_name(&header.name) {
            protect_value(&format!("header:{i}:{}", header.name), &mut header.value);
        }
    }
    for (i, param) in req.http.params.iter_mut().enumerate() {
        if sensitive_query(&param.name, &param.value) {
            protect_value(&format!("query:{i}:{}", param.name), &mut param.value);
        }
    }
    if let Some((base, query)) = req.http.url.split_once('?') {
        let base = base.to_string();
        let mut pairs: Vec<(String, String)> = url::form_urlencoded::parse(query.as_bytes())
            .into_owned()
            .collect();
        let mut query_changed = false;
        for (name, value) in &mut pairs {
            if sensitive_query(name, value) && !value.contains("{{") && !value.is_empty() {
                protect_value(&format!("url:{name}"), value);
                query_changed = true;
            }
        }
        if query_changed {
            req.http.url = base;
            for (name, value) in pairs {
                req.http.params.push(crate::model::KV {
                    name,
                    value,
                    enabled: Some(true),
                    ..Default::default()
                });
            }
        }
    }
    changed
}

pub fn has_literal_credentials(req: &Request) -> bool {
    let mut copy = req.clone();
    protect(&mut copy, &mut VaultData::default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_boolean_hide_secret_query_values_are_public() {
        for flag in ["true", "false"] {
            let mut req = Request::default();
            req.http.url = format!("https://example.test/?hide_secret={flag}");
            assert!(!has_literal_credentials(&req));

            let wire = reqwest::Client::new().get(&req.http.url).build().unwrap();
            let secrets = values(&wire, None);
            assert!(secrets.is_empty());
            assert_eq!(redacted_url(wire.url(), &secrets), req.http.url);
            assert!(sensitive_query("client_secret", flag));
        }

        let mut req = Request::default();
        req.http.url = "https://example.test/?hide_secret=private".into();
        req.http.headers.push(crate::model::KV {
            name: "hide_secret".into(),
            value: "false".into(),
            ..Default::default()
        });
        let mut vault = VaultData::default();
        assert!(protect(&mut req, &mut vault));
        assert_eq!(vault.secrets.len(), 2);
    }

    #[test]
    fn disabled_or_inherited_auth_never_persists_a_literal_token() {
        for mode in ["none", ""] {
            let mut req = Request::default();
            req.http.auth_config = Some(crate::model::AuthConfig {
                mode: mode.into(),
                token: "inactive-token".into(),
                ..Default::default()
            });
            assert!(has_literal_credentials(&req));
            let mut vault = VaultData::default();
            assert!(protect(&mut req, &mut vault));
            assert!(!serde_yaml::to_string(&req)
                .unwrap()
                .contains("inactive-token"));
            assert_eq!(vault.secrets.len(), 1);
            assert!(!has_literal_credentials(&req));
        }
    }

    #[test]
    fn credentials_are_replaced_by_stable_vault_references() {
        let mut req = Request::default();
        req.path = "/collection/test.yml".into();
        req.http.method = "GET".into();
        req.http.url = "https://example.test/?api_key=url-secret&state=active".into();
        req.http.auth_config = Some(crate::model::AuthConfig {
            mode: "bearer".into(),
            token: "test-secret".into(),
            ..Default::default()
        });
        let mut vault = VaultData::default();
        assert!(protect(&mut req, &mut vault));
        let yaml = serde_yaml::to_string(&req).unwrap();
        assert!(!yaml.contains("test-secret"));
        assert!(!yaml.contains("url-secret"));
        assert_eq!(vault.secrets.len(), 2);
        assert!(!protect(&mut req, &mut vault));
        let wire = crate::http::prepare(
            &reqwest::Client::new(),
            &req,
            None,
            Some(&vault),
            crate::http::RequestMode::Desktop,
        )
        .unwrap();
        assert_eq!(wire.headers()["authorization"], "Bearer test-secret");
        assert!(wire
            .url()
            .query_pairs()
            .any(|(name, value)| name == "api_key" && value == "url-secret"));
    }
}

pub fn values(request: &reqwest::Request, data: Option<&VaultData>) -> Vec<String> {
    let mut values = data
        .map(|data| data.secrets.values().cloned().collect::<Vec<_>>())
        .unwrap_or_default();
    for (name, value) in request.headers() {
        if sensitive_name(name.as_str()) {
            if let Ok(value) = value.to_str() {
                values.push(value.to_string());
                if name == "authorization" {
                    if let Some((_, credential)) = value.split_once(' ') {
                        values.push(credential.to_string());
                    }
                }
            }
        }
    }
    for (name, value) in request.url().query_pairs() {
        if sensitive_query(&name, &value) {
            values.push(value.into_owned());
        }
    }
    values.retain(|value| !value.is_empty());
    values.sort_by_key(|value| std::cmp::Reverse(value.len()));
    values
}

pub fn redacted_url(url: &reqwest::Url, values: &[String]) -> String {
    let mut safe = url.clone();
    if !safe.username().is_empty() {
        let _ = safe.set_username("REDACTED");
    }
    if safe.password().is_some() {
        let _ = safe.set_password(Some("REDACTED"));
    }
    let pairs: Vec<(String, String)> = safe
        .query_pairs()
        .map(|(name, value)| {
            let value = if sensitive_query(&name, &value)
                || values
                    .iter()
                    .any(|secret| !secret.is_empty() && value.contains(secret))
            {
                "REDACTED".to_string()
            } else {
                value.into_owned()
            };
            (name.into_owned(), value)
        })
        .collect();
    if safe.query().is_some() {
        safe.set_query(None);
        for (name, value) in pairs {
            safe.query_pairs_mut().append_pair(&name, &value);
        }
    }
    redact(safe.as_str(), values)
}

pub fn redact(text: &str, values: &[String]) -> String {
    let mut result = text.to_string();
    for value in values {
        if value.is_empty() {
            continue;
        }
        result = result.replace(value, "[REDACTED]");
        let encoded: String = url::form_urlencoded::byte_serialize(value.as_bytes()).collect();
        result = result.replace(&encoded, "[REDACTED]");
        if let Ok(escaped) = serde_json::to_string(value) {
            result = result.replace(&escaped[1..escaped.len() - 1], "[REDACTED]");
        }
    }
    result
}

#[cfg(test)]
mod url_tests {
    #[test]
    fn redacts_query_credentials_regardless_of_url_encoding() {
        for query in [
            "api_key=fixture+secret%2fvalue",
            "custom=fixture%20secret%2Fvalue",
        ] {
            let url =
                reqwest::Url::parse(&format!("https://example.test/?{query}&page=2")).unwrap();
            let redacted = super::redacted_url(&url, &["fixture secret/value".into()]);
            assert!(!redacted.contains("fixture"));
            assert!(redacted.contains("page=2"));
            assert!(redacted.contains("REDACTED"));
        }
    }
}
