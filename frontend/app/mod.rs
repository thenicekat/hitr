//! API workspace state, toolbar, and request list. Child components receive
//! the editor state and callbacks they need from `App`.

#![allow(non_snake_case)]

mod commands;
mod library;
mod response;
use crate::icons::{Icon, Symbol};
mod agent_access;
mod environments;
mod imports;
mod json_tree;
mod plugins;
mod request_editor;

use crate::api;
use crate::types::*;
use agent_access::{AgentAccess, use_mcp_settings};
use commands::{Command, Commands};
use dioxus::prelude::*;
use environments::{EditEnvModal, EnvironmentManager, NewEnvModal};
use imports::{ImportCurlModal, ImportOpenApiModal};
use request_editor::RequestEditor;
use response::Response;
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;

pub(crate) fn is_production(name: &str) -> bool {
    name.split(|c: char| !c.is_ascii_alphanumeric()).any(|s| {
        ["prod", "production", "live"]
            .iter()
            .any(|label| s.eq_ignore_ascii_case(label))
    })
}

fn body_size(bytes: usize) -> String {
    match bytes {
        0..1024 => format!("{bytes} B"),
        1024..1_048_576 => format!("{:.1} KiB", bytes as f64 / 1024.0),
        _ => format!("{:.1} MiB", bytes as f64 / 1_048_576.0),
    }
}

fn copy_to_clipboard(text: &str, success: &'static str, feedback: EventHandler<String>) {
    let Some(win) = web_sys::window() else { return };
    let result = win.navigator().clipboard().write_text(text);
    spawn(async move {
        let message = if wasm_bindgen_futures::JsFuture::from(result).await.is_ok() {
            success
        } else {
            "Could not copy. Check clipboard access and try again."
        };
        feedback.call(message.into());
    });
}

fn copy_redacted_curl(
    req: Request,
    environment: Option<String>,
    feedback: EventHandler<String>,
    on_error: EventHandler<String>,
) {
    spawn(async move {
        match api::to_curl(&req, environment.as_deref(), false).await {
            Ok(command) => {
                copy_to_clipboard(&command, "cURL copied with credentials redacted", feedback)
            }
            Err(message) => on_error.call(message),
        }
    });
}

