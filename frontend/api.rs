//! Tauri IPC wrappers.
//!
//! Every backend command in `backend/src/lib.rs` gets a Rust-typed wrapper
//! here. The wrappers serialize args to JS via `serde-wasm-bindgen`, invoke
//! the command, and deserialize the response.
//!
//! Argument struct fields must match Rust snake_case backend params, but
//! Tauri v2 converts them to camelCase over the wire — hence the
//! `#[serde(rename = "…")]` attrs on multi-word arg fields.

use crate::types::*;
use serde::Serialize;
use serde_wasm_bindgen::{from_value, to_value};
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = ["window", "__TAURI__", "core"], catch)]
    async fn invoke(cmd: &str, args: JsValue) -> Result<JsValue, JsValue>;
}

async fn call<T: for<'de> serde::Deserialize<'de>>(
    cmd: &str,
    args: impl Serialize,
) -> Result<T, String> {
    let a = to_value(&args).map_err(|e| e.to_string())?;
    match invoke(cmd, a).await {
        Ok(v) => from_value(v).map_err(|e| e.to_string()),
        Err(e) => Err(js_err(e)),
    }
}

async fn call_unit(cmd: &str, args: impl Serialize) -> Result<(), String> {
    let a = to_value(&args).map_err(|e| e.to_string())?;
    match invoke(cmd, a).await {
        Ok(_) => Ok(()),
        Err(e) => Err(js_err(e)),
    }
}

fn js_err(e: JsValue) -> String {
    if let Some(s) = e.as_string() {
        return s;
    }
    format!("{:?}", e)
}

#[derive(Serialize)]
struct Empty {}

#[derive(Serialize)]
struct SetRootArgs<'a> {
    root: &'a str,
}
#[derive(Serialize)]
struct EnvVarArgs<'a> {
    env: &'a str,
    name: &'a str,
}
#[derive(Serialize)]
struct SetSecretArgs<'a> {
    env: &'a str,
    name: &'a str,
    value: &'a str,
}
#[derive(Serialize)]
struct EnvArg<'a> {
    env: &'a Env,
}
#[derive(Serialize)]
struct RequestArg<'a> {
    req: &'a Request,
}
#[derive(Serialize)]
struct CreateEnvArgs<'a> {
    name: &'a str,
    #[serde(rename = "templateFrom", skip_serializing_if = "Option::is_none")]
    template_from: Option<&'a str>,
}
#[derive(Serialize)]
struct ExecuteArgs<'a> {
    req: &'a Request,
    #[serde(rename = "envName")]
    env_name: Option<&'a str>,
    #[serde(rename = "executionId")]
    execution_id: &'a str,
}

#[derive(Serialize)]
struct UnlockArgs<'a> {
    password: &'a str,
}

#[derive(serde::Deserialize)]
pub struct VaultStatus {
    pub unlocked: bool,
    pub exists: bool,
}

pub async fn vault_status() -> Result<VaultStatus, String> {
    call("vault_status", Empty {}).await
}
pub async fn mcp_help() -> Result<McpHelp, String> {
    call("mcp_help", Empty {}).await
}

