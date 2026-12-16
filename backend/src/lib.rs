//! Tauri host process. Owns filesystem, network, and the encrypted vault.
//!
//! Every function marked `#[tauri::command]` is invocable from the Dioxus
//! frontend via `invoke("cmd_name", args)`. The dispatch table is registered
//! in `run()` at the bottom of this file — new commands must be added there.
//!
//! ## AppState
//!
//! - `root: PathBuf` — collection root, persisted to `config.json`
//! - `collection: Option<Collection>` — cached parse of the collection tree,
//!   populated by `load` and re-used by `fire_request`
//! - `vault: VaultState` — password + decrypted vault cache; see `vault.rs`
//!
//! All three are behind Mutexes; long-running work (`load`) is dispatched to
//! `spawn_blocking` so the IPC event loop stays responsive.

mod credentials;
mod curl;
mod history;
mod http;
mod loader;
#[cfg(target_os = "macos")]
mod material;
#[cfg(unix)]
pub mod mcp;
mod mcp_inputs;
mod model;
#[cfg(target_os = "macos")]
mod notes_panel;
mod notes_store;
mod notes_window;
mod openapi;
mod paths;
#[path = "../../shared/plugins.rs"]
mod plugin_types;
use plugin_types::{GroupChange, PluginTool, Provider, SignIn};
mod recovery;
mod updates;
mod vault;
mod workspace;

use crate::model::*;
use crate::vault::VaultState;
use age::secrecy::SecretString;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tauri::AppHandle;
use tauri::{Emitter, Manager, State};
use tauri_plugin_dialog::DialogExt;

struct AppState {
    root: Mutex<PathBuf>,
    collection: Arc<Mutex<Option<Collection>>>,
    vault: Arc<VaultState>,
    executions: Mutex<std::collections::HashMap<String, tokio::sync::oneshot::Sender<()>>>,
    #[cfg(unix)]
    mcp_status: Mutex<mcp::Status>,
    #[cfg(unix)]
    mcp_access: Arc<mcp::Access>,
}

fn require_password(state: &AppState) -> Result<SecretString, String> {
    let p = state.vault.password.lock().unwrap();
    p.clone().ok_or_else(|| "vault_locked".to_string())
}

fn ensure_cache(state: &AppState) -> Result<(), String> {
    state
        .vault
        .last_used
        .store(http::now_ms(), std::sync::atomic::Ordering::Relaxed);
    let mut cache = state.vault.cache.lock().unwrap();
    if cache.is_some() {
        return Ok(());
    }
    let pw = require_password(state)?;
    *cache = Some(vault::read_encrypted(&pw)?);
    Ok(())
}

fn read_root_from_config() -> Option<PathBuf> {
    let p = paths::config_path()?;
    let s = std::fs::read_to_string(p).ok()?;
    let v: serde_json::Value = serde_json::from_str(&s).ok()?;
    v.get("root")
        .and_then(|r| r.as_str())
        .filter(|root| !root.is_empty())
        .map(PathBuf::from)
}

#[tauri::command]
fn get_root(state: State<AppState>) -> String {
    state.root.lock().unwrap().to_string_lossy().to_string()
}

#[tauri::command]
fn set_root(state: State<AppState>, root: String) -> Result<(), String> {
    let p = PathBuf::from(&root);
    if !p.is_dir() {
        return Err(format!("not a directory: {}", root));
    }
    workspace::select(&p)?;
    let mut active_root = state.root.lock().unwrap();
    let mut collection = state.collection.lock().unwrap();
    *active_root = p;
    *collection = None;
    #[cfg(unix)]
    state.mcp_access.revoke();
    Ok(())
}

#[tauri::command]
async fn load(state: State<'_, AppState>) -> Result<Collection, String> {
    let root = state.root.lock().unwrap().clone();
    let load_root = root.clone();
    let c = tokio::task::spawn_blocking(move || loader::load_collection(&load_root))
        .await
        .map_err(|e| e.to_string())??;
    let active_root = state.root.lock().unwrap();
    if *active_root != root {
        return Err("Collection changed while loading. Refresh and try again.".into());
    }
    *state.collection.lock().unwrap() = Some(c.clone());
    Ok(c)
}

#[tauri::command]
fn vault_status(state: State<AppState>) -> serde_json::Value {
    let unlocked = state.vault.password.lock().unwrap().is_some();
    let exists = vault::vault_exists();
    serde_json::json!({ "unlocked": unlocked, "exists": exists })
}

#[tauri::command]
fn mcp_activity(state: State<'_, AppState>) -> serde_json::Value {
    #[cfg(unix)]
    {
        state.mcp_access.activity.snapshot()
    }
    #[cfg(not(unix))]
    {
        let _ = state;
        serde_json::json!([])
    }
}

#[tauri::command]
fn decide_mcp_request(state: State<'_, AppState>, id: u64, allow: bool) -> Result<(), String> {
    #[cfg(unix)]
    {
        if allow {
            require_password(&state)?;
        }
        state.mcp_access.activity.decide(id, allow)
    }
    #[cfg(not(unix))]
    {
        let _ = (state, id, allow);
        Err("MCP is unavailable on this platform.".into())
    }
}

#[tauri::command]
fn mcp_help(state: State<'_, AppState>) -> serde_json::Value {
    #[cfg(unix)]
    {
        let enabled = state.mcp_access.enabled();
        let status = if enabled {
            state.mcp_status.lock().unwrap().clone()
        } else {
            mcp::Status::Disabled
        };
        let executable = std::env::current_exe()
            .ok()
            .and_then(|path| path.into_os_string().into_string().ok());
        let (client_config, codex_config) = executable
            .map(|path| mcp::client_configs(&path, std::env::var("HITR_DATA_DIR").ok().as_deref()))
            .unzip();
        let collection_root = get_root(state.clone());
        let grants = state.mcp_access.allowed_envs();
        serde_json::json!({
            "status": status,
            "enabled": enabled,
            "full_response": state.mcp_access.full_response(),
            "allow_json_body": state.mcp_access.allows_json_body(&collection_root),
            "collection_root": collection_root,
            "allowed_envs": grants.as_ref().ok().cloned().unwrap_or_default(),
            "allowed_envs_error": grants.err(),
            "plugins": state.mcp_access.plugins.status(),
            "codex_config": codex_config,
            "client_config": client_config
        })
    }
    #[cfg(not(unix))]
    {
        let _ = state;
        serde_json::json!({"status": {"state": "unsupported"}, "enabled": false})
    }
}

