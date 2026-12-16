//! Vault-backed credentials, token rotation and data protection.
pub(super) const WITHHELD: &str = "HITR withheld sensitive plugin data.";

pub(super) fn guard(
    value: &Value,
    vault: &super::VaultState,
    mut secrets: zeroize::Zeroizing<Vec<String>>,
) -> Result<(), &'static str> {
    if let Some(cache) = vault.cache.lock().unwrap().as_ref() {
        secrets.extend(cache.secrets.values().filter(|s| !s.is_empty()).cloned());
    }
    crate::mcp::filter_value(value, &secrets).ok_or(WITHHELD)?;
    Ok(())
}
use super::client::NETWORK;
use secrecy::{ExposeSecret, SecretString};
use serde_json::Value;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

pub(super) const REFRESH_FAILED: &str =
    "Couldn’t refresh sign-in. Retry the connection or sign in again.";
pub(super) const AUTH: &str =
    "The provider rejected this session or the token expired. Sign in again.";

fn valid(value: &str, max: usize) -> bool {
    !value.is_empty() && value.len() <= max && value.bytes().all(|b| b.is_ascii_graphic())
}

pub(super) async fn json_response(
    mut response: reqwest::Response,
    error: &'static str,
) -> Result<Value, &'static str> {
    if !response.status().is_success() {
        return Err(error);
    }
    let mut bytes = zeroize::Zeroizing::new(Vec::new());
    while let Some(chunk) = response.chunk().await.map_err(|_| NETWORK)? {
        if bytes.len() + chunk.len() > 65536 {
            return Err(error);
        }
        bytes.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&bytes).map_err(|_| error)
}

pub(super) struct Tokens {
    pub access: SecretString,
    expires: Option<u64>,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(u64::MAX, |d| d.as_secs())
}

impl Tokens {
    pub(super) fn new(value: &str, ttl: Option<u64>) -> Result<Self, &'static str> {
        if !valid(value, 32768) {
            return Err(AUTH);
        }
        Ok(Self {
            access: SecretString::from(value.to_owned()),
            expires: ttl
                .map(|seconds| now().checked_add(seconds.saturating_sub(30)).ok_or(AUTH))
                .transpose()?,
        })
    }

    pub fn current(&self) -> Result<&SecretString, &'static str> {
        if self.expires.is_some_and(|end| now() >= end) {
            return Err(AUTH);
        }
        Ok(&self.access)
    }
}

#[derive(Default, Clone)]
pub(super) struct TokenOptions {
    pub resource: Option<String>,
    pub secret: Option<SecretString>,
}

impl TokenOptions {
    pub fn apply<'a>(&'a self, fields: &mut Vec<(&'static str, &'a str)>) {
        if let Some(resource) = &self.resource {
            fields.push(("resource", resource));
        }
        if let Some(secret) = &self.secret {
            fields.push(("client_secret", secret.expose_secret()));
        }
    }
}

pub(super) struct Credentials {
    pub(super) binding: Option<super::store::Binding>,
    pub options: TokenOptions,
    tokens: Tokens,
    refresh: Option<SecretString>,
    client_id: String,
    endpoint: String,
    pub scopes: Vec<String>,
    pub retry_at: Option<Instant>,
}

impl From<Tokens> for Credentials {
    fn from(tokens: Tokens) -> Self {
        Self {
            tokens,
            refresh: None,
            client_id: String::new(),
            endpoint: String::new(),
            scopes: vec![],
            binding: None,
            retry_at: None,
            options: TokenOptions::default(),
        }
    }
}

fn take_secret(v: &mut Value) -> Result<SecretString, &'static str> {
    match v.take() {
        Value::String(s) if valid(&s, 32768) => Ok(SecretString::from(s)),
        _ => Err(AUTH),
    }
}