pub async fn connect_plugin(
    provider: Provider,
    method: SignIn,
    account: Option<String>,
    token: Option<String>,
    options: Option<BrowserOptions>,
) -> Result<(), String> {
    #[derive(Serialize)]
    struct Args {
        options: Option<BrowserOptions>,
        provider: Provider,
        method: SignIn,
        account: Option<String>,
        token: Option<String>,
    }
    call_unit(
        "connect_plugin",
        Args {
            provider,
            method,
            account,
            token,
            options,
        },
    )
    .await
}
pub async fn refresh_plugin(provider: Provider, revision: u32) -> Result<(), String> {
    #[derive(Serialize)]
    struct Args {
        provider: Provider,
        revision: u32,
    }
    call_unit("refresh_plugin", Args { provider, revision }).await
}
pub async fn plugin_tools(provider: Provider) -> Result<Vec<PluginTool>, String> {
    #[derive(Serialize)]
    struct Args {
        provider: Provider,
    }
    call("plugin_tools", Args { provider }).await
}
pub async fn github_accounts() -> Result<Vec<String>, String> {
    call("github_accounts", Empty {}).await
}
pub async fn github_device_code() -> Result<Option<String>, String> {
    call("github_device_code", Empty {}).await
}
pub async fn set_plugin_tool(
    provider: Provider,
    name: String,
    enabled: bool,
    revision: u32,
    confirmed: bool,
) -> Result<(), String> {
    #[derive(Serialize)]
    struct Args {
        provider: Provider,
        name: String,
        enabled: bool,
        revision: u32,
        confirmed: bool,
    }
    call_unit(
        "set_plugin_tool",
        Args {
            provider,
            name,
            enabled,
            revision,
            confirmed,
        },
    )
    .await
}
pub async fn set_plugin_group(provider: Provider, change: GroupChange) -> Result<(), String> {
    #[derive(Serialize)]
    struct Args {
        provider: Provider,
        change: GroupChange,
    }
    call_unit("set_plugin_group", Args { provider, change }).await
}
pub async fn disconnect_plugin(
    provider: Provider,
    remove: bool,
    cancel: bool,
) -> Result<(), String> {
    #[derive(Serialize)]
    struct Args {
        provider: Provider,
        remove: bool,
        cancel: bool,
    }
    call_unit(
        "disconnect_plugin",
        Args {
            provider,
            remove,
            cancel,
        },
    )
    .await
}

pub async fn set_mcp_enabled(enabled: bool) -> Result<(), String> {
    #[derive(Serialize)]
    struct Args {
        enabled: bool,
    }
    call_unit("set_mcp_enabled", Args { enabled }).await
}

pub async fn set_mcp_full_response(enabled: bool) -> Result<(), String> {
    #[derive(Serialize)]
    struct Args {
        enabled: bool,
    }
    call_unit("set_mcp_full_response", Args { enabled }).await
}

pub async fn set_mcp_allow_json_body(root: &str, enabled: bool) -> Result<(), String> {
    #[derive(Serialize)]
    struct Args<'a> {
        root: &'a str,
        enabled: bool,
    }
    call_unit("set_mcp_allow_json_body", Args { root, enabled }).await
}

pub async fn set_mcp_env_access(
    path: String,
    mode: Option<McpMode>,
    minutes: Option<u64>,
) -> Result<(), String> {
    #[derive(Serialize)]
    struct Args {
        path: String,
        mode: Option<McpMode>,
        minutes: Option<u64>,
    }
    call_unit(
        "set_mcp_env_access",
        Args {
            path,
            mode,
            minutes,
        },
    )
    .await
}

pub async fn vault_unlock(password: &str) -> Result<(), String> {
    call_unit("vault_unlock", UnlockArgs { password }).await
}
pub async fn vault_lock() -> Result<(), String> {
    call_unit("vault_lock", Empty {}).await
}

pub async fn set_root(root: &str) -> Result<(), String> {
    call_unit("set_root", SetRootArgs { root }).await
}
pub async fn load() -> Result<Collection, String> {
    call("load", Empty {}).await
}
pub async fn get_secret(env: &str, name: &str) -> Result<Option<String>, String> {
    call("get_secret", EnvVarArgs { env, name }).await
}
pub async fn set_secret(env: &str, name: &str, value: &str) -> Result<(), String> {
    call_unit("set_secret", SetSecretArgs { env, name, value }).await
}
pub async fn delete_secret(env: &str, name: &str) -> Result<(), String> {
    call_unit("delete_secret", EnvVarArgs { env, name }).await
}
pub async fn save_env(env: &Env) -> Result<(), String> {
    call_unit("save_env", EnvArg { env }).await
}
pub async fn create_env(name: &str, template_from: Option<&str>) -> Result<Env, String> {
    call(
        "create_env",
        CreateEnvArgs {
            name,
            template_from,
        },
    )
    .await
}
#[derive(Serialize)]
struct RenameEnvArgs<'a> {
    #[serde(rename = "oldName")]
    old_name: &'a str,
    #[serde(rename = "newName")]
    new_name: &'a str,
}
pub async fn rename_env(old_name: &str, new_name: &str) -> Result<Env, String> {
    call("rename_env", RenameEnvArgs { old_name, new_name }).await
}
pub async fn delete_env(env: &Env) -> Result<(), String> {
    call_unit("delete_env", EnvArg { env }).await
}
pub async fn save_request(req: &Request) -> Result<Request, String> {
    call("save_request", RequestArg { req }).await
}
#[derive(Serialize)]
struct ImportCurlArgs<'a> {
    input: &'a str,
    folder: &'a str,
    name: &'a str,
}
pub async fn import_curl(input: &str, folder: &str, name: &str) -> Result<String, String> {
    call(
        "import_curl",
        ImportCurlArgs {
            input,
            folder,
            name,
        },
    )
    .await
}
#[derive(Serialize)]
struct ParseCurlArgs<'a> {
    input: &'a str,
}
pub async fn parse_curl(input: &str) -> Result<Request, String> {
    call("parse_curl", ParseCurlArgs { input }).await
}

