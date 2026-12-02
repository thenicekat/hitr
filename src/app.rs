//! UI. Single file by design — every component, modal, and event handler
//! lives here so behavior is greppable.
//!
//! ## Component tree
//!
//! ```text
//! App
//! ├── UnlockModal          (blocks all interaction while vault locked)
//! ├── topbar (root picker, lock button, reload)
//! ├── envs pane
//! ├── requests pane        (search + list of ReqRow, capped at 300 rendered)
//! ├── response pane
//! │   ├── RequestEditor    (method, url, KVEditor for params/headers, body)
//! │   │   └── KVEditor
//! │   └── (response viewer inline)
//! ├── NewEnvModal
//! ├── EditEnvModal
//! ├── NewRequestModal
//! └── ImportCurlModal
//! ```
//!
//! ## Reactivity gotchas
//!
//! - `use_effect` re-runs whenever any signal it *reads* changes. If the
//!   effect also *writes* to signals it reads, you get an infinite loop.
//!   Use `use_hook` for one-shot side effects (like initial load) and
//!   `.peek()` inside the closure to read without subscribing.
//! - `use_callback` returns a stable `Callback<T>` — pass this to child
//!   components instead of raw closures, or prop-eq breaks and every child
//!   re-renders on every parent render.
//! - Child components are memoized by prop equality. `Signal<T>` is a stable
//!   `Copy` handle → passing it as a prop is cheap and doesn't invalidate.
//!
//! ## Render cap
//!
//! `RENDER_CAP = 300` limits how many request rows are actually mounted.
//! Search filters through the full collection first, then truncates for
//! display — matches still surface even if you have 1500 requests.

#![allow(non_snake_case)]

use crate::types::*;
use crate::{api, mcp_help::McpHelpPanel};
use dioxus::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;

/// Split a URL string on the first `?`. Everything before is kept in the URL
/// input; everything after becomes params rows. Handles `{{baseUrl}}/path?a=b`
/// safely — templates in the pre-`?` part pass through unchanged.
///
/// Params list preserves order and doesn't URL-decode values (Bruno stores
/// raw). Rows are enabled=true by default.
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
fn copy_to_clipboard(text: &str) {
    if let Some(win) = web_sys::window() {
        let clipboard = win.navigator().clipboard();
        let _ = clipboard.write_text(text);
    }
}

/// Global keyboard shortcuts: cmd/ctrl+Enter fires the selected request.
/// cmd/ctrl+S is intercepted only to prevent the browser's default save-page
/// dialog — the app already autosaves on every edit.
fn install_shortcuts(fire: Callback<()>) {
    let Some(win) = web_sys::window() else { return };
    let Some(doc) = win.document() else { return };
    let shortcut_document = doc.clone();
    let cb = Closure::<dyn FnMut(web_sys::KeyboardEvent)>::new(move |e: web_sys::KeyboardEvent| {
        let mod_key = e.meta_key() || e.ctrl_key();
        if shortcut_document
            .query_selector(".modal-bg")
            .ok()
            .flatten()
            .is_some()
        {
            return;
        }
        if !mod_key {
            return;
        }
        match e.key().as_str() {
            "Enter" => {
                e.prevent_default();
                fire.call(());
            }
            "s" | "S" => {
                e.prevent_default(); /* autosave already ran */
            }
            _ => {}
        }
    });
    let _ = doc.add_event_listener_with_callback("keydown", cb.as_ref().unchecked_ref());
    cb.forget();
}

/// Stamp `autocapitalize=off / autocorrect=off / spellcheck=false` on every
/// `<input>` and `<textarea>` in the document, plus any inserted afterwards
/// via a MutationObserver. Runs once on App mount.
///
/// Cheaper than adding attrs to every `input {}` in the RSX and impossible
/// to forget for future inputs.
fn install_input_attrs() {
    let Some(win) = web_sys::window() else { return };
    let Some(doc) = win.document() else { return };

    let apply = |root: &web_sys::Node| {
        if let Ok(el) = root.clone().dyn_into::<web_sys::Element>() {
            for tag in ["input", "textarea"] {
                if let Ok(list) = el.query_selector_all(tag) {
                    for i in 0..list.length() {
                        if let Some(node) = list.item(i)
                            && let Ok(e) = node.dyn_into::<web_sys::Element>()
                        {
                            let _ = e.set_attribute("autocapitalize", "off");
                            let _ = e.set_attribute("autocorrect", "off");
                            let _ = e.set_attribute("spellcheck", "false");
                        }
                    }
                }
            }
        }
    };

    // patch existing
    if let Some(body) = doc.body() {
        apply(body.as_ref());
    }

    // patch on insert
    let cb = Closure::<dyn FnMut(js_sys::Array)>::new(move |records: js_sys::Array| {
        for i in 0..records.length() {
            let rec = records.get(i);
            if let Ok(mr) = rec.dyn_into::<web_sys::MutationRecord>() {
                let added = mr.added_nodes();
                for j in 0..added.length() {
                    if let Some(n) = added.item(j) {
                        apply(&n);
                    }
                }
            }
        }
    });

    if let Ok(observer) = web_sys::MutationObserver::new(cb.as_ref().unchecked_ref()) {
        let init = web_sys::MutationObserverInit::new();
        init.set_child_list(true);
        init.set_subtree(true);
        if let Some(body) = doc.body() {
            let _ = observer.observe_with_options(body.as_ref(), &init);
        }
    }
    cb.forget();
}

static THEME: Asset = asset!("/assets/theme.css");
static CSS: Asset = asset!("/assets/styles.css");
static WORKSPACE_CSS: Asset = asset!("/assets/workspace.css");

#[derive(Clone, Copy, PartialEq, Eq)]
enum Modal {
    None,
    ManageEnvs,
    NewEnv,
    EditEnv,
    ImportCurl,
    ImportOpenApi,
}

#[derive(Clone, PartialEq)]
struct RequestListItem {
    id: String,
    name: String,
    method: String,
    rel_path: String,
}

fn empty_request() -> Request {
    Request {
        info: Info {
            name: "Untitled request".into(),
            kind: "http".into(),
            ..Default::default()
        },
        http: HttpSpec {
            method: "GET".into(),
            ..Default::default()
        },
        ..Default::default()
    }
}
fn request_key(req: &Request) -> String {
    if req.id.is_empty() {
        "draft".into()
    } else {
        req.id.clone()
    }
}
fn format_time(time: u64) -> String {
    if time == 0 {
        return "Earlier response".into();
    }
    let date = js_sys::Date::new(&wasm_bindgen::JsValue::from_f64(time as f64));
    format!(
        "{}",
        date.to_locale_string("default", &js_sys::Object::new())
    )
}

