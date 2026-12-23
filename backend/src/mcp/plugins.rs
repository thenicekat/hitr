//! Vault-backed MCP plugins. The desktop owns credentials and transports.
//! Only tools approved for the current account enter the agent router.
mod api;
mod catalog;
mod client;
#[cfg(test)]
mod contracts;
pub(crate) mod github;
mod grafana;
mod hosted;
mod oauth;
mod outlook;
mod pkce;
mod slack;
mod store;
mod stream;
pub(crate) mod suggestions;
const STALE: &str = "The provider session ended. Refresh tools and retry.";
#[cfg(test)]
mod tests;

use super::{tool_result, Broker, VaultState};
use crate::plugin_types::BrowserOptions;
use crate::plugin_types::{GroupChange, PluginStatus, PluginTool, Provider, SignIn, ToolKind};
use catalog::Session;
use client::Client;
use rmcp::handler::server::router::tool::{ToolRoute, ToolRouter};
use rmcp::model::{CallToolResult, Tool};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Instant;
use tokio::sync::watch;

const CHANGED: &str = "Plugin access changed. Check your connection in Plugins.";
const INVALID: &str = "The plugin server returned an unexpected response.";
const STORAGE: &str = "Couldn’t save the plugin in this HITR profile.";

#[derive(Default)]
struct Connections {
    vault: Option<Arc<VaultState>>,
    saved: BTreeSet<Provider>,
    issues: BTreeMap<Provider, &'static str>,
    sessions: BTreeMap<Provider, Session>,
    installed: BTreeSet<Provider>,
    router: Option<Arc<ToolRouter<Broker>>>,
    scoped: BTreeMap<Provider, Arc<ToolRouter<Broker>>>,
    revision: u32,
}

#[derive(Default)]
struct Lifecycle {
    registrations: hosted::Registrations,
    connecting: tokio::sync::Mutex<()>,
    revoked: watch::Sender<()>,
}

#[derive(Default)]
pub(crate) struct Gateway {
    data: Mutex<Connections>,
    lifecycles: std::sync::OnceLock<BTreeMap<Provider, Lifecycle>>,
    pub(crate) changed: watch::Sender<()>,
    code: Mutex<Option<String>>,
}

fn marker(provider: Provider) -> Result<std::path::PathBuf, &'static str> {
    Ok(crate::paths::config_path()
        .ok_or(STORAGE)?
        .with_file_name("plugins")
        .join(provider.key()))
}

fn install(path: &std::path::Path) -> Result<(), &'static str> {
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::create_dir_all(path.parent().ok_or(STORAGE)?).map_err(|_| STORAGE)?;
    std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(path)
        .map_err(|_| STORAGE)?;
    Ok(())
}

impl Gateway {
    pub(super) fn load_installed(&self) {
        self.data.lock().unwrap().installed = Provider::ALL
            .into_iter()
            .filter(|p| marker(*p).is_ok_and(|path| path.is_file()))
            .collect();
    }
    fn lifecycle(&self, provider: Provider) -> &Lifecycle {
        &self.lifecycles.get_or_init(|| {
            Provider::ALL
                .into_iter()
                .map(|p| (p, Lifecycle::default()))
                .collect()
        })[&provider]
    }
    fn publish(&self, data: &mut Connections, provider: Provider) {
        data.scoped.remove(&provider);
        data.router = Some(catalog::router(&data.sessions));
        data.revision = data.revision.wrapping_add(1);
        self.lifecycle(provider).revoked.send_replace(());
        self.changed.send_replace(());
    }

    pub(crate) fn status(&self) -> Vec<PluginStatus> {
        let cli = github::cli_path().is_some();
        let data = self.data.lock().unwrap();
        Provider::ALL
            .into_iter()
            .map(|provider| {
                let session = data
                    .sessions
                    .get(&provider)
                    .filter(|_| !provider.coming_soon());
                PluginStatus {
                    saved: data.saved.contains(&provider),
                    reauthenticate: data.issues.get(&provider) == Some(&oauth::AUTH),
                    issue: data.issues.get(&provider).map(|e| e.to_string()),
                    provider,
                    account: session.and_then(|s| s.account.clone()),
                    installed: data.installed.contains(&provider),
                    connected: session.is_some(),
                    total: session.map_or(0, |s| s.routes.len()),
                    enabled: session.map_or(0, |s| s.allowed.len()),
                    enabled_reads: session.map_or(0, |s| {
                        s.allowed
                            .iter()
                            .filter(|key| {
                                s.routes.get(*key).is_some_and(|r| r.kind == ToolKind::Read)
                            })
                            .count()
                    }),
                    configured: hosted::client_id(provider).is_some(),
                    write_scope: hosted::write_scope(provider),
                    browser: !provider.coming_soon()
                        && (provider != Provider::GitHub || github::browser_available()),
                    cli: provider == Provider::GitHub && cli,
                    revision: data.revision,
                }
            })
            .collect()
    }