#[derive(Serialize)]
struct PreviewOpenApiArgs<'a> {
    #[serde(rename = "specPath")]
    spec_path: &'a str,
}
pub async fn preview_openapi(spec_path: &str) -> Result<ImportPreview, String> {
    call("preview_openapi", PreviewOpenApiArgs { spec_path }).await
}

#[derive(Serialize)]
struct ImportOpenApiArgs<'a> {
    #[serde(rename = "specPath")]
    spec_path: &'a str,
    #[serde(rename = "folderPrefix")]
    folder_prefix: &'a str,
    #[serde(rename = "createEnv")]
    create_env: bool,
    #[serde(rename = "envName")]
    env_name: &'a str,
    #[serde(rename = "fillEmptyBodies")]
    fill_empty_bodies: bool,
}
pub async fn import_openapi(
    spec_path: &str,
    folder_prefix: &str,
    create_env: bool,
    env_name: &str,
    fill_empty_bodies: bool,
) -> Result<ImportStats, String> {
    call(
        "import_openapi",
        ImportOpenApiArgs {
            spec_path,
            folder_prefix,
            create_env,
            env_name,
            fill_empty_bodies,
        },
    )
    .await
}
pub async fn fire_request(
    req: &Request,
    env_name: Option<&str>,
    execution_id: &str,
) -> Result<FiredResponse, String> {
    call(
        "fire_request",
        ExecuteArgs {
            req,
            env_name,
            execution_id,
        },
    )
    .await
}
pub async fn cancel_request(execution_id: &str) -> Result<(), String> {
    #[derive(Serialize)]
    struct Args<'a> {
        #[serde(rename = "executionId")]
        execution_id: &'a str,
    }
    call_unit("cancel_request", Args { execution_id }).await
}

#[derive(Serialize)]
struct RequestIdArg<'a> {
    #[serde(rename = "requestId")]
    request_id: &'a str,
}
pub async fn delete_request(req: &Request) -> Result<(), String> {
    call_unit("delete_request", RequestArg { req }).await
}
pub async fn to_curl(
    req: &Request,
    env_name: Option<&str>,
    include_credentials: bool,
) -> Result<String, String> {
    #[derive(Serialize)]
    struct Args<'a> {
        req: &'a Request,
        #[serde(rename = "envName")]
        env_name: Option<&'a str>,
        #[serde(rename = "includeCredentials")]
        include_credentials: bool,
    }
    call(
        "to_curl",
        Args {
            req,
            env_name,
            include_credentials,
        },
    )
    .await
}
pub async fn load_history(request_id: &str) -> Result<Vec<FiredResponse>, String> {
    call("load_history", RequestIdArg { request_id }).await
}
pub async fn clear_history(request_id: &str) -> Result<(), String> {
    call_unit("clear_history", RequestIdArg { request_id }).await
}

/// Native OS folder picker via a custom Tauri command wrapper.
/// Frontend can't reliably reach plugin JS bindings from WASM without the
/// plugin's own JS shim, so we call our own #[tauri::command] that thin-wraps
/// the plugin's Rust API.
pub async fn pick_folder() -> Result<Option<String>, String> {
    call("pick_folder", Empty {}).await
}

