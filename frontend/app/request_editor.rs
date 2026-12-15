#![allow(non_snake_case)]

use super::copy_to_clipboard;
use crate::api;
use crate::icons::{Icon, Symbol};
use crate::types::*;
use dioxus::prelude::*;
use std::collections::BTreeMap;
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
    // DOM offsets count UTF-16 code units. Rust slices require byte boundaries.
    let as_byte = |offset: usize| {
        let mut units = 0;
        for (i, c) in text.char_indices() {
            units += c.len_utf16();
            if units > offset {
                return i;
            }
        }
        text.len()
    };
    let (start_byte, end_byte) = (as_byte(start), as_byte(end));
    let bytes = text.as_bytes();
    // find line-start for `start`
    let mut ls = start_byte;
    while ls > 0 && bytes[ls - 1] != b'\n' {
        ls -= 1;
    }
    // find line-end for `end`
    let mut le = end_byte;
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

// Display only the origin of a public base URL. Never interpolate vault values,
// userinfo, query data or untrusted template suffixes into a destination hint.
fn public_origin(url: &str, env: Option<&Env>) -> Option<String> {
    let suffix = url.trim().strip_prefix("{{baseUrl}}")?;
    if !suffix.is_empty() && !suffix.starts_with('/') {
        return None;
    }
    let base = env?
        .variables
        .iter()
        .find(|v| v.name == "baseUrl" && !v.secret)?;
    let parsed = url::Url::parse(&base.value).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return None;
    }
    Some(parsed.origin().ascii_serialization())
}

fn has_authorization(http: &HttpSpec) -> bool {
    http.headers
        .iter()
        .any(|h| h.enabled != Some(false) && h.name.eq_ignore_ascii_case("authorization"))
}

