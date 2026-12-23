//! Local stdio MCP bridge. The desktop process owns the vault and HTTP client.

mod activity;
mod grants;
pub(crate) mod plugins;
use crate::model::McpMode;
use crate::plugin_types::Provider;
use crate::{mcp_inputs, model, vault::VaultState, AppState};
use activity::{Activity, Phase, REVIEW_TIME};
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ContentBlock};
use rmcp::service::{RequestContext, RoleServer};
use rmcp::{schemars, tool, tool_router, ServiceExt};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::fs::{File, OpenOptions};
use std::io;
use std::os::unix::fs::{DirBuilderExt, FileTypeExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::{watch, Semaphore};

const MAX_BODY_BYTES: usize = 128 * 1024;

#[derive(Clone, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub(super) enum Status {
    Disabled,
    Starting,
    Ready,
    Error { message: String },
}

pub(super) struct Access {
    enabled: Mutex<bool>,
    full_response: Mutex<bool>,
    json_body_collections: Mutex<BTreeSet<String>>,
    grants: Mutex<Result<grants::Grants, String>>,
    pub(crate) activity: Activity,
    pub(super) unlock_requested: watch::Sender<Option<Instant>>,
    revoked: watch::Sender<()>,
    pub(super) plugins: plugins::Gateway,
}

impl Access {
    fn new(enabled: bool) -> Self {
        Self {
            enabled: Mutex::new(enabled),
            full_response: Mutex::new(false),
            json_body_collections: Mutex::new(BTreeSet::new()),
            grants: Mutex::new(Ok(grants::Grants::new())),
            activity: Activity::default(),
            unlock_requested: watch::channel(None).0,
            revoked: watch::channel(()).0,
            plugins: plugins::Gateway::default(),
        }
    }

    pub(super) fn load() -> Self {
        let access = Self::new(enabled_path().is_ok_and(|path| path.is_file()));
        access.plugins.load_installed();
        *access.full_response.lock().unwrap() =
            full_response_path().is_ok_and(|path| path.is_file());
        if let Ok(preferences) = crate::workspace::read() {
            *access.json_body_collections.lock().unwrap() = preferences.mcp_json_body_collections;
        }
        *access.grants.lock().unwrap() = allowed_envs_path()
            .map_err(|e| e.to_string())
            .and_then(|file| grants::load(&file));
        access
    }

    pub(super) fn full_response(&self) -> bool {
        *self.full_response.lock().unwrap()
    }

    pub(super) fn allows_json_body(&self, root: &str) -> bool {
        self.json_body_collections.lock().unwrap().contains(root)
    }

    pub(super) fn set_allow_json_body(&self, root: &str, enabled: bool) -> Result<(), String> {
        let mut collections = self.json_body_collections.lock().unwrap();
        crate::workspace::update(|preferences| {
            let permitted = &mut preferences.mcp_json_body_collections;
            if enabled {
                permitted.insert(root.to_owned());
            } else {
                permitted.remove(root);
            }
        })?;
        if enabled {
            collections.insert(root.to_owned());
        } else {
            collections.remove(root);
            self.revoke();
        }
        Ok(())
    }

    pub(super) fn set_full_response(&self, enabled: bool) -> io::Result<()> {
        let mut current = self.full_response.lock().unwrap();
        let path = full_response_path()?;
        if enabled {
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(false)
                .mode(0o600)
                .open(path)?;
        } else {
            match std::fs::remove_file(path) {
                Ok(()) => {}
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(e),
            }
        }
        *current = enabled;
        // Cancel in-flight requests so a response cannot use the previous policy.
        self.revoke();
        Ok(())
    }

    pub(super) fn enabled(&self) -> bool {
        *self.enabled.lock().unwrap()
    }

    pub(super) fn set_enabled(&self, enabled: bool) -> io::Result<()> {
        let mut current = self.enabled.lock().unwrap();
        if *current != enabled {
            let path = enabled_path()?;
            if enabled {
                if let Some(dir) = path.parent() {
                    std::fs::create_dir_all(dir)?;
                }
                OpenOptions::new()
                    .write(true)
                    .create(true)
                    .truncate(false)
                    .mode(0o600)
                    .open(path)?;
            } else {
                match std::fs::remove_file(path) {
                    Ok(()) => {}
                    Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                    Err(error) => return Err(error),
                }
                self.revoke();
            }
            *current = enabled;
            self.plugins.changed.send_replace(());
        }
        Ok(())
    }

    pub(super) fn lock_session(&self) {
        self.plugins.lock();
        self.revoke();
    }

    pub(super) fn revoke(&self) {
        self.revoked.send_modify(|_| {});
    }
}

#[derive(Clone)]
struct Broker {
    provider: Option<Provider>,
    access: Arc<Access>,
    vault: Arc<VaultState>,
    collection: Arc<Mutex<Option<model::Collection>>>,
    client: reqwest::Client,
    requests: Arc<Semaphore>,
}

const LOCKED: &str =
    "Unlock the vault in Hitr, then retry this call. Never send the password through MCP.";
const NO_COLLECTION: &str = "Load a collection in the Hitr desktop app first.";
#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct Search {
    #[schemars(
        description = "Words from the saved request name, ID or HTTP method. Empty lists all saved requests."
    )]
    query: String,
    #[serde(default)]
    #[schemars(description = "Search result offset. Use next_offset to retrieve the next page.")]
    offset: usize,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct SendRequest {
    #[schemars(description = "Exact request ID from search_requests.")]
    request_id: String,
    #[schemars(description = "Exact allowed environment name from search_requests.")]
    environment: Option<String>,
    #[serde(default)]
    #[schemars(
        description = "Optional query values and a typed body or complete JSON body for this call. Use the request's input_schema from search_requests."
    )]
    inputs: mcp_inputs::Inputs,
}

#[rmcp::tool_handler(router = self.active_tools())]
impl rmcp::ServerHandler for Broker {
    async fn call_tool(
        &self,
        request: rmcp::model::CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<rmcp::model::CallToolResponse, rmcp::ErrorData> {
        // Never forward a stale unlock request to a same-named provider tool.
        if request.name == "hitr_request_unlock" {
            if request
                .arguments
                .as_ref()
                .is_some_and(|args| !args.is_empty())
            {
                return Ok(tool_result(Err(
                    "This tool takes no arguments. Enter the password only in Hitr.",
                ))
                .into());
            }
            return Ok(self.hitr_request_unlock().into());
        }
        // Previously discovered plugin routes disappear on lock. Prompt at
        // dispatch so even those cached calls get the same local unlock flow.
        if self.access.enabled() && self.vault.password.lock().unwrap().is_none() {
            self.request_prompt();
            return Ok(tool_result(Err(LOCKED)).into());
        }
        let call = rmcp::handler::server::tool::ToolCallContext::new(self, request, context);
        self.active_tools().call(call).await
    }

    fn get_info(&self) -> rmcp::model::ServerConfig {
        rmcp::model::ServerConfig::new(
            rmcp::model::ServerCapabilities::builder()
                .enable_tools()
                .enable_tool_list_changed()
                .build(),
        )
    }
}

#[tool_router(router = unlock_router)]
impl Broker {
    #[tool(
        description = "Ask Hitr to show its local vault unlock prompt. Takes no password. Wait for the user to unlock Hitr, then refresh the tool list."
    )]
    fn hitr_request_unlock(&self) -> CallToolResult {
        if !self.access.enabled() {
            return tool_result(Err("Enable MCP in the Hitr desktop app first."));
        }
        if self.vault.password.lock().unwrap().is_some() {
            return tool_result(Ok(json!({"status": "already_unlocked"})));
        }
        self.request_prompt();
        tool_result(Ok(
            json!({"status": "locked", "next": "Unlock in Hitr, then refresh tools. Never share the password."}),
        ))
    }
}

