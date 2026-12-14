//! API workspace state, toolbar, and request list. Child components receive
//! the editor state and callbacks they need from `App`.

#![allow(non_snake_case)]

mod environments;
mod imports;
mod json_tree;
mod mcp_help;
mod request_editor;

use self::mcp_help::McpHelpPanel;
use crate::api;
use crate::types::*;
use dioxus::prelude::*;
use environments::{EditEnvModal, EnvironmentManager, NewEnvModal};
use imports::{ImportCurlModal, ImportOpenApiModal};
use json_tree::JsonTree;
use request_editor::RequestEditor;
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;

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

const REQUEST_BATCH_SIZE: usize = 300;

static THEME: Asset = asset!("/assets/shared/theme.css");
static CSS: Asset = asset!("/assets/workspace/styles.css");
static WORKSPACE_CSS: Asset = asset!("/assets/workspace/workspace.css");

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
    let mut visible_count = use_signal(|| REQUEST_BATCH_SIZE);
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
    let calls = crate::activity::use_activity();
    let waiting = crate::activity::pending(&calls.read());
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
        document::eval(include_str!("../../assets/shared/theme.js"));
        document::eval(include_str!("../../assets/workspace/workspace.js"));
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
        spawn(async move {
            let mut events = document::eval(
                "await window.__TAURI__.event.listen('vault-unlocked',()=>dioxus.send(true));await new Promise(()=>{});",
            );
            while events.recv::<bool>().await.is_ok() {
                vault_locked.set(false);
                if let Ok(status) = api::vault_status().await {
                    vault_exists.set(status.exists);
                }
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

    let environment_needs_unlock =
        vault_locked() && matches!(modal(), Modal::ManageEnvs | Modal::EditEnv | Modal::NewEnv);
    rsx! {
        link { rel: "stylesheet", href: THEME }
        link { rel: "stylesheet", href: CSS }
        link { rel: "stylesheet", href: WORKSPACE_CSS }
        link { rel: "stylesheet", href: crate::activity::CSS }
        div { class: "app consumer-app",
            header { class: "topbar",
                span { class: "brand", "hitr" }
                span { class: "workspace-name", "APIs" }
                span { class: "workspace-divider-vertical", aria_hidden: "true" }
                button { class: "btn ghost workspace-notes", title: "Return to notes, tasks, and reminders", onclick: move |_| { spawn(async move { if let Err(message) = api::open_notes_workspace().await { error.set(Some(message)); } }); }, "Notes" }
                span { class: "sep" }
                div { class: "layout-control", role: "group", aria_label: "Request layout",
                    for side_by_side in [false, true] {
                        button {
                            class: if preferences().side_by_side == side_by_side { "layout-button active" } else { "layout-button" },
                            aria_label: if side_by_side { "Side by side" } else { "Stacked" },
                            aria_pressed: preferences().side_by_side == side_by_side,
                            title: if side_by_side { "Side by side (stacked in narrow windows)" } else { "Stacked" },
                            disabled: !ready(),
                            onclick: move |_| {
                                spawn(async move {
                                    match api::set_request_layout(side_by_side).await {
                                        Ok(()) => preferences.write().side_by_side = side_by_side,
                                        Err(message) => error.set(Some(message)),
                                    }
                                });
                            },
                            svg { view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "1.8", stroke_linecap: "round", stroke_linejoin: "round", "aria-hidden": "true",
                                rect { x: "3", y: "4", width: "18", height: "16", rx: "2" }
                                if side_by_side { path { d: "M12 4v16" } } else { path { d: "M3 12h18" } }
                            }
                        }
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
                    class: "btn ghost topbar-icon agent-toggle", "data-waiting": waiting,
                    title: if waiting > 0 { format!("Review {waiting} pending MCP request(s)") } else { "Agent access (MCP)".into() },
                    aria_label: if waiting > 0 { format!("Agent access (MCP), {waiting} waiting") } else { "Agent access (MCP)".into() }, aria_expanded: mcp_help_open(),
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
                        input { id: "request-search", class: "search", placeholder: "Find a request…", aria_label: "Find a request", value: "{filter}", oninput: move |event| { filter.set(event.value()); visible_count.set(REQUEST_BATCH_SIZE); } }
                        button { id: "new-request", class: "btn", title: "New request (⌘N)", disabled: navigating(), onclick: move |_| navigate.call(None), "+ New" }
                        div { class: "import-actions",
                            button { class: "btn ghost topbar-icon", title: "Import cURL command", aria_label: "Import cURL command", onclick: move |_| modal.set(Modal::ImportCurl),
                                svg { view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "1.8", stroke_linecap: "round", stroke_linejoin: "round", "aria-hidden": "true",
                                    rect { x: "2", y: "4", width: "20", height: "16", rx: "3" }
                                    path { d: "m6 9 3 3-3 3m6 0h5" }
                                }
                            }
                            button { class: "btn ghost topbar-icon", title: "Import OpenAPI file", aria_label: "Import OpenAPI file", onclick: move |_| modal.set(Modal::ImportOpenApi),
                                svg { view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "1.8", stroke_linecap: "round", stroke_linejoin: "round", "aria-hidden": "true",
                                    path { d: "M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8zm0 0v6h6M9 12l-2 3 2 3m6-6 2 3-2 3" }
                                }
                            }
                        }
                    }
                    div { class: "list", role: "list", aria_label: "Requests",
                        button { class: if selected_req().is_none() { "draft-row selected" } else { "draft-row" }, disabled: navigating(), onclick: move |_| navigate.call(None), span { "Untitled draft" } small { "Local to this Mac" } }
                        for req in matches.iter().take(visible_count()) {
                            ReqRow { key: "{req.id}", id: req.id.clone(), method: req.method.clone(), name: req.name.clone(), rel_path: req.rel_path.clone(), selected: selected_req().as_deref() == Some(&req.id), disabled: navigating(), on_select: move |id| navigate.call(Some(id)) }
                        }
                        if matches.is_empty() { div { class: "list-empty", if filter().is_empty() { "Save a request to keep it here. You can start with a URL or import cURL." } else { "No matching requests. Try a name, method, or URL." } } }
                        if matches.len() > visible_count() { button { class: "btn load-more", onclick: move |_| visible_count += REQUEST_BATCH_SIZE, "Show more requests" } }
                    }
                    footer { class: "collection-footer", "{collection.read().requests.len()} saved requests" }
                }
                main { class: "pane response request-workspace", "data-layout": if preferences().side_by_side { "side-by-side" } else { "stacked" },
                    RequestEditor {
                        draft, saving: saving(), saved: last_saved.read().as_ref() == Some(&*draft.read()),
                        firing: execution.is_some(), on_fire: move |_| fire.call(()), on_save: move |_| save.call(()),
                        on_cancel: move |_| { if let Some(id) = execution.clone() { spawn(async move { if let Err(message) = api::cancel_request(&id).await { error.set(Some(message)); } }); } },
                        envs: collection.read().envs.clone(), selected_env, vault_locked: vault_locked(), on_unlock: move |_| unlocking.set(true),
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
                    h4 { "Local data" }
                    label { class: "setting-check", input { r#type: "checkbox", checked: preferences().history_enabled, onchange: move |event| { let enabled = event.checked(); spawn(async move { match api::set_history_enabled(enabled).await { Ok(()) => preferences.write().history_enabled = enabled, Err(message) => error.set(Some(message)) } }); } } "Keep response history" }
                    p { "History keeps 20 responses per saved request. Known credentials are redacted; other API data may be sensitive. History files are not encrypted." }
                    button { class: "btn", onclick: move |_| { spawn(async move { match api::export_backup().await { Ok(Some(_)) => toast.set(Some("Backup exported. Credentials and response history are excluded.".into())), Err(message) => error.set(Some(message)), _ => {} } }); }, "Export collection and notes…" }
                    button { class: "btn", onclick: move |_| { spawn(async move { match api::restore_deleted_file().await { Ok(_) => { load_all.call(()); toast.set(Some("Deleted file restored".into())); }, Err(message) => error.set(Some(message)) } }); }, "Restore last deleted file" }
                    button { class: "btn", onclick: move |_| load_all.call(()), "Reload collection" }
                    p { class: "muted", "Keyboard: ⌘N draft · ⌘K find · ⌘Enter send · ⌘S save · Esc close dialog" }
                    div { class: "modal-actions", button { class: "btn primary", onclick: move |_| settings.set(false), "Done" } }
                } }
            }
            match modal() {
                _ if environment_needs_unlock => rsx! {},
                Modal::None => rsx! {},
                Modal::ManageEnvs => rsx! { EnvironmentManager { envs: collection.read().envs.clone(), active: selected_env(), on_edit: move |env| { editing_env.set(Some(env)); modal.set(Modal::EditEnv); }, on_new: move |_| modal.set(Modal::NewEnv), on_close: move |_| modal.set(Modal::None) } },
                Modal::NewEnv => rsx! { NewEnvModal { envs: collection.read().envs.clone(), on_close: move |_| { modal.set(Modal::ManageEnvs); load_all.call(()); } } },
                Modal::EditEnv => rsx! { if let Some(env) = editing_env() { EditEnvModal { env, on_close: move |_| { modal.set(Modal::ManageEnvs); load_all.call(()); } } } },
                Modal::ImportCurl => rsx! { ImportCurlModal { default_folder: String::new(), on_unlock: move |_| unlocking.set(true), on_close: after_import } },
                Modal::ImportOpenApi => rsx! { ImportOpenApiModal { on_unlock: move |_| unlocking.set(true), on_close: after_import, on_toast: move |message| toast.set(Some(message)) } },
            }
            if unlocking() || environment_needs_unlock {
                UnlockModal {
                    exists: vault_exists(),
                    on_unlocked: move |_| {
                        vault_locked.set(false);
                        vault_exists.set(true);
                        unlocking.set(false);
                        failed_save.set(None);
                    },
                    on_close: move |_| {
                        unlocking.set(false);
                        if environment_needs_unlock { modal.set(Modal::None); }
                    },
                }
            }
            if mcp_help_open() && !unlocking() { McpHelpPanel { calls, on_unlock: move |_| unlocking.set(true), vault_locked: vault_locked(), envs: collection.read().envs.clone(), on_close: move |_| mcp_help_open.set(false) } }
            if let Some(message) = toast() { div { class: "toast", role: "status", "{message}" button { class: "btn ghost", onclick: move |_| toast.set(None), "×" } } }
        }
    }
}

#[component]
pub(crate) fn UnlockModal(
    exists: bool,
    on_unlocked: EventHandler<()>,
    on_close: EventHandler<()>,
) -> Element {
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
