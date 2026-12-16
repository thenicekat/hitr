//! Credential records live inside vault.age, separate from request variables.
//! Transactions take cache then password. Never acquire the gateway lock from
//! inside a transaction. A stale rotation cannot replace a newer sign-in.
use super::*;
use crate::vault::{PluginRecord, VaultData};
use catalog::Transport;
use oauth::Credentials;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
struct Record {
    id: [u8; 16],
    account: String,
    api_base: Option<String>,
    credential: oauth::Snapshot,
    grants: BTreeMap<String, String>,
    #[serde(default)]
    reauthenticate: bool,
}

#[derive(Clone)]
pub(super) struct Binding {
    vault: Arc<VaultState>,
    provider: Provider,
    id: [u8; 16],
}

fn update(
    vault: &VaultState,
    provider: Provider,
    change: impl FnOnce(Option<Record>) -> Result<Option<Record>, &'static str>,
) -> Result<(), &'static str> {
    let mut cache = vault.cache.lock().unwrap();
    let password = vault.password.lock().unwrap();
    let pw = password.as_ref().ok_or(super::super::LOCKED)?;
    let mut next = cache.clone().unwrap_or_default();
    let old = read(&next, provider)?;
    let was_revoked = old.as_ref().is_some_and(|r| r.reauthenticate);
    if let Some(record) = change(old)? {
        if was_revoked && record.reauthenticate {
            return Ok(());
        }
        next.plugins.insert(
            provider.key().into(),
            PluginRecord(serde_json::to_string(&record).map_err(|_| STORAGE)?),
        );
    } else if next.plugins.remove(provider.key()).is_none() {
        return Ok(());
    }
    #[cfg(test)]
    crate::vault::write_at(vault.test_path.clone().ok_or(STORAGE)?, pw, &next)
        .map_err(|_| STORAGE)?;
    #[cfg(not(test))]
    crate::vault::write_encrypted(pw, &next).map_err(|_| STORAGE)?;
    *cache = Some(next);
    Ok(())
}

fn read(data: &VaultData, p: Provider) -> Result<Option<Record>, &'static str> {
    data.plugins
        .get(p.key())
        .map(|v| serde_json::from_str(&v.0).map_err(|_| STORAGE))
        .transpose()
}

impl Binding {
    pub(super) fn rotate(&self, credentials: &Credentials) -> Result<(), &'static str> {
        update(&self.vault, self.provider, |old| {
            let mut record = old
                .filter(|r| r.id == self.id && !r.reauthenticate)
                .ok_or(CHANGED)?;
            record.credential = credentials.snapshot()?;
            Ok(Some(record))
        })
    }
}

impl Session {
    fn grants(&self) -> Result<BTreeMap<String, String>, &'static str> {
        self.allowed
            .iter()
            .map(|name| Ok((name.clone(), fingerprint(&self.routes[name])?)))
            .collect()
    }
}
fn fingerprint(route: &catalog::Route) -> Result<String, &'static str> {
    use sha2::{Digest, Sha256};
    let bytes =
        serde_json::to_vec(&(&route.upstream, route.kind, &route.tool)).map_err(|_| INVALID)?;
    Ok(hex::encode(Sha256::digest(bytes)))
}