impl Credentials {
    pub fn oauth(mut v: Value, client_id: String, endpoint: String) -> Result<Self, &'static str> {
        if v.get("token_type").is_some_and(|t| {
            !t.as_str()
                .is_some_and(|kind| kind.eq_ignore_ascii_case("bearer") || kind == "user")
        }) {
            return Err(AUTH);
        }
        let access = take_secret(&mut v["access_token"])?;
        let refresh = if v["refresh_token"].is_null() {
            None
        } else {
            Some(take_secret(&mut v["refresh_token"])?)
        };
        let ttl = v
            .get("expires_in")
            .map(|n| n.as_u64().ok_or(AUTH))
            .transpose()?;
        if refresh.is_some() && ttl.is_none() {
            return Err(AUTH);
        }
        let tokens = Tokens::new(access.expose_secret(), ttl)?;
        tokens.current()?;
        let scopes = v["scope"]
            .as_str()
            .unwrap_or_default()
            .split([',', ' '])
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect();
        Ok(Self {
            tokens,
            refresh,
            client_id,
            endpoint,
            scopes,
            binding: None,
            retry_at: None,
            options: TokenOptions::default(),
        })
    }

    #[cfg(test)]
    pub fn expire(&mut self) {
        self.tokens.expires = Some(0);
    }

    pub fn secrets(&self) -> zeroize::Zeroizing<Vec<String>> {
        let mut values =
            zeroize::Zeroizing::new(vec![self.tokens.access.expose_secret().to_owned()]);
        if let Some(r) = &self.refresh {
            values.push(r.expose_secret().to_owned());
        }
        if let Some(secret) = &self.options.secret {
            values.push(secret.expose_secret().to_owned());
        }
        values
    }

    // Call with the per-session mutex held. Concurrent tools share a single rotation.
    pub async fn current(&mut self, http: &reqwest::Client) -> Result<SecretString, &'static str> {
        if self.retry_at.is_some_and(|t| t > Instant::now()) {
            return Err(super::api::RATE);
        }
        if self.tokens.current().is_err() {
            let refresh = self.refresh.as_ref().ok_or(AUTH)?;
            let mut fields = vec![
                ("client_id", self.client_id.as_str()),
                ("grant_type", "refresh_token"),
                ("refresh_token", refresh.expose_secret()),
            ];
            self.options.apply(&mut fields);
            let response = http
                .post(&self.endpoint)
                .header(reqwest::header::ACCEPT, "application/json")
                .form(&fields)
                .send()
                .await
                .map_err(|_| REFRESH_FAILED)?;
            if response.status() == 429 {
                self.retry_at = super::api::retry_at(&response);
                return Err(super::api::RATE);
            }
            if response.status().is_server_error() {
                return Err(REFRESH_FAILED);
            }
            let mut body = json_response(response, AUTH).await.map_err(|e| {
                if e == NETWORK {
                    REFRESH_FAILED
                } else {
                    e
                }
            })?;
            if body["authed_user"]["access_token"].is_string() {
                body = body["authed_user"].take();
            }
            let mut next = Self::oauth(body, self.client_id.clone(), self.endpoint.clone())?;
            if next.tokens.expires.is_none() {
                return Err(AUTH);
            }
            if next.scopes.is_empty() {
                next.scopes = self.scopes.clone();
            }
            if !self.scopes.iter().all(|scope| next.scopes.contains(scope)) {
                return Err(AUTH);
            }
            if next.refresh.is_none() {
                next.refresh = self.refresh.clone();
            }
            next.options = self.options.clone();
            next.binding = self.binding.clone();
            if let Some(binding) = &next.binding {
                binding.rotate(&next)?;
            }
            *self = next;
        }
        Ok(self.tokens.access.clone())
    }
}

// Private on-disk representation. Only the encrypted vault serializer uses this.
#[derive(serde::Deserialize, serde::Serialize)]
pub(super) struct Snapshot {
    access: String,
    expires: Option<u64>,
    refresh: Option<String>,
    client_id: String,
    endpoint: String,
    resource: Option<String>,
    scopes: Vec<String>,
}

impl Drop for Snapshot {
    fn drop(&mut self) {
        use zeroize::Zeroize;
        self.access.zeroize();
        self.refresh.zeroize();
    }
}

impl Credentials {
    pub(super) fn snapshot(&self) -> Result<Snapshot, &'static str> {
        // Only public clients are supported for persistent sign-in.
        if self.options.secret.is_some() {
            return Err(AUTH);
        }
        Ok(Snapshot {
            access: self.tokens.access.expose_secret().to_owned(),
            expires: self.tokens.expires,
            refresh: self.refresh.as_ref().map(|s| s.expose_secret().to_owned()),
            client_id: self.client_id.clone(),
            endpoint: self.endpoint.clone(),
            resource: self.options.resource.clone(),
            scopes: self.scopes.clone(),
        })
    }
    pub(super) fn restore(
        s: &Snapshot,
        binding: super::store::Binding,
    ) -> Result<Self, &'static str> {
        let mut tokens = Tokens::new(&s.access, None)?;
        tokens.expires = s.expires;
        Ok(Self {
            tokens,
            refresh: s.refresh.clone().map(SecretString::from),
            client_id: s.client_id.clone(),
            endpoint: s.endpoint.clone(),
            scopes: s.scopes.clone(),
            options: TokenOptions {
                resource: s.resource.clone(),
                secret: None,
            },
            binding: Some(binding),
            retry_at: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expired_credentials_fail_closed() {
        assert!(Tokens::new("example", Some(20)).unwrap().current().is_err());
        assert!(Tokens::new("example", None).unwrap().current().is_ok());
    }

    #[test]
    fn expiry_is_absolute_and_no_longer_capped_at_one_day() {
        assert_eq!(Tokens::new("test", None).unwrap().expires, None);
        assert!(Tokens::new("test", Some(172800)).unwrap().expires.unwrap() > now() + 86400);
        for ttl in [
            serde_json::json!("bad"),
            serde_json::json!(-1),
            serde_json::json!(0),
            serde_json::json!(u64::MAX),
        ] {
            assert!(Credentials::oauth(
                serde_json::json!({"access_token":"test","expires_in":ttl}),
                String::new(),
                String::new()
            )
            .is_err());
        }
    }
}