    pub(crate) fn tools(&self, provider: Provider) -> Vec<PluginTool> {
        if provider.coming_soon() {
            return vec![];
        }
        self.data
            .lock()
            .unwrap()
            .sessions
            .get(&provider)
            .map(Session::entries)
            .unwrap_or_default()
    }
    pub(crate) fn device_code(&self) -> Option<String> {
        self.code.lock().unwrap().clone()
    }

    pub(crate) fn set_tool(
        &self,
        provider: Provider,
        name: String,
        enabled: bool,
        revision: u32,
        confirmed: bool,
    ) -> Result<(), &'static str> {
        let mut data = self.data.lock().unwrap();
        if provider.coming_soon() || data.revision != revision {
            return Err(CHANGED);
        }
        let session = data.sessions.get_mut(&provider).ok_or(CHANGED)?;
        let route = session
            .routes
            .get(&name)
            .ok_or("This tool is unavailable for this account.")?;
        if enabled && route.kind == ToolKind::Full && !confirmed {
            return Err("Confirm access to tools that may change data.");
        }
        let mut next = session.allowed.clone();
        let changed = if enabled {
            next.insert(name)
        } else {
            next.remove(&name)
        };
        if changed {
            data.set_allowed(provider, next)?;
            self.publish(&mut data, provider)
        }
        Ok(())
    }

    // Resolve the group against the native catalog, including every page. Publish
    // one change so agents never see a half-updated set of permissions.
    pub(crate) fn set_group(
        &self,
        provider: Provider,
        change: GroupChange,
    ) -> Result<(), &'static str> {
        let mut data = self.data.lock().unwrap();
        if provider.coming_soon() || data.revision != change.revision {
            return Err(CHANGED);
        }
        let session = data.sessions.get_mut(&provider).ok_or(CHANGED)?;
        if !change.confirmed {
            return Err("Confirm this change to tool access.");
        }
        let mut next = session.allowed.clone();
        for (name, route) in &session.routes {
            if !change.group.includes(route.kind) {
                continue;
            }
            if change.enabled {
                next.insert(name.clone());
            } else {
                next.remove(name);
            }
        }
        if next != session.allowed {
            data.set_allowed(provider, next)?;
            self.publish(&mut data, provider);
        }
        Ok(())
    }

    pub(crate) fn cancel(&self, provider: Provider) {
        self.lifecycle(provider).revoked.send_replace(());
    }
    pub(crate) fn disconnect(&self, provider: Provider) -> Result<(), &'static str> {
        let mut data = self.data.lock().unwrap();
        data.forget(provider)?;
        self.publish(&mut data, provider);
        Ok(())
    }

    pub(crate) fn remove(&self, provider: Provider) -> Result<(), &'static str> {
        let mut data = self.data.lock().unwrap();
        if data.vault.is_none() || data.saved.contains(&provider) {
            return Err("Disconnect first.");
        }
        match std::fs::remove_file(marker(provider)?) {
            Ok(()) => (),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => (),
            Err(_) => return Err(STORAGE),
        }
        data.installed.remove(&provider);
        data.sessions.remove(&provider);
        self.publish(&mut data, provider);
        Ok(())
    }

    pub(super) fn lock(&self) {
        let mut data = self.data.lock().unwrap();
        data.sessions.clear();
        data.vault = None;
        data.issues.clear();
        self.code.lock().unwrap().take();
        for provider in Provider::ALL {
            self.lifecycle(provider).revoked.send_replace(());
        }
        data.scoped.clear();
        data.router = None;
        data.revision = data.revision.wrapping_add(1);
        self.changed.send_replace(());
    }

    async fn authorize(
        &self,
        app: &tauri::AppHandle,
        provider: Provider,
        method: SignIn,
        account: Option<String>,
        token: Option<secrecy::SecretString>,
        options: Option<BrowserOptions>,
    ) -> Result<Session, &'static str> {
        let mut options = options;
        if let Some(config) = options.as_mut().filter(|c| c.client_id.is_empty()) {
            config.client_id = hosted::client_id(provider).unwrap_or_default();
        }
        match provider {
            Provider::OutlookCalendar | Provider::OutlookEmail => {
                outlook::connect(provider, app, method, options)
                    .await?
                    .discover()
                    .await
            }
            Provider::Slack => {
                slack::connect(app, method, options, token)
                    .await?
                    .discover()
                    .await
            }
            Provider::Grafana if method == SignIn::Token => {
                grafana::connect(method, account, token)?.discover().await
            }
            Provider::GitHub => {
                let http = Client::http()?;
                let (credentials, name) =
                    github::login(method, app, &http, &self.code, account, token).await?;
                Session::discover(name, Client::github(http, credentials)).await
            }
            _ if method == SignIn::Browser => {
                hosted::connect(
                    &self.lifecycle(provider).registrations,
                    provider,
                    app,
                    options.unwrap_or_default(),
                )
                .await
            }
            _ => Err("Continue in your browser to connect this plugin."),
        }
    }

    pub(crate) async fn refresh(
        &self,
        provider: Provider,
        revision: u32,
    ) -> Result<(), &'static str> {
        if provider.coming_soon() {
            return Err(CHANGED);
        }
        let retry = {
            let d = self.data.lock().unwrap();
            if d.revision != revision {
                return Err(CHANGED);
            }
            !d.sessions.contains_key(&provider) && d.saved.contains(&provider)
        };
        if retry {
            return self.restore(provider).await;
        }
        let lifecycle = self.lifecycle(provider);
        let _guard = lifecycle
            .connecting
            .try_lock()
            .map_err(|_| "A connection is already in progress.")?;
        let mut revoked = lifecycle.revoked.subscribe();
        let (account, transport) = {
            let data = self.data.lock().unwrap();
            if data.revision != revision {
                return Err(CHANGED);
            }
            let session = data.sessions.get(&provider).ok_or(CHANGED)?;
            let route = session.routes.values().next().ok_or(INVALID)?;
            (
                session.account.clone().ok_or(CHANGED)?,
                route.client.clone(),
            )
        };
        let result = tokio::select! {
            biased;
            _ = revoked.changed() => return Err(CHANGED),
            result = transport.refresh(account) => result,
        };
        let mut data = self.data.lock().unwrap();
        if data.revision != revision || revoked.has_changed().unwrap_or(true) {
            return Err(CHANGED);
        }
        match result {
            Ok(mut session) => {
                let previous = data.sessions.get(&provider).ok_or(CHANGED)?;
                session.inherit_grants(previous);
                if session.allowed != previous.allowed {
                    if let Err(e) = data.set_allowed(provider, session.allowed.clone()) {
                        data.fail(provider, e);
                        self.publish(&mut data, provider);
                        return Err(e);
                    }
                }
                data.sessions.insert(provider, session);
                self.publish(&mut data, provider);
                Ok(())
            }
            Err(err) => {
                if matches!(
                    err,
                    oauth::AUTH | oauth::REFRESH_FAILED | STORAGE | api::NO_TOOLS | api::DENIED
                ) {
                    data.fail(provider, err);
                    self.publish(&mut data, provider);
                }
                Err(err)
            }
        }
    }

    pub(crate) async fn connect(
        &self,
        app: &tauri::AppHandle,
        provider: Provider,
        method: SignIn,
        account: Option<String>,
        token: Option<secrecy::SecretString>,
        options: Option<BrowserOptions>,
    ) -> Result<(), &'static str> {
        let lifecycle = self.lifecycle(provider);
        let _connecting = lifecycle
            .connecting
            .try_lock()
            .map_err(|_| "Sign-in already in progress.")?;
        let mut revoked = lifecycle.revoked.subscribe();
        {
            let data = self.data.lock().unwrap();
            if provider.coming_soon() {
                return Err("Coming soon.");
            }
            if data.vault.is_none() {
                return Err(super::LOCKED);
            }
            if data.sessions.contains_key(&provider) {
                return Err("Disconnect before switching accounts.");
            }
        }
        let result = tokio::select! {
            biased;
            _ = revoked.changed() => Err(CHANGED),
            result = self.authorize(app,provider,method,account,token,options) => result,
        };
        if provider == Provider::GitHub {
            self.code.lock().unwrap().take();
        }
        let session = result?;
        let mut data = self.data.lock().unwrap();
        if revoked.has_changed().unwrap_or(true) {
            return Err(CHANGED);
        }
        install(&marker(provider)?)?;
        data.save(provider, &session)?;
        data.installed.insert(provider);
        data.sessions.insert(provider, session);
        self.publish(&mut data, provider);
        Ok(())
    }
}