impl Connections {
    pub(super) fn save(&mut self, p: Provider, session: &Session) -> Result<(), &'static str> {
        let vault = self.vault.as_ref().ok_or(super::super::LOCKED)?;
        let route = session.routes.values().next().ok_or(api::NO_TOOLS)?;
        let (credentials, api_base) = match &route.client {
            Transport::Api(c) => (&c.credentials, Some(c.base.clone())),
            Transport::Hosted(_, c) | Transport::Mcp(c) => (&*c.tokens, None),
            Transport::Workspace(_) => return Err(CHANGED),
        };
        let mut credentials = credentials.try_lock().map_err(|_| CHANGED)?;
        let mut id = [0; 16];
        getrandom::fill(&mut id).map_err(|_| STORAGE)?;
        let record = Record {
            id,
            account: session.account.clone().ok_or(INVALID)?,
            api_base,
            credential: credentials.snapshot()?,
            grants: session.grants()?,
            reauthenticate: false,
        };
        update(vault, p, |_| Ok(Some(record)))?;
        credentials.binding = Some(Binding {
            vault: vault.clone(),
            provider: p,
            id,
        });
        self.saved.insert(p);
        self.issues.remove(&p);
        Ok(())
    }

    pub(super) fn forget(&mut self, p: Provider) -> Result<(), &'static str> {
        if let Some(vault) = &self.vault {
            update(vault, p, |_| Ok(None))?;
        } else if self.saved.contains(&p) || !self.sessions.contains_key(&p) {
            return Err(super::super::LOCKED);
        }
        self.saved.remove(&p);
        self.issues.remove(&p);
        self.sessions.remove(&p);
        Ok(())
    }

    pub(super) fn fail(&mut self, p: Provider, mut error: &'static str) {
        self.sessions.remove(&p);
        if error == oauth::AUTH {
            if let Some(vault) = &self.vault {
                if update(vault, p, |mut old| {
                    if let Some(r) = &mut old {
                        r.reauthenticate = true;
                    }
                    Ok(old)
                })
                .is_err()
                {
                    error = STORAGE;
                }
            }
        }
        self.issues.insert(p, error);
    }

    pub(super) fn set_allowed(
        &mut self,
        p: Provider,
        next: BTreeSet<String>,
    ) -> Result<(), &'static str> {
        let session = self.sessions.get_mut(&p).ok_or(CHANGED)?;
        let old = std::mem::replace(&mut session.allowed, next);
        if let Some(vault) = &self.vault {
            if let Err(e) = update(vault, p, |old| {
                let mut record = old.ok_or(CHANGED)?;
                record.grants = session.grants()?;
                Ok(Some(record))
            }) {
                session.allowed = old;
                return Err(e);
            }
        }
        Ok(())
    }
}

impl Record {
    async fn open(
        &self,
        p: Provider,
        vault: Arc<VaultState>,
        http: reqwest::Client,
    ) -> Result<Session, &'static str> {
        if self.reauthenticate || p.coming_soon() {
            return Err(oauth::AUTH);
        }
        let credentials = Credentials::restore(
            &self.credential,
            Binding {
                vault: vault.clone(),
                provider: p,
                id: self.id,
            },
        )?;
        let mut session = match (p, &self.api_base) {
            (Provider::GitHub, None) => {
                Session::discover(self.account.clone(), Client::github(http, credentials)).await?
            }
            (Provider::Grafana | Provider::Slack, Some(base)) => {
                Arc::new(api::Api {
                    provider: p,
                    base: base.clone(),
                    http,
                    credentials: tokio::sync::Mutex::new(credentials),
                })
                .discover()
                .await?
            }
            (_, None) => {
                Session::hosted(p, Client::hosted(http, credentials, hosted::endpoint(p)?)).await?
            }
            _ => return Err(INVALID),
        };
        if session.account.as_ref() != Some(&self.account) {
            return Err(oauth::AUTH);
        }
        for (name, hash) in &self.grants {
            if let Some(route) = session.routes.get(name) {
                if fingerprint(route)? == *hash {
                    session.allowed.insert(name.clone());
                }
            }
        }
        if session.allowed.len() != self.grants.len() {
            update(&vault, p, |old| {
                let mut record = old.filter(|r| r.id == self.id).ok_or(CHANGED)?;
                record.grants = session.grants()?;
                Ok(Some(record))
            })?;
        }
        Ok(session)
    }
}

impl Gateway {
    pub(crate) fn unlocked(&self, vault: Arc<VaultState>) -> Vec<Provider> {
        let mut data = self.data.lock().unwrap();
        if vault.password.lock().unwrap().is_none() {
            return vec![];
        }
        data.vault = Some(vault.clone());
        let cache = vault.cache.lock().unwrap();
        let Some(cache) = cache.as_ref() else {
            return vec![];
        };
        let mut pending = vec![];
        for p in Provider::ALL {
            if cache.plugins.contains_key(p.key()) {
                data.saved.insert(p);
                data.installed.insert(p);
                if !p.coming_soon() && !data.sessions.contains_key(&p) {
                    pending.push(p);
                }
            }
        }
        self.changed.send_replace(());
        pending
    }