#[tool_router]
impl Broker {
    #[tool(
        description = "Find saved requests, their input schemas, and environments in Hitr’s active collection. Requires an unlocked vault."
    )]
    fn search_requests(&self, Parameters(input): Parameters<Search>) -> CallToolResult {
        tool_result(self.search(input))
    }

    #[tool(
        description = "Send a saved request with a chosen environment and optional inputs from its input_schema. Requires an unlocked vault and may change remote data. In Approval required mode, the user must approve each request in Hitr within 60 seconds, including GET and HEAD."
    )]
    async fn send_request(
        &self,
        Parameters(input): Parameters<SendRequest>,
        context: RequestContext<RoleServer>,
    ) -> CallToolResult {
        tool_result(tokio::select! {
            biased;
            _ = context.ct.cancelled() => Err("MCP request cancelled."),
            result = self.send(input) => result,
        })
    }
}

fn tool_result(result: Result<Value, &'static str>) -> CallToolResult {
    match result {
        Ok(result) => CallToolResult::structured(result),
        Err(message) => CallToolResult::error(vec![ContentBlock::text(message)]),
    }
}

impl Broker {
    fn request_prompt(&self) {
        // Coalesce retries from every bridge, including after dismissal.
        self.access.unlock_requested.send_if_modified(|last| {
            if last.is_some_and(|time| time.elapsed() < Duration::from_secs(30)) {
                return false;
            }
            *last = Some(Instant::now());
            true
        });
    }

    fn check_access(&self) -> Result<(), &'static str> {
        if !self.access.enabled() {
            return Err("Enable MCP in the Hitr desktop app first.");
        }
        if self.vault.password.lock().unwrap().is_none() {
            return Err(LOCKED);
        }
        self.vault
            .last_used
            .store(crate::http::now_ms(), std::sync::atomic::Ordering::Relaxed);
        Ok(())
    }

    fn search(&self, input: Search) -> Result<Value, &'static str> {
        self.check_access()?;
        let allowed = self
            .access
            .allowed_envs()
            .map_err(|_| "MCP environment restrictions could not be loaded.")?;
        let collection = self.collection.lock().unwrap();
        let collection = collection.as_ref().ok_or(NO_COLLECTION)?;
        let allow_json_body = self.access.allows_json_body(&collection.root);
        let query = input.query.to_lowercase();
        let words: Vec<_> = query.split_whitespace().collect();
        let mut found = collection
            .requests
            .iter()
            .filter(|req| {
                let text =
                    format!("{} {} {}", req.info.name, req.id, req.http.method).to_lowercase();
                words.iter().all(|word| text.contains(word))
            })
            .skip(input.offset);
        let requests: Vec<_> = found
            .by_ref()
            .take(25)
            .map(|req| {
                json!({
                    "request_id": req.id,
                    "name": req.info.name,
                    "method": req.http.method,
                    "input_schema": mcp_inputs::describe(req, allow_json_body),
                })
            })
            .collect();
        let next_offset = found.next().map(|_| input.offset + requests.len());
        let environments: Vec<_> = collection
            .envs
            .iter()
            .filter(|env| !env.path.is_empty() && allowed.contains_key(&env.path))
            .map(|env| &env.name)
            .collect();
        Ok(json!({
            "requests": requests,
            "environments": environments,
            "next_offset": next_offset,
            "more_matches": next_offset.is_some(),
        }))
    }

    fn selection(
        &self,
        input: &SendRequest,
    ) -> Result<(model::Request, model::Env, bool, McpMode), &'static str> {
        let allowed = self
            .access
            .allowed_envs()
            .map_err(|_| "MCP environment restrictions could not be loaded.")?;
        let collection = self.collection.lock().unwrap();
        let collection = collection.as_ref().ok_or(NO_COLLECTION)?;
        let req = collection
            .requests
            .iter()
            .find(|req| req.id == input.request_id)
            .ok_or("Saved request not found. Use search_requests.")?;
        let env = if let Some(name) = &input.environment {
            let mut matches = collection.envs.iter().filter(|env| env.name == *name);
            let env = matches
                .next()
                .filter(|_| matches.next().is_none())
                .ok_or("Environment is unknown or ambiguous. Use search_requests.")?;
            if env.path.is_empty() {
                return Err("Environment is unavailable.");
            }
            env.clone()
        } else {
            return Err("Choose an allowed environment.");
        };
        let mode = allowed
            .get(&env.path)
            .ok_or("Environment is unavailable.")?
            .mode;
        Ok((
            req.clone(),
            env,
            self.access.allows_json_body(&collection.root),
            mode,
        ))
    }

    async fn send(&self, input: SendRequest) -> Result<Value, &'static str> {
        let mut revoked = self.access.revoked.subscribe();
        self.check_access()?;
        let _permit = self
            .requests
            .try_acquire()
            .map_err(|_| "Hitr is busy. Retry shortly.")?;
        let (req, env, allow_json_body, mode) = self.selection(&input)?;
        let vault = {
            let cache = self.vault.cache.lock().unwrap();
            if self.vault.password.lock().unwrap().is_none() {
                return Err(LOCKED);
            }
            cache.clone()
        };
        let name = if req.info.name.is_empty() {
            req.id.clone()
        } else {
            req.info.name.clone()
        };
        let request = mcp_inputs::prepare(
            &self.client,
            req,
            Some(&env),
            vault.as_ref(),
            input.inputs,
            allow_json_body,
        )?;
        let secrets = response_secrets(&request, vault.as_ref());
        let full_response = self.access.full_response();
        let (mut call, decision) = self
            .access
            .activity
            .start(&request, &name, &env.name, mode, &secrets);
        if let Some(decision) = decision {
            approve(&mut call, decision, &mut revoked).await?;
            // The monotonic deadline can pass before the expiry task runs.
            self.check_access()?;
            if !self
                .access
                .allowed_envs()
                .is_ok_and(|envs| envs.get(&env.path).is_some_and(|grant| grant.mode == mode))
            {
                return Err("Environment is unavailable.");
            }
            call.update(Phase::Sending, None);
        }
        let send = async {
            let start = Instant::now();
            let response = self
                .client
                .execute(request)
                .await
                .map_err(|_| "Hitr could not reach the saved API.")?;
            let status = response.status().as_u16();
            let (body, omission_reason) = match read_body(response, &secrets, full_response).await?
            {
                Ok(body) => (Some(body), None),
                Err(reason) => (None, Some(reason)),
            };
            let latency = start.elapsed().as_millis() as u64;
            call.update(Phase::Complete, Some((status, latency)));
            Ok(json!({
                "status": status,
                "latency_ms": latency,
                "body": body,
                "body_omitted": body.is_none(),
                "body_omitted_reason": omission_reason,
            }))
        };
        tokio::select! {
            biased;
            _ = revoked.changed() => Err("MCP access changed while sending the request."),
            result = send => {
                if result.is_err() {
                    call.update(Phase::Failed, None);
                }
                result
            },
        }
    }
}

async fn approve(
    call: &mut activity::Call<'_>,
    decision: tokio::sync::oneshot::Receiver<bool>,
    revoked: &mut watch::Receiver<()>,
) -> Result<(), &'static str> {
    tokio::select! {
        biased;
        _ = revoked.changed() => return Err("MCP access changed during approval."),
        _ = tokio::time::sleep(REVIEW_TIME) => {
            call.update(Phase::Expired, None);
            return Err("Approval timed out. No request was sent.");
        }
        approved = decision => {
            if !matches!(approved, Ok(true)) {
                call.update(Phase::Denied, None);
                return Err("Request denied in Hitr. No request was sent.");
            }
        }
    }
    Ok(())
}