pub async fn pick_openapi_file() -> Result<Option<String>, String> {
    call("pick_openapi_file", Empty {}).await
}

#[derive(Serialize)]
struct NoteArgs<'a> {
    id: &'a str,
    text: &'a str,
    title: &'a str,
}

pub async fn load_notes() -> Result<NotesBook, String> {
    call("load_notes", Empty {}).await
}
pub async fn finish_onboarding() -> Result<(), String> {
    call_unit("finish_onboarding", Empty {}).await
}
pub async fn create_note() -> Result<NotesBook, String> {
    call("create_note", Empty {}).await
}
pub async fn select_note(id: &str) -> Result<NotesBook, String> {
    #[derive(Serialize)]
    struct Args<'a> {
        id: &'a str,
    }
    call("select_note", Args { id }).await
}
pub async fn save_note(id: &str, text: &str, title: &str) -> Result<(), String> {
    call_unit("save_note", NoteArgs { id, text, title }).await
}
pub async fn delete_note(id: &str, text: &str, title: &str) -> Result<NotesBook, String> {
    call("delete_note", NoteArgs { id, text, title }).await
}
pub async fn restore_deleted_note() -> Result<NotesBook, String> {
    call("restore_deleted_note", Empty {}).await
}
pub async fn dismiss_deleted_note() -> Result<NotesBook, String> {
    call("dismiss_deleted_note", Empty {}).await
}
pub async fn resize_notes(expanded: bool) -> Result<(), String> {
    #[derive(Serialize)]
    struct Args {
        expanded: bool,
    }
    call_unit("resize_notes", Args { expanded }).await
}

pub async fn load_notes_preferences() -> Result<NotesPreferences, String> {
    call("load_notes_preferences", Empty {}).await
}
pub async fn save_notes_preferences(preferences: &NotesPreferences) -> Result<(), String> {
    #[derive(Serialize)]
    struct Args<'a> {
        preferences: &'a NotesPreferences,
    }
    call_unit("save_notes_preferences", Args { preferences }).await
}

pub async fn open_api_workspace() -> Result<(), String> {
    call_unit("open_api_workspace", Empty {}).await
}

pub async fn close_workspace() -> Result<(), String> {
    call_unit("close_workspace", Empty {}).await
}

pub async fn collection_preferences() -> Result<CollectionPreferences, String> {
    call("collection_preferences", Empty {}).await
}
pub async fn open_note_link(url: &str) -> Result<(), String> {
    #[derive(Serialize)]
    struct Args<'a> {
        url: &'a str,
    }
    call_unit("open_note_link", Args { url }).await
}
pub async fn save_collection_session(session: &CollectionSession) -> Result<(), String> {
    #[derive(Serialize)]
    struct Args<'a> {
        session: &'a CollectionSession,
    }
    call_unit("save_collection_session", Args { session }).await
}
pub async fn set_history_enabled(enabled: bool) -> Result<(), String> {
    #[derive(Serialize)]
    struct Args {
        enabled: bool,
    }
    call_unit("set_history_enabled", Args { enabled }).await
}
pub async fn set_request_layout(side_by_side: bool) -> Result<(), String> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Args {
        side_by_side: bool,
    }
    call_unit("set_request_layout", Args { side_by_side }).await
}
pub async fn restore_deleted_file() -> Result<String, String> {
    call("restore_deleted_file", Empty {}).await
}
pub async fn export_backup() -> Result<Option<String>, String> {
    call("export_backup", Empty {}).await
}
pub async fn reveal_collection() -> Result<(), String> {
    call_unit("reveal_collection", Empty {}).await
}

pub async fn mcp_activity() -> Result<Vec<AgentCall>, String> {
    call("mcp_activity", Empty {}).await
}

pub async fn decide_mcp_request(id: u64, allow: bool) -> Result<(), String> {
    #[derive(Serialize)]
    struct Args {
        id: u64,
        allow: bool,
    }
    call_unit("decide_mcp_request", Args { id, allow }).await
}