pub fn App() -> Element {
    let mut collection = use_signal(Collection::default);
    let mut preferences = use_signal(CollectionPreferences::default);
    let mut selected_env = use_signal(|| None::<String>);
    let mut selected_req = use_signal(|| None::<String>);
    let mut draft = use_signal(empty_request);
    let mut scratch = use_signal(empty_request);
    let mut last_saved = use_signal(|| None::<Request>);
    let mut failed_save = use_signal(|| None::<Request>);
    let mut saving = use_signal(|| false);
    let mut navigating = use_signal(|| false);
    let mut ready = use_signal(|| false);
    let mut filter = use_signal(String::new);
    let mut visible_count = use_signal(|| 300usize);
    let mut response = use_signal(|| None::<FiredResponse>);
    let mut history = use_signal(Vec::<FiredResponse>::new);
    let mut response_view = use_signal(|| "draft".to_string());
    let mut running = use_signal(std::collections::HashMap::<String, String>::new);
    let mut error = use_signal(|| None::<String>);
    let mut save_error = use_signal(|| None::<String>);
    let mut toast = use_signal(|| None::<String>);
    let mut modal = use_signal(|| Modal::None);
    let mut editing_env = use_signal(|| None::<Env>);
    let mut dark_theme = use_signal(|| false);
    let mut vault_locked = use_signal(|| true);
    let mut vault_exists = use_signal(|| false);
    let mut unlocking = use_signal(|| false);
    let mut settings = use_signal(|| false);
    let mut collection_menu = use_signal(|| false);
    let mut mcp_help_open = use_signal(|| false);

    let load_all =
        use_callback(move |()| {
            spawn(async move {
                match api::load().await {
                    Ok(c) => {
                        if !*ready.peek() {
                            if let Ok(prefs) = api::collection_preferences().await {
                                if let Some(session) = prefs.sessions.get(&c.root) {
                                    selected_env.set(
                                        session.environment.clone().filter(|name| {
                                            c.envs.iter().any(|env| &env.name == name)
                                        }),
                                    );
                                    if let Some(saved_draft) = &session.draft {
                                        scratch.set(saved_draft.clone());
                                    }
                                    selected_req.set(
                                        session.request.clone().filter(|id| {
                                            c.requests.iter().any(|req| &req.id == id)
                                        }),
                                    );
                                }
                                preferences.set(prefs);
                            }
                            draft.set(scratch.peek().clone());
                        }
                        if selected_env
                            .peek()
                            .as_ref()
                            .is_some_and(|name| !c.envs.iter().any(|env| &env.name == name))
                        {
                            selected_env.set(None);
                        }
                        collection.set(c);
                        ready.set(true);
                    }
                    Err(message) => error.set(Some(message)),
                }
                if let Ok(status) = api::vault_status().await {
                    vault_locked.set(!status.unlocked);
                    vault_exists.set(status.exists);
                }
            });
        });

    use_effect(move || {
        let id = selected_req();
        let _ready = ready();
        if !_ready {
            return;
        }
        let next = id.as_ref().and_then(|id| {
            collection
                .peek()
                .requests
                .iter()
                .find(|req| &req.id == id)
                .cloned()
        });
        if draft.peek().path.is_empty() {
            scratch.set(draft.peek().clone());
        }
        let next = next.unwrap_or_else(|| scratch.peek().clone());
        let keep_response = response.peek().is_some()
            && *response_view.peek() == "draft"
            && !next.id.is_empty()
            && draft.peek().id == next.id;
        response_view.set(request_key(&next));
        last_saved.set(if next.path.is_empty() {
            None
        } else {
            Some(next.clone())
        });
        failed_save.set(None);
        save_error.set(None);
        draft.set(next);
        error.set(None);
        if !keep_response {
            response.set(None);
        }
        history.set(Vec::new());
        if let Some(id) = id {
            spawn(async move {
                match api::load_history(&id).await {
                    Ok(items) if selected_req.peek().as_ref() == Some(&id) => {
                        if !keep_response {
                            response.set(items.first().cloned());
                        }
                        history.set(items);
                    }
                    Err(message) => error.set(Some(format!("Could not load history: {message}"))),
                    _ => {}
                }
            });
        }
    });

    let keep_saved = use_callback(move |saved: Request| {
        let mut c = collection.write();
        if let Some(req) = c.requests.iter_mut().find(|req| req.id == saved.id) {
            *req = saved.clone();
        } else {
            c.requests.push(saved.clone());
        }
        c.requests.sort_by_key(|req| req.info.name.to_lowercase());
    });

    let save = use_callback(move |()| {
        if *saving.peek() {
            return;
        }
        let snapshot = draft.peek().clone();
        saving.set(true);
        save_error.set(None);
        spawn(async move {
            match api::save_request(&snapshot).await {
                Ok(saved) => {
                    keep_saved.call(saved.clone());
                    last_saved.set(Some(saved.clone()));
                    failed_save.set(None);
                    if *draft.peek() == snapshot {
                        draft.set(saved.clone());
                    } else if draft.peek().id == snapshot.id {
                        draft.write().revision = saved.revision.clone();
                    }
                    if snapshot.path.is_empty() {
                        scratch.set(empty_request());
                        selected_req.set(Some(saved.id));
                    }
                }
                Err(message) => {
                    failed_save.set(Some(snapshot));
                    save_error.set(Some(message));
                }
            }
            saving.set(false);
        });
    });

    // Finish saving an edited request before navigation can replace its editor state.
    let navigate = use_callback(move |id: Option<String>| {
        if *navigating.peek() {
            return;
        }
        navigating.set(true);
        spawn(async move {
            loop {
                while *saving.peek() {
                    gloo_timers::future::TimeoutFuture::new(20).await;
                }
                let snapshot = draft.peek().clone();
                if snapshot.path.is_empty() || last_saved.peek().as_ref() == Some(&snapshot) {
                    break;
                }
                save.call(());
                while *saving.peek() {
                    gloo_timers::future::TimeoutFuture::new(20).await;
                }
                if save_error.peek().is_some() {
                    navigating.set(false);
                    return;
                }
            }
            selected_req.set(id);
            navigating.set(false);
        });
    });

    use_effect(move || {
        let snapshot = draft();
        let busy = saving();
        let failed = failed_save();
        if !ready()
            || busy
            || snapshot.path.is_empty()
            || last_saved().as_ref() == Some(&snapshot)
            || failed.as_ref() == Some(&snapshot)
        {
            return;
        }
        spawn(async move {
            gloo_timers::future::TimeoutFuture::new(600).await;
            if *draft.peek() == snapshot && !*saving.peek() {
                save.call(());
            }
        });
    });

    use_effect(move || {
        let req = draft();
        let environment = selected_env();
        let request = selected_req();
        if !ready()
            || (req.path.is_empty()
                && req.http.url.is_empty()
                && request.is_none()
                && environment.is_none())
        {
            return;
        }
        spawn(async move {
            gloo_timers::future::TimeoutFuture::new(800).await;
            if *draft.peek() != req || *selected_env.peek() != environment {
                return;
            }
            let unsaved = if req.path.is_empty() {
                Some(req)
            } else {
                Some(scratch.peek().clone())
            };
            if let Err(message) = api::save_collection_session(&CollectionSession {
                request,
                environment,
                draft: unsaved,
            })
            .await
            {
                error.set(Some(format!(
                    "Could not remember this workspace: {message}"
                )));
            }
        });
    });

    let fire = use_callback(move |()| {
        let snapshot = draft.peek().clone();
        let key = request_key(&snapshot);
        if running.peek().contains_key(&key) {
            return;
        }
        let execution = format!("{}-{}", js_sys::Date::now(), js_sys::Math::random());
        let env = selected_env.peek().clone();
        running.write().insert(key.clone(), execution.clone());
        error.set(None);
        spawn(async move {
            let result = api::fire_request(&snapshot, env.as_deref(), &execution).await;
            running.write().remove(&key);
            if request_key(&draft.peek()) == key {
                match result {
                    Ok(result) => {
                        response.set(Some(result));
                        if !snapshot.id.is_empty()
                            && let Ok(items) = api::load_history(&snapshot.id).await
                        {
                            history.set(items);
                        }
                    }
                    Err(message) => error.set(Some(message)),
                }
            }
        });
    });

    use_hook(move || {
        document::eval(include_str!("../assets/theme.js"));
        document::eval(include_str!("../assets/workspace.js"));
        install_input_attrs();
        install_shortcuts(fire);
        load_all.call(());
        document::eval(
            r#"
            document.addEventListener('keydown', event => {
                if (document.querySelector('.modal-bg')) return;
                if ((event.metaKey || event.ctrlKey) && ['n','k','s'].includes(event.key.toLowerCase())) {
                    event.preventDefault();
                    document.getElementById(({n:'new-request',k:'request-search',s:'save-request'})[event.key.toLowerCase()])?.click();
                    if (event.key.toLowerCase()==='k') document.getElementById('request-search')?.focus();
                }
            });
            let lastActivity=0;
            const touch=()=>{if(Date.now()-lastActivity>30000){lastActivity=Date.now();window.__TAURI__.core.invoke('touch_vault');}};
            document.addEventListener('keydown',touch);document.addEventListener('pointerdown',touch);
            window.__TAURI__.event.listen('vault-locked',()=>window.dispatchEvent(new Event('hitr-vault-locked')));
        "#,
        );
        spawn(async move {
            let mut events = document::eval(
                r#"
                await window.__TAURI__.event.listen('notes-preferences-changed', event => dioxus.send(event.payload.dark));
                try { dioxus.send((await window.__TAURI__.core.invoke('load_notes_preferences')).dark); } catch (_) {}
                await new Promise(() => {});
            "#,
            );
            while let Ok(dark) = events.recv::<bool>().await {
                dark_theme.set(dark);
            }
        });
        spawn(async move {
            let mut events = document::eval(
                "window.addEventListener('hitr-vault-locked',()=>dioxus.send(true));await new Promise(()=>{});",
            );
            while events.recv::<bool>().await.is_ok() {
                vault_locked.set(true);
            }
        });
    });

    let change_collection = use_callback(move |path: String| {
        spawn(async move {
            match api::set_root(&path).await {
                Ok(()) => {
                    ready.set(false);
                    selected_req.set(None);
                    selected_env.set(None);
                    draft.set(empty_request());
                    scratch.set(empty_request());
                    collection_menu.set(false);
                    load_all.call(());
                }
                Err(message) => error.set(Some(message)),
            }
        });
    });
    let after_import = move |_| {
        modal.set(Modal::None);
        let previous: std::collections::HashSet<_> = collection
            .peek()
            .requests
            .iter()
            .map(|req| req.id.clone())
            .collect();
        spawn(async move {
            match api::load().await {
                Ok(c) => {
                    let added = c
                        .requests
                        .iter()
                        .find(|req| !previous.contains(&req.id))
                        .map(|req| req.id.clone());
                    collection.set(c);
                    if let Some(id) = added {
                        navigate.call(Some(id));
                    }
                }
                Err(message) => error.set(Some(message)),
            }
        });
    };
    let matching_requests = use_memo(move || {
        let query = filter.read().to_lowercase();
        collection
            .read()
            .requests
            .iter()
            .filter(|req| {
                let haystack = format!(
                    "{} {} {} {}",
                    req.info.name, req.http.url, req.rel_path, req.http.method
                )
                .to_lowercase();
                query.split_whitespace().all(|word| haystack.contains(word))
            })
            .map(|req| RequestListItem {
                id: req.id.clone(),
                name: req.info.name.clone(),
                method: req.http.method.clone(),
                rel_path: req.rel_path.clone(),
            })
            .collect::<Vec<_>>()
    });
    let matches = matching_requests.read();
    let key = request_key(&draft.read());
    let execution = running.read().get(&key).cloned();
    let root = collection.read().root.clone();
    let title = std::path::Path::new(&root)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("My collection")
        .to_string();

    rsx! {
        link { rel: "stylesheet", href: THEME }
        link { rel: "stylesheet", href: CSS }
        link { rel: "stylesheet", href: WORKSPACE_CSS }
        div { class: "app consumer-app",
            header { class: "topbar",
                span { class: "brand", "hitr" }
                button { class: "btn ghost", title: "Return to notes, tasks, and reminders", onclick: move |_| { spawn(async move { if let Err(message) = api::open_notes_workspace().await { error.set(Some(message)); } }); }, "Notes" }
                span { class: "workspace-name", "APIs" }
                span { class: "sep" }
                div { class: "layout-control",
                    label { r#for: "request-layout", "Layout" }
                    div { class: "layout-select",
                    svg { view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "1.8", stroke_linecap: "round", stroke_linejoin: "round", "aria-hidden": "true",
                        rect { x: "3", y: "4", width: "18", height: "16", rx: "2" }
                        if preferences().side_by_side { path { d: "M12 4v16" } } else { path { d: "M3 12h18" } }
                    }
                    select {
                        id: "request-layout",
                        value: if preferences().side_by_side { "side-by-side" } else { "stacked" },
                        disabled: !ready(),
                        title: "Side by side uses the stacked layout in narrow windows",
                        onchange: move |event| {
                            let side_by_side = event.value() == "side-by-side";
                            spawn(async move {
                                match api::set_request_layout(side_by_side).await {
                                    Ok(()) => preferences.write().side_by_side = side_by_side,
                                    Err(message) => error.set(Some(message)),
                                }
                            });
                        },
                        option { value: "stacked", "Stacked" }
                        option { value: "side-by-side", "Side by side" }
                    }
                    span { class: "layout-chevron", aria_hidden: "true", "⌄" }
                    }
                }
                button {
                    class: "btn ghost topbar-icon",
                    title: if vault_locked() { "Unlock credentials" } else { "Lock credentials" },
                    aria_label: if vault_locked() { "Unlock credentials" } else { "Lock credentials" },
                    onclick: move |_| {
                        if vault_locked() { unlocking.set(true); }
                        else { spawn(async move { match api::vault_lock().await { Ok(()) => vault_locked.set(true), Err(message) => error.set(Some(message)) } }); }
                    },
                    svg { view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "1.8", stroke_linecap: "round", stroke_linejoin: "round", "aria-hidden": "true",
                        rect { x: "5", y: "10", width: "14", height: "11", rx: "2" }
                        if vault_locked() { path { d: "M8 10V7a4 4 0 0 1 8 0v3" } } else { path { d: "M8 10V7a4 4 0 0 1 7.5-2" } }
                        path { d: "M12 14v3" }
                    }
                }
                button {
                    class: "btn ghost topbar-icon",
                    title: if dark_theme() { "Switch to light mode" } else { "Switch to dark mode" },
                    aria_label: if dark_theme() { "Switch to light mode" } else { "Switch to dark mode" },
                    onclick: move |_| { spawn(async move { match api::load_notes_preferences().await { Ok(mut prefs) => { prefs.dark = !prefs.dark; if let Err(message) = api::save_notes_preferences(&prefs).await { error.set(Some(message)); } }, Err(message) => error.set(Some(message)) } }); },
                    svg { view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "1.8", stroke_linecap: "round", stroke_linejoin: "round", "aria-hidden": "true",
                        if dark_theme() {
                            circle { cx: "12", cy: "12", r: "4" }
                            path { d: "M12 2v2m0 16v2M4.93 4.93l1.42 1.42m11.3 11.3 1.42 1.42M2 12h2m16 0h2M4.93 19.07l1.42-1.42m11.3-11.3 1.42-1.42" }
                        } else { path { d: "M20.5 14A8.5 8.5 0 0 1 10 3.5 8.5 8.5 0 1 0 20.5 14Z" } }
                    }
                }
                button {
                    class: "btn ghost topbar-icon", title: "Agent access (MCP)", aria_label: "Agent access (MCP)", aria_expanded: mcp_help_open(),
                    onclick: move |_| mcp_help_open.set(true),
                    svg { view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "1.8", stroke_linecap: "round", stroke_linejoin: "round", "aria-hidden": "true",
                        path { d: "M7 14 15 6a3 3 0 0 1 4 4l-8 8a3 3 0 0 1-4-4Zm3 3 2 2a2 2 0 0 0 3 0l3-3" }
                        path { d: "m5 12 8-8a3 3 0 0 1 4 0" }
                    }
                }
                button { class: "btn ghost topbar-icon", title: "Settings", aria_label: "Settings", aria_expanded: settings(), onclick: move |_| settings.toggle(),
                    svg { view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "1.8", stroke_linecap: "round", stroke_linejoin: "round", "aria-hidden": "true",
                        circle { cx: "12", cy: "12", r: "3" }
                        path { d: "M19.4 15a1.7 1.7 0 0 0 .34 1.88l.06.06-1.86 1.86-.06-.06A1.7 1.7 0 0 0 15 19.94V20h-2.63v-.06a1.7 1.7 0 0 0-2.91-1.2l-.06.06-1.86-1.86.06-.06A1.7 1.7 0 0 0 6.4 14H6v-2.63h.4a1.7 1.7 0 0 0 1.2-2.91l-.06-.06L9.4 6.54l.06.06a1.7 1.7 0 0 0 2.91-1.2V5H15v.4a1.7 1.7 0 0 0 2.88 1.2l.06-.06 1.86 1.86-.06.06A1.7 1.7 0 0 0 20.94 11H21v3h-.06A1.7 1.7 0 0 0 19.4 15Z" }
                    }
                }
            }
            if let Some(message) = error() { div { class: "workspace-message error", role: "alert", span { "{message}" } button { class: "btn ghost", onclick: move |_| error.set(None), "Dismiss" } } }
            if let Some(message) = save_error() { div { class: "workspace-message error", role: "alert", span { "{message}" } button { class: "btn ghost", onclick: move |_| { failed_save.set(None); save.call(()); }, "Retry save" } button { class: "btn ghost", onclick: move |_| unlocking.set(true), "Unlock credentials" }
                button { class: "btn ghost", onclick: move |_| { let mut copy = draft(); copy.path.clear(); copy.id.clear(); copy.rel_path.clear(); copy.revision.clear(); copy.info.name = format!("{} copy", copy.info.name); scratch.set(copy); navigate.call(None); }, "Keep draft as new" } } }
            if !collection.read().warnings.is_empty() {
                details { class: "collection-warnings", summary { "{collection.read().warnings.len()} collection files need attention" }
                    for warning in collection.read().warnings.iter() { p { "{warning}" } }
                    button { class: "btn", onclick: move |_| load_all.call(()), "Reload collection" }
                }
            }
            div { class: "main",
                aside { class: "pane requests", aria_label: "Saved requests",
                    div { class: "collection-selector",
                        button { class: "btn collection-name", title: "Choose a collection", aria_expanded: collection_menu(), onclick: move |_| collection_menu.toggle(), "{title}" span { aria_hidden: "true", "⌄" } }
                        if collection_menu() {
                            div { class: "collection-popover",
                                button { class: "btn ghost", onclick: move |_| { spawn(async move { match api::pick_folder().await { Ok(Some(path)) => change_collection.call(path), Err(message) => error.set(Some(message)), _ => {} } }); }, "Open collection folder…" }
                                for path in preferences.read().recent.clone() { button { class: "btn ghost recent-collection", title: "{path}", onclick: { let path = path.clone(); move |_| change_collection.call(path.clone()) }, "{std::path::Path::new(&path).file_name().unwrap_or_default().to_string_lossy()}" } }
                                button { class: "btn ghost", onclick: move |_| { spawn(async move { if let Err(message) = api::reveal_collection().await { error.set(Some(message)); } }); }, "Show in Finder" }
                            }
                        }
                    }
                    div { class: "request-tools",
                        input { id: "request-search", class: "search", placeholder: "Find a request…", aria_label: "Find a request", value: "{filter}", oninput: move |event| { filter.set(event.value()); visible_count.set(300); } }
                        button { id: "new-request", class: "btn", title: "New request (⌘N)", disabled: navigating(), onclick: move |_| navigate.call(None), "+ New" }
                        details { class: "import-menu", summary { "Import" }
                            button { class: "btn ghost", onclick: move |_| modal.set(Modal::ImportCurl), "cURL command…" }
                            button { class: "btn ghost", onclick: move |_| modal.set(Modal::ImportOpenApi), "OpenAPI file…" }
                        }
                    }
                    div { class: "list", role: "list", aria_label: "Requests",
                        button { class: if selected_req().is_none() { "draft-row selected" } else { "draft-row" }, disabled: navigating(), onclick: move |_| navigate.call(None), span { "Untitled draft" } small { "Local to this Mac" } }
                        for req in matches.iter().take(visible_count()) {
                            ReqRow { key: "{req.id}", id: req.id.clone(), method: req.method.clone(), name: req.name.clone(), rel_path: req.rel_path.clone(), selected: selected_req().as_deref() == Some(&req.id), disabled: navigating(), on_select: move |id| navigate.call(Some(id)) }
                        }
                        if matches.is_empty() { div { class: "list-empty", if filter().is_empty() { "Save a request to keep it here. You can start with a URL or import cURL." } else { "No matching requests. Try a name, method, or URL." } } }
                        if matches.len() > visible_count() { button { class: "btn load-more", onclick: move |_| visible_count += 300, "Show more requests" } }
                    }
                    footer { class: "collection-footer", "{collection.read().requests.len()} saved requests" }
                }
                main { class: "pane response request-workspace", "data-layout": if preferences().side_by_side { "side-by-side" } else { "stacked" },
                    RequestEditor {
                        draft, saving: saving(), saved: last_saved.read().as_ref() == Some(&*draft.read()),
                        firing: execution.is_some(), on_fire: move |_| fire.call(()), on_save: move |_| save.call(()),
                        on_cancel: move |_| { if let Some(id) = execution.clone() { spawn(async move { if let Err(message) = api::cancel_request(&id).await { error.set(Some(message)); } }); } },
                        envs: collection.read().envs.clone(), selected_env,
                        on_manage_env: move |_| modal.set(Modal::ManageEnvs),
                        on_toast: move |message| toast.set(Some(message)),
                        on_error: move |message| error.set(Some(message)),
                        on_duplicate: move |_| { let mut copy = draft(); copy.id.clear(); copy.path.clear(); copy.rel_path.clear(); copy.revision.clear(); copy.info.name = format!("{} copy", copy.info.name); scratch.set(copy); navigate.call(None); },
                        on_delete: move |_| { let req = draft(); spawn(async move { match api::delete_request(&req).await { Ok(()) => { selected_req.set(None); load_all.call(()); toast.set(Some("Request moved to deleted files. Restore it from Settings.".into())); }, Err(message) => error.set(Some(message)) } }); },
                    }
                    div { id: "response-divider", class: "workspace-divider", role: "separator", tabindex: "0", aria_label: "Resize request and response", aria_orientation: "horizontal" }
                    div { class: "response-body",
                        div { class: "response-heading",
                            strong { "Response" }
                            details { class: "history-menu", summary { "History ({history.read().len()})" }
                                if history.read().is_empty() { p { class: "muted", "Saved requests keep their last 20 responses on this Mac." } }
                                for item in history() {
                                    button { class: "history-entry", onclick: { let item = item.clone(); move |_| response.set(Some(item.clone())) },
                                        span { "{item.status} · {item.environment}" } small { "{format_time(item.sent_at)} · {item.latency_ms} ms" }
                                    }
                                }
                                if !history.read().is_empty() { button { class: "btn ghost", onclick: move |_| { if let Some(id) = selected_req() { spawn(async move { match api::clear_history(&id).await { Ok(()) => history.set(Vec::new()), Err(message) => error.set(Some(message)) } }); } }, "Clear this history" } }
                            }
                        }
                        if let Some(resp) = response() {
                            div { class: "resp-status",
                                span { class: "status-code s{resp.status / 100}xx", "{resp.status} {resp.status_text}" }
                                span { class: "latency", "{resp.latency_ms} ms" }
                                span { class: "response-context", "{resp.environment} · {format_time(resp.sent_at)}" }
                                button { class: "btn ghost", onclick: move |_| { let body = response.peek().as_ref().map(|resp| resp.body.clone()).unwrap_or_default(); copy_to_clipboard(&body); toast.set(Some("Response copied".into())); }, "Copy body" }
                            }
                            div { class: "response-destination", "{resp.method} {resp.request_url}" }
                            if let Some(note) = resp.body_note { p { class: "response-note", role: "status", "{note}" } }
                            if let Some(warning) = resp.warning { p { class: "error", role: "alert", "{warning}" } }
                            details { class: "headers", summary { "Headers ({resp.headers.len()})" } for (name,value) in resp.headers { div { class: "hdr", span { class: "hdr-k", "{name}" } span { class: "hdr-v", "{value}" } } } }
                            if resp.is_json { JsonTree { text: resp.body } } else { pre { class: "body-json", "{resp.body}" } }
                        } else {
                            div { class: "empty-state",
                                if draft.read().http.url.trim().is_empty() {
                                    strong { "Start with an address" } span { "Paste a URL or cURL command above, then send your request. No environment or account needed." }
                                    button { class: "btn", onclick: move |_| { draft.write().http.url = "https://httpbin.org/get".into(); }, "Try an example" }
                                } else { strong { "Ready to send" } span { "Send this request to inspect its response. Previous responses are available in History." } }
                            }
                        }
                    }
                }
            }
            if settings() {
                div { class: "modal-bg", div { class: "modal workspace-settings", role: "dialog", aria_modal: "true", aria_label: "Settings",
                    h3 { "Settings" }
                    p { "Notes, tasks, and reminders remain available from the floating icon. Hitr opens there on launch." }
                    button { class: "btn", onclick: move |_| { settings.set(false); spawn(async move { if let Err(message) = api::open_notes_workspace().await { error.set(Some(message)); } }); }, "Open notes" }
                    h4 { "Credentials" }
                    p { "Saved credentials are encrypted on this Mac. They lock after 15 minutes without activity. Public requests work while locked." }
                    h4 { "Local data" }
                    label { class: "setting-check", input { r#type: "checkbox", checked: preferences().history_enabled, onchange: move |event| { let enabled = event.checked(); spawn(async move { match api::set_history_enabled(enabled).await { Ok(()) => preferences.write().history_enabled = enabled, Err(message) => error.set(Some(message)) } }); } } "Keep response history" }
                    p { "History keeps 20 responses per saved request. Known credentials are redacted; other API data may be sensitive. History files are not encrypted." }
                    button { class: "btn", onclick: move |_| { spawn(async move { match api::export_backup().await { Ok(Some(_)) => toast.set(Some("Backup exported. Credentials and response history are excluded.".into())), Err(message) => error.set(Some(message)), _ => {} } }); }, "Export collection and notes…" }
                    button { class: "btn", onclick: move |_| { spawn(async move { match api::restore_deleted_file().await { Ok(_) => { load_all.call(()); toast.set(Some("Deleted file restored".into())); }, Err(message) => error.set(Some(message)) } }); }, "Restore last deleted file" }
                    button { class: "btn", onclick: move |_| load_all.call(()), "Reload collection" }
                    h4 { "Integrations" }
                    button { id: "mcp-help-toolbar", class: "btn", onclick: move |_| { settings.set(false); mcp_help_open.set(true); }, "Agent access (MCP)…" }
                    p { class: "muted", "Keyboard: ⌘N draft · ⌘K find · ⌘Enter send · ⌘S save · Esc close dialog" }
                    div { class: "modal-actions", button { class: "btn primary", onclick: move |_| settings.set(false), "Done" } }
                } }
            }
            match modal() {
                Modal::None => rsx! {},
                Modal::ManageEnvs => rsx! { EnvironmentManager { envs: collection.read().envs.clone(), active: selected_env(), on_edit: move |env| { editing_env.set(Some(env)); modal.set(Modal::EditEnv); }, on_new: move |_| modal.set(Modal::NewEnv), on_close: move |_| modal.set(Modal::None) } },
                Modal::NewEnv => rsx! { NewEnvModal { envs: collection.read().envs.clone(), on_close: move |_| { modal.set(Modal::ManageEnvs); load_all.call(()); } } },
                Modal::EditEnv => rsx! { if let Some(env) = editing_env() { EditEnvModal { env, vault_locked, on_unlock: move |_| unlocking.set(true), on_close: move |_| { modal.set(Modal::ManageEnvs); load_all.call(()); } } } },
                Modal::ImportCurl => rsx! { ImportCurlModal { default_folder: String::new(), on_unlock: move |_| unlocking.set(true), on_close: after_import } },
                Modal::ImportOpenApi => rsx! { ImportOpenApiModal { on_unlock: move |_| unlocking.set(true), on_close: after_import, on_toast: move |message| toast.set(Some(message)) } },
            }
            if unlocking() { UnlockModal { exists: vault_exists(), on_unlocked: move |_| { vault_locked.set(false); vault_exists.set(true); unlocking.set(false); failed_save.set(None); }, on_close: move |_| unlocking.set(false) } }
            if mcp_help_open() { McpHelpPanel { vault_locked: vault_locked(), envs: collection.read().envs.clone(), on_close: move |_| mcp_help_open.set(false) } }
            if let Some(message) = toast() { div { class: "toast", role: "status", "{message}" button { class: "btn ghost", onclick: move |_| toast.set(None), "×" } } }
        }
    }
}

#[component]
fn UnlockModal(exists: bool, on_unlocked: EventHandler<()>, on_close: EventHandler<()>) -> Element {
    let mut password = use_signal(String::new);
    let mut confirm = use_signal(String::new);
    let mut err = use_signal(|| None::<String>);
    let mut unlocking = use_signal(|| false);

    let mut submit = move || {
        if *unlocking.peek() {
            return;
        }
        let pw = password.read().clone();
        let cf = confirm.read().clone();
        if pw.is_empty() {
            err.set(Some("password required".into()));
            return;
        }
        if !exists && pw != cf {
            err.set(Some("passwords don't match".into()));
            return;
        }
        unlocking.set(true);
        err.set(None);
        spawn(async move {
            match api::vault_unlock(&pw).await {
                Ok(_) => on_unlocked.call(()),
                Err(e) => err.set(Some(e)),
            }
            unlocking.set(false);
        });
    };

    rsx! {
        div { class: "modal-bg",
            div { class: "modal",
                h3 { if exists { "Unlock credentials" } else { "Protect your credentials" } }
                div { class: "muted small",
                    if exists {
                        "Enter your password to use credentials saved on this Mac."
                    } else {
                        "Choose a password for encrypted credential storage. Keep it somewhere safe: a forgotten password cannot be recovered. Notes and public requests work without unlocking."
                    }
                }
                label { "password" }
                input {
                    autofocus: true,
                    r#type: "password",
                    value: "{password}",
                    oninput: move |e| password.set(e.value()),
                    onkeydown: move |e| {
                        if e.key() == Key::Enter && exists { submit(); }
                    },
                }
                if !exists {
                    label { "confirm" }
                    input {
                        r#type: "password",
                        value: "{confirm}",
                        oninput: move |e| confirm.set(e.value()),
                        onkeydown: move |e| {
                            if e.key() == Key::Enter { submit(); }
                        },
                    }
                }
                if let Some(e) = err.read().as_ref() { div { class: "error", "{e}" } }
                div { class: "modal-actions",
                    button {
                        class: "btn ghost",
                        disabled: unlocking(),
                        onclick: move |_| on_close.call(()),
                        "Cancel"
                    }
                    button { class: "btn primary", disabled: *unlocking.read(), onclick: move |_| submit(),
                        if *unlocking.read() { "Unlocking…" } else if exists { "Unlock" } else { "Create password" }
                    }
                }
            }
        }
    }
}

#[component]
fn ReqRow(
    id: String,
    method: String,
    name: String,
    rel_path: String,
    selected: bool,
    disabled: bool,
    on_select: EventHandler<String>,
) -> Element {
    let folder = std::path::Path::new(&rel_path)
        .parent()
        .and_then(|p| p.to_str())
        .unwrap_or("")
        .to_string();
    let method_lower = method.to_lowercase();
    let id_click = id.clone();
    rsx! {
        button {
            aria_current: if selected { "true" } else { "false" },
            class: if selected { "row request-row selected" } else { "row request-row" },
            disabled,
            onclick: move |_| on_select.call(id_click.clone()),
            span { class: "method method-{method_lower}", "{method}" }
            span { class: "row-title", "{name}" }
            span { class: "row-meta", "{folder}" }
        }
    }
}

#[component]
fn EnvironmentManager(
    envs: Vec<Env>,
    active: Option<String>,
    on_edit: EventHandler<Env>,
    on_new: EventHandler<()>,
    on_close: EventHandler<()>,
) -> Element {
    rsx! {
        div { class: "modal-bg", div { class: "modal environment-manager", role: "dialog", aria_modal: "true", aria_label: "Manage environments",
            h3 { "Environments" }
            p { class: "muted", "Create or edit environments here. Choose one beside Send when you want to use it." }
            if envs.is_empty() { p { class: "list-empty", "No environments yet. You can send a complete URL without one." } }
            for env in envs {
                div { class: "environment-manager-row",
                    div { strong { "{env.name}" } small { "{env.variables.len()} variables" } }
                    if active.as_ref() == Some(&env.name) { span { class: "environment-active", "Current" } }
                    button { class: "btn", aria_label: "Edit {env.name}", onclick: { let env = env.clone(); move |_| on_edit.call(env.clone()) }, "Edit" }
                }
            }
            div { class: "modal-actions",
                button { class: "btn", onclick: move |_| on_new.call(()), "New environment" }
                button { class: "btn primary", onclick: move |_| on_close.call(()), "Done" }
            }
        } }
    }
}

#[component]
fn NewEnvModal(on_close: EventHandler<()>, envs: Vec<Env>) -> Element {
    let mut name = use_signal(String::new);
    let mut template = use_signal(|| envs.first().map(|e| e.name.clone()));
    let mut err = use_signal(|| None::<String>);

    rsx! {
        div { class: "modal-bg",
            div { class: "modal",
                h3 { "New environment" }
                label { "name" }
                input {
                    autofocus: true,
                    value: "{name}",
                    oninput: move |e| name.set(e.value()),
                }
                label { "Copy variable names from" }
                select {
                    onchange: move |e| {
                        let v = e.value();
                        template.set(if v.is_empty() { None } else { Some(v) });
                    },
                    option { value: "", "— none —" }
                    for env in envs.iter() {
                        option {
                            value: "{env.name}",
                            selected: template.read().as_deref() == Some(env.name.as_str()),
                            "{env.name}"
                        }
                    }
                }
                if let Some(e) = err.read().as_ref() { div { class: "error", "{e}" } }
                div { class: "modal-actions",
                    button { class: "btn", onclick: move |_| on_close.call(()), "cancel" }
                    button {
                        class: "btn primary",
                        onclick: move |_| {
                            let n = name.read().clone();
                            let t = template.read().clone();
                            if n.trim().is_empty() { err.set(Some("name required".into())); return; }
                            spawn(async move {
                                match api::create_env(&n, t.as_deref()).await {
                                    Ok(_) => on_close.call(()),
                                    Err(e) => err.set(Some(e)),
                                }
                            });
                        },
                        "create"
                    }
                }
            }
        }
    }
}

#[component]
fn EditEnvModal(
    env: Env,
    vault_locked: Signal<bool>,
    on_unlock: EventHandler<()>,
    on_close: EventHandler<()>,
) -> Element {
    let mut vars = use_signal(|| env.variables.clone());
    let mut secret_values = use_signal(std::collections::HashMap::<String, String>::new);
    let mut err = use_signal(|| None::<String>);
    let mut new_name = use_signal(|| env.name.clone());
    let env_name = env.name.clone();
    let env_path = env.path.clone();
    let deleted_env = env.clone();

    let en = env_name.clone();
    use_effect(move || {
        if vault_locked() {
            return;
        }
        let en = en.clone();
        let vs = vars.peek().clone();
        spawn(async move {
            let mut map = std::collections::HashMap::new();
            for v in vs.iter().filter(|v| v.secret) {
                if let Ok(Some(s)) = api::get_secret(&en, &v.name).await {
                    map.entry(v.name.clone()).or_insert(s);
                }
            }
            let mut current = secret_values.write();
            for (name, value) in map {
                current.entry(name).or_insert(value);
            }
        });
    });

    rsx! {
        div { class: "modal-bg",
            div { class: "modal wide",
                h3 { "Environment settings" }
                label { "name" }
                input {
                    value: "{new_name}",
                    oninput: move |e| new_name.set(e.value()),
                }
                div { class: "muted small", "{env_path}" }
                table { class: "vars",
                    thead { tr {
                        th { "name" } th { "value" } th { "secret" } th { "" }
                    } }
                    tbody {
                        for (idx, v) in vars.read().iter().enumerate() {
                            {
                                let vname = v.name.clone();
                                let is_secret = v.secret;
                                let value = if is_secret {
                                    secret_values.read().get(&vname).cloned().unwrap_or_default()
                                } else {
                                    v.value.clone()
                                };
                                rsx! {
                                    tr { key: "{idx}",
                                        td {
                                            input {
                                                value: "{v.name}",
                                                oninput: move |e| {
                                                    let mut cur = vars.read().clone();
                                                    let name = e.value();
                                                    let old_name = cur[idx].name.clone();
                                                    { let mut values = secret_values.write(); if let Some(value) = values.remove(&old_name) { values.insert(name.clone(), value); } }
                                                    cur[idx].name = name;
                                                    vars.set(cur);
                                                },
                                            }
                                        }
                                        td {
                                            input {
                                                r#type: if is_secret { "password" } else { "text" },
                                                value: "{value}",
                                                oninput: move |e| {
                                                    let val = e.value();
                                                    if is_secret {
                                                        let mut m = secret_values.read().clone();
                                                        m.insert(vname.clone(), val);
                                                        secret_values.set(m);
                                                    } else {
                                                        let mut cur = vars.read().clone();
                                                        cur[idx].value = val;
                                                        vars.set(cur);
                                                    }
                                                },
                                            }
                                        }
                                        td {
                                            input {
                                                r#type: "checkbox",
                                                checked: is_secret,
                                                onchange: move |e| {
                                                    let mut cur = vars.read().clone();
                                                    let now_secret = e.checked();
                                                    let vname = cur[idx].name.clone();
                                                    if now_secret {
                                                        // moving plain → secret: preserve the value
                                                        // by seeding it into the secret_values map,
                                                        // then clear the on-disk value field.
                                                        let existing = cur[idx].value.clone();
                                                        if !existing.is_empty() {
                                                            let mut m = secret_values.read().clone();
                                                            m.insert(vname, existing);
                                                            secret_values.set(m);
                                                        }
                                                        cur[idx].value = String::new();
                                                    } else {
                                                        // moving secret → plain: hoist the current
                                                        // secret value (if any) back into the on-disk
                                                        // field, and drop it from the secret map.
                                                        let mut m = secret_values.read().clone();
                                                        if let Some(v) = m.remove(&vname) {
                                                            cur[idx].value = v;
                                                        }
                                                        secret_values.set(m);
                                                    }
                                                    cur[idx].secret = now_secret;
                                                    vars.set(cur);
                                                },
                                            }
                                        }
                                        td {
                                            button {
                                                class: "btn small danger",
                                                onclick: move |_| {
                                                    let mut cur = vars.read().clone();
                                                    cur.remove(idx);
                                                    vars.set(cur);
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
                        let mut cur = vars.read().clone();
                        cur.push(EnvVar::default());
                        vars.set(cur);
                    },
                    "Add variable"
                }

                if let Some(e) = err.read().as_ref() { div { class: "error", "{e}" } }
                if vault_locked() { button { class: "btn", onclick: move |_| on_unlock.call(()), "Unlock credentials…" } }
                div { class: "modal-actions",
                    button { class: "btn ghost danger", onclick: move |_| { let env = deleted_env.clone(); spawn(async move { match api::delete_env(&env).await { Ok(()) => on_close.call(()), Err(message) => err.set(Some(message)) } }); }, "Move to deleted files" }
                    button { class: "btn", onclick: move |_| on_close.call(()), "Cancel" }
                    button {
                        class: "btn primary",
                        onclick: move |_| {
                            let old_name = env_name.clone();
                            let target_name = new_name.read().trim().to_string();
                            let vs = vars.read().clone();
                            let secrets = secret_values.read().clone();
                            let path = env_path.clone();
                            let revision = env.revision.clone();
                            spawn(async move {
                                if target_name.is_empty() {
                                    err.set(Some("name required".into()));
                                    return;
                                }
                                let (final_name, final_path) = if target_name != old_name {
                                    match api::rename_env(&old_name, &target_name).await {
                                        Ok(renamed) => (renamed.name, renamed.path),
                                        Err(e) => { err.set(Some(format!("rename: {}", e))); return; }
                                    }
                                } else {
                                    (old_name.clone(), path.clone())
                                };
                                let stripped: Vec<EnvVar> = vs.iter().map(|v| EnvVar {
                                    name: v.name.clone(),
                                    value: if v.secret { String::new() } else { v.value.clone() },
                                    secret: v.secret,
                                }).collect();
                                let env = Env { name: final_name.clone(), variables: stripped.clone(), path: final_path, revision: if final_name == old_name { revision } else { String::new() } };
                                if let Err(e) = api::save_env(&env).await {
                                    err.set(Some(e));
                                    return;
                                }
                                for v in stripped.iter().filter(|v| v.secret) {
                                    if let Some(val) = secrets.get(&v.name) {
                                        if val.is_empty() {
                                            let _ = api::delete_secret(&final_name, &v.name).await;
                                        } else if let Err(e) = api::set_secret(&final_name, &v.name, val).await {
                                            err.set(Some(format!("secret {}: {}", v.name, e)));
                                            return;
                                        }
                                    }
                                }
                                on_close.call(());
                            });
                        },
                        "save"
                    }
                }
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum ImportAction {
    ChooseFile,
    Preview,
    Import,
}

#[component]
fn ImportCurlModal(
    default_folder: String,
    on_unlock: EventHandler<()>,
    on_close: EventHandler<()>,
) -> Element {
    let mut input = use_signal(String::new);
    let mut name = use_signal(String::new);
    let mut folder = use_signal(|| default_folder);
    let mut preview = use_signal(|| None::<Request>);
    let mut err = use_signal(|| None::<String>);
    let mut action = use_signal(|| None::<ImportAction>);
    let current_action = *action.read();
    let busy = current_action.is_some();
    let has_command = !input.read().trim().is_empty();
    let has_name = !name.read().trim().is_empty();

    let do_preview = move |_| {
        let raw = input.read().clone();
        action.set(Some(ImportAction::Preview));
        err.set(None);
        spawn(async move {
            match api::parse_curl(&raw).await {
                Ok(req) => preview.set(Some(req)),
                Err(error) => {
                    preview.set(None);
                    err.set(Some(error));
                }
            }
            action.set(None);
        });
    };

    let do_import = move |_| {
        let raw = input.read().clone();
        let request_name = name.read().clone();
        let folder = folder.read().clone();
        action.set(Some(ImportAction::Import));
        err.set(None);
        spawn(async move {
            match api::import_curl(&raw, &folder, &request_name).await {
                Ok(_) => on_close.call(()),
                Err(error) => {
                    err.set(Some(error));
                    action.set(None);
                }
            }
        });
    };

    rsx! {
        div { class: "modal-bg",
            div {
                class: "modal import-dialog",
                role: "dialog",
                aria_modal: "true",
                aria_labelledby: "curl-import-title",
                onkeydown: move |e| {
                    if e.key() == Key::Escape && action.peek().is_none() {
                        e.prevent_default();
                        on_close.call(());
                    }
                },
                header { class: "import-header",
                    h3 { id: "curl-import-title", "Import cURL" }
                }
                div { class: "import-content",
                    div { class: "import-field",
                        label { r#for: "curl-import-command", "cURL command" }
                        textarea {
                            id: "curl-import-command",
                            class: "body-text import-command",
                            autofocus: true,
                            disabled: busy,
                            spellcheck: false,
                            value: "{input}",
                            oninput: move |e| {
                                input.set(e.value());
                                preview.set(None);
                                err.set(None);
                            },
                            placeholder: "curl https://api.example.com/items"
                        }
                        div { class: "import-preview-row",
                            button { class: "btn ghost", disabled: busy || !has_command, onclick: do_preview,
                                if current_action == Some(ImportAction::Preview) { "Checking…" } else { "Preview request" }
                            }
                            if let Some(req) = preview.read().as_ref() {
                                div { class: "import-preview-request", role: "status",
                                    span { class: "method method-{req.http.method.to_lowercase()}", "{req.http.method}" }
                                    code { "{req.http.url}" }
                                }
                            }
                        }
                    }
                    div { class: "import-fields",
                        div { class: "import-field",
                            label { r#for: "curl-import-name", "Request name" }
                            input {
                                id: "curl-import-name",
                                disabled: busy,
                                aria_required: "true",
                                value: "{name}",
                                oninput: move |e| { name.set(e.value()); err.set(None); },
                                placeholder: "List items"
                            }
                        }
                        div { class: "import-field",
                            label { r#for: "curl-import-folder", "Save to folder" }
                            input {
                                id: "curl-import-folder",
                                disabled: busy,
                                value: "{folder}",
                                oninput: move |e| { folder.set(e.value()); err.set(None); },
                                placeholder: "Collection root",
                                aria_describedby: "curl-import-folder-hint",
                            }
                            p { id: "curl-import-folder-hint", class: "import-hint", "Leave blank to save at the collection root." }
                        }
                    }
                    if let Some(error) = err.read().as_ref() {
                        p { class: "import-error", role: "alert", "{error}" }
                        if error.to_lowercase().contains("unlock") { button { class: "btn", onclick: move |_| { err.set(None); on_unlock.call(()); }, "Unlock credentials…" } }
                    }
                }
                footer { class: "import-footer",
                    button { class: "btn ghost", disabled: busy, onclick: move |_| on_close.call(()), "Cancel" }
                    button { class: "btn primary", disabled: busy || !has_command || !has_name, onclick: do_import,
                        if current_action == Some(ImportAction::Import) { "Importing…" } else { "Import request" }
                    }
                }
            }
        }
    }
}

#[component]
fn ImportOpenApiModal(
    on_unlock: EventHandler<()>,
    on_close: EventHandler<()>,
    on_toast: EventHandler<String>,
) -> Element {
    let mut spec_path = use_signal(String::new);
    let mut folder_prefix = use_signal(|| "openapi".to_string());
    let mut env_name_override = use_signal(|| None::<String>);
    let mut create_env = use_signal(|| true);
    let mut fill_empty_bodies = use_signal(|| false);
    let mut preview = use_signal(|| None::<ImportPreview>);
    let mut err = use_signal(|| None::<String>);
    let mut action = use_signal(|| None::<ImportAction>);
    let current_action = *action.read();
    let busy = current_action.is_some();
    let has_spec = !spec_path.read().trim().is_empty();
    let has_preview = preview.read().is_some();
    let env_name = use_memo(move || {
        env_name_override
            .read()
            .clone()
            .or_else(|| preview.read().as_ref().map(|spec| slug_env(&spec.title)))
            .unwrap_or_default()
    });

    let choose_file = move |_| {
        action.set(Some(ImportAction::ChooseFile));
        spawn(async move {
            match api::pick_openapi_file().await {
                Ok(Some(path)) => {
                    spec_path.set(path);
                    preview.set(None);
                    err.set(None);
                }
                Ok(None) => {}
                Err(error) => err.set(Some(error)),
            }
            action.set(None);
        });
    };

    let do_preview = move |_| {
        let path = spec_path.read().clone();
        action.set(Some(ImportAction::Preview));
        err.set(None);
        spawn(async move {
            match api::preview_openapi(&path).await {
                Ok(pv) => preview.set(Some(pv)),
                Err(error) => {
                    preview.set(None);
                    err.set(Some(error));
                }
            }
            action.set(None);
        });
    };

    let do_import = move |_| {
        let path = spec_path.read().clone();
        let folder = folder_prefix.read().clone();
        let create = *create_env.read();
        let environment = env_name.read().clone();
        let fill = *fill_empty_bodies.read();
        if create && environment.trim().is_empty() {
            err.set(Some(
                "Enter an environment name or turn off environment creation.".into(),
            ));
            return;
        }
        action.set(Some(ImportAction::Import));
        err.set(None);
        spawn(async move {
            match api::import_openapi(&path, &folder, create, &environment, fill).await {
                Ok(stats) => {
                    on_toast.call(format!(
                        "Imported {} requests, filled {} empty bodies, and skipped {} existing requests",
                        stats.written, stats.filled_empty_bodies, stats.skipped_existing
                    ));
                    on_close.call(());
                }
                Err(error) => {
                    err.set(Some(error));
                    action.set(None);
                }
            }
        });
    };

    rsx! {
        div { class: "modal-bg",
            div {
                class: "modal import-dialog",
                role: "dialog",
                aria_modal: "true",
                aria_labelledby: "openapi-import-title",
                onkeydown: move |e| {
                    if e.key() == Key::Escape && action.peek().is_none() {
                        e.prevent_default();
                        on_close.call(());
                    }
                },
                header { class: "import-header",
                    h3 { id: "openapi-import-title", "Import OpenAPI" }
                }
                div { class: "import-content",
                    div { class: "import-field",
                        label { r#for: "openapi-import-file", "YAML or JSON file" }
                        div { class: "import-file-row",
                            input {
                                id: "openapi-import-file",
                                class: "import-file-path",
                                autofocus: true,
                                disabled: busy,
                                value: "{spec_path}",
                                oninput: move |e| {
                                    spec_path.set(e.value());
                                    preview.set(None);
                                    err.set(None);
                                },
                                placeholder: "/path/to/openapi.yaml"
                            }
                            button { class: "btn", disabled: busy, onclick: choose_file, "Choose file…" }
                            button { class: "btn ghost", disabled: busy || !has_spec, onclick: do_preview,
                                if current_action == Some(ImportAction::Preview) { "Checking…" } else { "Preview" }
                            }
                        }
                    }
                    if let Some(pv) = preview.read().as_ref() {
                        div { class: "import-summary",
                            div { role: "status",
                                strong { "{pv.title}" }
                                if !pv.version.is_empty() {
                                    span { class: "import-version", "{pv.version}" }
                                }
                                p { class: "import-hint", "{pv.op_count} requests in {pv.folder_count} folders" }
                            }
                            if !pv.sample_ops.is_empty() {
                                details {
                                    summary { "Sample requests ({pv.sample_ops.len()})" }
                                    ul { class: "import-samples",
                                        for op in pv.sample_ops.iter() {
                                            li {
                                                span { class: "method method-{op.method.to_lowercase()}", "{op.method}" }
                                                code { "{op.path}" }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    div { class: "import-options",
                        div { class: "import-fields",
                            div { class: "import-field",
                                label { r#for: "openapi-import-folder", "Save to folder" }
                                input {
                                    id: "openapi-import-folder",
                                    disabled: busy,
                                    value: "{folder_prefix}",
                                    oninput: move |e| folder_prefix.set(e.value()),
                                    placeholder: "Collection root"
                                }
                            }
                            div { class: "import-field",
                                label { class: "import-option",
                                    input { r#type: "checkbox", disabled: busy, checked: *create_env.read(), onchange: move |e| {
                                        create_env.set(e.checked());
                                        err.set(None);
                                    } }
                                    "Create an environment"
                                }
                                if *create_env.read() {
                                    input {
                                        aria_label: "Environment name",
                                        disabled: busy,
                                        value: "{env_name}",
                                        oninput: move |e| { env_name_override.set(Some(e.value())); err.set(None); },
                                        placeholder: "Environment name"
                                    }
                                    if let Some(pv) = preview.read().as_ref() {
                                        if !pv.suggested_vars.is_empty() {
                                            ul { class: "import-variables", aria_label: "Suggested environment variables",
                                                for var in pv.suggested_vars.iter() {
                                                    li {
                                                        code { "{var.name}" }
                                                        if var.secret { " (secret)" }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        label { class: "import-option",
                            input {
                                r#type: "checkbox",
                                disabled: busy,
                                checked: *fill_empty_bodies.read(),
                                aria_describedby: "openapi-import-fill-hint",
                                onchange: move |e| fill_empty_bodies.set(e.checked())
                            }
                            "Fill empty JSON bodies in existing requests"
                        }
                        p { id: "openapi-import-fill-hint", class: "import-hint import-option-detail",
                            "Only matching requests with empty JSON bodies are updated. Existing values, examples, and unrelated YAML content are preserved."
                        }
                    }
                    if let Some(error) = err.read().as_ref() {
                        p { class: "import-error", role: "alert", "{error}" }
                        if error.to_lowercase().contains("unlock") { button { class: "btn", onclick: move |_| { err.set(None); on_unlock.call(()); }, "Unlock credentials…" } }
                    }
                }
                footer { class: "import-footer",
                    button { class: "btn ghost", disabled: busy, onclick: move |_| on_close.call(()), "Cancel" }
                    button {
                        class: "btn primary",
                        disabled: busy || !has_preview,
                        onclick: do_import,
                        if current_action == Some(ImportAction::Import) { "Importing…" }
                        else { "Import requests" }
                    }
                }
            }
        }
    }
}

fn slug_env(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect::<String>()
        .trim_matches('_')
        .to_string()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum EditorTab {
    Params,
    Headers,
    Body,
    Auth,
}

#[component]
fn RequestEditor(
    mut draft: Signal<Request>,
    saving: bool,
    saved: bool,
    firing: bool,
    on_fire: EventHandler<()>,
    on_save: EventHandler<()>,
    on_cancel: EventHandler<()>,
    envs: Vec<Env>,
    mut selected_env: Signal<Option<String>>,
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
                select { class: "method-select method-{draft.read().http.method.to_lowercase()}", aria_label: "HTTP method", value: "{draft.read().http.method}", onchange: move |event| draft.write().http.method = event.value(),
                    for method in ["GET","POST","PUT","PATCH","DELETE","HEAD","OPTIONS"] { option { value: method, "{method}" } }
                }
                input { class: "url-input", aria_label: "Request URL or cURL command", placeholder: "Enter a URL or paste cURL", value: "{draft.read().http.url}",
                    oninput: move |event| {
                        let value = event.value();
                        if value.trim_start().starts_with("curl ") {
                            spawn(async move { match api::parse_curl(&value).await {
                                Ok(parsed) => { draft.write().http = parsed.http; on_toast.call("cURL ready to send. Credentials stay in memory until saved securely.".into()); }
                                Err(message) => on_error.call(message),
                            } });
                        } else { draft.write().http.url = value; }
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
                select { id: "active-environment", value: selected_env().unwrap_or_default(), onchange: move |event| { let value = event.value(); selected_env.set(if value.is_empty() { None } else { Some(value) }); },
                    option { value: "", "None" }
                    for env in envs { option { value: "{env.name}", "{env.name}" } }
                }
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
                            for (kind,label) in [("","None"),("json","JSON"),("text","Text")] { button { class: if draft.read().http.body.kind.as_deref().unwrap_or_default() == kind { "tab active" } else { "tab" }, onclick: move |_| draft.write().http.body.kind = if kind.is_empty() { None } else { Some(kind.into()) }, "{label}" } }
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

// -----------------------------------------------------------------------------
// JSON tree — virtual scroll edition.
//
// Instead of recursing into components per node, we flatten the JSON into a
// Vec<Line> once. Each Line is one visible row. The renderer keeps track of
// scroll position + viewport height, then mounts only the ~40 rows that fit
// on screen (plus a small overscan buffer). Collapsing a node hides its
// subtree by filtering the flat index list, which is O(n) once — not a re-diff
// of thousands of components.
// -----------------------------------------------------------------------------

const ROW_HEIGHT: f64 = 20.0;
const OVERSCAN: usize = 8;

#[derive(Clone, PartialEq)]
enum LineKind {
    /// Object/array opening bracket. `id` is the node id; `count` is # children.
    Open {
        id: usize,
        is_array: bool,
        count: usize,
        trailing_comma: bool,
    },
    /// Closing bracket. `id` matches the Open. `trailing_comma` = need "," after.
    Close {
        id: usize,
        is_array: bool,
        trailing_comma: bool,
    },
    /// A leaf key/value line inside an object.
    Kv {
        key: Option<String>,
        value: String,
        class: &'static str,
        trailing_comma: bool,
    },
    /// A leaf value line inside an array.
    Item {
        value: String,
        class: &'static str,
        trailing_comma: bool,
    },
}

#[derive(Clone, PartialEq)]
struct Line {
    depth: usize,
    /// Chain of parent node ids from root to this line. Used to test collapse.
    ancestors: Vec<usize>,
    kind: LineKind,
}

/// Flatten a JSON value into a linear sequence of visible lines.
fn flatten(v: &serde_json::Value) -> Vec<Line> {
    let mut out = Vec::new();
    let mut next_id = 0usize;
    walk(v, 0, &[], None, true, &mut next_id, &mut out);
    out
}

fn walk(
    v: &serde_json::Value,
    depth: usize,
    ancestors: &[usize],
    key: Option<&str>,
    is_last: bool,
    next_id: &mut usize,
    out: &mut Vec<Line>,
) {
    let key_str = key.map(|k| serde_json::to_string(k).unwrap_or_else(|_| format!("\"{}\"", k)));
    let trailing = !is_last;
    match v {
        serde_json::Value::Object(obj) => {
            let id = *next_id;
            *next_id += 1;
            let mut new_ancestors = ancestors.to_vec();
            out.push(Line {
                depth,
                ancestors: new_ancestors.clone(),
                kind: LineKind::Open {
                    id,
                    is_array: false,
                    count: obj.len(),
                    trailing_comma: false,
                },
            });
            // key label for the opening line lives inside Open render via `key_str`
            // but we render key separately in the row builder — encode it as an
            // Item-shaped extension? Simpler: prepend key by putting it in the
            // Kv line via a virtual approach. We instead flatten by rendering
            // "key: {" on the same line as the open; do that in build_row.
            // For that we need to stash the key on the Open — extend LineKind:
            //   ...already handled at row build time via ancestors trail.
            // Simpler: just push a Kv-style line marking open. Redo:
            //   pop the just-pushed Open and replace with a proper compound line.
            let _ = key_str.clone(); // key label handled in build_row via prev line lookup? too complex.
            new_ancestors.push(id);
            let entries: Vec<(&String, &serde_json::Value)> = obj.iter().collect();
            let n = entries.len();
            for (i, (k, val)) in entries.iter().enumerate() {
                walk(
                    val,
                    depth + 1,
                    &new_ancestors,
                    Some(k.as_str()),
                    i + 1 == n,
                    next_id,
                    out,
                );
            }
            out.push(Line {
                depth,
                ancestors: ancestors.to_vec(),
                kind: LineKind::Close {
                    id,
                    is_array: false,
                    trailing_comma: trailing,
                },
            });
        }
        serde_json::Value::Array(arr) => {
            let id = *next_id;
            *next_id += 1;
            let mut new_ancestors = ancestors.to_vec();
            out.push(Line {
                depth,
                ancestors: new_ancestors.clone(),
                kind: LineKind::Open {
                    id,
                    is_array: true,
                    count: arr.len(),
                    trailing_comma: false,
                },
            });
            new_ancestors.push(id);
            let n = arr.len();
            for (i, item) in arr.iter().enumerate() {
                walk(
                    item,
                    depth + 1,
                    &new_ancestors,
                    None,
                    i + 1 == n,
                    next_id,
                    out,
                );
            }
            out.push(Line {
                depth,
                ancestors: ancestors.to_vec(),
                kind: LineKind::Close {
                    id,
                    is_array: true,
                    trailing_comma: trailing,
                },
            });
        }
        serde_json::Value::Null => {
            out.push(Line {
                depth,
                ancestors: ancestors.to_vec(),
                kind: match key_str {
                    Some(k) => LineKind::Kv {
                        key: Some(k),
                        value: "null".into(),
                        class: "j-null",
                        trailing_comma: trailing,
                    },
                    None => LineKind::Item {
                        value: "null".into(),
                        class: "j-null",
                        trailing_comma: trailing,
                    },
                },
            });
        }
        serde_json::Value::Bool(b) => {
            let val = b.to_string();
            out.push(Line {
                depth,
                ancestors: ancestors.to_vec(),
                kind: match key_str {
                    Some(k) => LineKind::Kv {
                        key: Some(k),
                        value: val,
                        class: "j-bool",
                        trailing_comma: trailing,
                    },
                    None => LineKind::Item {
                        value: val,
                        class: "j-bool",
                        trailing_comma: trailing,
                    },
                },
            });
        }
        serde_json::Value::Number(n) => {
            let val = n.to_string();
            out.push(Line {
                depth,
                ancestors: ancestors.to_vec(),
                kind: match key_str {
                    Some(k) => LineKind::Kv {
                        key: Some(k),
                        value: val,
                        class: "j-num",
                        trailing_comma: trailing,
                    },
                    None => LineKind::Item {
                        value: val,
                        class: "j-num",
                        trailing_comma: trailing,
                    },
                },
            });
        }
        serde_json::Value::String(s) => {
            let val = serde_json::to_string(s).unwrap_or_else(|_| format!("\"{}\"", s));
            out.push(Line {
                depth,
                ancestors: ancestors.to_vec(),
                kind: match key_str {
                    Some(k) => LineKind::Kv {
                        key: Some(k),
                        value: val,
                        class: "j-str",
                        trailing_comma: trailing,
                    },
                    None => LineKind::Item {
                        value: val,
                        class: "j-str",
                        trailing_comma: trailing,
                    },
                },
            });
        }
    }
}

/// Compute the list of line indices visible under the current `collapsed` set.
/// A line is visible unless any of its ancestor ids is in collapsed. Skips
/// entire subtrees efficiently by tracking a hide-until-close counter.
fn line_matches(line: &Line, needle_lower: &str) -> bool {
    match &line.kind {
        LineKind::Kv { key, value, .. } => {
            key.as_deref()
                .map(|k| k.to_lowercase().contains(needle_lower))
                .unwrap_or(false)
                || value.to_lowercase().contains(needle_lower)
        }
        LineKind::Item { value, .. } => value.to_lowercase().contains(needle_lower),
        _ => false,
    }
}

fn compute_visible(
    lines: &[Line],
    collapsed: &std::collections::HashSet<usize>,
    query: &str,
) -> Vec<usize> {
    // Search mode: find matching lines, force-expand their ancestor chain, keep
    // only matches + their Open/Close bracket rows for context.
    if !query.is_empty() {
        let needle = query.to_lowercase();
        let mut keep_ancestors: std::collections::HashSet<usize> = Default::default();
        let mut matched_indices: Vec<usize> = Vec::new();
        for (i, line) in lines.iter().enumerate() {
            if line_matches(line, &needle) {
                matched_indices.push(i);
                for a in &line.ancestors {
                    keep_ancestors.insert(*a);
                }
            }
        }
        // Include matched lines + Open/Close rows whose id is a kept ancestor
        // (so structure remains visible around matches).
        let mut out: Vec<usize> = Vec::with_capacity(matched_indices.len() * 3);
        for (i, line) in lines.iter().enumerate() {
            let keep = matched_indices.binary_search(&i).is_ok()
                || match &line.kind {
                    LineKind::Open { id, .. } | LineKind::Close { id, .. } => {
                        keep_ancestors.contains(id)
                    }
                    _ => false,
                };
            if keep {
                out.push(i);
            }
        }
        return out;
    }

    let mut out = Vec::with_capacity(lines.len());
    let mut hide_ids: Vec<usize> = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        // Are we inside a collapsed subtree? If any of this line's ancestors
        // is currently in the hide stack, skip. Except the Open line of a
        // collapsed node itself, which stays visible so user can toggle it.
        let inside_hidden = hide_ids.iter().any(|h| line.ancestors.contains(h));
        if !inside_hidden {
            out.push(i);
        }
        match &line.kind {
            LineKind::Open { id, .. } => {
                if collapsed.contains(id) {
                    hide_ids.push(*id);
                }
            }
            LineKind::Close { id, .. } => {
                if let Some(pos) = hide_ids.iter().position(|h| h == id) {
                    hide_ids.remove(pos);
                    // Also hide the Close row itself: rewind out if we just
                    // pushed a Close under a collapse trigger. Simpler: drop
                    // the last pushed index if it matches this Close.
                    if !inside_hidden && out.last() == Some(&i) {
                        out.pop();
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// Compact summary label for a collapsed node.
fn collapsed_summary(kind: &LineKind) -> String {
    match kind {
        LineKind::Open {
            is_array: true,
            count,
            ..
        } => format!("[ …{} items ]", count),
        LineKind::Open {
            is_array: false,
            count,
            ..
        } => format!("{{ …{} keys }}", count),
        _ => String::new(),
    }
}

#[component]
fn JsonTree(text: String) -> Element {
    let parsed = serde_json::from_str::<serde_json::Value>(&text);
    let text_fallback = text.clone();
    let Ok(root) = parsed else {
        return rsx! { pre { class: "body-json", "{text_fallback}" } };
    };

    let flat = use_hook(|| flatten(&root));
    // Seed: collapse anything below depth 2, plus any array > 20.
    let initial_collapsed: std::collections::HashSet<usize> = flat
        .iter()
        .filter_map(|l| match &l.kind {
            LineKind::Open {
                id,
                count,
                is_array,
                ..
            } if l.depth >= 2 || (*is_array && *count > 20) => Some(*id),
            _ => None,
        })
        .collect();
    let lines = use_signal(move || flat.clone());
    let mut collapsed = use_signal(move || initial_collapsed.clone());
    let mut scroll_top = use_signal(|| 0.0f64);
    let mut viewport_h = use_signal(|| 400.0f64);
    let mut query = use_signal(String::new);

    let visible =
        use_memo(move || compute_visible(&lines.read(), &collapsed.read(), &query.read()));
    let match_count = use_memo(move || {
        let q = query.read();
        if q.is_empty() {
            return 0usize;
        }
        let needle = q.to_lowercase();
        lines
            .read()
            .iter()
            .filter(|l| line_matches(l, &needle))
            .count()
    });

    rsx! { div { class: "json-tree-wrap",
        div { class: "json-search",
            input {
                class: "json-search-input",
                placeholder: "search response…",
                value: "{query}",
                oninput: move |e| { query.set(e.value()); scroll_top.set(0.0); },
                onkeydown: move |e| {
                    if e.key() == Key::Escape { query.set(String::new()); }
                },
            }
            if !query.read().is_empty() {
                span { class: "muted small", "{match_count} matches" }
                button {
                    class: "btn small ghost",
                    onclick: move |_| query.set(String::new()),
                    "clear"
                }
            }
        }
        div {
            class: "json-viewport",
            onmounted: move |m| {
                spawn(async move {
                    if let Ok(rect) = m.get_client_rect().await {
                        viewport_h.set(rect.size.height);
                    }
                });
            },
            onscroll: move |e| {
                // Dioxus scroll event carries no delta by default; read from DOM.
                let _ = e;
                if let Some(el) = web_sys::window()
                    .and_then(|w| w.document())
                    .and_then(|d| d.query_selector(".json-viewport").ok().flatten())
                {
                    scroll_top.set(el.scroll_top() as f64);
                }
            },
            {
                // Snapshot only the window we need — cloning the entire lines
                // Vec on every scroll tick pegs the CPU on large responses.
                let vis_r = visible.read();
                let total_h = vis_r.len() as f64 * ROW_HEIGHT;
                let start = ((*scroll_top.read() / ROW_HEIGHT) as usize).saturating_sub(OVERSCAN);
                let visible_count = (*viewport_h.read() / ROW_HEIGHT).ceil() as usize + OVERSCAN * 2;
                let end = (start + visible_count).min(vis_r.len());
                let offset_y = start as f64 * ROW_HEIGHT;
                let window_indices: Vec<usize> = vis_r[start..end].to_vec();
                drop(vis_r);
                let lines_r = lines.read();
                let window: Vec<Line> = window_indices.iter().map(|&i| lines_r[i].clone()).collect();
                drop(lines_r);

                rsx! {
                    div {
                        class: "json-spacer",
                        style: "height: {total_h}px; position: relative;",
                        div {
                            class: "json-window",
                            style: "position: absolute; top: {offset_y}px; left: 0; right: 0;",
                            for line in window.iter() {
                                {
                                    let line = line.clone();
                                    let pad = line.depth * 16;
                                    let comma = |t: bool| if t { "," } else { "" };
                                    let row = match &line.kind {
                                        LineKind::Open { id, is_array, count: _, trailing_comma } => {
                                            let is_col = collapsed.read().contains(id);
                                            let node_id = *id;
                                            let arrow = if is_col { "▶" } else { "▼" };
                                            let brace = if *is_array { "[" } else { "{" };
                                            let summary = if is_col { collapsed_summary(&line.kind) } else { String::new() };
                                            let tail = comma(is_col && *trailing_comma);
                                            rsx! {
                                                div { class: "j-row", style: "padding-left: {pad}px",
                                                    span {
                                                        class: "j-toggle",
                                                        onclick: move |_| {
                                                            let mut s = collapsed.read().clone();
                                                            if !s.insert(node_id) { s.remove(&node_id); }
                                                            collapsed.set(s);
                                                        },
                                                        "{arrow} "
                                                    }
                                                    if is_col {
                                                        span { class: "j-summary", "{summary}{tail}" }
                                                    } else {
                                                        span { class: "j-punct", "{brace}" }
                                                    }
                                                }
                                            }
                                        }
                                        LineKind::Close { id: _, is_array, trailing_comma } => {
                                            let brace = if *is_array { "]" } else { "}" };
                                            let tail = comma(*trailing_comma);
                                            rsx! {
                                                div { class: "j-row", style: "padding-left: {pad}px",
                                                    span { class: "j-punct", "{brace}{tail}" }
                                                }
                                            }
                                        }
                                        LineKind::Kv { key, value, class, trailing_comma } => {
                                            let tail = comma(*trailing_comma);
                                            let k = key.clone().unwrap_or_default();
                                            let cls = *class;
                                            let v = value.clone();
                                            rsx! {
                                                div { class: "j-row", style: "padding-left: {pad}px",
                                                    span { class: "j-key", "{k}" }
                                                    span { class: "j-punct", ": " }
                                                    span { class: "{cls}", "{v}{tail}" }
                                                }
                                            }
                                        }
                                        LineKind::Item { value, class, trailing_comma } => {
                                            let tail = comma(*trailing_comma);
                                            let cls = *class;
                                            let v = value.clone();
                                            rsx! {
                                                div { class: "j-row", style: "padding-left: {pad}px",
                                                    span { class: "{cls}", "{v}{tail}" }
                                                }
                                            }
                                        }
                                    };
                                    rsx! { {row} }
                                }
                            }
                        }
                    }
                }
            }
        }
    }}
}
