use super::bulk::{Change, Scope};
use super::*;
use crate::types::ToolGroup;

// Bound the size of the composited scroll layer on high-density Mac displays.
// Search and counts always operate on the entire remote catalog.
const PAGE_SIZE: usize = 25;

fn page_range(count: usize, index: usize) -> std::ops::Range<usize> {
    let last = count.saturating_sub(1) / PAGE_SIZE;
    let start = index.min(last) * PAGE_SIZE;
    start..(start + PAGE_SIZE).min(count)
}

#[component]
fn Pager(start: usize, end: usize, count: usize, on_page: EventHandler<usize>) -> Element {
    if count <= PAGE_SIZE {
        return rsx! {};
    }
    let current = start / PAGE_SIZE;
    let first = start + 1;
    rsx! {
        nav { class: "tool-pages", aria_label: "Tool pages",
            span { aria_live: "polite", "{first}–{end} of {count}" }
            button {
                class: "btn icon",
                aria_label: "Previous tools",
                disabled: start == 0,
                onclick: move |_| on_page.call(current.saturating_sub(1)),
                Icon { symbol: Symbol::Back }
            }
            button {
                class: "btn icon",
                aria_label: "Next tools",
                disabled: end == count,
                onclick: move |_| on_page.call(current + 1),
                Icon { symbol: Symbol::Back }
            }
        }
    }
}

fn tool_label(name: &str) -> String {
    let raw = name
        .split_once('_')
        .filter(|(key, _)| Provider::ALL.iter().any(|p| p.key() == *key))
        .map_or(name, |(_, raw)| raw);
    if !name.starts_with("github_") {
        return readable_name(raw);
    }
    match raw {
        "get_me" => "Get my GitHub profile".into(),
        "actions_get" => "Get GitHub Actions details".into(),
        "actions_list" => "List GitHub Actions runs".into(),
        "pull_request_read" => "Read a pull request".into(),
        "issue_read" => "Read an issue".into(),
        "actions_run_trigger" => "Trigger a GitHub Actions run".into(),
        "custom_properties_read" => "Read custom properties".into(),
        "custom_properties_write" => "Manage custom properties".into(),
        "discussion_comment_write" => "Manage discussion comments".into(),
        "issue_write" => "Create or update an issue".into(),
        "label_write" => "Manage labels".into(),
        "list_label" => "List labels".into(),
        "mark_all_notifications_read" => "Mark all notifications as read".into(),
        "pull_request_review_write" => "Manage pull request reviews".into(),
        "projects_get" => "Get project details".into(),
        "projects_list" => "List projects".into(),
        "projects_write" => "Manage projects".into(),
        "repository_ruleset_read" => "Read repository rulesets".into(),
        "semantic_issue_similarity_search" => "Find similar issues".into(),
        "sub_issue_write" => "Manage sub-issues".into(),
        "ui_get" => "Get GitHub UI details".into(),
        "noodle_get" => "Get Noodle details".into(),
        "noodle_list" => "List Noodle items".into(),
        "github_support_docs_search" => "Search GitHub documentation".into(),
        _ => readable_name(raw),
    }
}
fn readable_name(raw: &str) -> String {
    let (prefix, words) = match raw.strip_prefix("noodle_") {
        Some(words) => ("Noodle · ", words),
        None => ("", raw),
    };
    let mut label = words
        .split(['_', '-'])
        .map(|word| match word {
            "prometheus" => "Prometheus",
            "loki" => "Loki",
            "datasources" => "data sources",
            "github" => "GitHub",
            "copilot" => "Copilot",
            "dependabot" => "Dependabot",
            "pr" => "PR",
            "url" => "URL",
            "sha" => "SHA",
            "api" => "API",
            "org" => "organization",
            "orgs" => "organizations",
            "html" => "HTML",
            "doc" => "document",
            "docs" => "documents",
            "markdown" => "Markdown",
            other => other,
        })
        .collect::<Vec<_>>()
        .join(" ");
    if let Some(initial) = label.get_mut(..1) {
        initial.make_ascii_uppercase();
    }
    format!("{prefix}{label}")
}

fn access_label(tool: &PluginTool) -> &'static str {
    match tool.kind {
        ToolKind::Read => "Read-only",
        ToolKind::Full => "May write",
    }
}