#[tauri::command]
fn set_mcp_full_response(state: State<'_, AppState>, enabled: bool) -> Result<(), String> {
    #[cfg(unix)]
    {
        state
            .mcp_access
            .set_full_response(enabled)
            .map_err(|e| format!("Could not save the MCP response setting: {e}"))
    }
    #[cfg(not(unix))]
    {
        let _ = (state, enabled);
        Err("MCP is unavailable on this platform.".into())
    }
}

#[tauri::command]
fn set_mcp_allow_json_body(
    state: State<'_, AppState>,
    root: String,
    enabled: bool,
) -> Result<(), String> {
    #[cfg(unix)]
    {
        let active_root = state.root.lock().unwrap();
        if root.is_empty() || active_root.to_string_lossy() != root {
            return Err("Collection changed. Try again in Agent Access.".into());
        }
        state.mcp_access.set_allow_json_body(&root, enabled)
    }
    #[cfg(not(unix))]
    {
        let _ = (state, root, enabled);
        Err("MCP is unavailable on this platform.".into())
    }
}

#[tauri::command]
fn set_mcp_env_access(
    state: State<'_, AppState>,
    path: String,
    mode: Option<McpMode>,
    minutes: Option<u64>,
) -> Result<(), String> {
    #[cfg(unix)]
    {
        if mode.is_some() {
            require_password(&state)?;
            let active = state.collection.lock().unwrap();
            if !active
                .as_ref()
                .is_some_and(|collection| collection.envs.iter().any(|env| env.path == path))
            {
                return Err("Environment unavailable. Reload the collection.".into());
            }
        }
        state.mcp_access.set_env_access(path, mode, minutes)
    }
    #[cfg(not(unix))]
    {
        let _ = (state, path, mode, minutes);
        Err("MCP is unavailable on this platform.".into())
    }
}

fn plugin_window(window: &tauri::WebviewWindow) -> Result<(), String> {
    if window.label() == "main" {
        Ok(())
    } else {
        Err("Open Plugins in the API workspace.".into())
    }
}

#[tauri::command]
async fn connect_plugin(
    window: tauri::WebviewWindow,
    state: State<'_, AppState>,
    provider: Provider,
    method: SignIn,
    account: Option<String>,
    token: Option<String>,
    options: Option<plugin_types::BrowserOptions>,
) -> Result<(), String> {
    let token = token.map(SecretString::from);
    plugin_window(&window)?;
    #[cfg(unix)]
    {
        state
            .mcp_access
            .plugins
            .connect(
                window.app_handle(),
                provider,
                method,
                account,
                token,
                options,
            )
            .await
            .map_err(str::to_owned)
    }
    #[cfg(not(unix))]
    {
        let _ = (state, provider, method, account, token, options);
        Err("MCP is unavailable on this platform.".into())
    }
}

#[tauri::command]
async fn refresh_plugin(
    window: tauri::WebviewWindow,
    state: State<'_, AppState>,
    provider: Provider,
    revision: u32,
) -> Result<(), String> {
    plugin_window(&window)?;
    #[cfg(unix)]
    {
        state
            .mcp_access
            .plugins
            .refresh(provider, revision)
            .await
            .map_err(str::to_owned)
    }
    #[cfg(not(unix))]
    {
        let _ = (state, provider, revision);
        Err("MCP is unavailable on this platform.".into())
    }
}

#[tauri::command]
fn plugin_tools(
    window: tauri::WebviewWindow,
    state: State<AppState>,
    provider: Provider,
) -> Result<Vec<PluginTool>, String> {
    plugin_window(&window)?;
    #[cfg(unix)]
    {
        Ok(state.mcp_access.plugins.tools(provider))
    }
    #[cfg(not(unix))]
    {
        let _ = (state, provider);
        Ok(vec![])
    }
}

#[tauri::command]
fn github_device_code(
    window: tauri::WebviewWindow,
    state: State<AppState>,
) -> Result<Option<String>, String> {
    plugin_window(&window)?;
    #[cfg(unix)]
    {
        Ok(state.mcp_access.plugins.device_code())
    }
    #[cfg(not(unix))]
    {
        let _ = state;
        Ok(None)
    }
}

#[tauri::command]
async fn github_accounts(window: tauri::WebviewWindow) -> Result<Vec<String>, String> {
    plugin_window(&window)?;
    #[cfg(unix)]
    {
        mcp::plugins::github::accounts()
            .await
            .map_err(str::to_owned)
    }
    #[cfg(not(unix))]
    {
        Ok(vec![])
    }
}

#[tauri::command]
async fn set_plugin_tool(
    window: tauri::WebviewWindow,
    state: State<'_, AppState>,
    provider: Provider,
    name: String,
    enabled: bool,
    revision: u32,
    confirmed: bool,
) -> Result<(), String> {
    plugin_window(&window)?;
    #[cfg(unix)]
    {
        state
            .mcp_access
            .plugins
            .set_tool(provider, name, enabled, revision, confirmed)
            .map_err(str::to_owned)
    }
    #[cfg(not(unix))]
    {
        let _ = (state, provider, name, enabled, revision, confirmed);
        Err("MCP is unavailable on this platform.".into())
    }
}

#[tauri::command]
async fn set_plugin_group(
    window: tauri::WebviewWindow,
    state: State<'_, AppState>,
    provider: Provider,
    change: GroupChange,
) -> Result<(), String> {
    plugin_window(&window)?;
    #[cfg(unix)]
    {
        state
            .mcp_access
            .plugins
            .set_group(provider, change)
            .map_err(str::to_owned)
    }
    #[cfg(not(unix))]
    {
        let _ = (state, provider, change);
        Err("MCP is unavailable on this platform.".into())
    }
}

