//! Frontend DTOs.
//!
//! Mirror of `backend/src/model.rs`. Kept in sync manually — no code
//! generation. If you add a field on the backend, add it here too, or IPC
//! deserialization will drop the field silently on the frontend side.
//!
//! Watch out for numeric types: `u128` in Rust silently overflows JSON's
//! number range and comes back as a float that fails to deserialize back to
//! `u128`. Stick to `u64` at the IPC boundary.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct KV {
    pub name: String,
    pub value: String,
    #[serde(rename = "type")]
    pub kind: Option<String>,
    pub description: Option<String>,
    pub enabled: Option<bool>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Body {
    #[serde(rename = "type")]
    pub kind: Option<String>,
    pub json: Option<String>,
    pub text: Option<String>,
    pub data: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct AuthConfig {
    pub mode: String,
    pub token: String,
    pub key: String,
    #[serde(rename = "in")]
    pub r#in: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct HttpSpec {
    pub method: String,
    pub url: String,
    pub headers: Vec<KV>,
    pub params: Vec<KV>,
    pub body: Body,
    pub auth: Option<String>,
    pub auth_config: Option<AuthConfig>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Info {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub seq: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Request {
    pub info: Info,
    pub http: HttpSpec,
    pub mcp_schema: Option<serde_json::Value>,
    pub path: String,
    pub rel_path: String,
    pub id: String,
    pub revision: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct EnvVar {
    pub name: String,
    pub value: String,
    pub secret: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Env {
    pub name: String,
    pub variables: Vec<EnvVar>,
    pub path: String,
    pub revision: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Collection {
    pub root: String,
    pub default_root: String,
    pub requests: Vec<Request>,
    pub envs: Vec<Env>,
    pub warnings: Vec<String>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CollectionSession {
    pub request: Option<String>,
    pub environment: Option<String>,
    pub draft: Option<Request>,
}

#[derive(Clone, Default, Deserialize)]
#[serde(default)]
pub struct CollectionPreferences {
    pub recent: Vec<String>,
    pub sessions: std::collections::BTreeMap<String, CollectionSession>,
    pub history_enabled: bool,
    pub side_by_side: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct SuggestedVar {
    pub name: String,
    pub secret: bool,
    pub value: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct SampleOp {
    pub method: String,
    pub name: String,
    pub folder: String,
    pub path: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ImportPreview {
    pub title: String,
    pub version: String,
    pub op_count: usize,
    pub folder_count: usize,
    pub suggested_vars: Vec<SuggestedVar>,
    pub sample_ops: Vec<SampleOp>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ImportStats {
    pub written: usize,
    pub skipped_existing: usize,
    pub filled_empty_bodies: usize,
    pub folder_prefix: String,
    pub env_created: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct FiredResponse {
    pub status: u16,
    pub status_text: String,
    pub latency_ms: u64,
    pub headers: Vec<(String, String)>,
    pub body: String,
    pub is_json: bool,
    pub final_url: String,
    pub sent_at: u64,
    pub environment: String,
    pub method: String,
    pub request_url: String,
    pub body_note: Option<String>,
    pub warning: Option<String>,
}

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

#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SavedNote {
    pub id: String,
    pub title: String,
    pub html: String,
}
#[derive(serde::Deserialize)]
pub struct DeletedNote {
    pub note: SavedNote,
}
#[derive(serde::Deserialize)]
pub struct NotesBook {
    pub active_id: String,
    pub notes: Vec<SavedNote>,
    #[serde(default = "already_onboarded")]
    pub onboarding_complete: bool,
    #[serde(default)]
    pub deleted_note: Option<DeletedNote>,
    #[serde(default)]
    pub warning: Option<String>,
}

fn already_onboarded() -> bool {
    true
}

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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum McpMode {
    FullyApproved,
    ApprovalRequired,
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