impl Broker {
    pub(super) fn active_tools(&self) -> Arc<ToolRouter<Self>> {
        static SAVED: LazyLock<Arc<ToolRouter<Broker>>> =
            LazyLock::new(|| catalog::router(&BTreeMap::new()));
        static EMPTY: LazyLock<Arc<ToolRouter<Broker>>> =
            LazyLock::new(|| Arc::new(ToolRouter::new()));
        static UNLOCK: LazyLock<Arc<ToolRouter<Broker>>> =
            LazyLock::new(|| Arc::new(Broker::unlock_router()));
        static LOCKED: LazyLock<Arc<ToolRouter<Broker>>> =
            LazyLock::new(|| Arc::new(Broker::tool_router() + Broker::unlock_router()));
        if self.access.enabled() {
            if self.vault.password.lock().unwrap().is_none() {
                return if self.provider.is_some() {
                    UNLOCK.clone()
                } else {
                    LOCKED.clone()
                };
            }
            let mut data = self.access.plugins.data.lock().unwrap();
            if let Some(provider) = self.provider {
                let Connections {
                    sessions, scoped, ..
                } = &mut *data;
                return scoped
                    .entry(provider)
                    .or_insert_with(|| catalog::build(sessions, Some(provider)))
                    .clone();
            }
            if let Some(router) = &data.router {
                return router.clone();
            }
        }
        if self.provider.is_some() {
            EMPTY.clone()
        } else {
            SAVED.clone()
        }
    }

