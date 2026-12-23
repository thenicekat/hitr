//! Shared IPC models and frontend views of backend state.
use serde::Deserialize;

#[path = "../shared/model.rs"]
mod model;
pub use model::*;

#[derive(Clone, Default, Deserialize)]
#[serde(default)]
pub struct CollectionPreferences {
    pub recent: Vec<String>,
    pub sessions: std::collections::BTreeMap<String, CollectionSession>,
    pub history_enabled: bool,
    pub side_by_side: bool,
}

#[path = "../shared/agents.rs"]
mod agents;
pub use agents::*;

#[path = "../shared/plugins.rs"]
mod plugin_types;
pub use plugin_types::*;

#[derive(Clone, Deserialize)]
pub struct McpHelp {
    #[serde(default)]
    pub plugins: Vec<PluginStatus>,
    #[serde(default)]
    pub full_response: bool,
    #[serde(default)]
    pub allow_json_body: bool,
    #[serde(default)]
    pub collection_root: String,
    pub status: McpStatus,
    pub enabled: bool,
    pub client_config: Option<String>,
    pub codex_config: Option<String>,
    #[serde(default)]
    pub allowed_envs: std::collections::BTreeMap<String, McpGrant>,
    #[serde(default)]
    pub allowed_envs_error: Option<String>,
}

#[derive(Clone, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum McpStatus {
    Disabled,
    Starting,
    Ready,
    Error { message: String },
    Unsupported,
}

#[path = "../shared/preferences.rs"]
mod preferences;
pub use preferences::{NotesPreferences, Tint};

#[path = "../shared/notes.rs"]
mod notes;
pub use notes::{NoteDetails, NotesBook, SavedNote};

#[derive(Clone, PartialEq, Deserialize)]
pub struct AgentCall {
    pub id: u64,
    pub method: String,
    pub name: String,
    pub environment: String,
    pub started: u64,
    pub phase: String,
    pub failure: Option<String>,
    pub status: Option<u16>,
    pub latency: Option<u64>,
    pub review: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Deserialize)]
pub struct McpGrant {
    pub mode: McpMode,
    pub seconds_left: Option<u64>,
}

impl NotesPreferences {
    pub fn appearance(&self) -> &'static str {
        if self.follow_system {
            "system"
        } else if self.dark {
            "dark"
        } else {
            "light"
        }
    }
    pub fn set_appearance(&mut self, value: &str) {
        self.follow_system = value == "system";
        self.dark = value == "dark";
    }
}
