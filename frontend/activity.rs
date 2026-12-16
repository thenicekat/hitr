use crate::{api, types::AgentCall};
use dioxus::prelude::*;

pub const CSS: Asset = asset!("/assets/shared/activity.css");

// Subscribe once in each window. Reopening a panel must not add listeners.
// Events carry no request data. Serial reads prevent an older snapshot from
// replacing the result of a decision in the other window.
pub fn use_activity() -> Signal<Vec<AgentCall>> {
    let mut calls = use_signal(Vec::new);
    use_future(move || async move {
        let mut events = document::eval(
            "await window.__TAURI__.event.listen('mcp-activity-changed', () => dioxus.send(true)); dioxus.send(true); await new Promise(() => {});",
        );
        while events.recv::<bool>().await.is_ok() {
            calls.set(api::mcp_activity().await.unwrap_or_default());
        }
    });
    calls
}

pub fn pending(calls: &[AgentCall]) -> usize {
    calls.iter().filter(|c| c.review.is_some()).count()
}

fn clock(ms: u64) -> String {
    let date = js_sys::Date::new(&wasm_bindgen::JsValue::from_f64(ms as f64));
    format!(
        "{:02}:{:02}:{:02}",
        date.get_hours(),
        date.get_minutes(),
        date.get_seconds()
    )
}

#[component]
pub fn Activity(calls: Signal<Vec<AgentCall>>) -> Element {
    let mut error = use_signal(|| None::<String>);
    let mut busy = use_signal(|| false);
    let decide = use_callback(move |(id, allow)| {
        if *busy.peek() {
            return;
        }
        busy.set(true);
        error.set(None);
        spawn(async move {
            if let Err(message) = api::decide_mcp_request(id, allow).await {
                error.set(Some(message));
            }
            // A double click must not approve the next queued request.
            gloo_timers::future::TimeoutFuture::new(500).await;
            busy.set(false);
        });
    });
    let calls = calls.read();
    let waiting = pending(&calls);
    // Oldest first. New arrivals must never displace a decision under the cursor.
    let review = calls.iter().rev().find(|call| call.review.is_some());
    rsx! {
        div { class: "agent-log",
            if let Some(call) = review {
                div { key: "{call.id}", class: "agent-review",
                    div { class: "agent-caption", role: "status",
                        strong { "Review request" }
                        if waiting > 1 { span { "{waiting} waiting" } }
                    }
                    div { class: "agent-operation",
                        code { class: "agent-method","data-method":"{call.method}", "{call.method}" }
                        strong { "{call.name}" }
                    }
                    div { class: "agent-meta", strong { "data-production":"{crate::app::is_production(&call.environment)}","{call.environment}" } " · Local MCP client" }
                    pre { tabindex: "0", aria_label: "Destination and body preview", "{call.review.as_deref().unwrap_or_default()}" }
                    div { class: "agent-actions",
                        Countdown { started: call.started }
                        for id in [call.id] {
                            button { disabled: busy(), onclick: move |_| decide.call((id, false)), "Deny" }
                            button { class: "agent-allow", disabled: busy(), onclick: move |_| decide.call((id, true)), "Allow once" }
                        }
                    }
                }
            }
            if let Some(message) = error() {
                div { class: "agent-error", role: "alert", "{message}" }
            }
            div { class: "agent-caption",
                strong { "Recent calls" }
                span { "This session" }
            }
            if calls.len() == waiting {
                p { class: "agent-empty", "Requests sent through Hitr’s MCP server will appear here." }
            }
            for call in calls.iter().filter(|call| call.review.is_none()) {
                div { class: "agent-row", key: "{call.id}",
                    div {
                        div { class: "agent-operation",
                            code { class: "agent-method", "data-method": "{call.method}", "{call.method}" }
                            strong { "{call.name}" }
                        }
                        div { class: "agent-meta", "{call.environment} · {clock(call.started)}" }
                        if let Some(message)=&call.failure { div { class:"agent-error","{message}" } }
                    }
                    div { class: "agent-result",
                        if let Some(status) = call.status {
                            strong { class: if status < 400 { "agent-success" } else { "agent-error" }, "{status}" }
                        } else {
                            strong { "{call.phase}" }
                        }
                        if let Some(ms) = call.latency { div { class: "agent-meta", "{ms} ms" } }
                    }
                }
            }
        }
    }
}

#[component]
fn Countdown(started: u64) -> Element {
    let mut now = use_signal(|| js_sys::Date::now() as u64);
    use_future(move || async move {
        loop {
            gloo_timers::future::TimeoutFuture::new(1000).await;
            now.set(js_sys::Date::now() as u64);
        }
    });
    let seconds = 60u64.saturating_sub(now().saturating_sub(started) / 1000);
    rsx! { span { "{seconds}s left" } }
}
