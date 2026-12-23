use crate::{api, types::*};
use dioxus::prelude::*;
use std::collections::BTreeSet;

struct Setup {
    settings: AgentSettings,
    name: &'static str,
    plugins: Vec<PluginStatus>,
}

async fn setup() -> Result<Setup, String> {
    let settings = api::agent_settings().await?;
    let name = match settings.selected {
        Some(AgentCli::Codex) => "Codex",
        Some(AgentCli::Claude) => "Claude Code",
        None => return Err("Choose and save an AI provider in Agent Access first.".into()),
    };
    if !api::vault_status().await?.unlocked {
        return Err("Unlock the vault before reading plugin data.".into());
    }
    let help = api::mcp_help().await?;
    if !help.enabled {
        return Err("Enable MCP in Agent Access to use approved plugin tools.".into());
    }
    let plugins = help
        .plugins
        .into_iter()
        .filter(|p| p.connected && !p.provider.coming_soon())
        .collect();
    Ok(Setup {
        settings,
        name,
        plugins,
    })
}

#[component]
pub(super) fn Suggestions(
    mut drafts: Signal<Option<Vec<Suggestion>>>,
    saving: bool,
    save_error: Option<String>,
    on_accept: EventHandler<Suggestion>,
    on_close: EventHandler<()>,
) -> Element {
    let mut sources = use_resource(setup);
    let mut selected = use_signal(BTreeSet::<Provider>::new);
    let mut prompt = use_signal(|| {
        "Find outstanding commitments, review requests and tasks I need to follow up on."
            .to_string()
    });
    let mut running = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    rsx! {
        div { class: "modal-bg",
            section { class: "modal suggestions",
                div { class: "suggestion-heading",
                    h3 { "Suggested notes" }
                    if running() {
                        button { class: "btn ghost small", onclick: move |_| {
                            spawn(async move {
                                if let Err(message) = api::cancel_suggestions().await { error.set(Some(message)); }
                            });
                        }, "Cancel" }
                    } else {
                        button { class: "btn ghost small", disabled: saving,
                            onclick: move |_| on_close.call(()), "Done" }
                    }
                }
                if let Some(items) = drafts() {
                    if items.is_empty() {
                        p { role: "status", "No suggestions to review." }
                    } else {
                        p { class: "muted", "Check the source and edit each task before saving. Done discards any remaining suggestions." }
                        for (index, item) in items.into_iter().enumerate() {
                            article { key: "{index}", class: "suggestion",
                                input { aria_label: "Task", maxlength: 120, value: "{item.title}", disabled: saving,
                                    oninput: move |event| {
                                        if let Some(row) = drafts.write().as_mut().and_then(|rows|rows.get_mut(index)) {
                                            row.title = event.value();
                                        }
                                    }
                                }
                                textarea { aria_label: "Context", maxlength: 320, value: "{item.reason}", rows: 2, disabled: saving,
                                    oninput: move |event| {
                                        if let Some(row) = drafts.write().as_mut().and_then(|rows|rows.get_mut(index)) {
                                            row.reason = event.value();
                                        }
                                    }
                                }
                                div { class: "suggestion-actions",
                                    if let Some(url) = item.url.clone() {
                                        button { class: "btn small ghost source-link", title: "{url}",
                                            onclick: move |_| {
                                                let url = url.clone();
                                                spawn(async move {
                                                    if let Err(message) = api::open_note_link(&url).await { error.set(Some(message)); }
                                                });
                                            },
                                            "Open in {item.source.name()} ↗"
                                        }
                                    } else {
                                        span { class: "source-link", "{item.source.name()}" }
                                    }
                                    button { class: "btn small ghost", disabled: saving, onclick: move |_| {
                                        if let Some(rows) = drafts.write().as_mut() { rows.remove(index); }
                                    }, "Dismiss" }
                                    button { class: "btn small primary", disabled: saving || item.title.trim().is_empty(),
                                        onclick: move |_| on_accept.call(item.clone()), "Accept as note" }
                                }
                            }
                        }
                    }
                    if let Some(message) = save_error { p { class: "error", role: "alert", "{message}" } }
                } else {
                    if *sources.state().read() == UseResourceState::Pending {
                        p { role: "status", "Checking connected plugins…" }
                    } else {
                        match &*sources.read() {
                            Some(Err(message)) => rsx! { p { role: "alert", "{message}" } },
                            Some(Ok(config)) if config.plugins.is_empty() => rsx! {
                                p { class: "muted", "Connect a plugin in Plugins and enable at least one read-only tool." }
                            },
                            Some(Ok(config)) => {
                                let settings = config.settings.clone();
                                let revision = config.plugins[0].revision;
                                let available: BTreeSet<_> = config.plugins.iter()
                                    .filter(|p| p.enabled_reads > 0).map(|p| p.provider).collect();
                                let all = available == *selected.read();
                                rsx! {
                                    label { r#for: "suggestion-prompt", "What should {config.name} look for?" }
                                    textarea {
                                        id: "suggestion-prompt", rows: 3, maxlength: 1200,
                                        disabled: running(), value: "{prompt}",
                                        oninput: move |e| prompt.set(e.value()),
                                    }
                                    div { class: "suggestion-heading",
                                        strong { "Connected plugins" }
                                        if available.len() > 1 {
                                            button { class: "btn small ghost", disabled: running(),
                                                onclick: move |_| selected.set(if all { BTreeSet::new() } else { available.clone() }),
                                                if all { "Clear selection" } else { "Select all" }
                                            }
                                        }
                                    }
                                    div { class: "suggestion-plugins",
                                        for plugin in &config.plugins {
                                            {
                                                let id = plugin.provider;
                                                let count = plugin.enabled_reads;
                                                rsx! {
                                                    label { class: "suggestion-source", key: "{id.key()}",
                                                        input {
                                                            r#type: "checkbox", aria_label: id.name(),
                                                            disabled: count == 0 || running(),
                                                            checked: selected.read().contains(&id),
                                                            onchange: move |e| {
                                                                if e.checked() { selected.write().insert(id); }
                                                                else { selected.write().remove(&id); }
                                                            },
                                                        }
                                                        "{id.name()}"
                                                        small {
                                                            if count == 0 { "Enable reads in Plugins" }
                                                            else if count == 1 { "1 read-only tool" }
                                                            else { "{count} read-only tools" }
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                    p { class: "muted",
                                        "{config.name} can request up to 12 reads from your selection. Your prompt and private results may be sent to the model and count toward your plan."
                                        if config.name == "Codex" { " Codex may include global instructions." }
                                    }
                                    div { class: "modal-actions",
                                        button { class: "primary",
                                            disabled: running() || selected.read().is_empty() || prompt.read().trim().is_empty(),
                                            onclick: move |_| {
                                                if *running.peek() { return; }
                                                error.set(None);
                                                running.set(true);
                                                let request = SuggestionRequest {
                                                    settings: settings.clone(), revision,
                                                    providers: selected.read().iter().copied().collect(),
                                                    prompt: prompt().trim().to_owned(),
                                                };
                                                spawn(async move {
                                                    match api::suggest_notes(request).await {
                                                        Ok(items) => drafts.set(Some(items)),
                                                        Err(message) => error.set(Some(message)),
                                                    }
                                                    running.set(false);
                                                });
                                            },
                                            if running() { "Finding suggestions…" } else { "Generate suggestions" }
                                        }
                                    }
                                }
                            },
                            None => rsx! {},
                        }
                        if !running() && (error.read().is_some() || sources.read().as_ref().is_some_and(|r| r.as_ref().map_or(true, |c| c.plugins.iter().all(|p| p.enabled_reads == 0)))) {
                            button { class: "btn small ghost", onclick: move |_| {
                                selected.write().clear();
                                error.set(None);
                                sources.restart();
                            }, "Refresh plugins" }
                        }
                    }
                }
                if let Some(message) = error() { p { class: "error", role: "alert", "{message}" } }
            }
        }
    }
}
