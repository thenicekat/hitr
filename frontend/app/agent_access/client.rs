use super::*;

#[component]
pub(super) fn ClientSetup(config: String, codex: Option<String>) -> Element {
    let mut config_open = use_signal(|| false);
    let mut use_codex = use_signal(|| false);
    let mut copy_result = use_signal(|| None::<bool>);
    let config = if use_codex() {
        codex.as_ref().unwrap_or(&config)
    } else {
        &config
    };
    rsx! {
        section { class: "mcp-setup",
            div { class: "mcp-config",
                div { class: "mcp-config-bar",
                    button {
                        class: "btn mcp-disclosure",
                        aria_expanded: *config_open.read(),
                        aria_controls: "mcp-config-json",
                        onclick: move |_| config_open.toggle(),
                        span { class: "mcp-chevron", aria_hidden: "true" }
                        "Connect your agent"
                    }
                    if codex.is_some() {
                        select {
                            aria_label: "Agent configuration format",
                            value: if use_codex() { "codex" } else { "json" },
                            onchange: move |e| {
                                use_codex.set(e.value() == "codex");
                                copy_result.set(None);
                                config_open.set(true);
                            },
                            option { value: "json", "JSON" }
                            option { value: "codex", "Codex" }
                        }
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
            p { class: "mcp-hint",
                if use_codex() {
                    "Add this to " code { "~/.codex/config.toml" } " and restart Codex."
                } else {
                    "Copy into your agent’s MCP settings. Restart the agent to refresh its tools."
                }
            }
        }
    }
}
