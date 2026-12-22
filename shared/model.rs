//! Collection data shared by the native YAML reader and the WebView.
//! The loader clears runtime paths, IDs and revisions before writing YAML.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct KV {
    pub name: String,
    #[serde(default)]
    pub value: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub r#type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Body {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub r#type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub json: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<String>,
}

impl Body {
    pub fn json_template(&self) -> Option<&str> {
        self.json
            .as_deref()
            .filter(|s| !s.is_empty())
            .or(self.data.as_deref())
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AuthConfig {
    /// "none" | "inherit" | "bearer" | "api_key" | "basic"
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub mode: String,
    /// bearer token or basic password; may contain {{vars}}
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub token: String,
    /// api_key header/query name (e.g. "X-API-Key") or basic username
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub key: String,
    /// "header" | "query" — where to put the api_key
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub r#in: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct HttpSpec {
    pub method: String,
    pub url: String,
    #[serde(default)]
    pub headers: Vec<KV>,
    #[serde(default)]
    pub params: Vec<KV>,
    #[serde(default)]
    pub body: Body,
    /// Legacy Bruno string field — kept for round-trip compat.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auth: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auth_config: Option<AuthConfig>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Info {
    pub name: String,
    #[serde(default)]
    pub r#type: String,
    #[serde(default)]
    pub seq: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Request {
    #[serde(default)]
    pub info: Info,
    pub http: HttpSpec,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mcp_schema: Option<InputSchema>,

    // runtime metadata — stripped before yaml write in loader
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub path: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub rel_path: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub revision: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct EnvVar {
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub value: String,
    #[serde(default)]
    pub secret: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Env {
    pub name: String,
    #[serde(default)]
    pub variables: Vec<EnvVar>,

    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub path: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub revision: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Collection {
    pub root: String,
    #[serde(default)]
    pub default_root: String,
    pub requests: Vec<Request>,
    pub envs: Vec<Env>,
    #[serde(default)]
    pub warnings: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum McpMode {
    FullyApproved,
    ApprovalRequired,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct InputSchema {
    #[serde(default, skip_serializing_if = "is_zero")]
    pub version: u8,
    pub method: String,
    pub url: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub query: BTreeMap<String, QueryField>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub omit_empty_query: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub body: BTreeMap<String, FieldType>,
}

fn is_zero(value: &u8) -> bool {
    *value == 0
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct QueryField {
    #[serde(flatten)]
    pub field: FieldType,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub separator: Option<char>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FieldType {
    #[serde(rename = "type")]
    pub scalar: Scalar,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub array: bool,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub properties: BTreeMap<String, FieldType>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Scalar {
    String,
    Integer,
    Number,
    Boolean,
    Object,
}

#[derive(Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct CollectionSession {
    pub request: Option<String>,
    pub environment: Option<String>,
    pub draft: Option<Request>,
}

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq)]
pub struct FiredResponse {
    pub status: u16,
    pub status_text: String,
    pub latency_ms: u64,
    pub headers: Vec<(String, String)>,
    pub body: String,
    pub is_json: bool,
    pub final_url: String,
    #[serde(default)]
    pub sent_at: u64,
    #[serde(default)]
    pub environment: String,
    #[serde(default)]
    pub method: String,
    #[serde(default)]
    pub request_url: String,
    #[serde(default)]
    pub body_note: Option<String>,
    #[serde(default)]
    pub warning: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SuggestedVar {
    pub name: String,
    pub secret: bool,
    pub value: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SampleOp {
    pub method: String,
    pub name: String,
    pub folder: String,
    pub path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportPreview {
    pub title: String,
    pub version: String,
    pub op_count: usize,
    pub folder_count: usize,
    pub suggested_vars: Vec<SuggestedVar>,
    pub sample_ops: Vec<SampleOp>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportStats {
    pub written: usize,
    pub skipped_existing: usize,
    pub filled_empty_bodies: usize,
    pub folder_prefix: String,
    pub env_created: Option<String>,
}
