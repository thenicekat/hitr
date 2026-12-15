//! Keep response rendering independent of edits to the next request.
use super::{api, body_size, copy_to_clipboard, format_time, json_tree::JsonTree};
use crate::{
    icons::{Icon, Symbol},
    types::FiredResponse,
};
use dioxus::prelude::*;

#[component]
pub(super) fn Response(
    response: Signal<Option<FiredResponse>>,
    mut history: Signal<Vec<FiredResponse>>,
    selected_req: Signal<Option<String>>,
    response_revision: u64,
    firing: bool,
    has_url: bool,
    on_example: EventHandler<()>,
    on_select: EventHandler<FiredResponse>,
    on_error: EventHandler<String>,
    on_toast: EventHandler<String>,
) -> Element {
    let current = response.read();
    let entries = history.read();
    let mut headers_open = use_signal(|| false);
    let mut search_open = use_signal(|| false);
    use_effect(use_reactive((&response_revision,), move |_| {
        headers_open.set(false);
        search_open.set(false);
    }));
    rsx! {
        section {
            class: "response-body",
            aria_label: "Response",
            aria_busy: firing,
            div { class: "response-heading",
                strong { "Response" }
                if let Some(resp) = current.as_ref() {
                    span {
                        class: "status-code s{resp.status / 100}xx",
                        role: "status",
                        key: "{response_revision}",
                        "{resp.status} {resp.status_text}"
                    }
                    span { class: "latency", "{resp.latency_ms} ms" }
                    span { class: "response-size", title: "Displayed body size",
                        "{body_size(resp.body.len())}"
                    }
                }
                details { class: "history-menu",
                    summary { title: "Response history",
                        Icon { symbol: Symbol::History }
                        "History"
                        Icon { symbol: Symbol::Down }
                    }
                    div { class: "history-popover",
                        if entries.is_empty() {
                            p { class: "muted", "No previous responses for this request." }
                        }
                        for (index, item) in entries.iter().enumerate() {
                            button {
                                class: "history-entry",
                                onclick: move |_| {
                                    if let Some(item) = history.peek().get(index) {
                                        on_select.call(item.clone());
                                    }
                                },
                                b { class: "s{item.status / 100}xx", "{item.status}" }
                                span { "{item.environment}" }
                                small { "{format_time(item.sent_at)} · {item.latency_ms} ms" }
                            }
                        }
                        if !entries.is_empty() {
                            button {
                                class: "btn ghost danger",
                                onclick: move |_| {
                                    spawn(async move {
                                        if let Some(id) = selected_req() {
                                            match api::clear_history(&id).await {
                                                Ok(()) if selected_req.peek().as_ref() == Some(&id) => {
                                                    history.set(Vec::new())
                                                }
                                                Err(message) => on_error.call(message),
                                                _ => {}
                                            }
                                        }
                                    });
                                },
                                "Clear this history"
                            }
                        }
                    }
                }
            }
            if let Some(resp) = current.as_ref() {
                div { class: "response-origin",
                    if firing {
                        span { class: "previous", role: "status", "Previous result" }
                    }
                    span {
                        class: "response-context",
                        "data-production": "{super::is_production(&resp.environment)}",
                        title: "Sent from {resp.environment}",
                        "{resp.environment}"
                    }
                    code { "{resp.method} {resp.request_url}" }
                    time { "{format_time(resp.sent_at)}" }
                }
                if let Some(note) = resp.body_note.as_ref() {
                    p { class: "response-note", role: "status", "{note}" }
                }
                if let Some(warning) = resp.warning.as_ref() {
                    p { class: "error", role: "alert", "{warning}" }
                }
                div { class: "response-tools",
                    button {
                        class: "tab",
                        aria_pressed: !headers_open(),
                        onclick: move |_| headers_open.set(false),
                        "Body"
                    }
                    button {
                        class: "tab",
                        aria_pressed: headers_open(),
                        onclick: move |_| headers_open.set(true),
                        "Headers"
                        small { "{resp.headers.len()}" }
                    }
                    span { class: "spacer" }
                    if resp.is_json && !headers_open() {
                        button {
                            class: "btn icon",
                            id: "find-response",
                            title: "Find in response (⌘F)",
                            aria_label: "Search response",
                            aria_expanded: search_open(),
                            onclick: move |_| search_open.toggle(),
                            Icon { symbol: Symbol::Search }
                        }
                    }
                    button {
                        class: "btn ghost copy-body",
                        title: "Copy body",
                        aria_label: "Copy body",
                        onclick: move |_| {
                            if let Some(resp) = response.peek().as_ref() {
                                copy_to_clipboard(&resp.body, "Response copied", on_toast);
                            }
                        },
                        Icon { symbol: Symbol::Copy }
                        "Copy body"
                    }
                }
                if headers_open() {
                    div { class: "headers",
                        for (name, value) in resp.headers.iter() {
                            div { class: "hdr",
                                span { class: "hdr-k", "{name}" }
                                span { class: "hdr-v", "{value}" }
                            }
                        }
                        if resp.headers.is_empty() {
                            p { class: "muted", "No response headers." }
                        }
                    }
                }
                div { class: "payload", hidden: headers_open(),
                    if resp.is_json {
                        JsonTree {
                            key: "{response_revision}",
                            text: resp.body.clone(),
                            search_open,
                        }
                    } else if resp.body.is_empty() && resp.body_note.is_none() {
                        p { class: "muted", "No response body." }
                    } else {
                        pre { class: "body-json", "{resp.body}" }
                    }
                }
            } else {
                div { class: "empty-state", role: "status",
                    svg {
                        view_box: "0 0 90 60",
                        fill: "none",
                        stroke_width: "3",
                        stroke_linecap: "round",
                        stroke_linejoin: "round",
                        "aria-hidden": "true",
                        path {
                            d: "M12 36V24Q12 15 21 15H71L62 6M71 15L62 24",
                            stroke: "var(--accent)",
                        }
                        path {
                            d: "M78 24V36Q78 45 69 45H19L28 54M19 45L28 36",
                            stroke: "var(--sun)",
                        }
                    }
                    if firing {
                        strong { "Waiting for response…" }
                    } else if !has_url {
                        strong { "Try a request" }
                        span { "Paste a URL or cURL above, or start with a sample GET." }
                        button {
                            class: "btn",
                            onclick: move |_| on_example.call(()),
                            "Load example"
                        }
                    } else {
                        strong { "Ready to send" }
                        span { "Press ⌘ Enter to run this request." }
                    }
                }
            }
        }
    }
}