#[tauri::command]
async fn disconnect_plugin(
    window: tauri::WebviewWindow,
    state: State<'_, AppState>,
    provider: Provider,
    remove: bool,
    cancel: Option<bool>,
) -> Result<(), String> {
    plugin_window(&window)?;
    #[cfg(unix)]
    {
        if cancel == Some(true) {
            state.mcp_access.plugins.cancel(provider);
            return Ok(());
        }
        if remove {
            return state
                .mcp_access
                .plugins
                .remove(provider)
                .map_err(str::to_owned);
        }
        state
            .mcp_access
            .plugins
            .disconnect(provider)
            .map_err(str::to_owned)?;
    }
    #[cfg(not(unix))]
    let _ = (state, provider, remove, cancel);
    Ok(())
}

#[tauri::command]
fn set_mcp_enabled(
    app: AppHandle,
    state: State<'_, AppState>,
    enabled: bool,
) -> Result<(), String> {
    #[cfg(unix)]
    {
        state
            .mcp_access
            .set_enabled(enabled)
            .map_err(|error| format!("Could not save the MCP setting: {error}"))?;
        if enabled {
            mcp::start(app);
        }
        Ok(())
    }
    #[cfg(not(unix))]
    {
        let _ = (app, state, enabled);
        Err("MCP is unavailable on this platform.".into())
    }
}

#[tauri::command]
async fn vault_unlock(
    app: AppHandle,
    state: State<'_, AppState>,
    password: String,
) -> Result<(), String> {
    let epoch = *state.vault.transition.lock().unwrap();
    let secret = SecretString::from(password);
    let password_for_worker = secret.clone();
    let data = tokio::task::spawn_blocking(move || {
        if vault::vault_exists() {
            vault::read_encrypted(&password_for_worker).map(Some)
        } else {
            Ok(None)
        }
    })
    .await
    .map_err(|_| "Vault unlock task failed.".to_string())??;
    let transition = state.vault.transition.lock().unwrap();
    if *transition != epoch {
        return Err("Vault locked during unlock.".into());
    }
    let mut cache = state.vault.cache.lock().unwrap();
    if state.vault.password.lock().unwrap().is_some() {
        return Ok(());
    }
    *state.vault.password.lock().unwrap() = Some(secret);
    *cache = data;
    state
        .vault
        .last_used
        .store(http::now_ms(), std::sync::atomic::Ordering::Relaxed);
    drop(cache);
    #[cfg(unix)]
    for provider in state.mcp_access.plugins.unlocked(state.vault.clone()) {
        let access = state.mcp_access.clone();
        tauri::async_runtime::spawn(async move {
            let _ = access.plugins.restore(provider).await;
        });
    }
    let _ = app.emit("vault-unlocked", ());
    Ok(())
}

#[tauri::command]
fn vault_lock(app: AppHandle, state: State<AppState>) {
    let mut transition = state.vault.transition.lock().unwrap();
    *transition = transition.wrapping_add(1);
    let mut cache = state.vault.cache.lock().unwrap();
    *state.vault.password.lock().unwrap() = None;
    *cache = None;
    drop(cache);
    #[cfg(unix)]
    state.mcp_access.lock_session();
    let _ = app.emit("vault-locked", ());
}

#[tauri::command]
fn get_secret(state: State<AppState>, env: String, name: String) -> Result<Option<String>, String> {
    ensure_cache(&state)?;
    let cache = state.vault.cache.lock().unwrap();
    Ok(cache.as_ref().and_then(|d| vault::get_from(d, &env, &name)))
}

#[tauri::command]
fn set_secret(
    state: State<AppState>,
    env: String,
    name: String,
    value: String,
) -> Result<(), String> {
    ensure_cache(&state)?;
    let pw = require_password(&state)?;
    let mut cache = state.vault.cache.lock().unwrap();
    let data = cache.as_mut().unwrap();
    vault::set_in(data, &env, &name, &value);
    vault::write_encrypted(&pw, data)?;
    Ok(())
}

#[tauri::command]
fn delete_secret(state: State<AppState>, env: String, name: String) -> Result<(), String> {
    ensure_cache(&state)?;
    let pw = require_password(&state)?;
    let mut cache = state.vault.cache.lock().unwrap();
    let data = cache.as_mut().unwrap();
    vault::delete_in(data, &env, &name);
    vault::write_encrypted(&pw, data)?;
    Ok(())
}

#[tauri::command]
fn save_env(state: State<AppState>, env: Env) -> Result<(), String> {
    if env.variables.iter().any(|var| var.secret) {
        require_password(&state)
            .map_err(|_| "Unlock credentials before saving secret variables.".to_string())?;
    }
    loader::validate_name(&env.name)?;
    loader::write_env(&env)
}

#[tauri::command]
fn rename_env(state: State<AppState>, old_name: String, new_name: String) -> Result<Env, String> {
    if new_name.trim().is_empty() {
        return Err("new name is empty".into());
    }
    if new_name.contains('/') || new_name.contains('\\') {
        return Err("name cannot contain slashes".into());
    }
    loader::validate_name(&new_name)?;
    let root = state.root.lock().unwrap().clone();
    let dir = root.join("environments");
    let old_path = dir.join(format!("{}.yml", old_name));
    let new_path = dir.join(format!("{}.yml", new_name));
    if !old_path.exists() {
        return Err(format!("not found: {}", old_path.display()));
    }
    // same underlying file (case-insensitive fs) → still allow rename
    let same_file = std::fs::canonicalize(&old_path)
        .ok()
        .zip(std::fs::canonicalize(&new_path).ok())
        .map(|(a, b)| a == b)
        .unwrap_or(false);
    if new_path.exists() && !same_file {
        return Err(format!("already exists: {}", new_path.display()));
    }

    let raw = std::fs::read_to_string(&old_path).map_err(|e| e.to_string())?;
    let mut env: Env = serde_yaml::from_str(&raw).map_err(|e| e.to_string())?;
    if env.variables.iter().any(|variable| variable.secret) {
        require_password(&state)
            .map_err(|_| "Unlock credentials before renaming this environment.".to_string())?;
    }
    env.name = new_name.clone();
    env.path = new_path.to_string_lossy().to_string();

    if state.vault.password.lock().unwrap().is_some() {
        ensure_cache(&state)?;
        let pw = require_password(&state)?;
        let mut cache = state.vault.cache.lock().unwrap();
        let data = cache.as_mut().unwrap();
        vault::rename_env_in(data, &old_name, &new_name);
        vault::write_encrypted(&pw, data)?;
    }

    if !same_file {
        loader::atomic_write(&new_path, raw.as_bytes())?;
    }
    env.revision = loader::revision(&raw);
    loader::write_env(&env)?;
    if !same_file {
        std::fs::remove_file(&old_path).map_err(|e| e.to_string())?;
    }
    Ok(env)
}