fn response_secrets(
    request: &reqwest::Request,
    vault: Option<&crate::vault::VaultData>,
) -> Vec<String> {
    let mut values: Vec<String> = vault
        .into_iter()
        .flat_map(|vault| vault.secrets.values())
        .cloned()
        .collect();
    // Requests may also contain literal credentials, including base64 Basic auth.
    for (name, header) in request.headers() {
        if matches!(name.as_str(), "accept" | "content-type" | "user-agent") {
            continue;
        }
        if let Ok(value) = header.to_str() {
            values.push(value.to_owned());
            if name == "authorization" {
                if let Some((_, credential)) = value.split_once(' ') {
                    values.push(credential.to_owned());
                }
            }
        }
    }
    if let Some(query) = request.url().query() {
        for (name, value) in url::form_urlencoded::parse(query.as_bytes()) {
            if ["key", "token", "secret", "password", "credential"]
                .iter()
                .any(|part| name.to_ascii_lowercase().contains(part))
            {
                values.push(value.into_owned());
            }
        }
    }
    values.retain(|value| !value.is_empty());
    values
}

async fn read_body(
    mut response: reqwest::Response,
    secrets: &[String],
    full_response: bool,
) -> Result<Result<String, &'static str>, &'static str> {
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| "Hitr could not read the API response.")?
    {
        if !full_response && bytes.len() + chunk.len() > MAX_BODY_BYTES {
            return Ok(Err("size_limit"));
        }
        bytes.extend_from_slice(&chunk);
    }
    let Ok(body) = String::from_utf8(bytes) else {
        return Ok(Err("invalid_utf8"));
    };
    if full_response {
        Ok(Ok(redact_body(body, secrets)))
    } else {
        Ok(filter_body(body, secrets).ok_or("credential_match"))
    }
}

fn redact_body(body: String, secrets: &[String]) -> String {
    let mut patterns: Vec<String> = secrets
        .iter()
        .filter(|s| !s.is_empty())
        .flat_map(|secret| {
            let encoded: String = url::form_urlencoded::byte_serialize(secret.as_bytes()).collect();
            [secret.clone(), encoded]
        })
        .collect();
    // Match longest first so overlapping credentials cannot leave a suffix exposed.
    patterns.sort_by_key(|s| std::cmp::Reverse(s.len()));
    patterns.dedup();
    fn redact(text: &str, patterns: &[String]) -> String {
        let mut output = String::new();
        let mut rest = text;
        while !rest.is_empty() {
            if let Some(pattern) = patterns.iter().find(|p| rest.starts_with(p.as_str())) {
                output.push_str("[REDACTED]");
                rest = &rest[pattern.len()..];
            } else {
                let c = rest.chars().next().unwrap();
                output.push(c);
                rest = &rest[c.len_utf8()..];
            }
        }
        output
    }
    fn walk(value: &mut Value, patterns: &[String]) {
        match value {
            Value::String(s) => *s = redact(s, patterns),
            Value::Array(items) => items.iter_mut().for_each(|v| walk(v, patterns)),
            Value::Object(map) => {
                for (key, mut value) in std::mem::take(map) {
                    let normalized: String = key
                        .chars()
                        .filter(|c| c.is_ascii_alphanumeric())
                        .flat_map(char::to_lowercase)
                        .collect();
                    if matches!(
                        normalized.as_str(),
                        "token"
                            | "accesstoken"
                            | "refreshtoken"
                            | "idtoken"
                            | "apikey"
                            | "password"
                            | "secret"
                            | "authorization"
                            | "cookie"
                            | "setcookie"
                    ) {
                        value = Value::String("[REDACTED]".into());
                    } else {
                        walk(&mut value, patterns);
                    }
                    let redacted_key = redact(&key, patterns);
                    let mut unique_key = redacted_key.clone();
                    let mut suffix = 2;
                    while map.contains_key(&unique_key) {
                        unique_key = format!("{redacted_key} ({suffix})");
                        suffix += 1;
                    }
                    map.insert(unique_key, value);
                }
            }
            Value::Number(_) | Value::Bool(_) => {
                let text = value.to_string();
                let redacted = redact(&text, patterns);
                if redacted != text {
                    *value = Value::String(redacted);
                }
            }
            _ => {}
        }
    }
    if let Ok(mut json) = serde_json::from_str::<Value>(&body) {
        walk(&mut json, &patterns);
        json.to_string()
    } else {
        redact(&body, &patterns)
    }
}

// Inspect both the wire representation and decoded keys and strings. Reuse
// parsed plugin data and defer JSON parsing for ordinary saved requests.
fn matches_secrets(body: &str, parsed: Option<&Value>, secrets: &[String]) -> bool {
    fn walk(value: &Value, matches: &impl Fn(&str) -> bool) -> bool {
        match value {
            Value::String(s) => matches(s),
            Value::Array(values) => values.iter().any(|v| walk(v, matches)),
            Value::Object(obj) => obj.iter().any(|(k, v)| matches(k) || walk(v, matches)),
            _ => false,
        }
    }

    // A changed form encoding always contains '%' or '+'. Check each decoded
    // string too, since JSON escapes can hide either marker in the raw body.
    let encoded = std::cell::OnceCell::new();
    let matches = |text: &str| {
        if secrets.iter().any(|secret| text.contains(secret)) {
            return true;
        }
        if !text.contains(['%', '+']) {
            return false;
        }
        let patterns = encoded.get_or_init(|| {
            zeroize::Zeroizing::new(
                secrets
                    .iter()
                    .map(|secret| {
                        url::form_urlencoded::byte_serialize(secret.as_bytes()).collect::<String>()
                    })
                    .collect::<Vec<_>>(),
            )
        });
        patterns.iter().any(|pattern| text.contains(pattern))
    };
    // Without JSON escapes, every decoded key and string occurs verbatim
    // in the wire text. Only escapes can hide a match from the first scan.
    if matches(body) {
        return true;
    }
    if !body.contains('\\') {
        return false;
    }
    match parsed {
        Some(value) => walk(value, &matches),
        None => serde_json::from_str::<Value>(body).is_ok_and(|value| walk(&value, &matches)),
    }
}

fn filter_body(body: String, secrets: &[String]) -> Option<String> {
    (secrets.is_empty() || !matches_secrets(&body, None, secrets)).then_some(body)
}

// Plugin responses and parameters are already parsed. Don't serialize and
// parse them a second time just to inspect decoded keys and string values.
fn filter_value(value: &Value, secrets: &[String]) -> Option<()> {
    (secrets.is_empty() || !matches_secrets(&value.to_string(), Some(value), secrets)).then_some(())
}

/// Export only the executable and an optional profile location. Leave time
/// for a 60-second approval followed by the upstream request in Codex.
pub(super) fn client_configs(command: &str, profile: Option<&str>) -> (String, String) {
    let mut server = json!({ "command": command, "args": ["mcp"] });
    let name = if profile.is_some() {
        "hitr_gateway"
    } else {
        "hitr"
    };
    let mut codex = format!(
        "[mcp_servers.{name}]\ncommand = {}\nargs = [\"mcp\"]\ntool_timeout_sec = 90",
        json!(command)
    );
    if let Some(dir) = profile {
        server["env"] = json!({"HITR_DATA_DIR": dir});
        codex.push_str(&format!(
            "\n[mcp_servers.{name}.env]\nHITR_DATA_DIR = {}",
            json!(dir)
        ));
    }
    let config = serde_json::to_string_pretty(&json!({"mcpServers": { (name): server }}))
        .expect("Hitr MCP configuration is serializable");
    (config, codex)
}

