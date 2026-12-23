//! The CLI owns authentication. Only the selection and model IDs are preferences.
use super::plugin_types::Provider;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentCli {
    Codex,
    Claude,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentModel {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentSettings {
    pub selected: Option<AgentCli>,
    pub codex_model: String,
    pub claude_model: String,
}

impl AgentSettings {
    pub fn model(&self, agent: AgentCli) -> &str {
        match agent {
            AgentCli::Codex => &self.codex_model,
            AgentCli::Claude => &self.claude_model,
        }
    }

    pub fn model_mut(&mut self, agent: AgentCli) -> &mut String {
        match agent {
            AgentCli::Codex => &mut self.codex_model,
            AgentCli::Claude => &mut self.claude_model,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentStatus {
    Missing,
    SignedOut,
    SignedIn,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SuggestionRequest {
    pub settings: AgentSettings,
    pub providers: Vec<Provider>,
    pub revision: u32,
    pub prompt: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Suggestion {
    pub title: String,
    pub reason: String,
    pub source: Provider,
    pub url: Option<String>,
}