#[tauri::command]
fn create_env(
    state: State<AppState>,
    name: String,
    template_from: Option<String>,
) -> Result<Env, String> {
    loader::validate_name(&name)?;
    let root = state.root.lock().unwrap().clone();
    let dir = root.join("environments");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join(format!("{}.yml", name));
    if path.exists() {
        return Err(format!("already exists: {}", path.display()));
    }
    let mut new_env = Env {
        name: name.clone(),
        variables: vec![],
        path: path.to_string_lossy().to_string(),
        revision: String::new(),
    };
    if let Some(tpl) = template_from {
        let coll = state.collection.lock().unwrap();
        if let Some(c) = coll.as_ref() {
            if let Some(t) = c.envs.iter().find(|e| e.name == tpl) {
                new_env.variables = t
                    .variables
                    .iter()
                    .map(|v| EnvVar {
                        name: v.name.clone(),
                        value: String::new(),
                        secret: v.secret,
                    })
                    .collect();
            }
        }
    }
    loader::write_env(&new_env)?;
    Ok(new_env)
}

#[tauri::command]
fn delete_env(state: State<AppState>, env: Env) -> Result<(), String> {
    recovery::remove(&state.root.lock().unwrap(), std::path::Path::new(&env.path))
}

fn protect_request_credentials(state: &AppState, req: &mut Request) -> Result<(), String> {
    if reqwest::Url::parse(&req.http.url)
        .is_ok_and(|url| !url.username().is_empty() || url.password().is_some())
    {
        return Err(
            "Move credentials out of the URL and into Authentication before saving.".into(),
        );
    }
    if credentials::has_literal_credentials(req) {
        ensure_cache(state).map_err(|_| "Unlock credentials before saving this authenticated request. Your draft is still here.".to_string())?;
        let password = require_password(state)?;
        let mut cache = state.vault.cache.lock().unwrap();
        let data = cache.as_mut().ok_or("Unlock credentials before saving.")?;
        credentials::protect(req, data);
        vault::write_encrypted(&password, data)?;
    }
    Ok(())
}

#[tauri::command]
fn save_request(state: State<AppState>, mut req: Request) -> Result<Request, String> {
    let root = state.root.lock().unwrap().clone();
    if req.path.is_empty() {
        let name = if req.info.name.trim().is_empty() {
            "Untitled request".to_string()
        } else {
            req.info.name.clone()
        };
        loader::validate_name(&name)?;
        std::fs::create_dir_all(&root).map_err(|e| e.to_string())?;
        let mut index = 1;
        let path = loop {
            let file = if index == 1 {
                format!("{name}.yml")
            } else {
                format!("{name} {index}.yml")
            };
            let candidate = root.join(file);
            if !candidate.exists() {
                break candidate;
            }
            index += 1;
        };
        req.path = path.to_string_lossy().to_string();
        req.rel_path = path
            .strip_prefix(&root)
            .map_err(|e| e.to_string())?
            .to_string_lossy()
            .to_string();
        req.id = req.rel_path.clone();
        req.info.name = name;
        req.info.r#type = "http".into();
    } else {
        let parent = std::path::Path::new(&req.path)
            .parent()
            .ok_or("Invalid request path")?
            .canonicalize()
            .map_err(|e| e.to_string())?;
        if !parent.starts_with(root.canonicalize().map_err(|e| e.to_string())?) {
            return Err("Request is outside the active collection.".into());
        }
    }
    if !req.revision.is_empty()
        && std::fs::read_to_string(&req.path)
            .map(|raw| loader::revision(&raw) != req.revision)
            .unwrap_or(true)
    {
        return Err("This file changed outside Hitr. Keep your draft as a new request or reload before saving.".into());
    }
    protect_request_credentials(&state, &mut req)?;
    loader::write_request(&req)?;
    req.revision =
        loader::revision(&std::fs::read_to_string(&req.path).map_err(|e| e.to_string())?);
    let mut cache = state.collection.lock().unwrap();
    if let Some(collection) = cache.as_mut() {
        if let Some(existing) = collection
            .requests
            .iter_mut()
            .find(|item| item.id == req.id)
        {
            *existing = req.clone();
        } else {
            collection.requests.push(req.clone());
        }
    }
    Ok(req)
}

#[tauri::command]
fn create_request(
    state: State<AppState>,
    folder: String,
    name: String,
    method: String,
    url: String,
) -> Result<String, String> {
    let root = state.root.lock().unwrap().clone();
    let path = loader::create_request_file(&root, &folder, &name, &method, &url)?;
    Ok(path.to_string_lossy().to_string())
}

#[tauri::command]
fn rename_request(
    state: State<AppState>,
    request_id: String,
    new_name: String,
) -> Result<String, String> {
    if new_name.trim().is_empty() {
        return Err("Enter a request name.".into());
    }
    let mut req = state
        .collection
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|collection| {
            collection
                .requests
                .iter()
                .find(|req| req.id == request_id)
                .cloned()
        })
        .ok_or("Request not found. Reload the collection.")?;
    req.info.name = new_name;
    let req = save_request(state, req)?;
    Ok(req.path)
}

#[tauri::command]
fn delete_request(state: State<AppState>, req: Request) -> Result<(), String> {
    recovery::remove(&state.root.lock().unwrap(), std::path::Path::new(&req.path))
}

#[tauri::command]
fn parse_curl(input: String) -> Result<Request, String> {
    curl::parse_curl(&input)
}