fn bridge_dir() -> io::Result<PathBuf> {
    let config = crate::paths::config_path()
        .ok_or_else(|| io::Error::other("Hitr config directory is unavailable."))?;
    Ok(config.with_file_name("mcp"))
}

fn enabled_path() -> io::Result<PathBuf> {
    bridge_dir().map(|dir| dir.with_file_name("mcp-enabled"))
}

fn full_response_path() -> io::Result<PathBuf> {
    bridge_dir().map(|dir| dir.with_file_name("mcp-full-response"))
}

fn allowed_envs_path() -> io::Result<PathBuf> {
    bridge_dir().map(|dir| dir.with_file_name("mcp-allowed-environments.json"))
}

fn listen(dir: &Path) -> io::Result<(File, UnixListener)> {
    match std::fs::DirBuilder::new().mode(0o700).create(dir) {
        Ok(()) => {}
        Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {}
        Err(err) => return Err(err),
    }
    let meta = dir.symlink_metadata()?;
    if !meta.is_dir() || meta.permissions().mode() & 0o077 != 0 {
        return Err(io::Error::other(
            "Hitr MCP needs a private socket directory.",
        ));
    }
    let lock = OpenOptions::new()
        .mode(0o600)
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join("lock"))?;
    lock.try_lock()
        .map_err(|_| io::Error::other("A Hitr MCP instance is already running."))?;
    let socket = dir.join("bridge.sock");
    match socket.symlink_metadata() {
        Ok(meta) if meta.file_type().is_socket() => std::fs::remove_file(&socket)?,
        Ok(_) => return Err(io::Error::other("Hitr MCP socket path is occupied.")),
        Err(err) if err.kind() == io::ErrorKind::NotFound => {}
        Err(err) => return Err(err),
    }
    let listener = UnixListener::bind(&socket)?;
    std::fs::set_permissions(&socket, std::fs::Permissions::from_mode(0o600))?;
    Ok((lock, listener))
}

pub(super) fn start(app: AppHandle) {
    {
        let state = app.state::<AppState>();
        let mut status = state.mcp_status.lock().unwrap();
        if !matches!(*status, Status::Disabled | Status::Error { .. }) {
            return;
        }
        *status = Status::Starting;
    }
    tauri::async_runtime::spawn(async move {
        if let Err(message) = serve(&app).await {
            eprintln!("Hitr MCP: {message}");
            *app.state::<AppState>().mcp_status.lock().unwrap() = Status::Error { message };
        }
    });
}

fn http_client_builder() -> reqwest::ClientBuilder {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            let target = attempt.url();
            let same_origin = attempt
                .previous()
                .first()
                .is_some_and(|initial| initial.origin() == target.origin());
            // Keep credentials within the original HTTPS origin on every hop.
            if !same_origin
                || target.scheme() != "https"
                || !target.username().is_empty()
                || target.password().is_some()
            {
                return attempt.stop();
            }
            reqwest::redirect::Policy::limited(5).redirect(attempt)
        }))
        .no_proxy()
        .timeout(Duration::from_secs(20))
}

async fn serve(app: &AppHandle) -> Result<(), String> {
    let dir = bridge_dir().map_err(|e| e.to_string())?;
    let state = app.state::<AppState>();
    let client = http_client_builder()
        .build()
        .map_err(|err| err.to_string())?;
    let broker = Broker {
        provider: None,
        access: state.mcp_access.clone(),
        vault: state.vault.clone(),
        collection: state.collection.clone(),
        client,
        requests: Arc::new(Semaphore::new(4)),
    };
    let (_lock, listener) = listen(&dir).map_err(|err| err.to_string())?;
    *state.mcp_status.lock().unwrap() = Status::Ready;
    let connections = Arc::new(Semaphore::new(8));
    loop {
        let (stream, _) = listener.accept().await.map_err(|err| err.to_string())?;
        let Ok(permit) = connections.clone().try_acquire_owned() else {
            continue;
        };
        let broker = broker.clone();
        tokio::spawn(async move {
            let _permit = permit;
            serve_agent(broker, stream).await;
        });
    }
}

// Optional private socket preface, never sent to an MCP client. A scoped
// bridge must receive the acknowledgement before it can forward any JSON.
// Older desktops therefore fail closed instead of exposing the full router.
fn provider_key(key: &str) -> io::Result<Provider> {
    Provider::ALL
        .into_iter()
        .find(|p| p.key() == key && !p.coming_soon())
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "Unknown or unavailable HITR provider.",
            )
        })
}

async fn select_provider(stream: &mut BufReader<UnixStream>) -> io::Result<Option<Provider>> {
    if stream.fill_buf().await?.first() != Some(&b'@') {
        return Ok(None);
    }
    let mut line = String::new();
    (&mut *stream).take(48).read_line(&mut line).await?;
    let key = line
        .strip_prefix("@hitr/1 ")
        .and_then(|s| s.strip_suffix('\n'))
        .ok_or_else(|| io::Error::other("Invalid HITR provider selection."))?;
    let provider = provider_key(key)?;
    stream.write_all(b"OK\n").await?;
    Ok(Some(provider))
}

async fn serve_agent(mut broker: Broker, stream: UnixStream) {
    let mut tools = broker.access.plugins.changed.subscribe();
    let initialized = tokio::time::timeout(Duration::from_secs(10), async {
        let mut stream = BufReader::new(stream);
        broker.provider = select_provider(&mut stream).await.ok()?;
        broker.serve(stream).await.ok()
    })
    .await;
    if let Ok(Some(service)) = initialized {
        let peer = service.peer().clone();
        let waiting = service.waiting();
        tokio::pin!(waiting);
        loop {
            tokio::select! {
                _ = &mut waiting => break,
                update = tools.changed() => {
                    if update.is_err() || peer.notify_tool_list_changed().await.is_err() {
                        break;
                    }
                }
            }
        }
    }
}

