use super::*;
use crate::icons::{Icon, Symbol};

#[component]
pub(super) fn Providers() -> Element {
    let mut settings = use_resource(api::agent_settings);
    rsx! {
        section { class: "ai-providers", aria_label: "AI providers",
            match &*settings.read() {
                None => rsx! { span { role: "status", "Loading AI providers…" } },
                Some(Err(error)) => rsx! {
                    p { class: "mcp-error", role: "alert", "{error}" }
                    button { class: "btn small", onclick: move |_| settings.restart(), "Retry" }
                },
                Some(Ok(initial)) => rsx! { ProviderForm { initial: initial.clone() } },
            }
        }
    }
}

#[component]
fn ProviderForm(initial: AgentSettings) -> Element {
    let mut saved = use_signal(|| initial.clone());
    let mut draft = use_signal(|| initial);
    let mut busy = use_signal(|| false);
    let mut feedback = use_signal(|| None::<Result<&'static str, String>>);
    let mut custom = use_signal(|| false);
    let selected = draft.read().selected;
    let changed = *saved.read() != *draft.read();
    rsx! {
        div { class: "ai-heading",
            strong { Icon { symbol: Symbol::Terminal } "AI provider" }
            div { class: "appearance", role: "group", aria_label: "Select AI provider",
                for (agent, label) in [(None, "Off"), (Some(AgentCli::Codex), "Codex"), (Some(AgentCli::Claude), "Claude Code")] {
                    button {
                        aria_pressed: selected == agent,
                        disabled: busy(),
                        onclick: move |_| {
                            if selected != agent {
                                custom.set(false);
                                draft.set(AgentSettings { selected: agent, ..saved() });
                            }
                            feedback.set(None);
                        },
                        "{label}"
                    }
                }
            }
        }
        if let Some(agent) = selected {
            Connection {
                key: "{agent:?}", agent, busy, feedback, draft, changed, custom,
            }
        } else {
            p { class: "mcp-hint", "Choose a provider to suggest notes from connected plugins. MCP access stays the same." }
        }
        if changed {
            div { class: "ai-actions",
                button { class: "btn small ghost", disabled: busy(),
                    onclick: move |_| {
                        custom.set(false);
                        draft.set(saved());
                        feedback.set(None);
                    },
                    "Cancel"
                }
                button { class: "btn small primary",
                    disabled: busy() || (custom() && selected.is_some_and(|agent| draft.read().model(agent).trim().is_empty())),
                    onclick: move |_| {
                        busy.set(true);
                        feedback.set(None);
                        let mut settings = draft();
                        if let Some(agent) = settings.selected {
                            let model = settings.model_mut(agent);
                            *model = model.trim().to_owned();
                        }
                        spawn(async move {
                            match api::save_agent_settings(settings.clone()).await {
                                Ok(()) => {
                                    custom.set(false);
                                    draft.set(settings.clone());
                                    saved.set(settings);
                                    feedback.set(Some(Ok("Provider settings saved.")));
                                }
                                Err(error) => feedback.set(Some(Err(error))),
                            }
                            busy.set(false);
                        });
                    },
                    "Save provider"
                }
            }
        }
        match &*feedback.read() {
            Some(Ok(message)) => rsx! { p { class: "mcp-status mcp-status-ready", role: "status", "{message}" } },
            Some(Err(error)) => rsx! { p { class: "mcp-error", role: "alert", "{error}" } },
            None => rsx! {},
        }
    }
}

#[component]
fn Connection(
    agent: AgentCli,
    draft: Signal<AgentSettings>,
    mut busy: Signal<bool>,
    mut feedback: Signal<Option<Result<&'static str, String>>>,
    changed: bool,
    custom: Signal<bool>,
) -> Element {
    let mut status = use_resource(move || api::agent_status(agent));
    let (name, login) = match agent {
        AgentCli::Codex => ("Codex", "codex login"),
        AgentCli::Claude => ("Claude Code", "claude auth login"),
    };
    let pending = *status.state().read() == UseResourceState::Pending;
    let result = status.read();
    let (state, label) = match result.as_ref() {
        _ if pending => ("off", "Checking sign-in…"),
        Some(Ok(AgentStatus::Missing)) => ("off", "CLI not found"),
        Some(Ok(AgentStatus::SignedOut)) => ("paused", "Signed out"),
        Some(Ok(AgentStatus::SignedIn)) => ("ready", "Signed in"),
        _ => ("failed", "Status unavailable"),
    };
    rsx! {
        div { class: "ai-connection",
            div { class: "mcp-status mcp-status-{state}", role: "status",
                span { class: "mcp-status-dot", aria_hidden: "true" }
                "{label}"
                button { class: "btn icon ghost", aria_label: "Refresh sign-in", title: "Refresh sign-in",
                    disabled: busy() || pending,
                    onclick: move |_| {
                        feedback.set(None);
                        status.restart();
                    },
                    Icon { symbol: Symbol::Refresh }
                }
            }
            if state == "ready" {
                ModelPicker { agent, draft, busy, feedback, custom }
            }
            if state == "ready" && !changed {
                button {
                    class: "btn small", disabled: busy(),
                    title: "Sends a test prompt that may count toward your plan.",
                    onclick: move |_| {
                        busy.set(true);
                        feedback.set(None);
                        spawn(async move {
                            feedback.set(Some(api::test_agent().await.map(|_| "Connection verified.")));
                            busy.set(false);
                        });
                    },
                    if busy() { "Testing…" } else { "Test connection" }
                }
            }
        }
        if !pending {
            match result.as_ref() {
                Some(Ok(AgentStatus::Missing)) => rsx! {
                    p { class: "mcp-hint", "Install the {name} CLI in ~/.local/bin or with Homebrew, then refresh." }
                },
                Some(Ok(AgentStatus::SignedOut)) => rsx! {
                    p { class: "mcp-hint", "Run " code { "{login}" } " in Terminal, then refresh sign-in." }
                },
                Some(Err(error)) => rsx! { p { class: "mcp-error", role: "alert", "{error}" } },
                Some(Ok(AgentStatus::SignedIn)) | None => rsx! {},
            }
        }
    }
}

#[component]
fn ModelPicker(
    agent: AgentCli,
    mut draft: Signal<AgentSettings>,
    busy: Signal<bool>,
    mut feedback: Signal<Option<Result<&'static str, String>>>,
    mut custom: Signal<bool>,
) -> Element {
    let catalog = use_resource(move || api::agent_models(agent));
    let result = catalog.read();
    let models = result
        .as_ref()
        .and_then(|r| r.as_deref().ok())
        .unwrap_or_default();
    let model = draft.read().model(agent).to_owned();
    let unlisted = !model.is_empty() && !models.iter().any(|m| m.id == model);
    rsx! {
        div { class: "ai-model",
            label { r#for: "agent-model", "Model" }
            select {
                id: "agent-model",
                disabled: busy(),
                onchange: move |e| {
                    let value = e.value();
                    custom.set(value == "*");
                    if value != "*" {
                        *draft.write().model_mut(agent) = value;
                    }
                    feedback.set(None);
                },
                option { value: "", selected: !custom() && model.is_empty(), "Default model" }
                if result.is_none() {
                    option { disabled: true, "Loading models…" }
                }
                for item in models {
                    option {
                        key: "{item.id}", value: "{item.id}",
                        selected: !custom() && model == item.id,
                        "{item.name}"
                    }
                }
                if unlisted && !custom() {
                    option { value: "{model}", selected: true, "{model}" }
                }
                option { value: "*", selected: custom(), "Custom model…" }
            }
            if custom() {
                input {
                    aria_label: "Custom model ID", placeholder: "Model ID", maxlength: 128,
                    spellcheck: "false", disabled: busy(), value: "{model}",
                    onmounted: move |el| async move { let _ = el.data().set_focus(true).await; },
                    oninput: move |e| {
                        *draft.write().model_mut(agent) = e.value();
                        feedback.set(None);
                    }
                }
            }
        }
        if let Some(Err(_)) = &*result {
            p { class: "mcp-hint ai-model-error", role: "status",
                "Model list unavailable. Refresh sign-in, use the default or enter a custom ID."
            }
        }
    }
}