fn sample_prompt(tool: &PluginTool) -> Option<&'static str> {
    if !tool.enabled || tool.kind != ToolKind::Read {
        return None;
    }
    Some(match tool.name.as_str() {
        "outlookemail_list_messages" => "Use HITR to summarize my recent Outlook messages.",
        "outlookcalendar_list_events" => "Use HITR to summarize my Outlook meetings for today.",
        "slack_list_channels" => "Use HITR to list available Slack channels.",
        "slack_channel_history" => {
            "Use HITR to summarize recent messages in a Slack channel I choose."
        }
        "grafana_search_dashboards" => "Use HITR to find Grafana dashboards for latency.",
        "grafana_list_datasources" => "Use HITR to list Grafana data sources and their UIDs.",
        "github_list_branches" => "Use HITR to list the branches of thenicekat/hitr on GitHub.",
        "github_list_pull_requests" => {
            "Use HITR to list the open pull requests in thenicekat/hitr."
        }
        "github_get_file_contents" => "Use HITR to read README.md from thenicekat/hitr.",
        "github_list_commits" => "Use HITR to summarize the latest commit in thenicekat/hitr.",
        "github_search_repositories" => {
            "Use HITR to find the thenicekat/hitr repository on GitHub."
        }
        _ => return None,
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Filter {
    All,
    Reads,
    Full,
    Enabled,
}

impl Filter {
    fn scope(self, tools: &[PluginTool]) -> Option<Scope> {
        // Enabled is a view of current permissions, never a way to expand them.
        let group = match self {
            Self::All => ToolGroup::All,
            Self::Reads => ToolGroup::Reads,
            Self::Full => ToolGroup::Writes,
            Self::Enabled => return None,
        };
        let mut scope = Scope {
            group,
            total: 0,
            active: 0,
            new_writes: 0,
        };
        for t in tools.iter().filter(|t| group.includes(t.kind)) {
            scope.total += 1;
            scope.active += usize::from(t.enabled);
            scope.new_writes += usize::from(!t.enabled && t.kind == ToolKind::Full);
        }
        Some(scope)
    }

    fn matches(self, t: &PluginTool) -> bool {
        match self {
            Self::All => true,
            Self::Reads => ToolGroup::Reads.includes(t.kind),
            Self::Full => ToolGroup::Writes.includes(t.kind),
            Self::Enabled => t.enabled,
        }
    }
}

#[component]
pub(super) fn ToolList(
    provider: Provider,
    revision: u32,
    busy: bool,
    on_run: EventHandler<Action>,
    on_toast: EventHandler<String>,
) -> Element {
    let mut loaded = use_signal(|| None::<u32>);
    let mut tools = use_signal(Vec::<PluginTool>::new);
    let mut error = use_signal(|| None::<String>);
    let mut filter = use_signal(|| Filter::All);
    let mut query = use_signal(String::new);
    let mut confirm = use_signal(|| None::<(u32, Change)>);
    let mut fetch = use_resource(use_reactive((&revision,), move |_| async move {
        match api::plugin_tools(provider).await {
            Ok(entries) => {
                tools.set(entries);
                loaded.set(Some(revision));
                error.set(None);
            }
            Err(message) => error.set(Some(message)),
        }
    }));
    let busy = busy || loaded() != Some(revision);
    let data = tools.read();
    let enabled = data.iter().filter(|t| t.enabled).count();
    let total = data.len();
    let reads = data.iter().filter(|t| Filter::Reads.matches(t)).count();
    let scope = filter().scope(&data);
    let term = query.read().trim().to_lowercase();
    let mut page = use_signal(|| 0usize);
    let change_page = use_callback(move |index| {
        page.set(index);
        confirm.set(None);
        document::eval(
            "requestAnimationFrame(()=>{const el=document.querySelector('.plugin-heading');if(el && el.getBoundingClientRect().top<60){el.scrollIntoView({block:'start'});el.focus({preventScroll:true})}})",
        );
    });
    let reset_results = use_callback(move |()| {
        page.set(0);
        confirm.set(None);
        document::eval(
            "requestAnimationFrame(()=>{const h=document.querySelector('.plugin-heading');if(h && h.getBoundingClientRect().bottom<48)h.scrollIntoView({block:'start'})})",
        );
    });
    let matches: Vec<_> = data
        .iter()
        .filter(|t| {
            filter().matches(t)
                && (term.is_empty()
                    || t.name.to_lowercase().contains(&term)
                    || tool_label(&t.name).to_lowercase().contains(&term)
                    || t.description.to_lowercase().contains(&term))
        })
        .collect();
    let count = matches.len();
    let range = page_range(count, page());
    let start = range.start;
    let end = range.end;
    rsx! {
        section { class: "plugin-tools",
            if let Some(message) = error() {
                p { class: "plugin-error", role: "alert", "{message}" }
                button { class: "btn ghost", onclick: move |_| fetch.restart(), "Retry" }
            } else if total == 0 {
                p { role: "status", "Loading tools…" }
            } else {
                div { class: "plugin-heading", tabindex: "-1",
                    h3 { "{total} {provider.name()} tools" }
                    button {
                        class: "btn icon refresh-tools",
                        title: "Refresh {provider.name()} tools",
                        aria_label: "Refresh {provider.name()} tools",
                        disabled: busy,
                        onclick: move |_| {
                            confirm.set(None);
                            on_run.call(Action::Refresh(revision));
                        },
                        Icon { symbol: Symbol::Refresh }
                    }
                    Pager {
                        start,
                        end,
                        count,
                        on_page: change_page,
                    }
                }
                p { class: "tool-hint",
                    "All local agents can use enabled tools without asking again."
                }
                div { class: "tool-filters",
                    label { class: "plugin-search",
                        Icon { symbol: Symbol::Search }
                        input {
                            r#type: "search",
                            aria_label: "Filter {provider.name()} tools",
                            placeholder: "Find a tool",
                            value: query,
                            oninput: move |e| {
                                query.set(e.value());
                                reset_results.call(());
                            },
                        }
                    }
                    nav { class: "tool-scopes", aria_label: "Filter tools",
                        for (scope, title, n) in [
                            (Filter::All, "All", total),
                            (Filter::Reads, "Read-only", reads),
                            (Filter::Full, "May write", total - reads),
                            (Filter::Enabled, "Enabled", enabled),
                        ]
                        {
                            button {
                                aria_pressed: filter() == scope,
                                onclick: move |_| {
                                    filter.set(scope);
                                    reset_results.call(());
                                },
                                "{title}"
                                small { "{n}" }
                            }
                        }
                    }
                }
                if let Some(group) = scope.filter(|s| s.total > 0) {
                    div { class: "bulk-row",
                        strong { "{group.label()}" }
                        span { "{group.active} of {group.total} on" }
                        button {
                            class: "plugin-switch bulk-switch",
                            role: "checkbox",
                            aria_checked: group.checked(),
                            aria_label: "{group.label()}",
                            aria_haspopup: "dialog",
                            disabled: busy,
                            onclick: move |_| confirm.set(Some((revision, Change::Group(group)))),
                        }
                    }
                }
                if matches.is_empty() {
                    p { class: "plugin-empty", role: "status",
                        if filter() == Filter::Enabled && enabled == 0 {
                            "No tools enabled yet."
                        } else {
                            "No matching tools."
                        }
                    }
                }
                for tool in matches[range].iter().copied() {
                    {
                        let name = tool.name.clone();
                        let label = tool_label(&name);
                        let enabled = tool.enabled;
                        let may_write = tool.kind == ToolKind::Full;
                        rsx! {
                            div { class: "plugin-tool", key: "{tool.name}",
                                details {
                                    summary {
                                        Icon { symbol: Symbol::Back }
                                        span { "{label}" }
                                        if may_write && filter() != Filter::Full {
                                            small { class: "plugin-risk", "{access_label(tool)}" }
                                        }
                                    }
                                    div { class: "tool-info",
                                        code { "{tool.name}" }
                                        if !may_write {
                                            small { class: "plugin-read", "{access_label(tool)}" }
                                        }
                                        if !tool.description.is_empty() {
                                            p { "{tool.description}" }
                                        }
                                        if let Some(text) = sample_prompt(tool) {
                                            button {
                                                class: "plugin-prompt",
                                                title: "Copy prompt",
                                                onclick: move |_| copy_to_clipboard(text, "Prompt copied", on_toast),
                                                "{text}"
                                                Icon { symbol: Symbol::Copy }
                                            }
                                        }
                                    }
                                }
                                button {
                                    class: "plugin-switch",
                                    role: "switch",
                                    aria_checked: enabled,
                                    aria_label: "{label}",
                                    disabled: busy,
                                    onclick: move |_| {
                                        if !enabled && may_write {
                                            confirm
                                                .set(
                                                    Some((
                                                        revision,
                                                        Change::Tool {
                                                            name: name.clone(),
                                                            label: label.clone(),
                                                        },
                                                    )),
                                                );
                                        } else {
                                            on_run
                                                .call(Action::Share {
                                                    name: name.clone(),
                                                    enabled: !enabled,
                                                    revision,
                                                    confirmed: false,
                                                })
                                        }
                                    },
                                }
                            }
                        }
                    }
                }
                if let Some((_, change)) = confirm().filter(|(rev, _)| *rev == revision && !busy) {
                    bulk::ConfirmAccess {
                        change,
                        revision,
                        on_run,
                        on_cancel: move |_| confirm.set(None),
                    }
                }
                Pager {
                    start,
                    end,
                    count,
                    on_page: change_page,
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paging_covers_every_tool_and_shrinks_with_the_enabled_filter() {
        assert_eq!(page_range(0, 0), 0..0);
        for count in [1usize, PAGE_SIZE, PAGE_SIZE + 1, 89, 158] {
            let rows = (0..count.div_ceil(PAGE_SIZE))
                .flat_map(|page| page_range(count, page))
                .collect::<Vec<_>>();
            assert_eq!(rows, (0..count).collect::<Vec<_>>());
        }
        assert_eq!(page_range(PAGE_SIZE, 1), 0..PAGE_SIZE);
    }

    #[test]
    fn provider_names_are_readable_without_changing_tool_ids() {
        assert_eq!(tool_label("grafana_query_loki"), "Query Loki");
        assert_eq!(tool_label("github_get_me"), "Get my GitHub profile");
        assert_eq!(
            tool_label("github_actions_run_trigger"),
            "Trigger a GitHub Actions run"
        );
        assert_eq!(
            tool_label("github_noodle_get_doc_html"),
            "Noodle · Get document HTML"
        );
        assert_eq!(
            tool_label("github_pull_request_read"),
            "Read a pull request"
        );
        assert_eq!(
            tool_label("github_list_pull_requests"),
            "List pull requests"
        );
    }

    #[test]
    fn prompts_only_suggest_enabled_restricted_reads() {
        let mut t = PluginTool {
            name: "github_list_branches".into(),
            enabled: false,
            kind: ToolKind::Read,
            description: String::new(),
        };
        assert_eq!(sample_prompt(&t), None);
        t.enabled = true;
        assert!(sample_prompt(&t).unwrap().contains("thenicekat/hitr"));
        t.kind = ToolKind::Full;
        assert_eq!(sample_prompt(&t), None);
    }

    #[test]
    fn bulk_scope_counts_the_full_category_even_when_some_rows_are_hidden() {
        let tools: Vec<_> = (0..51)
            .map(|i| PluginTool {
                name: format!("tool_{i}"),
                enabled: i < 26,
                kind: if i < 35 {
                    ToolKind::Read
                } else {
                    ToolKind::Full
                },
                description: String::new(),
            })
            .collect();
        assert_eq!(page_range(51, 1), 25..50);
        assert_eq!(page_range(51, 2), 50..51);
        let all = Filter::All.scope(&tools).unwrap();
        assert_eq!(
            (all.total, all.active, all.new_writes, all.checked()),
            (51, 26, 16, "mixed")
        );
        assert_eq!(
            Filter::Reads.scope(&tools).unwrap(),
            Scope {
                group: ToolGroup::Reads,
                total: 35,
                active: 26,
                new_writes: 0
            }
        );
        assert_eq!(Filter::Full.scope(&tools).unwrap().checked(), "false");
        assert_eq!(Filter::All.scope(&tools[..26]).unwrap().checked(), "true");
        assert!(Filter::Enabled.scope(&tools).is_none());
        assert_eq!(
            tools.iter().filter(|t| Filter::Enabled.matches(t)).count(),
            26
        );
    }

    #[test]
    fn tool_filters_separate_risk_and_grants() {
        let mut t = PluginTool {
            name: "demo".into(),
            enabled: false,
            kind: ToolKind::Read,
            description: String::new(),
        };
        assert!(!Filter::Enabled.matches(&t) && Filter::Reads.matches(&t));
        assert_eq!(access_label(&t), "Read-only");
        t.enabled = true;
        t.kind = ToolKind::Full;
        assert_eq!(access_label(&t), "May write");
        assert!(
            Filter::Full.matches(&t) && Filter::Enabled.matches(&t) && !Filter::Reads.matches(&t)
        );
    }
}
