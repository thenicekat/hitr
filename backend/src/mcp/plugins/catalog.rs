//! Catalog and router construction. The restricted GitHub server
//! determines which tools are read-only. Its calls use that session's schema
//! and endpoint, even if a same-named tool also exists on the full server.
use super::*;
use std::collections::BTreeMap;

pub(super) struct Route {
    pub upstream: String,
    pub tool: Tool,
    pub kind: ToolKind,
    pub client: Transport,
}

#[derive(Clone)]
pub(super) enum Transport {
    Mcp(Arc<Client>),
    Hosted(Provider, Arc<Client>),
    Workspace(Arc<Client>),
    Api(Arc<api::Api>),
}

impl Transport {
    pub async fn refresh(&self, account: String) -> Result<Session, &'static str> {
        match self {
            Self::Workspace(c) => Session::workspace(c.workspace()).await,
            Self::Hosted(p, c) => Session::hosted(*p, c.reconnect()).await,
            Self::Mcp(c) => Session::discover(account, c.reopen()).await,
            Self::Api(c) => c.discover().await,
        }
    }

    pub async fn guard(&self, params: &Value, vault: &VaultState) -> Result<(), &'static str> {
        match self {
            Self::Mcp(c) | Self::Workspace(c) | Self::Hosted(_, c) => c.guard(params, vault).await,
            Self::Api(c) => c.guard(params, vault).await,
        }
    }

    pub async fn call(&self, params: Value, vault: &VaultState) -> Result<Value, &'static str> {
        match self {
            Self::Mcp(c) | Self::Workspace(c) | Self::Hosted(_, c) => c.call(params, vault).await,
            Self::Api(c) => c.call(params, vault).await,
        }
    }
}

#[derive(Default)]
pub(super) struct Session {
    pub routes: BTreeMap<String, Route>,
    pub allowed: BTreeSet<String>,
    pub account: Option<String>,
    pub slack_user: Option<String>,
}

impl Session {
    pub fn add(&mut self, provider: Provider, tool: Tool, kind: ToolKind, client: Transport) {
        self.add_prefixed(provider, "", tool, kind, client);
    }
    fn add_prefixed(
        &mut self,
        provider: Provider,
        prefix: &str,
        mut tool: Tool,
        kind: ToolKind,
        client: Transport,
    ) {
        use sha2::{Digest, Sha256};
        let upstream = tool.name.to_string();
        let mut name = format!("{}_{prefix}{}", provider.key(), upstream);
        // Agent tool names must fit 64 ASCII characters. Keep the original for calls.
        if name.len() > 64 || name.contains('.') {
            let digest = format!("{:x}", Sha256::digest(name.as_bytes()));
            name.truncate(47);
            name = format!("{}_{}", name.replace('.', "_"), &digest[..16]);
        }
        tool.name = name.into();
        self.routes.insert(
            tool.name.to_string(),
            Route {
                upstream,
                tool,
                kind,
                client,
            },
        );
    }
    pub async fn hosted(provider: Provider, client: Client) -> Result<Self, &'static str> {
        let tools = client.verify().await?;
        let mut session = Self {
            account: Some(
                client
                    .url
                    .trim_start_matches("https://")
                    .split('/')
                    .next()
                    .ok_or(INVALID)?
                    .into(),
            ),
            ..Self::default()
        };
        session.add_remote(
            provider,
            "",
            Transport::Hosted(provider, Arc::new(client)),
            tools,
        )?;
        Ok(session)
    }

    pub async fn workspace(
        [drive, docs, sheets, slides]: [Client; 4],
    ) -> Result<Self, &'static str> {
        let (files, documents, spreadsheets, presentations) = tokio::try_join!(
            drive.verify(),
            docs.verify(),
            sheets.verify(),
            slides.verify()
        )?;
        let mut session = Self {
            account: Some("Drive, Docs, Sheets and Slides".into()),
            ..Default::default()
        };
        for (client, prefix, tools) in [
            (drive, "drive_", files),
            (docs, "docs_", documents),
            (sheets, "sheets_", spreadsheets),
            (slides, "slides_", presentations),
        ] {
            session.add_remote(
                Provider::GoogleDrive,
                prefix,
                Transport::Workspace(Arc::new(client)),
                tools,
            )?;
        }
        Ok(session)
    }

    fn add_remote(
        &mut self,
        provider: Provider,
        prefix: &str,
        transport: Transport,
        tools: Vec<Tool>,
    ) -> Result<(), &'static str> {
        for tool in tools {
            // Only the pinned services in hosted.rs can reach this path.
            // Missing or conflicting hints always require full confirmation.
            let kind = if tool.annotations.as_ref().and_then(|a| a.read_only_hint) == Some(true) {
                ToolKind::Read
            } else {
                ToolKind::Full
            };
            let before = self.routes.len();
            self.add_prefixed(provider, prefix, tool, kind, transport.clone());
            if self.routes.len() == before {
                return Err(INVALID);
            }
        }
        Ok(())
    }

    pub fn github(account: String, read: (Client, Vec<Tool>), all: (Client, Vec<Tool>)) -> Self {
        let mut s = Self {
            account: Some(account),
            ..Self::default()
        };
        for ((client, tools), kind) in [(all, ToolKind::Full), (read, ToolKind::Read)] {
            let client = Arc::new(client);
            for tool in tools {
                s.add(Provider::GitHub, tool, kind, Transport::Mcp(client.clone()));
            }
        }
        s
    }

    // Discovery can change both schemas and access levels. Never carry a grant
    // to a different identity, or silently promote a read to a write.
    pub fn inherit_grants(&mut self, previous: &Self) {
        if self.account.is_none() || self.account != previous.account {
            return;
        }
        for name in &previous.allowed {
            if let (Some(old), Some(new)) = (previous.routes.get(name), self.routes.get(name)) {
                if old.upstream == new.upstream && old.kind == new.kind && old.tool == new.tool {
                    self.allowed.insert(name.clone());
                }
            }
        }
    }

    pub async fn discover(
        account: String,
        clients: (Client, Client),
    ) -> Result<Self, &'static str> {
        let (read, all) = clients;
        let (reads, full) = tokio::try_join!(read.verify(), all.verify())?;
        Ok(Self::github(account, (read, reads), (all, full)))
    }

    pub fn entries(&self) -> Vec<PluginTool> {
        let mut entries: Vec<_> = self
            .routes
            .iter()
            .map(|(key, entry)| {
                let description = entry
                    .tool
                    .description
                    .as_deref()
                    .unwrap_or_default()
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ");
                PluginTool {
                    name: key.clone(),
                    enabled: self.allowed.contains(key),
                    description,
                    kind: entry.kind,
                }
            })
            .collect();
        entries.sort_by_key(|t| match t.name.as_str() {
            "github_list_pull_requests"
            | "github_get_file_contents"
            | "github_search_code"
            | "github_list_branches"
            | "github_pull_request_read"
                if t.kind == ToolKind::Read =>
            {
                0
            }
            _ if t.kind == ToolKind::Read => 1,
            _ => 2,
        });
        entries
    }
}

