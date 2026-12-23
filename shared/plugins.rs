//! IPC types shared by the desktop and the workspace. Tokens, upstream session
//! IDs and JSON schemas stay on the native side.
use serde::{Deserialize, Serialize};

/// Public OAuth settings only. Secrets never belong in configuration.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct BrowserOptions {
    pub client_id: String,
    pub tenant: String,
    pub write: bool,
    #[serde(default)]
    pub register: bool,
    #[serde(default)]
    pub editors: bool,
    pub private_channels: bool,
    pub search: bool,
}

// Declaration order is the catalog order. Keys are stable tool namespaces.
macro_rules! providers {
    ($($id:ident => ($key:literal, $name:literal, $group:literal, $summary:literal),)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
        pub enum Provider { $(#[serde(rename = $key)] $id,)* }
        impl Provider {
            pub const ALL: [Self; [$($key,)*].len()] = [$(Self::$id,)*];
            pub fn name(self) -> &'static str { match self { $(Self::$id => $name,)* } }
            pub fn key(self) -> &'static str { match self { $(Self::$id => $key,)* } }
            #[allow(dead_code)]
            pub fn group(self) -> &'static str { match self { $(Self::$id => $group,)* } }
            #[allow(dead_code)]
            pub fn summary(self) -> &'static str { match self { $(Self::$id => $summary,)* } }
        }
    }
}
providers! {
    GitHub => ("github", "GitHub", "Developer Tools", "Review pull requests, code and checks"),
    Grafana => ("grafana", "Grafana", "Developer Tools", "Investigate dashboards, metrics and logs"),
    Vercel => ("vercel", "Vercel", "Developer Tools", "Check deployments and project logs"),
    Netlify => ("netlify", "Netlify", "Developer Tools", "Manage sites and deployments"),
    Slack => ("slack", "Slack", "Communication", "Follow channels, threads and messages"),
    Notion => ("notion", "Notion", "Productivity", "Explore pages, tasks and databases"),
    Granola => ("granola", "Granola", "Productivity", "Find notes and meeting takeaways"),
    Fireflies => ("fireflies", "Fireflies", "Productivity", "Search meeting transcripts"),
    Todoist => ("todoist", "Todoist", "Productivity", "Plan tasks and projects"),
    Dropbox => ("dropbox", "Dropbox", "Business", "Find and manage shared files"),
    Canva => ("canva", "Canva", "Business", "Find, review and edit designs"),
    Stripe => ("stripe", "Stripe", "Business", "Explore payments and revenue"),
    Klaviyo => ("klaviyo", "Klaviyo", "Business", "Review campaigns and audiences"),
    Wix => ("wix", "Wix", "Business", "Manage sites and business data"),
    Webflow => ("webflow", "Webflow", "Business", "Work with sites and CMS content"),
    Linear => ("linear", "Linear", "Project Management", "Track issues and milestones"),
    Atlassian => ("atlassian", "Atlassian", "Project Management", "Search Jira and Confluence"),
    Monday => ("monday", "monday.com", "Project Management", "Organize boards and work items"),
    Airtable => ("airtable", "Airtable", "Project Management", "Find bases, tables and records"),
    ClickUp => ("clickup", "ClickUp", "Project Management", "Explore tasks and workspaces"),
    Amplitude => ("amplitude", "Amplitude", "Analytics", "Understand product usage"),
    PostHog => ("posthog", "PostHog", "Analytics", "Analyze events and feature flags"),
    Semrush => ("semrush", "Semrush", "Analytics", "Research keywords and search traffic"),
    Gmail => ("gmail", "Gmail", "Coming soon", "Search and manage mail"),
    GoogleCalendar => ("googlecalendar", "Google Calendar", "Coming soon", "Find events and manage schedules"),
    GoogleDrive => ("googledrive", "Google Drive", "Coming soon", "Drive, Docs, Sheets and Slides"),
    OutlookCalendar => ("outlookcalendar", "Outlook Calendar", "Coming soon", "Check availability and plan events"),
    OutlookEmail => ("outlookemail", "Outlook Email", "Coming soon", "Find messages and triage your inbox"),

}

impl Provider {
    pub fn coming_soon(self) -> bool {
        matches!(
            self,
            Self::Gmail
                | Self::GoogleCalendar
                | Self::GoogleDrive
                | Self::OutlookEmail
                | Self::OutlookCalendar
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SignIn {
    Browser,
    Cli,
    Token,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ToolKind {
    Read,
    Full,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct PluginTool {
    pub name: String,
    pub description: String,
    pub enabled: bool,
    pub kind: ToolKind,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct PluginStatus {
    #[serde(default)]
    pub saved: bool,
    #[serde(default)]
    pub reauthenticate: bool,
    #[serde(default)]
    pub issue: Option<String>,
    pub provider: Provider,
    pub account: Option<String>,
    pub installed: bool,
    pub connected: bool,
    pub total: usize,
    pub enabled: usize,
    #[serde(default)]
    pub enabled_reads: usize,
    pub revision: u32,
    #[serde(default)]
    pub configured: bool,
    #[serde(default)]
    pub write_scope: bool,
    pub browser: bool,
    pub cli: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ToolGroup {
    All,
    Reads,
    Writes,
}

impl ToolGroup {
    pub fn includes(self, kind: ToolKind) -> bool {
        match self {
            Self::All => true,
            Self::Reads => kind == ToolKind::Read,
            Self::Writes => kind == ToolKind::Full,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct GroupChange {
    pub group: ToolGroup,
    pub enabled: bool,
    pub revision: u32,
    pub confirmed: bool,
}