    pub(crate) async fn restore(&self, p: Provider) -> Result<(), &'static str> {
        self.restore_with(p, Client::http()?).await
    }
    async fn restore_with(&self, p: Provider, http: reqwest::Client) -> Result<(), &'static str> {
        if p.coming_soon() {
            return Err(CHANGED);
        }
        let lifecycle = self.lifecycle(p);
        let _guard = lifecycle.connecting.lock().await;
        let mut revoked = lifecycle.revoked.subscribe();
        let vault = {
            let data = self.data.lock().unwrap();
            if data.sessions.contains_key(&p) || !data.saved.contains(&p) {
                return Err(CHANGED);
            }
            data.vault.clone().ok_or(CHANGED)?
        };
        let record = {
            let cache = vault.cache.lock().unwrap();
            read(cache.as_ref().ok_or(CHANGED)?, p)
        };
        let result = match record {
            Ok(Some(r)) => tokio::select! {
                biased;
                _=revoked.changed()=>return Err(CHANGED),
                result=r.open(p,vault,http)=>result,
            },
            _ => Err(STORAGE),
        };
        let mut data = self.data.lock().unwrap();
        if revoked.has_changed().unwrap_or(true) {
            return Err(CHANGED);
        }
        let outcome = match result {
            Ok(session) => {
                data.issues.remove(&p);
                data.sessions.insert(p, session);
                Ok(())
            }
            Err(e) => {
                data.fail(p, e);
                Err(e)
            }
        };
        self.publish(&mut data, p);
        outcome
    }
}

#[cfg(test)]
mod tests {
    use super::super::contracts::ok;
    use super::*;
    use crate::mcp::tests::https_server;
    use secrecy::SecretString;

    const P: Provider = Provider::Grafana;
    const KEY: &str = "grafana_search_dashboards";

    fn load(path: &std::path::Path) -> Arc<VaultState> {
        let pw = SecretString::from("test passphrase".to_string());
        let vault = VaultState {
            test_path: Some(path.to_owned()),
            ..Default::default()
        };
        let data = if path.exists() {
            let bytes = std::fs::read(path).unwrap();
            assert!(!String::from_utf8_lossy(&bytes).contains("fixture-secret"));
            crate::vault::decrypt_vault(&bytes, &pw).unwrap()
        } else {
            serde_json::from_str(r#"{"secrets":{"dev/key":"existing"}}"#).unwrap()
        };
        assert_eq!(data.secrets.len(), 1);
        assert_eq!(data.secrets["dev/key"], "existing");
        *vault.cache.lock().unwrap() = Some(data);
        *vault.password.lock().unwrap() = Some(pw);
        Arc::new(vault)
    }

    fn api(base: String, http: reqwest::Client, credentials: Credentials) -> Arc<api::Api> {
        Arc::new(api::Api {
            provider: P,
            base,
            http,
            credentials: tokio::sync::Mutex::new(credentials),
        })
    }

    fn save(gw: &Gateway, client: &Arc<api::Api>) {
        let session = client
            .session(client.base.clone(), grafana::TOOLS.iter())
            .unwrap();
        let mut data = gw.data.lock().unwrap();
        data.save(P, &session).unwrap();
        data.sessions.insert(P, session);
        gw.publish(&mut data, P);
    }

    #[tokio::test]
    async fn encrypted_restart_lock_revoke_reconnect_and_disconnect() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("vault.age");
        let grants = ok(json!({"dashboards:read":["*"]}));
        let (base, cert, server) = https_server(|_| {
            vec![
                grants.clone(),
                grants,
                "HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    .into(),
            ]
        });
        let http = reqwest::Client::builder()
            .no_proxy()
            .add_root_certificate(cert)
            .build()
            .unwrap();
        let client = api(
            base,
            http.clone(),
            oauth::Tokens::new("fixture-secret", None).unwrap().into(),
        );
        {
            let gw = Gateway::default();
            assert!(gw.unlocked(load(&path)).is_empty());
            save(&gw, &client);
            gw.set_tool(P, KEY.into(), true, gw.status()[0].revision, false)
                .unwrap();
        }
        let gw = Gateway::default();
        let vault = load(&path);
        assert_eq!(gw.unlocked(vault.clone()), [P]);
        gw.restore_with(P, http.clone()).await.unwrap();
        assert!(gw.tools(P).iter().any(|t| t.name == KEY && t.enabled));
        *vault.password.lock().unwrap() = None;
        *vault.cache.lock().unwrap() = None;
        gw.lock();
        assert!(gw.tools(P).is_empty());
        assert!(gw.disconnect(P).is_err());
        assert_eq!(gw.unlocked(load(&path)), [P]);
        gw.restore_with(P, http.clone()).await.unwrap();
        gw.lock();
        gw.unlocked(load(&path));
        assert_eq!(gw.restore_with(P, http.clone()).await, Err(oauth::AUTH));
        let status = gw.status().into_iter().find(|s| s.provider == P).unwrap();
        assert!(!status.connected && status.saved && status.issue.unwrap().contains("Sign in"));
        assert_eq!(server.join().unwrap().len(), 3);
        gw.cancel(P);
        gw.lock();
        assert_eq!(gw.unlocked(load(&path)), [P]);
        assert_eq!(gw.restore_with(P, http).await, Err(oauth::AUTH));
        save(&gw, &client);
        assert!(gw.tools(P).iter().all(|t| !t.enabled));
        gw.disconnect(P).unwrap();
        assert!(Gateway::default().unlocked(load(&path)).is_empty());
    }

