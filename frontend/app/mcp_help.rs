use crate::{api, types::*};
use dioxus::prelude::*;
use wasm_bindgen_futures::JsFuture;

#[component]
pub fn McpHelpPanel(
    calls: Signal<Vec<AgentCall>>,
    on_unlock: EventHandler<()>,
    on_close: EventHandler<()>,
    vault_locked: bool,
    envs: Vec<Env>,
) -> Element {
    let mut show_activity = use_signal(|| crate::activity::pending(&calls.peek()) > 0);
    let mut status = use_signal(|| None::<Result<McpHelp, String>>);
    let mut config_open = use_signal(|| false);
    let mut copy_result = use_signal(|| None::<bool>);
    let mut saving = use_signal(|| false);
    let mut settings_error = use_signal(|| None::<String>);
    let mut editing = use_signal(|| None::<String>);
    let mut mode = use_signal(|| McpMode::ApprovalRequired);
    let mut minutes = use_signal(|| Some(5_u64));
    let change_access = use_callback(move |(path, access, expiry)| {
        if *saving.peek() {
            return;
        }
        saving.set(true);
        settings_error.set(None);
        spawn(async move {
            match api::set_mcp_env_access(path, access, expiry).await {
                Ok(()) => editing.set(None),
                Err(message) => settings_error.set(Some(message)),
            }
            status.set(Some(api::mcp_help().await));
            saving.set(false);
        });
    });
    let refresh = use_callback(move |()| {
        status.set(None);
        spawn(async move {
            status.set(Some(api::mcp_help().await));
        });
    });
    use_hook(move || refresh.call(()));
    use_future(move || async move {
        loop {
            gloo_timers::future::TimeoutFuture::new(5000).await;
            if !*saving.read() {
                status.set(Some(api::mcp_help().await));
            }
        }
    });

    let result = status.read();
    let help = result.as_ref().and_then(|result| result.as_ref().ok());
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
        None if result.is_none() => ("off", "Checking…"),
        None => ("failed", "Status unavailable"),
    };

    rsx! {
        aside {
            id: "mcp-help",
            class: "mcp-help", role:"dialog",aria_modal:"true",
            aria_labelledby: "mcp-help-title",
            onkeydown: move |event| {
                if event.key() == Key::Enter {
                    event.stop_propagation();
                }
                if event.key() == Key::Escape {
                    event.prevent_default();
                    on_close.call(());
                }
            },
            header { class: "mcp-panel-header",
                h2 { id: "mcp-help-title", if show_activity() { "Agent activity" } else { "Agent access" } }
                button {
                    class: "btn small ghost mcp-view", onclick: move |_| show_activity.toggle(),
                    if show_activity() { "Settings" }
                    else if crate::activity::pending(&calls.read()) > 0 { "Review requests" }
                    else { "Activity" }
                }
                button {
                    class: "btn icon mcp-close",
                    aria_label: "Close MCP",
                    title: "Close",
                    onmounted: move |element| async move {
                        let _ = element.data().set_focus(true).await;
                    },
                    onclick: move |_| on_close.call(()),
                    "×"
                }
            }
            if show_activity() {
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
                                saving.set(true);
                                settings_error.set(None);
                                spawn(async move {
                                    if let Err(error) = api::set_mcp_enabled(enabled).await {
                                        settings_error.set(Some(error));
                                    }
                                    status.set(Some(api::mcp_help().await));
                                    saving.set(false);
                                });
                            }
                        }
                    }
                }
                if let Some(McpStatus::Error { message }) = help.map(|help| &help.status) {
                    p { class: "mcp-error", "{message} Restart Hitr after fixing the issue." }
                }
                if state == "failed" || matches!(help.map(|help| &help.status), Some(McpStatus::Starting)) {
                    button { class: "btn small ghost", disabled: *saving.read(), onclick: move |_| refresh.call(()), "Refresh status" }
                }
                if let Some(error) = settings_error.read().as_ref() {
                    p { role: "alert", class: "mcp-error", "{error}" }
                }
                if enabled.is_some() {
                    p { id: "mcp-access-scope", class: "mcp-hint", "While the vault is unlocked, all local MCP clients can use saved requests in allowed environments." }
                    if let Some(help) = help {
                        if let Some(error) = &help.allowed_envs_error {
                            p { role: "alert", class: "mcp-error", "MCP requests are blocked because restrictions could not be loaded: {error}" }
                        }
                        if vault_locked {
                            button { class: "btn small", onclick: move |_| on_unlock.call(()), "Unlock to view environments…" }
                        } else { fieldset { class: "mcp-environments",
                            disabled: *saving.read() || help.allowed_envs_error.is_some(),
                            legend { "Environment access" }
                            if envs.is_empty() {
                                p { class: "mcp-hint", "Load a collection to choose environments." }
                            }
                            for env in envs.iter() {
                                {
                                    let name = env.name.clone();
                                    let path = env.path.clone();
                                    let grant = help.allowed_envs.get(&path).copied();
                                    let open = editing.read().as_ref() == Some(&path);
                                    let edit_path = path.clone();
                                    let revoke_path = path.clone();
                                    rsx! {
                                        div { key: "{path}", class: "mcp-env",
                                            div { class: "mcp-env-heading",
                                                div {
                                                    strong { "data-production":"{super::is_production(&name)}", "{name}" }
                                                    if let Some(grant) = grant {
                                                        div { class: "mcp-env-summary","data-unrestricted":grant.mode==McpMode::FullyApproved,
                                                            "{grant.mode.label()} · "
                                                            if let Some(left) = grant.seconds_left {
                                                                "{left / 60}m {left % 60}s left"
                                                            } else { "Until revoked" }
                                                        }
                                                    }
                                                }
                                                button {
                                                    class: "btn small ghost",
                                                    aria_expanded: open,
                                                    aria_label: if open { format!("Cancel changes for {name}") } else if grant.is_some() { format!("Edit access for {name}") } else { format!("Set access for {name}") },
                                                    onclick: move |_| {
                                                        settings_error.set(None);
                                                        if open { editing.set(None); return; }
                                                        mode.set(grant.map_or(McpMode::ApprovalRequired, |g| g.mode));
                                                        minutes.set(if grant.is_some_and(|g| g.seconds_left.is_none()) { None } else { Some(5) });
                                                        editing.set(Some(edit_path.clone()));
                                                    },
                                                    if open { "Cancel" } else if grant.is_some() { "Edit" } else { "Set access" }
                                                }
                                                if grant.is_some() {
                                                    button {
                                                        class: "btn small ghost", aria_label: "Revoke access for {name}",
                                                        onclick: move |_| change_access.call((revoke_path.clone(), None, None)),
                                                        "Revoke"
                                                    }
                                                }
                                            }
                                            if open {
                                                div { class: "mcp-modes", role: "group", aria_label: "Approval mode for {name}",
                                                    for option in [McpMode::ApprovalRequired, McpMode::FullyApproved] {
                                                        button {
                                                            r#type: "button", aria_pressed: mode() == option,
                                                            onclick: move |_| mode.set(option),
                                                            "{option.label()}"
                                                        }
                                                    }
                                                }
                                                p { class: "mcp-hint", "data-unrestricted":mode()==McpMode::FullyApproved,
                                                    if mode() == McpMode::ApprovalRequired {
                                                        "Review every request, including GET and HEAD. Unanswered requests expire after 60 seconds."
                                                    } else {
                                                        "All local clients can run saved requests without asking, including writes and deletes."
                                                    }
                                                }
                                                div { class: "mcp-expiry",
                                                    label { r#for: "mcp-expiry", "Expires" }
                                                    select {
                                                        id: "mcp-expiry",
                                                        value: minutes().map_or_else(|| "never".to_owned(), |n| n.to_string()),
                                                        onchange: move |event| match event.value().as_str() {
                                                            "never" => minutes.set(None),
                                                            value => if let Ok(n) = value.parse() { minutes.set(Some(n)); },
                                                        },
                                                        option { value: "5", "In 5 minutes" }
                                                        option { value: "10", "In 10 minutes" }
                                                        option { value: "30", "In 30 minutes" }
                                                        option { value: "60", "In 1 hour" }
                                                        option { value: "never", "Until revoked" }
                                                    }
                                                    button {
                                                        class: "btn small primary",
                                                        onclick: move |_| change_access.call((path.clone(), Some(mode()), minutes())),
                                                        if grant.is_some() { "Save" } else { "Grant access" }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        }
                        p { class: "mcp-hint", "Grants cover every saved request in this collection. A fixed URL can still point to another server." }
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
                                    saving.set(true);
                                    settings_error.set(None);
                                    spawn(async move {
                                        if let Err(error) = api::set_mcp_full_response(enabled).await {
                                            settings_error.set(Some(error));
                                        }
                                        status.set(Some(api::mcp_help().await));
                                        saving.set(false);
                                    });
                                }
                            }
                        }
                        p { id: "mcp-full-response-scope", class: "mcp-hint",
                            "Send the entire text response to your MCP client and LLM with known credentials and common JSON token fields replaced by [REDACTED]. Removes the 128 KiB limit. Other sensitive data may still be included. Off by default; remembered across launches."
                        }
                        if !help.collection_root.is_empty() {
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
                                            saving.set(true);
                                            settings_error.set(None);
                                            spawn(async move {
                                                if let Err(error) = api::set_mcp_allow_json_body(&root, enabled).await {
                                                    settings_error.set(Some(error));
                                                }
                                                status.set(Some(api::mcp_help().await));
                                                saving.set(false);
                                            });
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
        }
    }
}

impl McpMode {
    fn label(self) -> &'static str {
        match self {
            Self::FullyApproved => "Fully approved",
            Self::ApprovalRequired => "Approval required",
        }
    }
}