pub fn stdio_bridge() -> io::Result<()> {
    let mut args = std::env::args().skip(2);
    let provider = match (args.next().as_deref(), args.next(), args.next()) {
        (None, None, None) => None,
        (Some("--provider"), Some(key), None) => Some(provider_key(&key)?),
        _ => return Err(io::Error::other("Usage: hitr mcp [--provider KEY]")),
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let result = runtime.block_on(async {
        let mut stream = UnixStream::connect(bridge_dir()?.join("bridge.sock")).await.map_err(|err| {
            io::Error::new(err.kind(), format!("Could not connect to Hitr MCP. Start the Hitr desktop app and turn on MCP help’s Enable MCP setting. ({err})"))
        })?;
        if let Some(p) = provider {
            stream.write_all(format!("@hitr/1 {}\n", p.key()).as_bytes()).await?;
            let mut ack = [0; 3];
            if !matches!(tokio::time::timeout(Duration::from_secs(3), stream.read_exact(&mut ack)).await, Ok(Ok(_))) || &ack != b"OK\n" {
                return Err(io::Error::other("HITR desktop did not confirm the requested provider."));
            }
        }
        let (mut incoming, mut outgoing) = stream.into_split();
        let mut stdin = tokio::io::stdin();
        let mut stdout = tokio::io::stdout();
        let upstream = async {
            tokio::io::copy(&mut stdin, &mut outgoing).await?;
            outgoing.shutdown().await
        };
        let downstream = async {
            tokio::io::copy(&mut incoming, &mut stdout).await?;
            stdout.flush().await
        };
        tokio::pin!(downstream);
        tokio::select! {
            result = upstream => {
                result?;
                downstream.await
            }
            result = &mut downstream => result,
        }
    });
    // A pending read on local stdin cannot be cancelled by Tokio. Let the
    // process exit when the desktop socket closes, even if stdin stays open.
    runtime.shutdown_background();
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http;
    use tokio::io::{AsyncBufReadExt, BufReader};

    // Vault setup and token rotation can take longer than a network timeout.
    // Keep accepting while the test owns the fixture, then check every expected request.
    pub(super) struct HttpsServer {
        stop: std::sync::mpsc::Sender<()>,
        thread: std::thread::JoinHandle<Vec<String>>,
        expected: usize,
    }

    impl HttpsServer {
        pub(super) fn join(self) -> Result<Vec<String>, String> {
            drop(self.stop);
            let requests = self.thread.join().map_err(|_| "HTTPS fixture panicked")?;
            if requests.len() != self.expected {
                return Err(format!(
                    "expected {} HTTPS requests, received {}",
                    self.expected,
                    requests.len()
                ));
            }
            Ok(requests)
        }
    }

    pub(super) fn https_server(
        responses: impl FnOnce(&str) -> Vec<String>,
    ) -> (String, reqwest::Certificate, HttpsServer) {
        use std::io::{BufRead, BufReader, Read, Write};
        let certified = rcgen::generate_simple_self_signed(vec!["127.0.0.1".into()]).unwrap();
        let certificate = reqwest::Certificate::from_der(certified.cert.der()).unwrap();
        let key =
            rustls::pki_types::PrivatePkcs8KeyDer::from(certified.signing_key.serialize_der());
        #[allow(deprecated)] // Loopback test certificates only, matching reqwest’s ring backend.
        let config = rustls::ServerConfig::builder_with_provider(Arc::new(
            rustls::crypto::ring::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![certified.cert.der().clone()], key.into())
        .unwrap();
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        let base = format!("https://{}", listener.local_addr().unwrap());
        let responses = responses(&base);
        let expected = responses.len();
        let (stop, shutdown) = std::sync::mpsc::channel();
        let thread = std::thread::spawn(move || {
            let mut requests = Vec::new();
            for response in responses {
                let socket = loop {
                    match listener.accept() {
                        Ok((socket, _)) => break socket,
                        Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                            if let Err(std::sync::mpsc::RecvTimeoutError::Disconnected) =
                                shutdown.recv_timeout(Duration::from_millis(5))
                            {
                                return requests;
                            }
                        }
                        Err(error) => panic!("accept failed: {error}"),
                    }
                };
                socket.set_nonblocking(false).unwrap();
                socket
                    .set_read_timeout(Some(Duration::from_secs(3)))
                    .unwrap();
                socket
                    .set_write_timeout(Some(Duration::from_secs(3)))
                    .unwrap();
                let connection = rustls::ServerConnection::new(Arc::new(config.clone())).unwrap();
                let mut stream = rustls::StreamOwned::new(connection, socket);
                let mut reader = BufReader::new(&mut stream);
                let mut request = String::new();
                let mut content_length = 0;
                loop {
                    let mut line = String::new();
                    assert!(reader.read_line(&mut line).unwrap() > 0);
                    request.push_str(&line);
                    if line == "\r\n" {
                        break;
                    }
                    if let Some((name, value)) = line.split_once(':') {
                        if name.eq_ignore_ascii_case("content-length") {
                            content_length = value.trim().parse::<usize>().unwrap();
                        }
                    }
                }
                let mut body = vec![0; content_length];
                reader.read_exact(&mut body).unwrap();
                request.push_str(std::str::from_utf8(&body).unwrap());
                requests.push(request);
                stream.write_all(response.as_bytes()).unwrap();
                stream.flush().unwrap();
            }
            requests
        });
        (
            base,
            certificate,
            HttpsServer {
                stop,
                thread,
                expected,
            },
        )
    }

    #[test]
    fn https_fixture_reports_missing_requests_on_join() {
        let (_, _, server) = https_server(|_| vec![ok_response(), ok_response()]);
        assert_eq!(
            server.join().unwrap_err(),
            "expected 2 HTTPS requests, received 0"
        );
    }

    fn redirect_response(status: &str, location: &str) -> String {
        format!("HTTP/1.1 {status}\r\nLocation: {location}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
    }

    fn ok_response() -> String {
        let body = r#"{"widgets":[]}"#;
        format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())
    }

    #[tokio::test]
    async fn mcp_follows_same_origin_https_redirects_with_auth() {
        let (base, certificate, server) = https_server(|_| {
            let mut responses: Vec<_> = (1..=5)
                .map(|hop| redirect_response("301 Moved Permanently", &format!("/hop-{hop}")))
                .collect();
            responses.push(ok_response());
            responses
        });
        let mut broker = fixture();
        broker.client = http_client_builder()
            .add_root_certificate(certificate)
            .build()
            .unwrap();
        {
            let mut collection = broker.collection.lock().unwrap();
            let env = &mut collection.as_mut().unwrap().envs[0];
            env.variables[0].value = base;
            env.variables[1].secret = false;
            env.variables[1].value = "fixture-token".into();
        }
        let result = broker
            .send(SendRequest {
                request_id: "widgets/list.yml".into(),
                environment: Some("sandbox".into()),
                inputs: Default::default(),
            })
            .await
            .unwrap();
        assert_eq!(result["status"], 200);
        assert_eq!(result["body"], r#"{"widgets":[]}"#);
        let requests = server.join().unwrap();
        assert!(requests[0].starts_with("GET /widgets "));
        assert_eq!(requests.len(), 6);
        assert!(requests[5].starts_with("GET /hop-5 "));
        for request in requests {
            assert!(request
                .to_lowercase()
                .contains("authorization: bearer fixture-token\r\n"));
        }
    }

    #[tokio::test]
    async fn mcp_sends_nested_json_for_multiple_requests_in_one_enabled_collection() {
        let (base, certificate, server) =
            https_server(|_| vec![ok_response(), ok_response(), ok_response()]);
        let mut broker = fixture();
        broker.client = http_client_builder()
            .add_root_certificate(certificate)
            .build()
            .unwrap();
        {
            let mut collection = broker.collection.lock().unwrap();
            let collection = collection.as_mut().unwrap();
            collection.root = "/test".into();
            let env = &mut collection.envs[0];
            env.variables[0].value = base;
            env.variables[1].secret = false;
            env.variables[1].value = "fixture-token".into();
            let req = &mut collection.requests[0];
            req.http.method = "POST".into();
            req.http.body.r#type = Some("json".into());
            req.http.body.data = Some(r#"{"widget":"saved example"}"#.into());
            let mut dashboard = req.clone();
            dashboard.id = "dashboards/create.yml".into();
            dashboard.http.url = "{{baseUrl}}/dashboards".into();
            collection.requests.push(dashboard);
        }
        let payload = json!({
            "layout": [{"layout": [{"position": {"x": 0}, "reference_id": "turns"}]}],
            "widgets": [{"reference_id": "turns", "widget": "widget-1"}],
            "filters": [{"expression": {"operands": [{"condition": {"key": "{{literal}}"}}]}}]
        });
        let input = |request_id, environment| {
            serde_json::from_value(json!({
                "request_id": request_id,
                "environment": environment,
                "inputs": {"json_body": payload}
            }))
            .unwrap()
        };
        let advertised = || {
            let results = broker
                .search(Search {
                    query: String::new(),
                    offset: 0,
                })
                .unwrap();
            results["requests"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|request| {
                    request["input_schema"]["properties"]
                        .get("json_body")
                        .is_some()
                })
                .count()
        };
        assert_eq!(advertised(), 0);
        assert!(broker
            .send(input("widgets/list.yml", "sandbox"))
            .await
            .is_err());
        broker
            .access
            .json_body_collections
            .lock()
            .unwrap()
            .insert("/test".into());
        assert_eq!(advertised(), 2);
        assert!(broker
            .send(input("widgets/list.yml", "other"))
            .await
            .is_err());
        // A timer alone does not require approval.
        *broker.access.grants.lock().unwrap() = Ok(sandbox(McpMode::FullyApproved, true));
        let result = tokio::time::timeout(
            Duration::from_secs(3),
            broker.send(input("widgets/list.yml", "sandbox")),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(result["status"], 200);
        assert_eq!(broker.access.activity.snapshot()[0]["phase"], "complete");
        *broker.access.grants.lock().unwrap() = Ok(sandbox(McpMode::ApprovalRequired, false));
        for id in ["widgets/list.yml", "dashboards/create.yml"] {
            let (result, ()) = tokio::join!(broker.send(input(id, "sandbox")), async {
                let pending = broker.access.activity.snapshot();
                assert_eq!(pending[0]["phase"], "pending");
                assert!(pending[0]["review"].as_str().unwrap().contains("widget-1"));
                let id = pending[0]["id"].as_u64().unwrap();
                broker.access.activity.decide(id, true).unwrap();
                assert!(broker.access.activity.decide(id, true).is_err());
            });
            assert_eq!(result.unwrap()["status"], 200);
            let completed = broker.access.activity.snapshot();
            assert_eq!(completed[0]["phase"], "complete");
            assert!(completed[0]["review"].is_null());
        }
        broker.collection.lock().unwrap().as_mut().unwrap().root = "/other".into();
        assert_eq!(advertised(), 0);
        assert!(broker
            .send(input("dashboards/create.yml", "sandbox"))
            .await
            .is_err());
        let requests = server.join().unwrap();
        for (request, path) in requests.iter().zip(["/widgets", "/widgets", "/dashboards"]) {
            let (headers, body) = request.split_once("\r\n\r\n").unwrap();
            assert!(headers.starts_with(&format!("POST {path} ")));
            assert!(headers.contains("authorization: Bearer fixture-token"));
            assert!(headers.contains("content-type: application/json"));
            assert_eq!(serde_json::from_str::<Value>(body).unwrap(), payload);
        }
    }

    #[tokio::test]
    async fn mcp_redirects_preserve_post_bodies_for_307_and_308() {
        for status in ["307 Temporary Redirect", "308 Permanent Redirect"] {
            let (base, certificate, server) =
                https_server(|_| vec![redirect_response(status, "/final"), ok_response()]);
            let client = http_client_builder()
                .add_root_certificate(certificate)
                .build()
                .unwrap();
            let response = client
                .post(format!("{base}/widgets"))
                .json(&json!({"limit": 1}))
                .send()
                .await
                .unwrap();
            assert_eq!(response.status(), 200);
            let requests = server.join().unwrap();
            assert!(requests[0].starts_with("POST /widgets "));
            assert!(requests[1].starts_with("POST /final "));
            for request in requests {
                assert!(request.ends_with(r#"{"limit":1}"#));
            }
        }
    }

    #[tokio::test]
    async fn mcp_does_not_follow_redirects_outside_the_https_origin() {
        for destination in [
            "http://127.0.0.1:9/final",
            "https://localhost:9/final",
            "https://127.0.0.1:9/final",
            "{base}/final-with-userinfo",
        ] {
            let (base, certificate, server) = https_server(|base| {
                let location = if destination.contains("{base}") {
                    format!("{}/final", base.replace("https://", "https://user@"))
                } else {
                    destination.to_owned()
                };
                vec![redirect_response("301 Moved Permanently", &location)]
            });
            let client = http_client_builder()
                .add_root_certificate(certificate)
                .build()
                .unwrap();
            let response = client
                .get(format!("{base}/widgets"))
                .bearer_auth("fixture-token")
                .send()
                .await
                .unwrap();
            assert_eq!(response.status(), 301, "destination: {destination}");
            assert_eq!(server.join().unwrap().len(), 1);
        }
    }

    #[tokio::test]
    async fn mcp_stops_redirect_loops_after_five_hops() {
        let (base, certificate, server) =
            https_server(|_| vec![redirect_response("301 Moved Permanently", "/widgets"); 6]);
        let client = http_client_builder()
            .add_root_certificate(certificate)
            .build()
            .unwrap();
        let error = client
            .get(format!("{base}/widgets"))
            .send()
            .await
            .unwrap_err();
        assert!(error.is_redirect());
        assert_eq!(server.join().unwrap().len(), 6);
    }

    fn sandbox(mode: McpMode, timed: bool) -> grants::Grants {
        let deadline = timed.then(|| tokio::time::Instant::now() + Duration::from_secs(300));
        grants::Grants::from([(
            "/test/environments/sandbox.yml".into(),
            grants::Grant { mode, deadline },
        )])
    }

    pub(super) fn fixture() -> Broker {
        let collection = model::Collection {
            requests: vec![model::Request {
                id: "widgets/list.yml".into(),
                info: model::Info {
                    name: "List widgets".into(),
                    ..Default::default()
                },
                http: model::HttpSpec {
                    method: "GET".into(),
                    url: "{{baseUrl}}/widgets".into(),
                    ..Default::default()
                },
                ..Default::default()
            }],
            envs: vec![model::Env {
                name: "sandbox".into(),
                path: "/test/environments/sandbox.yml".into(),
                variables: vec![
                    model::EnvVar {
                        name: "baseUrl".into(),
                        value: "https://api.example.test".into(),
                        secret: false,
                    },
                    model::EnvVar {
                        name: "bearerToken".into(),
                        value: String::new(),
                        secret: true,
                    },
                ],
                ..Default::default()
            }],
            ..Default::default()
        };
        let vault = Arc::new(VaultState::default());
        *vault.password.lock().unwrap() =
            Some(age::secrecy::SecretString::from("fixture".to_owned()));
        let access = Access::new(true);
        *access.grants.lock().unwrap() = Ok(sandbox(McpMode::FullyApproved, false));
        Broker {
            provider: None,
            access: Arc::new(access),
            vault,
            collection: Arc::new(Mutex::new(Some(collection))),
            client: http_client_builder().build().unwrap(),
            requests: Arc::new(Semaphore::new(1)),
        }
    }

    #[tokio::test]
    async fn mcp_requires_an_explicitly_allowed_environment() {
        let broker = fixture();
        *broker.access.grants.lock().unwrap() = Ok(grants::Grants::new());
        let search = || Search {
            query: String::new(),
            offset: 0,
        };
        assert_eq!(broker.search(search()).unwrap()["environments"], json!([]));
        let input = |environment| SendRequest {
            request_id: "widgets/list.yml".into(),
            environment,
            inputs: Default::default(),
        };
        assert!(broker.send(input(Some("sandbox".into()))).await.is_err());
        assert!(broker.send(input(None)).await.is_err());
        *broker.access.grants.lock().unwrap() = Ok(sandbox(McpMode::FullyApproved, false));
        assert_eq!(
            broker.search(search()).unwrap()["environments"],
            json!(["sandbox"])
        );
        assert!(broker.selection(&input(Some("sandbox".into()))).is_ok());
        *broker.access.grants.lock().unwrap() = Err("bad settings".into());
        assert!(broker.search(search()).is_err());
        assert!(broker.send(input(Some("sandbox".into()))).await.is_err());
    }

    #[tokio::test]
    async fn mcp_lists_the_collection_and_blocks_calls_when_locked() {
        let (client, server) = UnixStream::pair().unwrap();
        let broker = fixture();
        let mut prompts = broker.access.unlock_requested.subscribe();
        let server_broker = broker.clone();
        let session = tokio::spawn(async move {
            server_broker
                .serve(server)
                .await
                .unwrap()
                .waiting()
                .await
                .unwrap();
        });
        let (incoming, mut outgoing) = client.into_split();
        let mut responses = BufReader::new(incoming).lines();

        let messages = [
            json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"test","version":"1"}}}),
            json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
            json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
            json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"search_requests","arguments":{"query":"get widgets"}}}),
            json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"send_request","arguments":{"request_id":"widgets/list.yml","environment":"other"}}}),
            json!({"jsonrpc":"2.0","id":8,"method":"tools/call","params":{"name":"send_request","arguments":{"request_id":"widgets/list.yml","environment":"sandbox","inputs":{"query":{"limit":10}}}}}),
            json!({"jsonrpc":"2.0","id":9,"method":"tools/list"}),
            json!({"jsonrpc":"2.0","id":11,"method":"tools/call","params":{"name":"hitr_request_unlock","arguments":{"unexpected":true}}}),
            json!({"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"send_request","arguments":{"request_id":"widgets/list.yml","environment":"sandbox"}}}),
            json!({"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"search_requests","arguments":{"query":""}}}),
            json!({"jsonrpc":"2.0","id":10,"method":"tools/call","params":{"name":"hitr_request_unlock","arguments":{}}}),
            json!({"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"search_requests","arguments":{"query":""}}}),
        ];
        for message in messages {
            if message["id"] == 9 {
                *broker.vault.password.lock().unwrap() = None;
                broker.access.revoke();
            }
            if message["id"] == 7 {
                *broker.access.enabled.lock().unwrap() = false;
            }
            outgoing
                .write_all(format!("{message}\n").as_bytes())
                .await
                .unwrap();
            let Some(id) = message.get("id").and_then(Value::as_u64) else {
                continue;
            };
            let reply = tokio::time::timeout(Duration::from_secs(3), responses.next_line())
                .await
                .unwrap()
                .unwrap()
                .unwrap();
            let reply: Value = serde_json::from_str(&reply).unwrap();
            assert_eq!(reply["id"], id);
            let result = &reply["result"];
            assert_eq!(prompts.has_changed().unwrap(), id == 5);
            prompts.borrow_and_update();
            match id {
                1 => assert!(result["capabilities"]["tools"].is_object()),
                11 => assert!(result.to_string().contains("takes no arguments")),
                10 => assert_eq!(result["structuredContent"]["status"], "locked"),
                2 | 9 => {
                    let tools = result["tools"].as_array().unwrap();
                    assert_eq!(tools.len(), if id == 9 { 3 } else { 2 });
                    assert_eq!(
                        tools
                            .iter()
                            .any(|tool| tool["name"] == "hitr_request_unlock"),
                        id == 9
                    );
                    assert!(tools.iter().any(|tool| tool["name"] == "search_requests"));
                    assert!(tools.iter().any(|tool| tool["name"] == "send_request"));
                }
                3 => {
                    let requests = &result["structuredContent"]["requests"];
                    assert_eq!(requests[0]["request_id"], "widgets/list.yml");
                    assert_eq!(requests[0]["input_schema"]["additionalProperties"], false);
                    assert_eq!(result["structuredContent"]["environments"][0], "sandbox");
                    assert!(!reply.to_string().contains("api.example.test"));
                }
                4 => {
                    assert_eq!(result["isError"], true);
                    assert!(result.to_string().contains("Environment is unknown"));
                }
                5 | 6 => {
                    assert_eq!(result["isError"], true);
                    assert!(result.to_string().contains("Unlock the vault"));
                }
                7 => {
                    assert_eq!(result["isError"], true);
                    assert!(result.to_string().contains("Enable MCP"));
                }
                8 => {
                    assert_eq!(result["isError"], true);
                    assert!(result
                        .to_string()
                        .contains("Unknown or protected query input"));
                }
                _ => unreachable!(),
            }
        }
        drop(outgoing);
        drop(responses);
        tokio::time::timeout(Duration::from_secs(3), session)
            .await
            .unwrap()
            .unwrap();
    }

    #[test]
    fn example_collections_prepare_without_credentials() {
        let client = http_client_builder().build().unwrap();
        let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../examples");
        for (folder, host, count) in [
            ("playground", "jsonplaceholder.typicode.com", 2),
            ("github", "api.github.com", 1),
            ("httpbin", "httpbin.org", 1),
        ] {
            let collection = crate::loader::load_collection(&examples.join(folder)).unwrap();
            assert!(collection.warnings.is_empty());
            assert_eq!(collection.envs.len(), 1);
            assert_eq!(collection.requests.len(), count);
            for req in collection.requests {
                let prepared = mcp_inputs::prepare(
                    &client,
                    req,
                    Some(&collection.envs[0]),
                    None,
                    Default::default(),
                    false,
                )
                .unwrap();
                assert_eq!(prepared.url().host_str(), Some(host));
                assert!(!prepared.headers().contains_key("authorization"));
            }
        }
    }

    #[tokio::test(start_paused = true)]
    async fn approval_fails_closed_before_any_network_io() {
        let broker = fixture();
        *broker.access.grants.lock().unwrap() = Ok(sandbox(McpMode::ApprovalRequired, true));
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let origin = format!("https://{}", listener.local_addr().unwrap());
        {
            let mut collection = broker.collection.lock().unwrap();
            let c = collection.as_mut().unwrap();
            c.envs[0].variables[0].value = origin;
            c.envs[0].variables.truncate(1);
            c.requests[0].http.method = "delete".into();
        }
        let send = || {
            broker.send(SendRequest {
                request_id: "widgets/list.yml".into(),
                environment: Some("sandbox".into()),
                inputs: Default::default(),
            })
        };
        for outcome in ["denied", "expired", "revoked", "dropped", "elapsed"] {
            let mut call = Box::pin(send());
            let mut changes = broker.access.activity.subscribe();
            tokio::select! {
                result = &mut call => panic!("no decision yet: {result:?}"),
                _ = changes.changed() => {}
            }
            let activity = &broker.access.activity;
            let row = &activity.snapshot()[0];
            assert_eq!(row["phase"], "pending");
            let id = row["id"].as_u64().unwrap();
            match outcome {
                "denied" => activity.decide(id, false).unwrap(),
                "expired" => tokio::time::advance(REVIEW_TIME).await,
                "revoked" => {
                    activity.decide(id, true).unwrap();
                    broker.access.revoke();
                }
                "elapsed" => {
                    broker
                        .access
                        .grants
                        .lock()
                        .unwrap()
                        .as_mut()
                        .unwrap()
                        .clear();
                    activity.decide(id, true).unwrap();
                }
                _ => {}
            }
            if outcome == "dropped" {
                drop(call);
            } else {
                assert!(call.await.is_err());
            }
            assert!(activity.decide(id, true).is_err());
            let row = &activity.snapshot()[0];
            assert_eq!(
                row["phase"],
                match outcome {
                    "expired" | "denied" => outcome,
                    _ => "cancelled",
                }
            );
            assert!(row["review"].is_null());
        }
        assert!(
            tokio::time::timeout(Duration::from_millis(5), listener.accept())
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn vault_lock_cancels_an_in_flight_mcp_call() {
        let broker = fixture();
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        {
            let mut collection = broker.collection.lock().unwrap();
            collection.as_mut().unwrap().requests[0].http.url =
                format!("https://{}/widgets", listener.local_addr().unwrap());
            collection.as_mut().unwrap().envs[0].variables[0].value =
                format!("https://{}", listener.local_addr().unwrap());
            collection.as_mut().unwrap().envs[0].variables.truncate(1);
        }
        let mut send = Box::pin(broker.send(SendRequest {
            request_id: "widgets/list.yml".into(),
            environment: Some("sandbox".into()),
            inputs: mcp_inputs::Inputs::default(),
        }));
        // Hold the connection before completing TLS so access can be revoked
        // with an outbound call still pending.
        let (_connection, _) = tokio::select! {
            result = &mut send => panic!("request finished before cancellation: {result:?}"),
            accepted = tokio::time::timeout(Duration::from_secs(3), listener.accept()) =>
                accepted.unwrap().unwrap(),
        };
        *broker.vault.password.lock().unwrap() = None;
        broker.access.revoke();
        assert_eq!(
            send.await,
            Err("MCP access changed while sending the request.")
        );
    }

    #[test]
    fn request_origin_is_checked_before_using_the_vault() {
        let broker = fixture();
        let collection = broker.collection.lock().unwrap();
        let collection = collection.as_ref().unwrap();
        let req = &collection.requests[0];
        let env = &collection.envs[0];
        let mut vault = crate::vault::VaultData::default();
        crate::vault::set_in(
            &mut vault,
            "sandbox",
            "bearerToken",
            "example-fixture-token",
        );
        let request = http::prepare(
            &broker.client,
            req,
            Some(env),
            Some(&vault),
            http::RequestMode::Mcp,
        )
        .unwrap();
        assert_eq!(
            request.headers()["authorization"],
            "Bearer example-fixture-token"
        );

        let mut req = req.clone();
        req.http.url = "https://other.example.test/widgets".into();
        let err = http::prepare(
            &broker.client,
            &req,
            Some(env),
            Some(&vault),
            http::RequestMode::Mcp,
        )
        .unwrap_err();
        assert!(err.contains("environment’s HTTPS origin"));
        assert!(!err.contains("example-fixture-token"));
    }

    #[tokio::test]
    async fn full_response_returns_large_body_with_credentials_redacted() {
        let body = format!(
            r#"{{"token":"fixture/token","data":"{}"}}"#,
            "x".repeat(MAX_BODY_BYTES)
        );
        let reply = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let (base, certificate, server) = https_server(|_| vec![reply.clone(), reply]);
        let client = http_client_builder()
            .add_root_certificate(certificate)
            .build()
            .unwrap();
        let secrets = vec!["fixture/token".into()];
        let full = read_body(client.get(&base).send().await.unwrap(), &secrets, true)
            .await
            .unwrap()
            .unwrap();
        let json: Value = serde_json::from_str(&full).unwrap();
        assert_eq!(json["token"], "[REDACTED]");
        assert_eq!(json["data"].as_str().unwrap().len(), MAX_BODY_BYTES);
        assert!(!full.contains("fixture/token"));
        assert_eq!(
            read_body(client.get(&base).send().await.unwrap(), &secrets, false)
                .await
                .unwrap(),
            Err("size_limit")
        );
        server.join().unwrap();
        assert!(!Access::new(true).full_response());
    }

    #[test]
    fn full_response_redacts_encoded_nested_and_overlapping_credentials() {
        let secrets = vec!["fixture".into(), "fixture/token".into()];
        let body =
            r#"{"nested":["fixture/token","fixture%2Ftoken","fixture\u002ftoken"],"ok":true}"#;
        let redacted: Value = serde_json::from_str(&redact_body(body.into(), &secrets)).unwrap();
        assert_eq!(
            redacted,
            json!({"nested":["[REDACTED]","[REDACTED]","[REDACTED]"],"ok":true})
        );
        assert_eq!(
            redact_body("fixture/token fixture%2Ftoken".into(), &secrets),
            "[REDACTED] [REDACTED]"
        );
        assert_eq!(redact_body("unchanged".into(), &secrets), "unchanged");
        let body =
            r#"{"access_token":"new-token","count":12,"nested":{"refresh_token":"another-token"}}"#;
        let redacted: Value = serde_json::from_str(&redact_body(body.into(), &[])).unwrap();
        assert_eq!(
            redacted,
            json!({"access_token":"[REDACTED]", "count":12,"nested":{"refresh_token":"[REDACTED]"}})
        );
        let body = r#"{"first-token":1,"second-token":2,"value":12345}"#;
        let redacted: Value = serde_json::from_str(&redact_body(
            body.into(),
            &["first-token".into(), "second-token".into(), "12345".into()],
        ))
        .unwrap();
        assert_eq!(redacted.as_object().unwrap().len(), 3);
        assert_eq!(redacted["value"], "[REDACTED]");
    }

    #[test]
    fn filter_checks_multiple_secrets_in_keys_values_and_plain_text() {
        let secrets = vec![
            "plain".into(),
            "a/b c".into(),
            "12345".into(),
            "two words".into(),
        ];
        for body in [
            r#"{"nested":[{"pl\u0061in":0}]}"#,
            r#"{"nested":[{"a%2Fb+c":true}]}"#,
            r#"{"items":[0,{"key":"a\u002fb c"}]}"#,
            r#"{"items":["a%2Fb\u002bc"]}"#,
            r#"{"a\u00252Fb\u002bc":true}"#,
            r#"{"count":12345}"#,
            "raw a/b c",
            "encoded a%2Fb+c",
            "two+words",
            r#"{"nested":["two\u002bwords"]}"#,
        ] {
            assert!(filter_body(body.into(), &secrets).is_none(), "{body}");
        }
        for body in ["no match", r#"{ "safe": ["a/b", 1234] }"#] {
            assert_eq!(filter_body(body.into(), &secrets).as_deref(), Some(body));
        }
        assert_eq!(filter_body("plain".into(), &[]).as_deref(), Some("plain"));
    }

    #[test]
    fn response_body_suppresses_reflected_secrets() {
        let secrets = vec!["fixture/token".to_string()];
        assert!(filter_body(r#"{"value":"fixture/token"}"#.into(), &secrets).is_none());
        assert!(filter_body(r#"{"value":"fixture%2Ftoken"}"#.into(), &secrets).is_none());
        assert!(filter_body(r#"{"value":"fixture\u002ftoken"}"#.into(), &secrets).is_none());
        assert_eq!(
            filter_body(r#"{"ok":true}"#.into(), &secrets).as_deref(),
            Some(r#"{"ok":true}"#)
        );
    }
}

#[cfg(test)]
mod bridge_tests {
    use super::*;

    #[tokio::test]
    async fn selection_is_bounded_and_preserves_buffered_json() {
        for prefix in [
            "",
            "@hitr/1 github\n",
            "@hitr/1 gmail\n",
            "@hitr/1 unknown\n",
            "@hitr/1 github extra\n",
            "@hitr/1 xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx",
        ] {
            let (mut sender, receiver) = UnixStream::pair().unwrap();
            sender
                .write_all(format!("{prefix}{{}}\n").as_bytes())
                .await
                .unwrap();
            let mut input = BufReader::new(receiver);
            let selection = select_provider(&mut input).await;
            match prefix {
                "" => assert_eq!(selection.unwrap(), None),
                "@hitr/1 github\n" => {
                    assert_eq!(selection.unwrap(), Some(Provider::GitHub));
                    let mut ack = [0; 3];
                    sender.read_exact(&mut ack).await.unwrap();
                    assert_eq!(&ack, b"OK\n");
                }
                _ => {
                    assert!(selection.is_err());
                    continue;
                }
            }
            let mut json = String::new();
            input.read_line(&mut json).await.unwrap();
            assert_eq!(json, "{}\n");
        }
    }

    #[test]
    fn plugin_filter_checks_wire_and_decoded_values_and_keys() {
        let secrets = vec!["a/b".to_owned(), "X\"Y".to_owned(), "12345".to_owned()];
        for value in [
            json!({"a%2Fb":true}),
            json!({"outer":[{"key":"X\"Y"}]}),
            json!({"a/b":0}),
            json!([12345]),
            json!({"key":"x a%2Fb y"}),
        ] {
            assert!(filter_value(&value, &secrets).is_none());
        }
        assert!(filter_value(&json!({"ok":["clean",12]}), &secrets).is_some());
    }
}