    #[tokio::test]
    async fn refresh_rotation_survives_restart_and_failure_keeps_record() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("vault.age");
        let (base, cert, server) = https_server(|_| {
            vec![
                ok(
                    json!({"access_token":"fixture-secret-new","refresh_token":"second","expires_in":7200}),
                ),
                ok(json!({"dashboards:read":["*"]})),
                "HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".into(),
            ]
        });
        let http = reqwest::Client::builder()
            .no_proxy()
            .add_root_certificate(cert)
            .build()
            .unwrap();
        let mut c = Credentials::oauth(
            json!({"access_token":"fixture-secret-old","refresh_token":"first","expires_in":3600}),
            "client".into(),
            base.clone(),
        )
        .unwrap();
        c.expire();
        let gw = Gateway::default();
        gw.unlocked(load(&path));
        save(&gw, &api(base, http.clone(), c));
        gw.lock();
        gw.unlocked(load(&path));
        gw.restore_with(P, http.clone()).await.unwrap();
        gw.lock();
        let vault = load(&path);
        let binding = Binding {
            vault: vault.clone(),
            provider: P,
            id: [1; 16],
        };
        update(&vault, P, |record| {
            let mut record = record.unwrap();
            let mut c = Credentials::restore(&record.credential, binding.clone()).unwrap();
            c.expire();
            record.credential = c.snapshot()?;
            assert!(c.secrets().iter().any(|s| s == "second"));
            Ok(Some(record))
        })
        .unwrap();
        gw.unlocked(vault);
        assert_eq!(gw.restore_with(P, http).await, Err(oauth::AUTH));
        assert_eq!(Gateway::default().unlocked(load(&path)), [P]);
        let sent = server.join().unwrap();
        assert!(sent[0].contains("refresh_token=first"));
        assert!(sent[1].contains("Bearer fixture-secret-new"));
        assert!(sent[2].contains("refresh_token=second"));
    }

    #[test]
    fn disabled_records_and_failed_writes_preserve_vault() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("vault.age");
        let vault = load(&path);
        vault
            .cache
            .lock()
            .unwrap()
            .as_mut()
            .unwrap()
            .plugins
            .insert("gmail".into(), PluginRecord("legacy".into()));
        let gw = Gateway::default();
        assert!(gw.unlocked(vault.clone()).is_empty());
        let client = api(
            "https://fixture.invalid".into(),
            Client::http().unwrap(),
            oauth::Tokens::new("fixture-secret", None).unwrap().into(),
        );
        save(&gw, &client);
        let stale = client
            .credentials
            .try_lock()
            .unwrap()
            .binding
            .clone()
            .unwrap();
        save(&gw, &client);
        assert_eq!(
            stale.rotate(&client.credentials.try_lock().unwrap()),
            Err(CHANGED)
        );
        let backup = dir.path().join("backup.age");
        std::fs::rename(&path, &backup).unwrap();
        std::fs::create_dir(&path).unwrap();
        assert_eq!(gw.disconnect(P), Err(STORAGE));
        assert!(!gw.tools(P).is_empty());
        let reloaded = load(&backup);
        let cache = reloaded.cache.lock().unwrap();
        let plugins = &cache.as_ref().unwrap().plugins;
        assert!(plugins.contains_key("grafana"));
        assert_eq!(plugins["gmail"].0, "legacy");
    }
}
