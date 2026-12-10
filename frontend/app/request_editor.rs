#![allow(non_snake_case)]

use super::copy_to_clipboard;
use crate::api;
use crate::types::*;
use dioxus::prelude::*;
use wasm_bindgen::JsCast;

/// Split a URL string on the first `?`. Everything before is kept in the URL
/// input; everything after becomes params rows. Handles `{{baseUrl}}/path?a=b`
/// safely — templates in the pre-`?` part pass through unchanged.
///
/// Query pairs are form-decoded in order, including repeated keys.
fn split_url_and_params(url: &str) -> (String, Vec<KV>) {
    let Some(q_pos) = url.find('?') else {
        return (url.to_string(), Vec::new());
    };
    let base = url[..q_pos].to_string();
    let query = &url[q_pos + 1..];
    let mut out = Vec::new();
    for (name, value) in url::form_urlencoded::parse(query.as_bytes()) {
        out.push(KV {
            name: name.into_owned(),
            value: value.into_owned(),
            kind: Some("query".into()),
            enabled: Some(true),
            ..Default::default()
        });
    }
    (base, out)
}

/// Toggle `// ` comment on the line(s) covered by [start,end] in `text`.
/// Returns (new_text, new_caret_start, new_caret_end). If every line in the
/// range is already commented, uncomment; otherwise, comment all.
fn toggle_line_comment(text: &str, start: usize, end: usize) -> (String, usize, usize) {
    let bytes = text.as_bytes();
    // find line-start for `start`
    let mut ls = start.min(bytes.len());
    while ls > 0 && bytes[ls - 1] != b'\n' {
        ls -= 1;
    }
    // find line-end for `end`
    let mut le = end.min(bytes.len());
    while le < bytes.len() && bytes[le] != b'\n' {
        le += 1;
    }

    let block = &text[ls..le];
    let all_commented = !block.is_empty()
        && block
            .lines()
            .all(|l| l.is_empty() || l.trim_start().starts_with("//"));

    let mut new_lines: Vec<String> = Vec::new();
    let mut delta_start: isize = 0;
    let mut delta_end: isize = 0;
    let mut first = true;
    for line in block.split('\n') {
        if all_commented {
            // remove leading whitespace + `//` + optional single space
            if let Some(idx) = line.find("//") {
                let head = &line[..idx];
                let rest = &line[idx + 2..];
                let rest = rest.strip_prefix(' ').unwrap_or(rest);
                let new_line = format!("{}{}", head, rest);
                let removed = (line.len() as isize) - (new_line.len() as isize);
                if first {
                    delta_start -= removed;
                }
                delta_end -= removed;
                new_lines.push(new_line);
            } else {
                new_lines.push(line.to_string());
            }
        } else if !line.is_empty() {
            let new_line = format!("// {}", line);
            let added = (new_line.len() as isize) - (line.len() as isize);
            if first {
                delta_start += added;
            }
            delta_end += added;
            new_lines.push(new_line);
        } else {
            new_lines.push(line.to_string());
        }
        first = false;
    }

    let new_block = new_lines.join("\n");
    let mut out = String::with_capacity(text.len() + 32);
    out.push_str(&text[..ls]);
    out.push_str(&new_block);
    out.push_str(&text[le..]);

    let new_start = (start as isize + delta_start).max(0) as usize;
    let new_end = (end as isize + delta_end).max(0) as usize;
    (out, new_start, new_end)
}

/// Best-effort clipboard write. Silently drops errors — clipboard access can
/// fail if the WebView doesn't have focus, and there's nothing useful to say.
#[derive(Clone, Copy, PartialEq, Eq)]
enum EditorTab {
    Params,
    Headers,
    Body,
    Auth,
}

