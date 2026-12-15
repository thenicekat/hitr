use crate::{api, types::*};
use dioxus::prelude::*;
use std::future::Future;
use wasm_bindgen_futures::JsFuture;

#[derive(Clone, Copy)]
pub(super) struct McpSettings {
    pub status: Resource<Result<Option<McpHelp>, String>>,
    pub saving: Signal<bool>,
    pub error: Signal<Option<String>>,
}

impl McpSettings {
    pub(super) fn save(
        mut self,
        change: impl Future<Output = Result<(), String>> + 'static,
        on_saved: impl FnOnce() + 'static,
    ) {
        if *self.saving.peek() {
            return;
        }
        self.saving.set(true);
        self.error.set(None);
        spawn(async move {
            match change.await {
                Ok(()) => on_saved(),
                Err(message) => self.error.set(Some(message)),
            }
            self.status.restart();
            self.saving.set(false);
        });
    }
}

pub(super) fn use_mcp_settings(visible: Memo<bool>, root: Memo<String>) -> McpSettings {
    let mut status = use_resource(move || async move {
        if !visible() {
            return Ok(None);
        }
        // Sharing settings are scoped to the currently loaded collection.
        let _ = root();
        api::mcp_help().await.map(Some)
    });
    let saving = use_signal(|| false);
    use_future(move || async move {
        loop {
            gloo_timers::future::TimeoutFuture::new(5000).await;
            if *visible.peek() && !*saving.peek() {
                status.restart();
            }
        }
    });

    McpSettings {
        status,
        saving,
        error: use_signal(|| None),
    }
}