#[tauri::command]
fn duplicate_request(state: State<AppState>, request_id: String) -> Result<String, String> {
    let coll = state.collection.lock().unwrap();
    let c = coll
        .as_ref()
        .ok_or_else(|| "collection not loaded".to_string())?;
    let src = c
        .requests
        .iter()
        .find(|r| r.id == request_id)
        .ok_or_else(|| format!("not found: {}", request_id))?
        .clone();
    drop(coll);

    let src_path = std::path::PathBuf::from(&src.path);
    let dir = src_path
        .parent()
        .ok_or_else(|| "no parent dir".to_string())?;
    let stem = src_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("copy");
    let mut n = 1;
    let new_path = loop {
        let candidate = dir.join(format!(
            "{}-copy{}.yml",
            stem,
            if n == 1 { String::new() } else { n.to_string() }
        ));
        if !candidate.exists() {
            break candidate;
        }
        n += 1;
        if n > 100 {
            return Err("too many copies".into());
        }
    };
    let mut new_req = src.clone();
    new_req.info.name = format!("{} (copy)", src.info.name);
    new_req.path = new_path.to_string_lossy().to_string();
    new_req.rel_path = String::new();
    new_req.id = String::new();
    new_req.revision.clear();
    loader::write_request(&new_req)?;
    Ok(new_path.to_string_lossy().to_string())
}

#[tauri::command]
fn to_curl(
    state: State<AppState>,
    req: Request,
    env_name: Option<String>,
    include_credentials: bool,
) -> Result<String, String> {
    let env = selected_environment(&state, env_name.as_deref())?;
    let data = unlocked_data(&state)?;
    let prepared = http::prepare(
        &reqwest::Client::new(),
        &req,
        env.as_ref(),
        data.as_ref(),
        http::RequestMode::Desktop,
    )?;
    let mut values = credentials::values(&prepared, data.as_ref());
    if let Some(auth) = &req.http.auth_config {
        if !auth.token.is_empty() && !auth.token.contains("{{") {
            values.push(auth.token.clone());
        }
    }
    Ok(http::as_curl(&prepared, include_credentials, &values))
}

#[tauri::command]
async fn preview_openapi(spec_path: String) -> Result<openapi::ImportPreview, String> {
    tokio::task::spawn_blocking(move || openapi::preview(std::path::Path::new(&spec_path)))
        .await
        .map_err(|error| error.to_string())?
}

#[tauri::command]
fn import_openapi(
    state: State<AppState>,
    spec_path: String,
    folder_prefix: String,
    create_env: bool,
    env_name: String,
    fill_empty_bodies: bool,
) -> Result<openapi::ImportStats, String> {
    let root = state.root.lock().unwrap().clone();
    openapi::import_with_credentials(
        &root,
        std::path::Path::new(&spec_path),
        &folder_prefix,
        create_env,
        &env_name,
        fill_empty_bodies,
        |req| protect_request_credentials(&state, req),
    )
    .map_err(|message| {
        format!("Import stopped: {message} Requests already added are kept; retrying skips them.")
    })
}

#[tauri::command]
fn import_curl(
    state: State<AppState>,
    input: String,
    folder: String,
    name: String,
) -> Result<String, String> {
    loader::validate_name(&name)?;
    let mut req = curl::parse_curl(&input)?;
    req.info.name = name.clone();
    let root = state.root.lock().unwrap().clone();
    let dir = loader::safe_folder(&root, &folder)?;
    let path = dir.join(format!("{name}.yml"));
    if path.exists() {
        return Err("A request with that name already exists. Choose another name.".into());
    }
    req.path = path.to_string_lossy().to_string();
    req.id = path
        .strip_prefix(&root)
        .map_err(|e| e.to_string())?
        .to_string_lossy()
        .to_string();
    req.rel_path = req.id.clone();
    save_request(state, req).map(|req| req.path)
}

fn selected_environment(state: &AppState, name: Option<&str>) -> Result<Option<Env>, String> {
    let Some(name) = name else { return Ok(None) };
    state
        .collection
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|collection| collection.envs.iter().find(|env| env.name == name).cloned())
        .map(Some)
        .ok_or_else(|| {
            "This environment is no longer available. Choose another environment.".into()
        })
}
fn unlocked_data(state: &AppState) -> Result<Option<vault::VaultData>, String> {
    if state.vault.password.lock().unwrap().is_none() {
        return Ok(None);
    }
    ensure_cache(state)?;
    Ok(state.vault.cache.lock().unwrap().clone())
}

#[tauri::command]
async fn fire_request(
    state: State<'_, AppState>,
    req: Request,
    env_name: Option<String>,
    execution_id: String,
) -> Result<http::FiredResponse, String> {
    let root = state.root.lock().unwrap().clone();
    let env = selected_environment(&state, env_name.as_deref())?;
    let data = unlocked_data(&state)?;
    let prepared = http::prepare(
        &reqwest::Client::new(),
        &req,
        env.as_ref(),
        data.as_ref(),
        http::RequestMode::Desktop,
    )?;
    let mut values = credentials::values(&prepared, data.as_ref());
    if let Some(auth) = &req.http.auth_config {
        if !auth.token.is_empty() && !auth.token.contains("{{") {
            values.push(auth.token.clone());
        }
    }
    let (cancel, cancelled) = tokio::sync::oneshot::channel();
    state
        .executions
        .lock()
        .unwrap()
        .insert(execution_id.clone(), cancel);
    let result = tokio::select! {
        result = http::fire(&req, env.as_ref(), data.as_ref()) => result,
        _ = cancelled => Err("Request cancelled. Your previous response is still available.".into()),
    };
    state.executions.lock().unwrap().remove(&execution_id);
    let mut response = result?;
    response.request_url = reqwest::Url::parse(&response.request_url)
        .map(|url| credentials::redacted_url(&url, &values))
        .unwrap_or_else(|_| credentials::redact(&response.request_url, &values));
    response.final_url = reqwest::Url::parse(&response.final_url)
        .map(|url| credentials::redacted_url(&url, &values))
        .unwrap_or_else(|_| credentials::redact(&response.final_url, &values));
    let record_history = match workspace::read() {
        Ok(prefs) => prefs.history_enabled,
        Err(error) => {
            response.warning = Some(format!(
                "Response received, but history preferences could not be read: {error}"
            ));
            false
        }
    };
    if !req.id.is_empty() && record_history {
        let mut stored = response.clone();
        stored.body = credentials::redact(&stored.body, &values);
        stored.headers = stored
            .headers
            .into_iter()
            .map(|(name, value)| {
                let value = if credentials::sensitive_name(&name) {
                    "[REDACTED]".into()
                } else {
                    credentials::redact(&value, &values)
                };
                (name, value)
            })
            .collect();
        if let Err(error) = history::append(&root, &req.id, &stored) {
            response.warning = Some(format!(
                "Response received, but history could not be saved: {error}"
            ));
        }
    }
    Ok(response)
}