#[component]
pub(super) fn RequestEditor(
    mut draft: Signal<Request>,
    saving: bool,
    saved: bool,
    firing: bool,
    on_fire: EventHandler<()>,
    on_save: EventHandler<()>,
    on_cancel: EventHandler<()>,
    envs: Vec<Env>,
    mut selected_env: Signal<Option<String>>,
    vault_locked: bool,
    on_unlock: EventHandler<()>,
    on_manage_env: EventHandler<()>,
    on_toast: EventHandler<String>,
    on_error: EventHandler<String>,
    on_duplicate: EventHandler<()>,
    on_delete: EventHandler<()>,
) -> Element {
    let mut tab = use_signal(|| EditorTab::Params);
    let mut more = use_signal(|| false);
    let headers = use_signal(Vec::<KV>::new);
    let params = use_signal(Vec::<KV>::new);
    let auth_config = use_signal(AuthConfig::default);
    let mut editor_id = use_signal(String::new);
    let mut headers = headers;
    let mut params = params;
    let mut auth_config = auth_config;
    // Row editors own their editing signals; synchronize on selection and changes from saved credentials.
    use_effect(move || {
        let req = draft();
        if *headers.peek() != req.http.headers {
            headers.set(req.http.headers.clone());
        }
        if *params.peek() != req.http.params {
            params.set(req.http.params.clone());
        }
        let auth = req.http.auth_config.unwrap_or_default();
        if *auth_config.peek() != auth {
            auth_config.set(auth);
        }
        if *editor_id.peek() != req.id {
            editor_id.set(req.id);
            tab.set(EditorTab::Params);
        }
    });
    rsx! {
        section { class: "req-editor", aria_label: "Request editor",
            div { class: "req-line request-title-line",
                input { class: "name-input", aria_label: "Request name", value: "{draft.read().info.name}", oninput: move |event| draft.write().info.name = event.value() }
                span { class: "save-status", role: "status", if saving { "Saving…" } else if saved { "Saved" } else if draft.read().path.is_empty() { "Unsaved request" } else { "Edited" } }
                button { id: "save-request", class: "btn ghost", disabled: saving, onclick: move |_| on_save.call(()), "Save" }
                div { class: "request-more",
                    button { class: "btn ghost", aria_label: "Request actions", aria_expanded: more(), onclick: move |_| more.toggle(), "•••" }
                    if more() { div { class: "request-actions-menu",
                        button { class: "btn ghost", onclick: move |_| { more.set(false); let req = draft(); let env = selected_env(); spawn(async move { match api::to_curl(&req, env.as_deref(), false).await { Ok(command) => { copy_to_clipboard(&command); on_toast.call("cURL copied with credentials redacted".into()); }, Err(message) => on_error.call(message) } }); }, "Copy as cURL" }
                        button { class: "btn ghost", onclick: move |_| { more.set(false); let req = draft(); let env = selected_env(); spawn(async move { match api::to_curl(&req, env.as_deref(), true).await { Ok(command) => { copy_to_clipboard(&command); on_toast.call("cURL copied, including credentials".into()); }, Err(message) => on_error.call(message) } }); }, "Copy cURL with credentials" }
                        if !draft.read().path.is_empty() {
                            button { class: "btn ghost", onclick: move |_| { more.set(false); on_duplicate.call(()); }, "Duplicate as draft" }
                            button { class: "btn ghost danger", onclick: move |_| { more.set(false); on_delete.call(()); }, "Move to deleted files" }
                        }
                    } }
                }
            }
            div { class: "req-line request-address-line",
                select { class: "method-select method-{draft.read().http.method.to_lowercase()}", aria_label: "HTTP method", value: "{draft.read().http.method}", onchange: move |event| {
                        let mut req = draft.write();
                        req.http.method = event.value();
                        req.mcp_allow_json_body = false;
                    },
                    for method in ["GET","POST","PUT","PATCH","DELETE","HEAD","OPTIONS"] { option { value: method, "{method}" } }
                }
                input { class: "url-input", aria_label: "Request URL or cURL command", placeholder: "Enter a URL or paste cURL", value: "{draft.read().http.url}",
                    oninput: move |event| {
                        let value = event.value();
                        if value.trim_start().starts_with("curl ") {
                            spawn(async move { match api::parse_curl(&value).await {
                                Ok(parsed) => {
                                    let mut req = draft.write();
                                    req.http = parsed.http;
                                    req.mcp_allow_json_body = false;
                                    on_toast.call("cURL ready to send. Credentials stay in memory until saved securely.".into());
                                }
                                Err(message) => on_error.call(message),
                            } });
                        } else {
                            let mut req = draft.write();
                            req.http.url = value;
                            req.mcp_allow_json_body = false;
                        }
                    },
                    onblur: move |_| {
                        let url = draft.peek().http.url.clone();
                        if url.contains('?') {
                            let (base, extras) = split_url_and_params(&url);
                            let mut req = draft.write(); req.http.url = base;
                            for extra in extras { if let Some(existing) = req.http.params.iter_mut().find(|item| item.name == extra.name) { *existing = extra; } else { req.http.params.push(extra); } }
                        }
                    }
                }
                if firing { button { class: "btn", onclick: move |_| on_cancel.call(()), "Cancel" } }
                button { class: "btn primary send-button", title: "Send request (⌘Enter)", disabled: firing || draft.read().http.url.trim().is_empty(), onclick: move |_| on_fire.call(()), if firing { "Sending…" } else { "Send" } }
            }
            div { class: "request-environment",
                label { r#for: "active-environment", "Environment" }
                if vault_locked {
                    button { id: "active-environment", class: "btn small", onclick: move |_| on_unlock.call(()), "Unlock to choose…" }
                } else { select { id: "active-environment", value: selected_env().unwrap_or_default(), onchange: move |event| { let value = event.value(); selected_env.set(if value.is_empty() { None } else { Some(value) }); },
                    option { value: "", "None" }
                    for env in envs { option { value: "{env.name}", "{env.name}" } }
                } }
                button { class: "btn small ghost", onclick: move |_| on_manage_env.call(()), "Manage…" }
            }
            div { class: "req-tabs", role: "tablist", aria_label: "Request details",
                for (value,label) in [(EditorTab::Params,"Parameters"),(EditorTab::Headers,"Headers"),(EditorTab::Body,"Body"),(EditorTab::Auth,"Authentication")] {
                    button { class: if tab() == value { "tab active" } else { "tab" }, role: "tab", aria_selected: tab() == value, onclick: move |_| tab.set(value), "{label}" }
                }
            }
            div { class: "req-tab-body", role: "tabpanel",
                match tab() {
                    EditorTab::Params => rsx! { KVEditor { items: params, on_change: move |_| draft.write().http.params = params.peek().clone() } },
                    EditorTab::Headers => rsx! { KVEditor { items: headers, on_change: move |_| draft.write().http.headers = headers.peek().clone() } },
                    EditorTab::Auth => rsx! {
                        AuthEditor { config: auth_config, on_change: move |_| draft.write().http.auth_config = Some(auth_config.peek().clone()) }
                        p { class: "auth-storage-hint", "Credentials typed here stay in memory until you save. Saving stores them in your encrypted vault; collection files keep references." }
                    },
                    EditorTab::Body => rsx! {
                        div { class: "body-type-row",
                            for (kind,label) in [("","None"),("json","JSON"),("text","Text")] { button { class: if draft.read().http.body.kind.as_deref().unwrap_or_default() == kind { "tab active" } else { "tab" }, onclick: move |_| {
                                let mut req = draft.write();
                                req.http.body.kind = if kind.is_empty() { None } else { Some(kind.into()) };
                                if kind != "json" { req.mcp_allow_json_body = false; }
                            }, "{label}" } }
                            if draft.read().http.body.kind.as_deref() == Some("json") {
                                button { class: "btn small ghost", onclick: move |_| {
                                    let body = draft.peek().http.body.clone(); let raw = body.data.or(body.json).or(body.text).unwrap_or_default();
                                    match serde_json::from_str::<serde_json::Value>(&raw) {
                                        Ok(value) => { if let Ok(pretty) = serde_json::to_string_pretty(&value) { let mut req = draft.write(); req.http.body.data = Some(pretty); req.http.body.json = None; req.http.body.text = None; } }
                                        Err(message) => on_error.call(format!("Could not format JSON: {message}")),
                                    }
                                }, "Format JSON" }
                            }
                        }
                        if draft.read().http.body.kind.is_some() {
                            textarea { class: "body-text", aria_label: "Request body", spellcheck: false, value: draft.read().http.body.data.clone().or(draft.read().http.body.json.clone()).or(draft.read().http.body.text.clone()).unwrap_or_default(), placeholder: "Request body", oninput: move |event| { let mut req = draft.write(); req.http.body.data = Some(event.value()); req.http.body.json = None; req.http.body.text = None; },
                                onkeydown: move |event| {
                                    if (event.modifiers().meta() || event.modifiers().ctrl()) && event.key() == Key::Character("/".into()) {
                                        event.prevent_default();
                                        if let Some(area) = web_sys::window().and_then(|window| window.document()).and_then(|doc| doc.active_element()).and_then(|element| element.dyn_into::<web_sys::HtmlTextAreaElement>().ok()) {
                                            let (value,start,end) = toggle_line_comment(&area.value(), area.selection_start().ok().flatten().unwrap_or(0) as usize, area.selection_end().ok().flatten().unwrap_or(0) as usize);
                                            area.set_value(&value); let _ = area.set_selection_start(Some(start as u32)); let _ = area.set_selection_end(Some(end as u32)); draft.write().http.body.data = Some(value);
                                        }
                                    }
                                }
                            }
                            if draft.read().http.body.kind.as_deref() == Some("json") {
                                label { class: "body-mcp-option",
                                    input {
                                        r#type: "checkbox",
                                        checked: draft.read().mcp_allow_json_body,
                                        onchange: move |event| draft.write().mcp_allow_json_body = event.checked(),
                                    }
                                    "Allow MCP to replace this JSON body"
                                }
                            }
                        } else { p { class: "muted", "This request has no body." } }
                    },
                }
            }
        }
    }
}

#[component]
fn KVEditor(items: Signal<Vec<KV>>, on_change: EventHandler<()>) -> Element {
    rsx! {
        div { class: "kv-editor",
            table { class: "vars",
                thead { tr {
                    th { "" } th { "name" } th { "value" } th { "" }
                } }
                tbody {
                    for (idx, item) in items.read().iter().enumerate() {
                        {
                            let enabled = item.enabled.unwrap_or(true);
                            let name = item.name.clone();
                            let value = item.value.clone();
                            rsx! {
                                tr { key: "{idx}",
                                    td {
                                        input {
                                            r#type: "checkbox",
                                            checked: enabled,
                                            onchange: move |e| {
                                                let mut cur = items.read().clone();
                                                cur[idx].enabled = Some(e.checked());
                                                items.set(cur);
                                                on_change.call(());
                                            },
                                        }
                                    }
                                    td {
                                        input {
                                            value: "{name}",
                                            oninput: move |e| {
                                                let mut cur = items.read().clone();
                                                cur[idx].name = e.value();
                                                items.set(cur);
                                                on_change.call(());
                                            },
                                        }
                                    }
                                    td {
                                        input {
                                            value: "{value}",
                                            oninput: move |e| {
                                                let mut cur = items.read().clone();
                                                cur[idx].value = e.value();
                                                items.set(cur);
                                                on_change.call(());
                                            },
                                        }
                                    }
                                    td {
                                        button {
                                            class: "btn small danger",
                                            onclick: move |_| {
                                                let mut cur = items.read().clone();
                                                cur.remove(idx);
                                                items.set(cur);
                                                on_change.call(());
                                            },
                                            "×"
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            button {
                class: "btn small",
                onclick: move |_| {
                    let mut cur = items.read().clone();
                    cur.push(KV::default());
                    items.set(cur);
                    on_change.call(());
                },
                "+ add"
            }
        }
    }
}

// -----------------------------------------------------------------------------
// Auth editor

#[component]
fn AuthEditor(config: Signal<AuthConfig>, on_change: EventHandler<()>) -> Element {
    let mode = config.read().mode.clone();
    let mode_display = if mode.is_empty() {
        "inherit".to_string()
    } else {
        mode.clone()
    };
    rsx! {
        div { class: "auth-editor",
            div { class: "auth-mode-row",
                span { class: "muted small", "type" }
                for m in ["inherit", "bearer", "api_key", "basic", "none"].iter() {
                    button {
                        class: if mode_display.as_str() == *m { "tab active" } else { "tab" },
                        onclick: move |_| {
                            let mut c = config.read().clone();
                            c.mode = if *m == "inherit" { String::new() } else { m.to_string() };
                            config.set(c);
                            on_change.call(());
                        },
                        match *m { "inherit" => "Use environment", "bearer" => "Bearer token", "api_key" => "API key", "basic" => "Basic", _ => "None" }
                    }
                }
            }
            match mode_display.as_str() {
                "bearer" => rsx! {
                    div { class: "auth-field",
                        label { class: "auth-label", "token" }
                        input {
                            class: "auth-input",
                            r#type: "password",
                            placeholder: "Token or {{variable}}",
                            value: "{config.read().token}",
                            oninput: move |e| {
                                let mut c = config.read().clone();
                                c.token = e.value();
                                config.set(c);
                                on_change.call(());
                            },
                        }
                        span { class: "auth-hint muted small", "sent as: Authorization: Bearer <token>" }
                    }
                },
                "api_key" => rsx! {
                    div { class: "auth-field",
                        label { class: "auth-label", "key name" }
                        input {
                            class: "auth-input",
                            placeholder: "X-API-Key",
                            value: "{config.read().key}",
                            oninput: move |e| {
                                let mut c = config.read().clone();
                                c.key = e.value();
                                config.set(c);
                                on_change.call(());
                            },
                        }
                        label { class: "auth-label", "value" }
                        input {
                            class: "auth-input",
                            r#type: "password",
                            placeholder: "API key or {{variable}}",
                            value: "{config.read().token}",
                            oninput: move |e| {
                                let mut c = config.read().clone();
                                c.token = e.value();
                                config.set(c);
                                on_change.call(());
                            },
                        }
                        label { class: "auth-label", "add to" }
                        div { class: "auth-mode-row",
                            for loc in ["header", "query"].iter() {
                                button {
                                    class: if config.read().r#in.as_str() == *loc || (loc == &"header" && config.read().r#in.is_empty()) { "tab active" } else { "tab" },
                                    onclick: move |_| {
                                        let mut c = config.read().clone();
                                        c.r#in = loc.to_string();
                                        config.set(c);
                                        on_change.call(());
                                    },
                                    "{loc}"
                                }
                            }
                        }
                    }
                },
                "basic" => rsx! {
                    div { class: "auth-field",
                        label { class: "auth-label", "username" }
                        input {
                            class: "auth-input",
                            placeholder: "{{username}} or literal",
                            value: "{config.read().key}",
                            oninput: move |e| {
                                let mut c = config.read().clone();
                                c.key = e.value();
                                config.set(c);
                                on_change.call(());
                            },
                        }
                        label { class: "auth-label", "password" }
                        input {
                            class: "auth-input",
                            r#type: "password",
                            placeholder: "{{password}} or literal",
                            value: "{config.read().token}",
                            oninput: move |e| {
                                let mut c = config.read().clone();
                                c.token = e.value();
                                config.set(c);
                                on_change.call(());
                            },
                        }
                        span { class: "auth-hint muted small", "sent as: Authorization: Basic <base64>" }
                    }
                },
                "none" => rsx! {
                    span { class: "muted small", style: "padding: 8px 0; display:block;", "no auth sent" }
                },
                _ => rsx! {
                    span { class: "muted small", style: "padding: 8px 0; display:block;",
                        "Uses the selected environment’s bearerToken when available."
                    }
                },
            }
        }
    }
}