#[component]
pub(super) fn AgentAccess(
    visible: bool,
    calls: Signal<Vec<AgentCall>>,
    mut show_activity: Signal<bool>,
    vault_locked: bool,
    collection_root: String,
    children: Element,
) -> Element {
    let settings = use_context::<McpSettings>();
    let mut status = settings.status;
    let saving = settings.saving;
    let mut config_open = use_signal(|| false);
    let mut copy_result = use_signal(|| None::<bool>);

    let result = status.read();
    let help = result
        .as_ref()
        .and_then(|result| result.as_ref().ok())
        .and_then(Option::as_ref);
    let enabled = help
        .filter(|help| !matches!(help.status, McpStatus::Unsupported))
        .map(|help| help.enabled);
    let (state, label) = match help.map(|help| &help.status) {
        Some(McpStatus::Ready) if vault_locked => ("paused", "Vault locked"),
        Some(McpStatus::Ready) => ("ready", "Ready"),
        Some(McpStatus::Starting) => ("paused", "Starting…"),
        Some(McpStatus::Disabled) => ("off", "Off"),
        Some(McpStatus::Error { .. }) => ("failed", "Couldn’t start"),
        Some(McpStatus::Unsupported) => ("off", "Unavailable on this platform"),
        None if matches!(*result, Some(Err(_))) => ("failed", "Status unavailable"),
        None => ("off", "Checking…"),
    };

    rsx! {
        div {
            id: "workspace-agent-access",
            class: "management-page",
            role: "tabpanel",
            aria_labelledby: "workspace-agent-access-tab",
            tabindex: "0",
            hidden: !visible,
            div { class: "management-content",
                header { class: "management-header",
                    h1 { if show_activity() { "Agent activity" } else { "Agent Access & Environments" } }
                    button {
                        class: "btn small", onclick: move |_| show_activity.toggle(),
                        if show_activity() { "Settings" }
                        else if crate::activity::pending(&calls.read()) > 0 { "Review requests" }
                        else { "Activity" }
                    }
                }
                if visible && show_activity() {
                    crate::activity::Activity { calls }
                }
                div { class: "mcp-access", hidden: show_activity(),
                    div { class: "mcp-access-row",
                        div {
                            if enabled.is_some() {
                                label { r#for: "mcp-enabled", "Enable MCP" }
                            }
                            div { class: "mcp-status mcp-status-{state}", role: "status",
                                span { class: "mcp-status-dot", aria_hidden: "true" }
                                if *saving.read() { "Saving…" } else { "{label}" }
                            }
                        }
                        if let Some(enabled) = enabled {
                            input {
                                id: "mcp-enabled",
                                class: "mcp-switch",
                                r#type: "checkbox",
                                role: "switch",
                                aria_describedby: "mcp-access-scope",
                                checked: enabled,
                                disabled: *saving.read(),
                                onchange: move |event| {
                                    let enabled = event.checked();
                                    settings.save(api::set_mcp_enabled(enabled), || {});
                                }
                            }
                        }
                    }
                    if let Some(McpStatus::Error { message }) = help.map(|help| &help.status) {
                        p { class: "mcp-error", "{message} Restart Hitr after fixing the issue." }
                    }
                    if state == "failed" || matches!(help.map(|help| &help.status), Some(McpStatus::Starting)) {
                        button { class: "btn small ghost", disabled: *saving.read(), onclick: move |_| status.restart(), "Refresh status" }
                    }
                    if let Some(error) = settings.error.read().as_ref() {
                        p { role: "alert", class: "mcp-error", "{error}" }
                    }
                    if enabled.is_some() {
                        p { id: "mcp-access-scope", class: "mcp-hint", "While the vault is unlocked, all local MCP clients can use saved requests in allowed environments." }
                        if let Some(help) = help {
                            details { class:"sharing",
                                summary { "Sharing and inputs"
                                    small {
                                        if help.full_response { "Full response on " }
                                        if help.allow_json_body { "Full JSON on" }
                                        if !help.full_response && !help.allow_json_body { "Limited" }
                                    }
                                }
                                div { class: "mcp-access-row",
                                    label { r#for: "mcp-full-response", "Share full response" }
                                    input {
                                        id: "mcp-full-response",
                                        class: "mcp-switch",
                                        r#type: "checkbox",
                                        role: "switch",
                                        aria_describedby: "mcp-full-response-scope",
                                        checked: help.full_response,
                                        disabled: *saving.read(),
                                        onchange: move |event| {
                                            let enabled = event.checked();
                                            settings.save(api::set_mcp_full_response(enabled), || {});
                                        }
                                    }
                                }
                                p { id: "mcp-full-response-scope", class: "mcp-hint",
                                    "Send the entire text response to your MCP client and LLM with known credentials and common JSON token fields replaced by [REDACTED]. Removes the 128 KiB limit. Other sensitive data may still be included. Off by default; remembered across launches."
                                }
                                if !collection_root.is_empty() && help.collection_root == collection_root {
                                    div { class: "mcp-access-row",
                                        label { r#for: "mcp-allow-json-body", "Allow full JSON bodies" }
                                        input {
                                            id: "mcp-allow-json-body",
                                            class: "mcp-switch",
                                            r#type: "checkbox",
                                            role: "switch",
                                            aria_describedby: "mcp-json-body-scope",
                                            checked: help.allow_json_body,
                                            disabled: *saving.read(),
                                            onchange: {
                                                let root = help.collection_root.clone();
                                                move |event| {
                                                    let root = root.clone();
                                                    let enabled = event.checked();
                                                    settings.save(async move {
                                                        api::set_mcp_allow_json_body(&root, enabled).await
                                                    }, || {});
                                                }
                                            }
                                        }
                                    }
                                    p { id: "mcp-json-body-scope", class: "mcp-hint",
                                        "Let MCP clients supply the entire JSON body for eligible saved requests in this collection and its allowed environments. The API validates the supplied body."
                                    }
                                }
                            }
                        }
                    }
                }
                if let Some(config) = help.and_then(|help| help.client_config.as_ref()) {
                    section { class: "mcp-setup", hidden: show_activity(),
                        div { class: "mcp-config",
                            div { class: "mcp-config-bar",
                                button {
                                    class: "btn mcp-disclosure",
                                    aria_expanded: *config_open.read(),
                                    aria_controls: "mcp-config-json",
                                    onclick: move |_| config_open.toggle(),
                                    span { class: "mcp-chevron", aria_hidden: "true" }
                                    "Client configuration"
                                }
                                span { class: "mcp-copied", role: "status",
                                    if *copy_result.read() == Some(true) { "Copied" }
                                }
                                button {
                                    class: "btn mcp-copy",
                                    aria_label: "Copy configuration",
                                    title: "Copy configuration",
                                    onclick: {
                                        let config = config.clone();
                                        move |_| {
                                            let Some(window) = web_sys::window() else {
                                                copy_result.set(Some(false));
                                                config_open.set(true);
                                                return;
                                            };
                                            let write = window.navigator().clipboard().write_text(&config);
                                            spawn(async move {
                                                let copied = JsFuture::from(write).await.is_ok();
                                                copy_result.set(Some(copied));
                                                if !copied {
                                                    config_open.set(true);
                                                }
                                            });
                                        }
                                    },
                                    span { class: "copy-icon", aria_hidden: "true" }
                                }
                            }
                            pre {
                                id: "mcp-config-json",
                                class: "mcp-snippet",
                                hidden: !*config_open.read(),
                                tabindex: "0",
                                "{config}"
                            }
                        }
                        if *copy_result.read() == Some(false) {
                            p { role: "alert", class: "mcp-error", "Copy failed. Select the JSON to copy it manually." }
                        }
                        p { class: "mcp-hint", "Paste into your MCP client’s settings, then restart the client." }
                    }
                }
                div { hidden: show_activity(), {children} }
            }
        }
    }
}