#[tauri::command]
fn cancel_request(state: State<AppState>, execution_id: String) {
    if let Some(cancel) = state.executions.lock().unwrap().remove(&execution_id) {
        let _ = cancel.send(());
    }
}

#[tauri::command]
fn load_history(
    state: State<AppState>,
    request_id: String,
) -> Result<Vec<http::FiredResponse>, String> {
    let root = state.root.lock().unwrap().clone();
    history::load(&root, &request_id)
}

#[tauri::command]
fn clear_history(state: State<AppState>, request_id: String) -> Result<(), String> {
    let root = state.root.lock().unwrap().clone();
    history::clear(&root, &request_id)
}

#[tauri::command]
fn collection_preferences() -> Result<workspace::Preferences, String> {
    workspace::read()
}

#[tauri::command]
fn save_collection_session(
    state: State<AppState>,
    mut session: workspace::Session,
) -> Result<(), String> {
    let root = state.root.lock().unwrap().to_string_lossy().to_string();
    if session
        .draft
        .as_ref()
        .is_some_and(credentials::has_literal_credentials)
    {
        session.draft = None;
    }
    workspace::update(|prefs| {
        prefs.sessions.insert(root, session);
    })
}

#[tauri::command]
fn set_history_enabled(enabled: bool) -> Result<(), String> {
    workspace::update(|prefs| prefs.history_enabled = enabled)
}

#[tauri::command]
fn set_request_layout(side_by_side: bool) -> Result<(), String> {
    workspace::update(|prefs| prefs.side_by_side = side_by_side)
}

#[tauri::command]
fn restore_deleted_file(state: State<AppState>) -> Result<String, String> {
    recovery::restore(&state.root.lock().unwrap())
}

#[tauri::command]
fn reveal_collection(app: AppHandle, state: State<AppState>) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    app.opener()
        .open_path(
            state.root.lock().unwrap().to_string_lossy().to_string(),
            None::<&str>,
        )
        .map_err(|e| e.to_string())
}

fn note_link_url(value: &str) -> Result<url::Url, String> {
    let value = value.trim();
    let parsed = url::Url::parse(value).map_err(|_| "Enter a complete HTTP or HTTPS URL.")?;
    if !matches!(parsed.scheme(), "http" | "https")
        || parsed.host_str().is_none()
        || !value
            .to_ascii_lowercase()
            .starts_with(&format!("{}://", parsed.scheme()))
        || value.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err("Enter a complete HTTP or HTTPS URL.".into());
    }
    Ok(parsed)
}

#[tauri::command]
fn open_note_link(app: AppHandle, url: String) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    let url = note_link_url(&url)?;
    app.opener()
        .open_url(url.as_str(), None::<&str>)
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn export_backup(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Option<String>, String> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.dialog()
        .file()
        .set_file_name("Hitr backup.zip")
        .add_filter("ZIP archive", &["zip"])
        .save_file(move |path| {
            let _ = tx.send(path);
        });
    let Some(path) = rx.await.map_err(|e| e.to_string())? else {
        return Ok(None);
    };
    let path = path.into_path().map_err(|e| e.to_string())?;
    let root = state.root.lock().unwrap().clone();
    let notes = notes_store::path()?;
    let destination = path.clone();
    tokio::task::spawn_blocking(move || workspace::backup(&root, &destination, Some(&notes)))
        .await
        .map_err(|e| e.to_string())??;
    Ok(Some(path.to_string_lossy().to_string()))
}

#[tauri::command]
fn touch_vault(state: State<AppState>) {
    if state.vault.password.lock().unwrap().is_some() {
        state
            .vault
            .last_used
            .store(http::now_ms(), std::sync::atomic::Ordering::Relaxed);
    }
}

#[tauri::command]
async fn pick_folder(app: AppHandle) -> Result<Option<String>, String> {
    // Plugin's blocking builder deadlocks on the main thread; use the async
    // variant with a oneshot channel.
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.dialog().file().pick_folder(move |path| {
        let _ = tx.send(path);
    });
    match rx.await {
        Ok(Some(p)) => Ok(Some(p.to_string())),
        Ok(None) => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

#[tauri::command]
async fn pick_openapi_file(app: AppHandle) -> Result<Option<String>, String> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.dialog()
        .file()
        .set_title("Choose an OpenAPI file")
        .add_filter("OpenAPI files", &["yaml", "yml", "json"])
        .pick_file(move |path| {
            let _ = tx.send(path);
        });
    rx.await
        .map(|path| path.map(|file| file.to_string()))
        .map_err(|error| error.to_string())
}

#[path = "../../shared/preferences.rs"]
mod preferences;
use preferences::NotesPreferences;

impl NotesPreferences {
    fn native_theme(&self) -> Option<tauri::Theme> {
        if self.follow_system {
            None
        } else if self.dark {
            Some(tauri::Theme::Dark)
        } else {
            Some(tauri::Theme::Light)
        }
    }
}

#[tauri::command]
fn load_notes_preferences() -> Result<NotesPreferences, String> {
    let path = paths::notes_dir()?.join("notes-preferences.json");
    match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| e.to_string()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(NotesPreferences::default()),
        Err(e) => Err(e.to_string()),
    }
}

#[tauri::command]
fn save_notes_preferences(
    window: tauri::WebviewWindow,
    preferences: NotesPreferences,
) -> Result<(), String> {
    use std::io::Write;
    if !matches!(window.label(), "notes" | "main") {
        return Err("Invalid window".into());
    }
    if !(13..=19).contains(&preferences.text_size) {
        return Err("Text size must be between 13 and 19".into());
    }
    let path = paths::notes_dir()?.join("notes-preferences.json");
    let dir = path.parent().ok_or("Invalid preferences path")?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let mut file = tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
    file.write_all(&serde_json::to_vec(&preferences).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    if let Some(notes) = window.app_handle().get_webview_window("notes") {
        set_notes_always_on_top(&notes, preferences.always_on_top)?;
    }
    file.persist(path).map_err(|e| e.to_string())?;
    window.app_handle().set_theme(preferences.native_theme());
    window
        .app_handle()
        .emit("notes-preferences-changed", &preferences)
        .map_err(|e| e.to_string())?;
    Ok(())
}

fn read_note(path: &std::path::Path) -> Result<String, String> {
    match std::fs::read_to_string(path.with_extension("html")) {
        Ok(html) => return Ok(html),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("Could not load note: {e}")),
    }
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(text
            .lines()
            .map(|line| {
                format!(
                    "<div>{}</div>",
                    line.replace('&', "&amp;")
                        .replace('<', "&lt;")
                        .replace('>', "&gt;")
                )
            })
            .collect()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(format!("Could not load note: {e}")),
    }
}