    async fn remote(&self, key: &str, args: Value) -> Result<Value, &'static str> {
        self.call_plugin(key, args, None).await
    }

    async fn call_plugin(
        &self,
        key: &str,
        args: Value,
        scan_revision: Option<u32>,
    ) -> Result<Value, &'static str> {
        if !args.is_object() {
            return Err(INVALID);
        }
        let (prefix, name) = key.split_once('_').ok_or(INVALID)?;
        let provider = Provider::ALL
            .into_iter()
            .find(|p| p.key() == prefix)
            .ok_or(INVALID)?;

        if provider.coming_soon() {
            return Err(CHANGED);
        }
        let gateway = &self.access.plugins;
        let mut revoked = gateway.lifecycle(provider).revoked.subscribe();
        let mut disabled = self.access.revoked.subscribe();
        self.check_access()?;
        let (client, kind, params) = {
            let data = gateway.data.lock().unwrap();
            let session = data
                .sessions
                .get(&provider)
                .filter(|s| s.allowed.contains(key))
                .ok_or("Enable this tool in Plugins first.")?;
            let route = session.routes.get(key).ok_or(CHANGED)?;
            // A scan pins the exact catalog shown at selection time. The public
            // key can differ from the upstream name for namespaced or long tools.
            if scan_revision.is_some_and(|rev| rev != data.revision || route.kind != ToolKind::Read)
            {
                return Err(CHANGED);
            }
            (
                route.client.clone(),
                route.kind,
                json!({"name":route.upstream,"arguments":args}),
            )
        };
        let _permit = self
            .requests
            .try_acquire()
            .map_err(|_| "Hitr is busy. Retry shortly.")?;
        let arguments = serde_json::to_string_pretty(&params).map_err(|_| INVALID)?;
        if arguments.len() > 8192
            || arguments
                .chars()
                .any(|c| matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
        {
            return Err("Use smaller, plain arguments for this tool.");
        }
        client.guard(&params, &self.vault).await?;
        let origin = provider.name();
        // The tool switch grants access for this connection. Never retain arguments in
        // activity or request another decision. Saved requests still use approve().
        let (mut call, _) = self.access.activity.record(
            if kind == ToolKind::Full {
                "TOOL"
            } else {
                "READ"
            },
            name,
            origin,
            None,
        );
        self.check_access()?;
        let start = Instant::now();
        let result = tokio::select! {
            biased;
            _ = revoked.changed() => return Err(CHANGED),
            _ = disabled.changed() => return Err(CHANGED),
            result = client.call(params,&self.vault) => result,
        };
        if revoked.has_changed().unwrap_or(true) {
            return Err(CHANGED);
        }
        call.plugin_result(result.as_ref().err().copied(), start.elapsed());
        if result == Err(STALE) {
            let revision = gateway.data.lock().unwrap().revision;
            gateway.refresh(provider, revision).await?;
            return Err("Provider session restored. Retry the request.");
        }
        if let Err(error @ (oauth::AUTH | oauth::REFRESH_FAILED | STORAGE)) = result {
            let mut data = gateway.data.lock().unwrap();
            if !revoked.has_changed().unwrap_or(true) {
                data.fail(provider, error);
                gateway.publish(&mut data, provider);
            }
        }
        result
    }
}