fn auth_label(http: &HttpSpec, env: Option<&Env>) -> &'static str {
    let header = has_authorization(http);
    let mode = http.auth_config.as_ref().map_or("", |a| a.mode.as_str());
    match mode {
        "api_key" if header => "Key + header",
        _ if header => "Header",
        "api_key" => "API key",
        "bearer" => "Bearer",
        "basic" => "Basic",
        "none" => "None",
        _ if env.is_some_and(|e| e.variables.iter().any(|v| v.name == "bearerToken")) => {
            "Environment"
        }
        _ => "None",
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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
    // Keep inactive methods out of the request. Discard them when leaving
    // the request, saving, or changing the vault lock state.
    let mut inactive_auth = use_signal(BTreeMap::<String, AuthConfig>::new);
    use_effect(use_reactive((&vault_locked, &saving), move |_| {
        inactive_auth.write().clear();
    }));
    let mut editor_id = use_signal(|| None::<String>);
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
        if editor_id.peek().as_ref() != Some(&req.id) {
            inactive_auth.write().clear();
            editor_id.set(Some(req.id));
            let initial = if req.http.params.is_empty() && req.http.body.kind.is_some() {
                EditorTab::Body
            } else {
                EditorTab::Params
            };
            tab.set(initial);
        }
    });
    let selected = selected_env().unwrap_or_default();
    let environment = envs.iter().find(|e| e.name == selected);
    let production = super::is_production(&selected);
    let origin = public_origin(&draft.read().http.url, environment);
    let auth = auth_label(&draft.read().http, environment);
    let enabled = |items: &[KV]| {
        items
            .iter()
            .filter(|kv| kv.enabled != Some(false) && !kv.name.is_empty())
            .count()
    };
    let parameter_count = enabled(&params.read());
    let header_count = enabled(&headers.read());
    rsx! {
        section { class: "req-editor", aria_label: "Request editor",
            div { class: "req-line request-title-line",
                input {
                    class: "name-input",
                    placeholder: "Untitled request",
                    title: "Rename request",
                    aria_label: "Request name",
                    value: "{draft.read().info.name}",
                    oninput: move |event| draft.write().info.name = event.value(),
                }
                button {
                    id: "save-request",
                    class: "btn ghost",
                    title: "Save request (⌘S)",
                    aria_label: "Save request",
                    disabled: saving,
                    onclick: move |_| on_save.call(()),
                    span {
                        class: "save-status",
                        "data-saved": saved,
                        role: "status",
                        if saving {
                            "Saving…"
                        } else if saved {
                            Icon { symbol: Symbol::Check }
                            "Saved"
                        } else {
                            "Save"
                        }
                    }
                }
                span { class: "drag-space", "data-tauri-drag-region": "" }
                div {
                    class: "request-environment",
                    title: "Environment: {selected}",
                    "data-production": "{production}",
                    Icon { symbol: Symbol::Globe }
                    if vault_locked {
                        button {
                            id: "active-environment",
                            class: "btn ghost",
                            title: "Unlock credentials to change environment",
                            onclick: move |_| on_unlock.call(()),
                            if selected.is_empty() {
                                "No environment"
                            } else {
                                "{selected}"
                            }
                            Icon { symbol: Symbol::Locked }
                        }
                    } else {
                        select {
                            id: "active-environment",
                            aria_label: "Active environment",
                            title: "Switch environment",
                            value: "{selected}",
                            onchange: move |event| {
                                let value = event.value();
                                selected_env.set((!value.is_empty()).then_some(value));
                            },
                            option { value: "", "No environment" }
                            for env in &envs {
                                option { value: "{env.name}", "{env.name}" }
                            }
                        }
                        Icon { symbol: Symbol::Down }
                    }
                    button {
                        class: "btn icon",
                        aria_label: "Manage environments",
                        title: "Manage environments",
                        onclick: move |_| on_manage_env.call(()),
                        Icon { symbol: Symbol::Tune }
                    }
                }
                div { class: "request-more",
                    button {
                        class: "btn ghost",
                        aria_label: "Request actions",
                        aria_expanded: more(),
                        title: "Request actions",
                        onclick: move |_| more.toggle(),
                        Icon { symbol: Symbol::More }
                    }
                    if more() {
                        div { class: "request-actions-menu",
                            button {
                                class: "btn ghost",
                                onclick: move |_| {
                                    more.set(false);
                                    super::copy_redacted_curl(draft(), selected_env(), on_toast, on_error);
                                },
                                "Copy cURL (redacted)"
                            }
                            button {
                                class: "btn ghost",
                                onclick: move |_| {
                                    more.set(false);
                                    let req = draft();
                                    let env = selected_env();
                                    spawn(async move {
                                        match api::to_curl(&req, env.as_deref(), true).await {
                                            Ok(command) => {
                                                copy_to_clipboard(
                                                    &command,
                                                    "cURL copied, including credentials",
                                                    on_toast,
                                                );
                                            }
                                            Err(message) => on_error.call(message),
                                        }
                                    });
                                },
                                span { class: "sensitive-action",
                                    Icon { symbol: Symbol::Unlocked }
                                    "Copy cURL with credentials"
                                }
                            }
                            if !draft.read().path.is_empty() {
                                button {
                                    class: "btn ghost",
                                    onclick: move |_| {
                                        more.set(false);
                                        on_duplicate.call(());
                                    },
                                    "Duplicate as draft"
                                }
                                button {
                                    class: "btn ghost danger",
                                    onclick: move |_| {
                                        more.set(false);
                                        on_delete.call(());
                                    },
                                    "Move to deleted files"
                                }
                            }
                        }
                    }
                }
            }
            div { class: "req-line request-address-line",
                select {
                    class: "method-select method-{draft.read().http.method.to_lowercase()}",
                    aria_label: "HTTP method",
                    value: "{draft.read().http.method}",
                    onchange: move |event| draft.write().http.method = event.value(),
                    for method in ["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS"] {
                        option { value: method, "{method}" }
                    }
                }
                input {
                    class: "url-input",
                    aria_label: "Request URL or cURL command",
                    placeholder: "Enter a URL or paste cURL",
                    value: "{draft.read().http.url}",
                    oninput: move |event| {
                        let value = event.value();
                        if value.trim_start().starts_with("curl ") {
                            spawn(async move {
                                match api::parse_curl(&value).await {
                                    Ok(parsed) => {
                                        draft.write().http = parsed.http;
                                        on_toast
                                            .call(
                                                "cURL ready to send. Credentials stay in memory until saved securely."
                                                    .into(),
                                            );
                                    }
                                    Err(message) => on_error.call(message),
                                }
                            });
                        } else {
                            draft.write().http.url = value;
                        }
                    },
                    onblur: move |_| {
                        let url = draft.peek().http.url.clone();
                        if url.contains('?') {
                            let (base, extras) = split_url_and_params(&url);
                            let mut req = draft.write();
                            req.http.url = base;
                            for extra in extras {
                                if let Some(existing) = req
                                    .http
                                    .params
                                    .iter_mut()
                                    .find(|item| item.name == extra.name)
                                {
                                    *existing = extra;
                                } else {
                                    req.http.params.push(extra);
                                }
                            }
                        }
                    },
                }
                if firing {
                    button {
                        class: "btn send-button cancel",
                        onclick: move |_| on_cancel.call(()),
                        title: "Cancel request",
                        span { class: "spinner", aria_hidden: "true" }
                        "Cancel"
                    }
                } else {
                    button {
                        class: "btn primary send-button",
                        title: "Send request (⌘Enter)",
                        disabled: draft.read().http.url.trim().is_empty(),
                        onclick: move |_| on_fire.call(()),
                        "Send"
                        Icon { symbol: Symbol::Send }
                    }
                }
            }
            if let Some(origin) = origin {
                div { class: "origin", "data-production": "{production}",
                    "Destination"
                    code { "{origin}" }
                }
            }
            div {
                class: "req-tabs",
                role: "tablist",
                aria_label: "Request details",
                for (value, label) in [
                    (EditorTab::Params, "Parameters"),
                    (EditorTab::Headers, "Headers"),
                    (EditorTab::Body, "Body"),
                    (EditorTab::Auth, "Auth"),
                ]
                {
                    button {
                        id: "request-tab-{value:?}",
                        class: if tab() == value { "tab active" } else { "tab" },
                        role: "tab",
                        aria_selected: tab() == value,
                        aria_controls: "request-details",
                        tabindex: if tab() == value { "0" } else { "-1" },
                        onclick: move |_| tab.set(value),
                        "{label}"
                        match value {
                            EditorTab::Params if parameter_count > 0 => rsx! {
                                small { "{parameter_count}" }
                            },
                            EditorTab::Headers if header_count > 0 => rsx! {
                                small { "{header_count}" }
                            },
                            EditorTab::Body if draft.read().http.body.kind.is_some() => rsx! {
                                small { "{body_type_label(draft.read().http.body.kind.as_deref())}" }
                            },
                            EditorTab::Auth => rsx! {
                                small { "{auth}" }
                            },
                            _ => rsx! {},
                        }
                    }
                }
            }
            div {
                id: "request-details",
                class: "req-tab-body",
                "data-editor": "{tab():?}",
                role: "tabpanel",
                aria_labelledby: format!("request-tab-{:?}", tab()),
                match tab() {
                    EditorTab::Params => rsx! {
                        KVEditor {
                            items: params,
                            on_change: move |_| draft.write().http.params = params.peek().clone(),
                        }
                    },
                    EditorTab::Headers => rsx! {
                        KVEditor {
                            items: headers,
                            on_change: move |_| draft.write().http.headers = headers.peek().clone(),
                        }
                    },
                    EditorTab::Auth => rsx! {
                        AuthEditor {
                            config: auth_config,
                            inactive: inactive_auth,
                            environment: environment.map(|env| env.name.clone()),
                            has_token: environment.is_some_and(|env| env.variables.iter().any(|v| v.name == "bearerToken")),
                            explicit_header: has_authorization(&draft.read().http),
                            on_change: move |_| draft.write().http.auth_config = Some(auth_config.peek().clone()),
                        }
                    },
                    EditorTab::Body => rsx! {
                        div { class: "body-toolbar",
                            div { class: "body-type-row", role: "group", aria_label: "Body format",
                                for (kind, label) in [("", "None"), ("json", "JSON"), ("text", "Text")] {
                                    button {
                                        aria_pressed: draft.read().http.body.kind.as_deref().unwrap_or_default() == kind,
                                        onclick: move |_| set_body_type(&mut draft.write().http.body, kind),
                                        "{label}"
                                    }
                                }
                            }
                            if draft.read().http.body.kind.as_deref() == Some("json") {
                                button {
                                    class: "btn small ghost format-json",
                                    onclick: move |_| {
                                        let parsed = serde_json::from_str::<serde_json::Value>(
                                            body_content(&draft.peek().http.body),
                                        );
                                        match parsed {
                                            Ok(value) => {
                                                if let Ok(pretty) = serde_json::to_string_pretty(&value) {
                                                    set_body_content(&mut draft.write().http.body, pretty);
                                                }
                                            }
                                            Err(message) => on_error.call(format!("Could not format JSON: {message}")),
                                        }
                                    },
                                    "Format JSON"
                                }
                            }
                        }
                        if draft.read().http.body.kind.is_some() {
                            textarea {
                                class: "body-text",
                                aria_label: "Request body",
                                spellcheck: false,
                                value: body_content(&draft.read().http.body).to_owned(),
                                placeholder: if draft.read().http.body.kind.as_deref() == Some("json") {
                                    "Enter JSON…"
                                } else {
                                    "Enter text…"
                                },
                                oninput: move |event| set_body_content(&mut draft.write().http.body, event.value()),
                                onkeydown: move |event| {
                                    if (event.modifiers().meta() || event.modifiers().ctrl())
                                        && event.key() == Key::Character("/".into())
                                    {
                                        event.prevent_default();
                                        if let Some(area) = web_sys::window()
                                            .and_then(|window| window.document())
                                            .and_then(|doc| doc.active_element())
                                            .and_then(|element| {
                                                element.dyn_into::<web_sys::HtmlTextAreaElement>().ok()
                                            })
                                        {
                                            let (value, start, end) = toggle_line_comment(
                                                &area.value(),
                                                area.selection_start().ok().flatten().unwrap_or(0) as usize,
                                                area.selection_end().ok().flatten().unwrap_or(0) as usize,
                                            );
                                            area.set_value(&value);
                                            let _ = area.set_selection_start(Some(start as u32));
                                            let _ = area.set_selection_end(Some(end as u32));
                                            set_body_content(&mut draft.write().http.body, value);
                                        }
                                    }
                                },
                            }
                        } else {
                            p { class: "muted", "This request has no body." }
                        }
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
                thead {
                    tr {
                        th { "" }
                        th { "Name" }
                        th { "Value" }
                        th { "" }
                    }
                }
                tbody {
                    for (idx, item) in items.read().iter().enumerate() {
                        {
                            let enabled = item.enabled.unwrap_or(true);
                            let name = item.name.clone();
                            let value = item.value.clone();
                            rsx! {
                                tr { key: "{idx}", "data-enabled": "{enabled}",
                                    td {
                                        input {
                                            r#type: "checkbox",
                                            aria_label: "Enable row {idx + 1}",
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
                                            aria_label: "Name {idx + 1}",
                                            placeholder: "Name",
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
                                            aria_label: "Value {idx + 1}",
                                            placeholder: "Value",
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
                                            class: "btn icon danger",
                                            aria_label: "Remove row {idx + 1}",
                                            onclick: move |_| {
                                                let mut cur = items.read().clone();
                                                cur.remove(idx);
                                                items.set(cur);
                                                on_change.call(());
                                            },
                                            Icon { symbol: Symbol::Close }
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
                    let row = cur.len() + 1;
                    cur.push(KV::default());
                    document::eval(
                        &format!(
                            r#"requestAnimationFrame(()=>document.querySelector('.kv-editor input[aria-label="Name {row}"]')?.focus())"#,
                        ),
                    );
                    items.set(cur);
                    on_change.call(());
                },
                Icon { symbol: Symbol::Plus }
                "Add row"
            }
        }
    }
}

fn body_type_label(kind: Option<&str>) -> &str {
    match kind {
        Some("json") => "JSON",
        Some("text") => "Text",
        other => other.unwrap_or_default(),
    }
}

// A collection may store the payload as data, json or text. Keep the visible
// value and the outgoing payload in sync across edits and format changes.
fn body_content(body: &Body) -> &str {
    let typed = match body.kind.as_deref() {
        Some("json") => body.json.as_deref(),
        Some("text") => body.text.as_deref(),
        _ => None,
    };
    typed
        .filter(|s| !s.is_empty())
        .or(body.data.as_deref())
        .or(body.json.as_deref())
        .or(body.text.as_deref())
        .unwrap_or_default()
}

fn set_body_content(body: &mut Body, value: String) {
    body.data = Some(value);
    body.json = None;
    body.text = None;
}

fn set_body_type(body: &mut Body, kind: &str) {
    if body.kind.as_deref().unwrap_or_default() == kind {
        return;
    }
    if body.json.is_some() || body.text.is_some() {
        let value = body_content(body).to_owned();
        set_body_content(body, value);
    }
    body.kind = (!kind.is_empty()).then(|| kind.to_owned());
}

fn switch_auth_method(
    active: &mut AuthConfig,
    inactive: &mut BTreeMap<String, AuthConfig>,
    method: String,
) {
    let next = inactive.remove(&method).unwrap_or_else(|| AuthConfig {
        mode: if method == "inherit" {
            String::new()
        } else {
            method
        },
        ..Default::default()
    });
    let previous = std::mem::replace(active, next);
    if matches!(previous.mode.as_str(), "api_key" | "bearer" | "basic") {
        inactive.insert(previous.mode.clone(), previous);
    }
}

#[component]
fn AuthEditor(
    mut config: Signal<AuthConfig>,
    mut inactive: Signal<BTreeMap<String, AuthConfig>>,
    environment: Option<String>,
    has_token: bool,
    explicit_header: bool,
    on_change: EventHandler<()>,
) -> Element {
    let mode = config.read().mode.clone();
    let mode = if mode.is_empty() {
        "inherit"
    } else {
        mode.as_str()
    };
    let uses_key = mode == "api_key";
    let basic = mode == "basic";
    let manual = uses_key || basic || mode == "bearer";
    let query = uses_key && config.read().r#in == "query";
    let summary = if explicit_header && !uses_key {
        "The Authorization header in Headers takes precedence.".into()
    } else {
        match mode {
            "none" => "No automatic authentication.".into(),
            "api_key" if query => "The key will appear in the request URL.".into(),
            "api_key" if explicit_header => "The Authorization header is also sent.".into(),
            "api_key" => String::new(),
            "basic" | "bearer" => String::new(),
            _ => match environment {
                Some(name) if has_token => format!("Uses bearerToken from {name}."),
                Some(name) => format!("{name} has no bearerToken. No automatic authentication."),
                None => "Choose an environment to use its bearerToken.".into(),
            },
        }
    };
    rsx! {
        div { class: "auth-editor",
            div { class: "auth-source",
                select {
                    class: "auth-method",
                    aria_label: "Authentication method",
                    value: mode,
                    onchange: move |event| {
                        switch_auth_method(&mut config.write(), &mut inactive.write(), event.value());
                        on_change.call(());
                    },
                    option { value: "inherit", "Use environment" }
                    option { value: "bearer", "Bearer token" }
                    option { value: "api_key", "API key" }
                    option { value: "basic", "Basic" }
                    option { value: "none", "None" }
                }
                if !summary.is_empty() {
                    span { class: "auth-summary", "data-warning": query || explicit_header, "{summary}" }
                }
            }
            if manual {
                div { class: "auth-fields",
                    if basic || uses_key {
                        label { class: "auth-field",
                            if basic { "Username" } else { "Key name" }
                            input {
                                class: "auth-input",
                                id: if basic { "auth-username" } else { "auth-key-name" },
                                placeholder: if basic { "Username or {{{{variable}}}}" } else { "X-API-Key" },
                                autocomplete: "off",
                                value: "{config.read().key}",
                                oninput: move |event| {
                                    config.write().key = event.value();
                                    on_change.call(());
                                },
                            }
                        }
                    }
                    label { class: "auth-field auth-secret",
                        if basic { "Password" } else if uses_key { "Value" } else { "Token" }
                        input {
                            class: "auth-input",
                            id: if basic { "auth-password" } else if uses_key { "auth-value" } else { "auth-token" },
                            r#type: "password",
                            autocomplete: "off",
                            placeholder: if basic { "Password or {{{{variable}}}}" } else if uses_key { "API key or {{{{variable}}}}" } else { "Token or {{{{variable}}}}" },
                            value: "{config.read().token}",
                            oninput: move |event| {
                                config.write().token = event.value();
                                on_change.call(());
                            },
                        }
                    }
                    if uses_key {
                        label { class: "auth-field auth-place",
                            "Send in"
                            select {
                                value: if query { "query" } else { "header" },
                                onchange: move |event| {
                                    config.write().r#in = event.value();
                                    on_change.call(());
                                },
                                option { value: "header", "Header" }
                                option { value: "query", "Query string" }
                            }
                        }
                    }
                }
                div { class: "auth-storage-hint",
                    Icon { symbol: Symbol::Locked }
                    "HITR encrypts saved secrets in your vault."
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn authentication_methods_never_reuse_each_others_credentials() {
        let mut inactive = BTreeMap::new();
        let basic = AuthConfig {
            mode: "basic".into(),
            key: "username".into(),
            token: "password".into(),
            ..Default::default()
        };
        let mut active = basic.clone();
        switch_auth_method(&mut active, &mut inactive, "api_key".into());
        assert!(active.key.is_empty() && active.token.is_empty());
        active.r#in = "query".into();
        active.key = "key".into();
        active.token = "api-token".into();
        let api_key = active.clone();
        for mode in ["bearer", "none", "inherit"] {
            switch_auth_method(&mut active, &mut inactive, mode.into());
            assert!(active.key.is_empty() && active.token.is_empty() && active.r#in.is_empty());
        }
        switch_auth_method(&mut active, &mut inactive, "basic".into());
        assert_eq!(active, basic);
        switch_auth_method(&mut active, &mut inactive, "api_key".into());
        assert_eq!(active, api_key);
    }

    #[test]
    fn changing_format_keeps_legacy_payloads_and_comment_edits() {
        for kind in ["json", "text"] {
            let mut body = Body {
                kind: Some(kind.into()),
                ..Default::default()
            };
            if kind == "json" {
                body.json = Some("123".into());
            } else {
                body.text = Some("123".into());
            }
            set_body_type(&mut body, "");
            assert_eq!(body.kind, None);
            set_body_type(&mut body, if kind == "json" { "text" } else { "json" });
            assert_eq!(body.data.as_deref(), Some("123"));
            set_body_content(&mut body, "// 123".to_string());
            assert_eq!(body_content(&body), "// 123");
            assert!(body.json.is_none() && body.text.is_none());
        }
    }

    #[test]
    fn destination_hints_are_origins_only_and_never_resolve_secrets() {
        let mut env = Env {
            variables: vec![EnvVar {
                name: "baseUrl".into(),
                value: "https://user:pass@staging.example:8443/path?key=hidden".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let url = "{{baseUrl}}/orders";
        assert_eq!(
            public_origin(url, Some(&env)).as_deref(),
            Some("https://staging.example:8443")
        );
        assert_eq!(public_origin("{{baseUrl}}.example.org", Some(&env)), None);
        assert_eq!(public_origin("https://fixed.example", Some(&env)), None);
        env.variables[0].secret = true;
        assert_eq!(public_origin(url, Some(&env)), None);
    }

    #[test]
    fn explicit_authorization_is_visible_even_with_automatic_auth_off() {
        let mut http = HttpSpec {
            auth_config: Some(AuthConfig {
                mode: "none".into(),
                ..Default::default()
            }),
            ..Default::default()
        };
        assert_eq!(auth_label(&http, None), "None");
        http.headers.push(KV {
            name: "Authorization".into(),
            ..Default::default()
        });
        assert_eq!(auth_label(&http, None), "Header");
        http.headers[0].enabled = Some(false);
        assert_eq!(auth_label(&http, None), "None");
    }

    #[test]
    fn production_names_are_matched_as_whole_words() {
        for name in ["PROD", "us-production-2", "live_eu"] {
            assert!(super::super::is_production(name));
        }
        for name in ["Products", "delivery", "Staging"] {
            assert!(!super::super::is_production(name));
        }
    }

    #[test]
    fn editor_selection_uses_dom_offsets_after_multibyte_characters() {
        assert_eq!(
            toggle_line_comment("🚆\norder", 3, 8),
            ("🚆\n// order".into(), 6, 11)
        );
    }
}
