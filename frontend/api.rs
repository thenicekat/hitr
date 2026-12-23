//! Typed wrappers for the Tauri commands registered in the backend.
use crate::types::*;
use serde::{Serialize, de::DeserializeOwned};
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = ["window", "__TAURI__", "core"], catch)]
    async fn invoke(cmd: &str, args: JsValue) -> Result<JsValue, JsValue>;
}

async fn call<T: DeserializeOwned>(cmd: &str, args: impl Serialize) -> Result<T, String> {
    // Tauri sends JSON. In particular, nested OpenAPI maps must be plain objects.
    let args = args
        .serialize(&serde_wasm_bindgen::Serializer::new().serialize_maps_as_objects(true))
        .map_err(|e| e.to_string())?;
    let result = invoke(cmd, args)
        .await
        .map_err(|e| e.as_string().unwrap_or_else(|| format!("{e:?}")))?;
    serde_wasm_bindgen::from_value(result).map_err(|e| e.to_string())
}

// Only the top-level argument names use Tauri's camelCase convention.
macro_rules! command {
    ($name:ident $(<$lt:lifetime>)? ($($arg:ident: $ty:ty),* $(,)?) -> $result:ty) => {
        pub async fn $name $(<$lt>)? ($($arg: $ty),*) -> Result<$result, String> {
            #[derive(Serialize)]
            #[serde(rename_all = "camelCase")]
            struct Args $(<$lt>)? { $($arg: $ty),* }

            call(stringify!($name), Args { $($arg),* }).await
        }
    };
}

#[derive(serde::Deserialize)]
pub struct VaultStatus {
    pub unlocked: bool,
    pub exists: bool,
}

command!(vault_status() -> VaultStatus);
command!(vault_unlock<'a>(password: &'a str) -> ());
command!(vault_lock() -> ());
command!(get_secret<'a>(env: &'a str, name: &'a str) -> Option<String>);
command!(set_secret<'a>(env: &'a str, name: &'a str, value: &'a str) -> ());
command!(delete_secret<'a>(env: &'a str, name: &'a str) -> ());

command!(set_root<'a>(root: &'a str) -> ());
command!(load() -> Collection);
command!(collection_preferences() -> CollectionPreferences);
command!(save_collection_session<'a>(session: &'a CollectionSession) -> ());
command!(set_history_enabled(enabled: bool) -> ());
command!(set_request_layout(side_by_side: bool) -> ());
command!(pick_folder() -> Option<String>);
command!(restore_deleted_file() -> String);
command!(export_backup() -> Option<String>);
command!(reveal_collection() -> ());

command!(save_env<'a>(env: &'a Env) -> ());
command!(create_env<'a>(name: &'a str, template_from: Option<&'a str>) -> Env);
command!(rename_env<'a>(old_name: &'a str, new_name: &'a str) -> Env);
command!(delete_env<'a>(env: &'a Env) -> ());

command!(save_request<'a>(req: &'a Request) -> Request);
command!(delete_request<'a>(req: &'a Request) -> ());
command!(fire_request<'a>(
    req: &'a Request,
    env_name: Option<&'a str>,
    execution_id: &'a str,
) -> FiredResponse);
command!(cancel_request<'a>(execution_id: &'a str) -> ());
command!(load_history<'a>(request_id: &'a str) -> Vec<FiredResponse>);
command!(clear_history<'a>(request_id: &'a str) -> ());
command!(to_curl<'a>(
    req: &'a Request,
    env_name: Option<&'a str>,
    include_credentials: bool,
) -> String);
command!(parse_curl<'a>(input: &'a str) -> Request);
command!(import_curl<'a>(input: &'a str, folder: &'a str, name: &'a str) -> String);
command!(pick_openapi_file() -> Option<String>);
command!(preview_openapi<'a>(spec_path: &'a str) -> ImportPreview);
command!(import_openapi<'a>(
    spec_path: &'a str,
    folder_prefix: &'a str,
    create_env: bool,
    env_name: &'a str,
    fill_empty_bodies: bool,
) -> ImportStats);

command!(agent_settings() -> AgentSettings);
command!(save_agent_settings(settings: AgentSettings) -> ());
command!(agent_status(agent: AgentCli) -> AgentStatus);
command!(agent_models(agent: AgentCli) -> Vec<AgentModel>);
command!(test_agent() -> ());
command!(cancel_suggestions() -> ());
command!(suggest_notes(request: SuggestionRequest) -> Vec<Suggestion>);
command!(accept_suggestion(suggestion: Suggestion) -> NotesBook);

command!(mcp_help() -> McpHelp);
command!(mcp_activity() -> Vec<AgentCall>);
command!(decide_mcp_request(id: u64, allow: bool) -> ());
command!(set_mcp_enabled(enabled: bool) -> ());
command!(set_mcp_full_response(enabled: bool) -> ());
command!(set_mcp_allow_json_body<'a>(root: &'a str, enabled: bool) -> ());
command!(set_mcp_env_access(path: String, mode: Option<McpMode>, minutes: Option<u64>) -> ());

command!(
    connect_plugin(
        provider: Provider,
        method: SignIn,
        account: Option<String>,
        token: Option<String>,
        options: Option<BrowserOptions>,
    ) -> ()
);
command!(refresh_plugin(provider: Provider, revision: u32) -> ());
command!(plugin_tools(provider: Provider) -> Vec<PluginTool>);
command!(github_accounts() -> Vec<String>);
command!(github_device_code() -> Option<String>);
command!(
    set_plugin_tool(
        provider: Provider,
        name: String,
        enabled: bool,
        revision: u32,
        confirmed: bool,
    ) -> ()
);
command!(set_plugin_group(provider: Provider, change: GroupChange) -> ());
command!(disconnect_plugin(provider: Provider, remove: bool, cancel: bool) -> ());

command!(load_notes() -> NotesBook);
command!(finish_onboarding() -> ());
command!(create_note() -> NotesBook);
command!(select_note<'a>(id: &'a str) -> NotesBook);
command!(save_note<'a>(id: &'a str, text: &'a str, title: &'a str) -> ());
command!(save_note_details<'a>(id: &'a str, details: &'a NoteDetails) -> ());
command!(delete_note<'a>(id: &'a str, text: &'a str, title: &'a str) -> NotesBook);
command!(restore_deleted_note() -> NotesBook);
command!(dismiss_deleted_note() -> NotesBook);
command!(resize_notes(expanded: bool) -> ());
command!(load_notes_preferences() -> NotesPreferences);
command!(save_notes_preferences<'a>(preferences: &'a NotesPreferences) -> ());
command!(open_note_link<'a>(url: &'a str) -> ());
command!(open_api_workspace() -> ());
command!(close_workspace() -> ());