fn install_shortcuts(fire: Callback<()>) {
    let Some(win) = web_sys::window() else { return };
    let Some(doc) = win.document() else { return };
    let shortcut_document = doc.clone();
    let cb = Closure::<dyn FnMut(web_sys::KeyboardEvent)>::new(move |e: web_sys::KeyboardEvent| {
        let mod_key = e.meta_key() || e.ctrl_key();
        if shortcut_document
            .query_selector(".modal-bg, .request-workspace[hidden]")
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
    NewEnv,
    EditEnv,
    ImportCurl,
    ImportOpenApi,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Requests,
    AgentAccess,
    Plugins,
    Notes,
}

impl Page {
    fn tab(self) -> (&'static str, &'static str, Symbol) {
        match self {
            Self::Requests => ("requests", "Requests", Symbol::File),
            Self::AgentAccess => ("agent-access", "Agent Access & Environments", Symbol::Agent),
            Self::Plugins => ("plugins", "Plugins", Symbol::Plugins),
            Self::Notes => ("notes", "Notes", Symbol::Notes),
        }
    }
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
    let mut sidebar_hidden = use_signal(|| false);
    let mut page = use_signal(|| Page::Requests);
    let mut notes_opened = use_signal(|| false);
    let mut commands_open = use_signal(|| false);
    let mut recent_requests = use_signal(Vec::<String>::new);
    use_context_provider(|| commands::Workspace {
        recent: recent_requests,
        environment: selected_env,
    });
    let mut filter = use_signal(String::new);
    let mut visible_count = use_signal(|| REQUEST_BATCH_SIZE);
    let mut response = use_signal(|| None::<FiredResponse>);
    let mut response_revision = use_signal(|| 0u64);
    let show_response = use_callback(move |next: Option<FiredResponse>| {
        response_revision += 1;
        response.set(next);
    });
    let mut history = use_signal(Vec::<FiredResponse>::new);
    let mut response_view = use_signal(|| "draft".to_string());
    let mut running = use_signal(std::collections::HashMap::<String, String>::new);
    let mut error = use_signal(|| None::<String>);
    let mut save_error = use_signal(|| None::<String>);
    let mut toast = use_signal(|| None::<String>);
    use_effect(move || {
        if let Some(message) = toast() {
            spawn(async move {
                gloo_timers::future::TimeoutFuture::new(4300).await;
                if toast.peek().as_ref() == Some(&message) {
                    toast.set(None);
                }
            });
        }
    });
    let mut modal = use_signal(|| Modal::None);
    let mut editing_env = use_signal(|| None::<Env>);
    let mut appearance = use_signal(NotesPreferences::default);
    let mut vault_locked = use_signal(|| true);
    let mut vault_exists = use_signal(|| false);
    let mut unlocking = use_signal(|| false);
    let mut settings = use_signal(|| false);
    let mut collection_menu = use_signal(|| false);
    let calls = crate::activity::use_activity();
    let waiting = crate::activity::pending(&calls.read());
    let mut plugin_page = use_signal(|| None::<Provider>);
    let plugins_visible = use_memo(move || page() == Page::Plugins);
    let open_plugins = use_callback(move |target: Option<Provider>| {
        plugin_page.set(target);
        page.set(Page::Plugins);
    });
    let mut show_activity = use_signal(|| false);
    let open_agent_access = use_callback(move |()| {
        let has_pending = crate::activity::pending(&calls.peek()) > 0;
        if *page.peek() != Page::AgentAccess || has_pending {
            show_activity.set(has_pending);
        }
        page.set(Page::AgentAccess);
    });
    let open_environments = use_callback(move |()| {
        show_activity.set(false);
        page.set(Page::AgentAccess);
        document::eval(
            "requestAnimationFrame(()=>document.getElementById('workspace-environments-title')?.focus())",
        );
    });
    let root = use_memo(move || collection.read().root.clone());
    let management_visible = use_memo(move || page() == Page::AgentAccess);
    let mcp_settings = use_mcp_settings(management_visible, root);
    use_context_provider(|| mcp_settings);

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
            show_response.call(None);
        }
        history.set(Vec::new());
        if let Some(id) = id {
            commands::remember(&mut recent_requests.write(), &id);
            spawn(async move {
                match api::load_history(&id).await {
                    Ok(items) if selected_req.peek().as_ref() == Some(&id) => {
                        if !keep_response {
                            show_response.call(items.first().cloned());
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
            let renamed = req.info.name != saved.info.name;
            *req = saved.clone();
            if !renamed {
                return;
            }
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
            let opening_draft = id.is_none();
            selected_req.set(id);
            page.set(Page::Requests);
            navigating.set(false);
            if opening_draft {
                document::eval(
                    "requestAnimationFrame(()=>document.querySelector('.url-input')?.focus())",
                );
            }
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
        if snapshot.http.url.trim().is_empty() || running.peek().contains_key(&key) {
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
                        show_response.call(Some(result));
                        if !snapshot.id.is_empty()
                            && let Ok(items) = api::load_history(&snapshot.id).await
                            && selected_req.peek().as_ref() == Some(&snapshot.id)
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
        document::eval(include_str!("../../assets/shared/dialogs.js"));
        document::eval(include_str!("../../assets/workspace/workspace.js"));
        install_input_attrs();
        install_shortcuts(fire);
        load_all.call(());
        document::eval(
            r#"
            document.addEventListener('keydown', event => {
                if (document.querySelector('.modal-bg')) return;
                const action = {n:'new-request', k:'quick-actions', s:'save-request'}[event.key.toLowerCase()];
                if (action === 'quick-actions' && event.target.closest?.('#workspace-notes')) return;
                if (action === 'save-request' && document.querySelector('.request-workspace[hidden]')) return;
                if ((event.metaKey || event.ctrlKey) && action) {
                    event.preventDefault();
                    document.getElementById(action)?.click();
                }
            });
            let lastActivity=0;
            const touch=()=>{if(Date.now()-lastActivity>30000){lastActivity=Date.now();window.__TAURI__.core.invoke('touch_vault');}};
            document.addEventListener('keydown',touch);document.addEventListener('pointerdown',touch);
            window.__TAURI__.event.listen('vault-locked',()=>window.dispatchEvent(new Event('hitr-vault-locked')));
        "#,
        );
        spawn(async move {
            let mut events = document::eval(include_str!("../../assets/shared/theme.js"));
            while let Ok(prefs) = events.recv::<NotesPreferences>().await {
                appearance.set(prefs);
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
                    recent_requests.write().clear();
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
    let key = request_key(&draft.read());
    let execution = running.read().get(&key).cloned();
    let root = collection.read().root.clone();
    let default_root = collection.read().default_root.clone();
    let title = if root == default_root {
        "My collection".to_string()
    } else {
        std::path::Path::new(&root)
            .file_name()
            .map_or_else(|| root.clone(), |name| name.to_string_lossy().into_owned())
    };

    let environment_needs_unlock =
        vault_locked() && matches!(modal(), Modal::EditEnv | Modal::NewEnv);
    let notes_visible = page() == Page::Notes;
    rsx! {
        link { rel: "stylesheet", href: THEME }
        link { rel: "stylesheet", href: CSS }
        link { rel: "stylesheet", href: WORKSPACE_CSS }
        link { rel: "stylesheet", href: crate::activity::CSS }
        div { class: "app consumer-app",
            div { class: "reflection", aria_hidden: "true" }
            div { class: "alerts",
                if let Some(message) = error() {
                    div { class: "workspace-message error", role: "alert",
                        span { "{message}" }
                        button {
                            class: "btn ghost",
                            onclick: move |_| error.set(None),
                            "Dismiss"
                        }
                    }
                }
                if let Some(message) = save_error() {
                    div { class: "workspace-message error", role: "alert",
                        span { "{message}" }
                        button {
                            class: "btn ghost",
                            onclick: move |_| {
                                failed_save.set(None);
                                save.call(());
                            },
                            "Retry save"
                        }
                        button {
                            class: "btn ghost",
                            onclick: move |_| unlocking.set(true),
                            "Unlock credentials"
                        }
                        button {
                            class: "btn ghost",
                            onclick: move |_| {
                                let mut copy = draft();
                                copy.path.clear();
                                copy.id.clear();
                                copy.rel_path.clear();
                                copy.revision.clear();
                                copy.info.name = format!("{} copy", copy.info.name);
                                scratch.set(copy);
                                navigate.call(None);
                            },
                            "Keep draft as new"
                        }
                    }
                }
                if !collection.read().warnings.is_empty() {
                    details { class: "collection-warnings",
                        summary { "{collection.read().warnings.len()} collection files need attention" }
                        for warning in collection.read().warnings.iter() {
                            p { "{warning}" }
                        }
                        button { class: "btn", onclick: move |_| load_all.call(()), "Reload collection" }
                    }
                }
            }
            div { class: "main", "data-compact": sidebar_hidden() || notes_visible,
                aside {
                    class: "pane requests",
                    hidden: sidebar_hidden() || notes_visible,
                    aria_label: "Saved requests",
                    div { class: "rail-drag", "data-tauri-drag-region": "",
                        button {
                            class: "btn icon sidebar-toggle",
                            aria_label: "Hide sidebar",
                            title: "Hide sidebar (⌘\\)",
                            onclick: move |_| sidebar_hidden.set(true),
                            Icon { symbol: Symbol::Rail }
                        }
                    }
                    div { class: "collection-selector",
                        button {
                            class: "collection-name",
                            title: "Choose a collection",
                            aria_expanded: collection_menu(),
                            onclick: move |_| collection_menu.toggle(),
                            span { class: "mark",
                                Icon { symbol: Symbol::Folder }
                            }
                            span { class: "collection-title", "{title}" }
                            Icon { symbol: Symbol::Down }
                        }
                        if collection_menu() {
                            div { class: "collection-popover", role: "group", aria_label: "Collections",
                                div { class: "collection-current",
                                    strong { "Current folder" }
                                    span { title: "{root}", "{root}" }
                                }
                                button {
                                    class: "btn ghost",
                                    onclick: move |_| {
                                        collection_menu.set(false);
                                        spawn(async move {
                                            if let Err(message) = api::reveal_collection().await {
                                                error.set(Some(message));
                                            }
                                        });
                                    },
                                    "Show in Finder"
                                }
                                button {
                                    class: "btn ghost",
                                    onclick: move |_| {
                                        collection_menu.set(false);
                                        spawn(async move {
                                            match api::pick_folder().await {
                                                Ok(Some(path)) if path != collection.peek().root => {
                                                    change_collection.call(path);
                                                }
                                                Err(message) => error.set(Some(message)),
                                                _ => {}
                                            }
                                        });
                                    },
                                    "Switch collection folder…"
                                }
                                if !default_root.is_empty() && default_root != root {
                                    button {
                                        class: "btn ghost recent-collection",
                                        title: "{default_root}",
                                        onclick: move |_| {
                                            collection_menu.set(false);
                                            change_collection.call(default_root.clone());
                                        },
                                        Icon { symbol: Symbol::Folder }
                                        span { "My collection" }
                                    }
                                }
                                for path in preferences.read().recent.iter().filter(|path| **path != root && **path != collection.read().default_root) {
                                    button {
                                        class: "btn ghost recent-collection",
                                        title: "{path}",
                                        onclick: {
                                            let path = path.clone();
                                            move |_| {
                                                collection_menu.set(false);
                                                change_collection.call(path.clone());
                                            }
                                        },
                                        Icon { symbol: Symbol::Folder }
                                        span { "{std::path::Path::new(&path).file_name().unwrap_or_default().to_string_lossy()}" }
                                    }
                                }
                            }
                        }
                    }
                    div { class: "filter-bar",
                        Icon { symbol: Symbol::Search }
                        input {
                            id: "request-search",
                            class: "search",
                            placeholder: "Filter requests",
                            aria_label: "Find a request",
                            value: "{filter}",
                            oninput: move |event| {
                                filter.set(event.value());
                                visible_count.set(REQUEST_BATCH_SIZE);
                            },
                            onkeydown: move |event| {
                                if event.key() == Key::Escape {
                                    filter.set(String::new());
                                }
                            },
                        }
                        if !filter.read().is_empty() {
                            button {
                                class: "btn icon",
                                aria_label: "Clear filter",
                                onclick: move |_| filter.set(String::new()),
                                Icon { symbol: Symbol::Close }
                            }
                        }
                    }
                    div { class: "request-tools",
                        button {
                            id: "new-request",
                            class: "btn ghost",
                            title: "Open draft (⌘N)",
                            disabled: navigating(),
                            onclick: move |_| navigate.call(None),
                            Icon { symbol: Symbol::Plus }
                            "New request"
                        }
                        button {
                            class: "btn icon",
                            title: "Import cURL",
                            aria_label: "Import cURL command",
                            onclick: move |_| modal.set(Modal::ImportCurl),
                            Icon { symbol: Symbol::Terminal }
                        }
                        button {
                            class: "btn icon",
                            title: "Import OpenAPI",
                            aria_label: "Import OpenAPI file",
                            onclick: move |_| modal.set(Modal::ImportOpenApi),
                            Icon { symbol: Symbol::File }
                        }
                    }
                    if selected_req().is_none() || scratch.read().ne(&empty_request()) {
                        button {
                            class: if selected_req().is_none() { "draft-row selected" } else { "draft-row" },
                            disabled: navigating(),
                            onclick: move |_| navigate.call(None),
                            span {
                                if selected_req().is_none() {
                                    "{draft.read().info.name}"
                                } else {
                                    "{scratch.read().info.name}"
                                }
                            }
                            small { "Draft" }
                        }
                    }
                    library::Library {
                        key: "{root}",
                        collection,
                        filter,
                        visible_count,
                        selected: selected_req(),
                        disabled: navigating(),
                        on_select: move |id| navigate.call(Some(id)),
                    }
                    footer { class: "collection-footer",
                        div { class: "rail-actions",
                            button {
                                class: "btn icon",
                                title: "Settings",
                                aria_label: "Settings",
                                aria_expanded: settings(),
                                onclick: move |_| settings.toggle(),
                                Icon { symbol: Symbol::Settings }
                            }
                        }
                    }
                }
                div { class: "desk",
                    header { class: "window-tools", "data-tauri-drag-region": "",
                        if sidebar_hidden() && !notes_visible {
                            button {
                                class: "btn icon sidebar-toggle",
                                aria_label: "Show sidebar",
                                title: "Show sidebar (⌘\\)",
                                onclick: move |_| sidebar_hidden.set(false),
                                Icon { symbol: Symbol::Rail }
                            }
                        }
                        button {
                            class: "btn ghost",
                            id: "quick-actions",
                            title: "Search requests and actions (⌘K)",
                            aria_label: "Commands",
                            onclick: move |_| commands_open.set(true),
                            Icon { symbol: Symbol::Search }
                            span { class: "toolbar-label", "Commands" }
                            kbd { "⌘K" }
                        }
                        div { class: "workspace-tabs", role: "tablist", aria_label: "API workspace",
                            for tab in [Page::Requests, Page::AgentAccess, Page::Plugins, Page::Notes] {
                                {
                                    let (id, label, icon) = tab.tab();
                                    let selected = page() == tab;
                                    rsx! {
                                        button {
                                            key: "{id}",
                                            id: "workspace-{id}-tab",
                                            class: "workspace-tab",
                                            role: "tab",
                                            aria_selected: selected,
                                            aria_controls: "workspace-{id}",
                                            tabindex: if selected { "0" } else { "-1" },
                                            aria_label: if tab == Page::AgentAccess && waiting > 0 {format!("{label}, {waiting} pending")} else {label.to_owned()},
                                            title: label,
                                            onclick: move |_| {
                                                if tab == Page::AgentAccess {
                                                    open_agent_access.call(());
                                                } else {
                                                    if tab == Page::Notes {
                                                        notes_opened.set(true);
                                                    }
                                                    page.set(tab);
                                                }
                                            },
                                            Icon { symbol: icon }
                                            span { class: "workspace-tab-label", "{label}" }
                                            if tab == Page::AgentAccess && waiting > 0 {
                                                span { class: "workspace-pending", aria_hidden: "true", "{waiting}" }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        span { class: "drag-space", "data-tauri-drag-region": "" }
                        button {
                            class: "btn ghost topbar-icon",
                            title: if vault_locked() { "Unlock credentials" } else { "Lock credentials" },
                            aria_label: if vault_locked() { "Unlock credentials" } else { "Lock credentials" },
                            onclick: move |_| {
                                if vault_locked() {
                                    unlocking.set(true);
                                } else {
                                    spawn(async move {
                                        match api::vault_lock().await {
                                            Ok(()) => vault_locked.set(true),
                                            Err(message) => error.set(Some(message)),
                                        }
                                    });
                                }
                            },
                            Icon { symbol: if vault_locked() { Symbol::Locked } else { Symbol::Unlocked } }
                            span { class: "toolbar-label",
                                if vault_locked() {
                                    "Unlock vault"
                                } else {
                                    "Lock vault"
                                }
                            }
                        }
                        details { class: "tint-menu",
                            summary {
                                aria_label: "Customize appearance",
                                title: "Customize appearance",
                                span { class: "tint-orb", aria_hidden: "true" }
                            }
                            div { class: "tint-popover",
                                crate::appearance::Appearance { preferences: appearance, on_error: move |msg| error.set(Some(msg)) }
                            }
                        }
                        div {
                            class: "layout-control",
                            hidden: page() != Page::Requests,
                            role: "group",
                            aria_label: "Request layout",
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
                                    Icon { symbol: if side_by_side { Symbol::Split } else { Symbol::Rows } }
                                }
                            }
                        }
                    }
                    div {
                        id: "workspace-requests",
                        class: "pane response request-workspace",
                        role: "tabpanel",
                        aria_labelledby: "workspace-requests-tab",
                        hidden: page() != Page::Requests,
                        "data-layout": if preferences().side_by_side { "side-by-side" } else { "stacked" },
                        RequestEditor {
                            draft,
                            saving: saving(),
                            saved: last_saved.read().as_ref() == Some(&*draft.read()),
                            firing: execution.is_some(),
                            on_fire: move |_| fire.call(()),
                            on_save: move |_| save.call(()),
                            on_cancel: move |_| {
                                if let Some(id) = execution.clone() {
                                    spawn(async move {
                                        if let Err(message) = api::cancel_request(&id).await {
                                            error.set(Some(message));
                                        }
                                    });
                                }
                            },
                            envs: collection.read().envs.clone(),
                            selected_env,
                            vault_locked: vault_locked(),
                            on_unlock: move |_| unlocking.set(true),
                            on_manage_env: open_environments,
                            on_toast: move |message| toast.set(Some(message)),
                            on_error: move |message| error.set(Some(message)),
                            on_duplicate: move |_| {
                                let mut copy = draft();
                                copy.id.clear();
                                copy.path.clear();
                                copy.rel_path.clear();
                                copy.revision.clear();
                                copy.info.name = format!("{} copy", copy.info.name);
                                scratch.set(copy);
                                navigate.call(None);
                            },
                            on_delete: move |_| {
                                let req = draft();
                                spawn(async move {
                                    match api::delete_request(&req).await {
                                        Ok(()) => {
                                            selected_req.set(None);
                                            load_all.call(());
                                            toast
                                                .set(
                                                    Some(
                                                        "Request moved to deleted files. Restore it from Settings."
                                                            .into(),
                                                    ),
                                                );
                                        }
                                        Err(message) => error.set(Some(message)),
                                    }
                                });
                            },
                        }
                        div {
                            id: "response-divider",
                            class: "workspace-divider",
                            role: "separator",
                            tabindex: "0",
                            aria_label: "Resize request and response",
                            aria_orientation: "horizontal",
                        }
                        Response {
                            response,
                            history,
                            selected_req,
                            response_revision: response_revision(),
                            firing: running.read().contains_key(&key),
                            has_url: !draft.read().http.url.trim().is_empty(),
                            on_example: move |_| draft.write().http.url = "https://httpbin.org/get".into(),
                            on_select: move |item| show_response.call(Some(item)),
                            on_error: move |message| error.set(Some(message)),
                            on_toast: move |message| toast.set(Some(message)),
                        }
                    }
                    plugins::Plugins {
                        visible: plugins_visible,
                        page: plugin_page,
                        locked: vault_locked(),
                        on_back: move |_| page.set(Page::Requests),
                        on_unlock: move |_| unlocking.set(true),
                        on_toast: move |message| toast.set(Some(message)),
                    }
                    AgentAccess {
                        on_plugin: open_plugins,
                        visible: page() == Page::AgentAccess,
                        calls,
                        show_activity,
                        vault_locked: vault_locked(),
                        collection_root: root.clone(),
                        EnvironmentManager {
                            envs: collection.read().envs.clone(),
                            active: selected_env(),
                            vault_locked: vault_locked(),
                            on_unlock: move |_| unlocking.set(true),
                            on_edit: move |env| {
                                editing_env.set(Some(env));
                                modal.set(Modal::EditEnv);
                            },
                            on_new: move |_| modal.set(Modal::NewEnv),
                        }
                    }
                    div {
                        id: "workspace-notes",
                        class: "notes-workspace",
                        role: "tabpanel",
                        aria_labelledby: "workspace-notes-tab",
                        hidden: !notes_visible,
                        if notes_opened() {
                            crate::notes::Notebook {
                                calls,
                                floating: false,
                                visible: notes_visible,
                                on_close_error: move |message| error.set(Some(message)),
                            }
                        }
                    }
                }
            }
            if commands_open() {
                Commands {
                    collection,
                    on_choose: move |action| {
                        commands_open.set(false);
                        match action {
                            Command::New => navigate.call(None),
                            Command::Request(id) => navigate.call(Some(id)),
                            Command::Save => save.call(()),
                            Command::Curl => modal.set(Modal::ImportCurl),
                            Command::OpenApi => modal.set(Modal::ImportOpenApi),
                            Command::Environments => open_environments.call(()),
                            Command::Settings => settings.set(true),
                            Command::Plugins(target) => open_plugins.call(target),
                            Command::Agent => open_agent_access.call(()),
                            Command::Copy(id, format) => {
                                let request = if draft.peek().id == id {
                                    Some(draft.peek().clone())
                                } else {
                                    collection.peek().requests.iter().find(|r| r.id == id).cloned()
                                };
                                if let Some(req) = request {
                                    let feedback = EventHandler::new(move |message| toast.set(Some(message)));
                                    if format == commands::CopyFormat::Path {
                                        copy_to_clipboard(&req.rel_path, "Relative path copied", feedback);
                                    } else {
                                        copy_redacted_curl(req, selected_env(), feedback, EventHandler::new(move |message| error.set(Some(message))));
                                    }
                                }
                            }
                            Command::Close => {}
                        }
                    },
                }
            }
            if settings() {
                div { class: "modal-bg",
                    div {
                        class: "modal workspace-settings",
                        role: "dialog",
                        aria_modal: "true",
                        aria_label: "Settings",
                        h3 { "Settings" }
                        crate::appearance::Appearance { preferences: appearance, on_error: move |msg| error.set(Some(msg)) }
                        h4 { "Local data" }
                        label { class: "setting-check",
                            input {
                                r#type: "checkbox",
                                checked: preferences().history_enabled,
                                onchange: move |event| {
                                    let enabled = event.checked();
                                    spawn(async move {
                                        match api::set_history_enabled(enabled).await {
                                            Ok(()) => preferences.write().history_enabled = enabled,
                                            Err(message) => error.set(Some(message)),
                                        }
                                    });
                                },
                            }
                            "Keep response history"
                        }
                        p {
                            "Keep up to 20 responses per saved request on this Mac. Known credentials are redacted. Other sensitive data can remain in unencrypted history files."
                        }
                        button {
                            class: "btn",
                            onclick: move |_| {
                                spawn(async move {
                                    match api::export_backup().await {
                                        Ok(Some(_)) => {
                                            toast
                                                .set(
                                                    Some(
                                                        "Backup exported. Credentials and response history are excluded."
                                                            .into(),
                                                    ),
                                                )
                                        }
                                        Err(message) => error.set(Some(message)),
                                        _ => {}
                                    }
                                });
                            },
                            "Export collection and notes…"
                        }
                        button {
                            class: "btn",
                            onclick: move |_| {
                                spawn(async move {
                                    match api::restore_deleted_file().await {
                                        Ok(_) => {
                                            load_all.call(());
                                            toast.set(Some("Deleted file restored".into()));
                                        }
                                        Err(message) => error.set(Some(message)),
                                    }
                                });
                            },
                            "Restore last deleted file"
                        }
                        button { class: "btn", onclick: move |_| load_all.call(()), "Reload collection" }
                        h4 { "Shortcuts" }
                        div { class: "shortcut-list",
                            for (shortcut, label) in [
                                ("⌘N", "Open draft"),
                                ("⌘K", "Commands"),
                                ("⌘↩", "Send"),
                                ("⌘S", "Save"),
                                ("⌘F", "Find in JSON"),
                                ("⌘\\", "Toggle sidebar"),
                            ]
                            {
                                span {
                                    "{label}"
                                    kbd { "{shortcut}" }
                                }
                            }
                        }
                        div { class: "modal-actions",
                            button {
                                class: "btn primary",
                                onclick: move |_| settings.set(false),
                                "Done"
                            }
                        }
                    }
                }
            }
            match modal() {
                _ if environment_needs_unlock => rsx! {},
                Modal::None => rsx! {},
                Modal::NewEnv => rsx! {
                    NewEnvModal {
                        envs: collection.read().envs.clone(),
                        on_close: move |_| {
                            modal.set(Modal::None);
                            load_all.call(());
                        },
                    }
                },
                Modal::EditEnv => rsx! {
                    if let Some(env) = editing_env() {
                        EditEnvModal {
                            env,
                            on_close: move |_| {
                                modal.set(Modal::None);
                                editing_env.set(None);
                                load_all.call(());
                            },
                        }
                    }
                },
                Modal::ImportCurl => rsx! {
                    ImportCurlModal {
                        default_folder: String::new(),
                        on_unlock: move |_| unlocking.set(true),
                        on_close: after_import,
                    }
                },
                Modal::ImportOpenApi => rsx! {
                    ImportOpenApiModal {
                        on_unlock: move |_| unlocking.set(true),
                        on_close: after_import,
                        on_toast: move |message| toast.set(Some(message)),
                    }
                },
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
                        if environment_needs_unlock {
                            modal.set(Modal::None);
                            editing_env.set(None);
                        }
                    },
                }
            }
            if let Some(message) = toast() {
                div { class: "toast", role: "status",
                    "{message}"
                    button {
                        class: "btn icon",
                        aria_label: "Dismiss notification",
                        onclick: move |_| toast.set(None),
                        Icon { symbol: Symbol::Close }
                    }
                }
            }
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
            div { class: "modal vault-dialog",
                h3 {
                    if exists {
                        "Unlock credentials"
                    } else {
                        "Protect your credentials"
                    }
                }
                div { class: "muted small",
                    if exists {
                        "Enter your password to use credentials saved on this Mac."
                    } else {
                        "Choose a password for encrypted credential storage. Keep it somewhere safe: a forgotten password cannot be recovered. Notes and public requests work without unlocking."
                    }
                }
                label { r#for: "vault-password", "Password" }
                input {
                    id: "vault-password",
                    autofocus: true,
                    autocomplete: if exists { "current-password" } else { "new-password" },
                    r#type: "password",
                    onmounted: move |el| async move {
                        let _ = el.data().set_focus(true).await;
                    },
                    oninput: move |e| password.set(e.value()),
                    onkeydown: move |e| {
                        if e.key() == Key::Enter && exists {
                            submit();
                        }
                    },
                }
                if !exists {
                    label { r#for: "vault-confirm", "Confirm password" }
                    input {
                        id: "vault-confirm",
                        autocomplete: "new-password",
                        r#type: "password",
                        oninput: move |e| confirm.set(e.value()),
                        onkeydown: move |e| {
                            if e.key() == Key::Enter {
                                submit();
                            }
                        },
                    }
                }
                if let Some(e) = err.read().as_ref() {
                    div { class: "error", role: "alert", "{e}" }
                }
                div { class: "modal-actions",
                    button {
                        class: "btn ghost",
                        disabled: unlocking(),
                        onclick: move |_| on_close.call(()),
                        "Cancel"
                    }
                    button {
                        class: "btn primary",
                        disabled: *unlocking.read(),
                        onclick: move |_| submit(),
                        if *unlocking.read() {
                            "Unlocking…"
                        } else if exists {
                            "Unlock"
                        } else {
                            "Create password"
                        }
                    }
                }
            }
        }
    }
}