pub(super) fn router(sessions: &BTreeMap<Provider, Session>) -> Arc<ToolRouter<Broker>> {
    build(sessions, None)
}

// The view changes only the advertised name. Dispatch always uses the
// original permission key, even for shortened or hashed upstream names.
pub(super) fn build(
    sessions: &BTreeMap<Provider, Session>,
    scope: Option<Provider>,
) -> Arc<ToolRouter<Broker>> {
    let mut router = if scope.is_some() {
        ToolRouter::new()
    } else {
        Broker::tool_router()
    };
    for (provider, s) in sessions {
        if provider.coming_soon() || scope.is_some_and(|p| p != *provider) {
            continue;
        }
        for name in &s.allowed {
            let route = &s.routes[name];
            let mut tool = route.tool.clone();
            if scope.is_some() {
                let Some((prefix, local)) = name.split_once('_') else {
                    continue;
                };
                if prefix != provider.key() || local.is_empty() || local == "hitr_request_unlock" {
                    continue;
                }
                tool.name = local.to_owned().into();
            }
            let key: Arc<str> = Arc::from(name.as_str());
            router.add_route(ToolRoute::<Broker>::new_dyn(tool, move |ctx| {
                let key = key.clone();
                Box::pin(async move {
                    let args = Value::Object(ctx.arguments.unwrap_or_default());
                    let result = tokio::select! {
                        biased;
                        _ = ctx.request_context.ct.cancelled() => Err("MCP request cancelled."),
                        result = ctx.service.remote(&key,args) => result,
                    };
                    let outcome = match result.and_then(|value| {
                        serde_json::from_value::<CallToolResult>(value).map_err(|_| INVALID)
                    }) {
                        Ok(mut output) => {
                            output.result_type = Some(rmcp::model::ResultType::COMPLETE);
                            output
                        }
                        Err(message) => tool_result(Err(message)),
                    };
                    Ok(outcome.into())
                })
            }));
        }
    }
    Arc::new(router)
}