#[cfg(test)]
fn write_note(path: &std::path::Path, text: &str) -> Result<(), String> {
    use std::io::Write;
    let path = path.with_extension("html");
    let dir = path.parent().ok_or("Invalid note path")?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let mut file = tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
    file.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
    file.persist(path).map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
fn notes_drag_origin(window: tauri::WebviewWindow) -> Result<(i32, i32, f64), String> {
    if window.label() != "notes" {
        return Err("Invalid window".into());
    }
    let position = window.outer_position().map_err(|e| e.to_string())?;
    let scale = window.scale_factor().map_err(|e| e.to_string())?;
    Ok((position.x, position.y, scale))
}

#[tauri::command]
fn move_notes(window: tauri::WebviewWindow, x: i32, y: i32) -> Result<(), String> {
    if window.label() != "notes" {
        return Err("Invalid window".into());
    }
    notes_window::move_icon(&window, x, y)
}

fn workspace_window(app: &AppHandle, label: &str) -> Result<tauri::WebviewWindow, String> {
    match app.get_webview_window(label) {
        Some(window) => Ok(window),
        None => {
            let config = app
                .config()
                .app
                .windows
                .iter()
                .find(|window| window.label == label)
                .ok_or("Window configuration not found")?;
            let window = tauri::WebviewWindowBuilder::from_config(app, config)
                .map_err(|e| e.to_string())?
                .visible(false)
                .focused(false)
                .build()
                .map_err(|e| e.to_string())?;
            #[cfg(target_os = "macos")]
            if label == "main" {
                material::install(&window);
            }
            if label == "notes" {
                notes_window::reset(app);
            }
            Ok(window)
        }
    }
}

fn set_notes_always_on_top(notes: &tauri::WebviewWindow, enabled: bool) -> Result<(), String> {
    // Tao schedules its own level change asynchronously on macOS. Using both
    // setters can overwrite the panel's status level with the floating level.
    #[cfg(not(target_os = "macos"))]
    notes
        .set_always_on_top(enabled)
        .map_err(|e| e.to_string())?;
    #[cfg(target_os = "macos")]
    {
        let window = notes.clone();
        notes
            .run_on_main_thread(move || {
                use objc2_app_kit::{NSNormalWindowLevel, NSStatusWindowLevel, NSWindow};
                if let Ok(handle) = window.ns_window() {
                    // The panel stays a utility window; this preference controls its level.
                    let native = unsafe { &*(handle as *const NSWindow) };
                    native.setLevel(if enabled {
                        NSStatusWindowLevel
                    } else {
                        NSNormalWindowLevel
                    });
                }
            })
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn configure_notes_window(notes: &tauri::WebviewWindow) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    notes_panel::configure(notes)?;
    let preferences = load_notes_preferences().unwrap_or_default();
    set_notes_always_on_top(notes, preferences.always_on_top)
}

#[tauri::command]
async fn open_api_workspace(app: AppHandle) -> Result<(), String> {
    let window = workspace_window(&app, "main")?;
    window.show().map_err(|e| e.to_string())?;
    window.unminimize().map_err(|e| e.to_string())?;
    window.set_focus().map_err(|e| e.to_string())?;
    if let Some(notes) = app.get_webview_window("notes") {
        notes.hide().map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
fn close_workspace(window: tauri::WebviewWindow) -> Result<(), String> {
    if window.label() != "main" {
        return Err("Only the main window can be closed from the workspace".into());
    }
    window.destroy().map_err(|error| error.to_string())
}

#[tauri::command]
fn resize_notes(window: tauri::WebviewWindow, expanded: bool) -> Result<(), String> {
    if window.label() != "notes" {
        return Err("Only the notes window can be resized".into());
    }
    notes_window::resize(&window, expanded)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let root = read_root_from_config().unwrap_or_else(paths::default_root);

    tauri::Builder::default()
        .manage(notes_window::NotesPlacement::default())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .on_window_event(|window, event| {
            if window.label() != "main" || !matches!(event, tauri::WindowEvent::Destroyed) {
                return;
            }
            if let Some(notes) = window.app_handle().get_webview_window("notes") {
                // Reload the notebook before the floating editor can reuse its cached copy.
                let _ = notes.emit_to("notes", "floating-notes-shown", ());
                let _ = notes.show();
            }
        })
        .setup(move |app| {
            #[cfg(target_os = "macos")]
            app.handle().plugin(tauri_nspanel::init())?;
            app.handle()
                .set_theme(load_notes_preferences().unwrap_or_default().native_theme());
            #[cfg(target_os = "macos")]
            if let Some(main) = app.get_webview_window("main") {
                material::install(&main);
            }
            if let Some(notes) = app.get_webview_window("notes") {
                configure_notes_window(&notes)?;
                notes.show()?;
            }
            #[cfg(target_os = "macos")]
            {
                app.handle()
                    .plugin(tauri_plugin_updater::Builder::new().build())?;
                let menu = tauri::menu::Menu::default(app.handle())?;
                let items = menu.items()?;
                let app_menu = items
                    .first()
                    .and_then(|item| item.as_submenu())
                    .ok_or("macOS application menu not found")?;
                let check = tauri::menu::MenuItem::with_id(
                    app,
                    "check-for-updates",
                    "Check for Updates…",
                    true,
                    None::<&str>,
                )?;
                app_menu.insert(&check, 1)?;
                app.set_menu(menu)?;
                app.on_menu_event(|app, event| {
                    if event.id().as_ref() == "check-for-updates" {
                        updates::check_from_menu(app.clone());
                    }
                });
            }
            app.manage(updates::Installer::default());
            #[cfg(target_os = "macos")]
            updates::start_automatic_checks(app.handle().clone());
            app.manage(AppState {
                root: Mutex::new(root.clone()),
                collection: Arc::new(Mutex::new(None)),
                vault: Arc::new(VaultState::default()),
                executions: Mutex::new(std::collections::HashMap::new()),
                #[cfg(unix)]
                mcp_status: Mutex::new(mcp::Status::Disabled),
                #[cfg(unix)]
                mcp_access: Arc::new(mcp::Access::load()),
            });
            #[cfg(unix)]
            {
                let mut changes = app.state::<AppState>().mcp_access.activity.subscribe();
                let handle = app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    while changes.changed().await.is_ok() {
                        let _ = handle.emit("mcp-activity-changed", ());
                    }
                });
            }
            #[cfg(unix)]
            if app.state::<AppState>().mcp_access.enabled() {
                mcp::start(app.handle().clone());
            }
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                loop {
                    tokio::time::sleep(std::time::Duration::from_secs(30)).await;
                    let state = handle.state::<AppState>();
                    let last = state
                        .vault
                        .last_used
                        .load(std::sync::atomic::Ordering::Relaxed);
                    if http::now_ms().saturating_sub(last) > 15 * 60 * 1000 {
                        let mut transition = state.vault.transition.lock().unwrap();
                        if http::now_ms().saturating_sub(
                            state
                                .vault
                                .last_used
                                .load(std::sync::atomic::Ordering::Relaxed),
                        ) <= 15 * 60 * 1000
                        {
                            continue;
                        }
                        let mut cache = state.vault.cache.lock().unwrap();
                        let mut password = state.vault.password.lock().unwrap();
                        if password.take().is_some() {
                            *transition = transition.wrapping_add(1);
                            *cache = None;
                            drop(password);
                            drop(cache);
                            #[cfg(unix)]
                            state.mcp_access.lock_session();
                            let _ = handle.emit("vault-locked", ());
                        }
                    }
                }
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            load_notes_preferences,
            save_notes_preferences,
            notes_store::load_notes,
            notes_store::finish_onboarding,
            notes_store::save_note,
            notes_store::create_note,
            notes_store::select_note,
            notes_store::delete_note,
            notes_store::restore_deleted_note,
            notes_store::dismiss_deleted_note,
            resize_notes,
            open_api_workspace,
            close_workspace,
            notes_drag_origin,
            move_notes,
            get_root,
            set_root,
            load,
            vault_status,
            mcp_help,
            mcp_activity,
            decide_mcp_request,
            set_mcp_enabled,
            refresh_plugin,
            connect_plugin,
            disconnect_plugin,
            set_plugin_tool,
            set_plugin_group,
            plugin_tools,
            github_device_code,
            github_accounts,
            set_mcp_env_access,
            set_mcp_full_response,
            set_mcp_allow_json_body,
            updates::check_update,
            updates::install_update,
            vault_unlock,
            vault_lock,
            get_secret,
            set_secret,
            delete_secret,
            save_env,
            create_env,
            rename_env,
            delete_env,
            save_request,
            create_request,
            delete_request,
            rename_request,
            parse_curl,
            import_curl,
            preview_openapi,
            import_openapi,
            duplicate_request,
            to_curl,
            fire_request,
            cancel_request,
            collection_preferences,
            save_collection_session,
            set_history_enabled,
            set_request_layout,
            restore_deleted_file,
            export_backup,
            reveal_collection,
            open_note_link,
            touch_vault,
            load_history,
            clear_history,
            pick_folder,
            pick_openapi_file,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

#[cfg(test)]
mod notes_tests {
    use super::{note_link_url, read_note, write_note, NotesPreferences};

    #[test]
    fn legacy_profiles_keep_their_appearance_and_new_profiles_follow_macos() {
        assert_eq!(NotesPreferences::default().native_theme(), None);
        for dark in [true, false] {
            let legacy: NotesPreferences = serde_json::from_value(serde_json::json!({
                "dark": dark, "text_size": 17, "always_on_top": false
            }))
            .unwrap();
            let expected = if dark {
                tauri::Theme::Dark
            } else {
                tauri::Theme::Light
            };
            assert_eq!(legacy.native_theme(), Some(expected));
            assert_eq!(legacy.tint, super::preferences::Tint::Linen);
            let bytes = serde_json::to_vec(&legacy).unwrap();
            let stored: NotesPreferences = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(stored.native_theme(), Some(expected));
            assert_eq!(stored.text_size, 17);
            assert!(!stored.always_on_top);
        }
    }

    #[test]
    fn window_tint_round_trips_without_changing_appearance() {
        use super::preferences::Tint;
        let prefs = NotesPreferences {
            tint: Tint::Sage,
            ..Default::default()
        };
        let mut value = serde_json::to_value(&prefs).unwrap();
        let stored: NotesPreferences = serde_json::from_value(value.clone()).unwrap();
        assert_eq!(stored.tint, Tint::Sage);
        assert!(stored.follow_system);
        value["tint"] = "Future".into();
        let fallback: NotesPreferences = serde_json::from_value(value).unwrap();
        assert_eq!(fallback.tint, Tint::Linen);
    }

    #[test]
    fn note_links_only_open_complete_web_addresses() {
        for input in [
            "https://example.com/docs?q=rust#notes",
            "http://localhost:3000",
            " HTTPS://example.com/ ",
        ] {
            assert!(note_link_url(input).is_ok(), "{input}");
        }
        for input in [
            "javascript:alert(1)",
            "data:text/html,test",
            "file:///tmp/note",
            "mailto:me@example.com",
            "//example.com",
            "/docs",
            "https:example.com",
            "https:/example.com",
            "https://",
            "https://example.com/hello world",
            "https://exam\nple.com",
            "https://example.com/\u{7f}",
        ] {
            assert!(note_link_url(input).is_err(), "{input:?}");
        }
    }

    #[test]
    fn migrates_plain_text_without_interpreting_markup() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("quick-note.txt");
        std::fs::write(&path, "<example> & café\nNext line").unwrap();
        assert_eq!(
            read_note(&path).unwrap(),
            "<div>&lt;example&gt; &amp; café</div><div>Next line</div>"
        );
        let html = "<h2>Plan</h2><ul><li><b>Write</b> this</li></ul>";
        write_note(&path, html).unwrap();
        assert_eq!(read_note(&path).unwrap(), html);
        assert_eq!(
            std::fs::read_to_string(path).unwrap(),
            "<example> & café\nNext line"
        );
    }
}
