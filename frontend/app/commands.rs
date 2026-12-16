//! Search the collection independently of the sidebar filter and paging.
mod search;
use crate::{
    icons::{Icon, Symbol},
    types::{Collection, Provider, Request},
};
use dioxus::prelude::*;
pub(super) use search::remember;
use search::{SearchEntry, action_score};

const PAGE: usize = 60;

#[derive(Clone, Copy)]
pub(super) struct Workspace {
    pub recent: Signal<Vec<String>>,
    pub environment: Signal<Option<String>>,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum CopyFormat {
    Curl,
    Path,
}

#[derive(Clone, PartialEq)]
pub(super) enum Command {
    Request(String),
    New,
    Save,
    Curl,
    OpenApi,
    Environments,
    Agent,
    Plugins(Option<Provider>),
    Settings,
    Copy(String, CopyFormat),
    Close,
}

impl Command {
    fn shortcut(&self) -> &'static str {
        match self {
            Self::New => "⌘N",
            Self::Save => "⌘S",
            _ => "",
        }
    }
}

struct Row {
    name: String,
    kind: String,
    detail: String,
    group: Option<&'static str>,
    action: Command,
}

impl Row {
    fn request(request: &Request, group: Option<&'static str>) -> Self {
        Self {
            name: request.info.name.clone(),
            kind: request.http.method.to_lowercase(),
            detail: request
                .rel_path
                .rsplit_once('/')
                .map_or("", |(path, _)| path)
                .to_owned(),
            group,
            action: Command::Request(request.id.clone()),
        }
    }
}

fn focus_search() {
    document::eval(
        "requestAnimationFrame(()=>document.getElementById('command-search')?.focus({preventScroll:true}))",
    );
}

fn reveal(index: usize) {
    document::eval(&format!(
        "requestAnimationFrame(()=>{{const el=document.getElementById('choice-{index}'); if(el){{if({index}===0)el.parentElement.scrollTop=0;else el.scrollIntoView({{block:'nearest'}})}}}})"
    ));
}

const ACTIONS: [(&str, Symbol, &str); 3] = [
    ("Open request", Symbol::File, "↵"),
    ("Copy cURL (redacted)", Symbol::Terminal, "⇧⌘C"),
    ("Copy relative path", Symbol::Copy, ""),
];

fn request_action(id: String, index: usize) -> Command {
    match index {
        1 => Command::Copy(id, CopyFormat::Curl),
        2 => Command::Copy(id, CopyFormat::Path),
        _ => Command::Request(id),
    }
}

#[component]
pub(super) fn Commands(
    collection: Signal<Collection>,
    on_choose: EventHandler<Command>,
) -> Element {
    let mut query = use_signal(String::new);
    let mut cursor = use_signal(|| 0usize);
    let mut secondary = use_signal(|| None::<usize>);
    let mut limit = use_signal(|| PAGE);
    let mut scope = use_signal(|| "all".to_owned());
    let Workspace {
        recent,
        environment,
    } = use_context::<Workspace>();
    let environment = environment().unwrap_or_default();
    let needle = use_memo(move || query.read().trim().to_lowercase());
    // Arrow key and pointer movement must not rescan the collection.
    let index = use_memo(move || {
        collection
            .read()
            .requests
            .iter()
            .map(SearchEntry::from)
            .collect::<Vec<_>>()
    });
    let hits = use_memo(move || search::ranked(&index.read(), &needle.read()));
    let needle = needle.read();
    let matches =
        |text: &str| scope.read().as_str() != "requests" && action_score(text, &needle).is_some();
    let mut choices = Vec::new();
    for (name, action) in [
        ("New request", Command::New),
        ("Save request", Command::Save),
        ("Import cURL", Command::Curl),
        ("Import OpenAPI", Command::OpenApi),
        ("Manage environments", Command::Environments),
        ("Agent Access (MCP)", Command::Agent),
        ("Plugins", Command::Plugins(None)),
        ("Settings", Command::Settings),
    ] {
        if matches(name) {
            choices.push((name.to_string(), "Action".to_string(), action));
        }
    }
    for provider in Provider::ALL.into_iter().filter(|p| !p.coming_soon()) {
        let label = format!("Plugins · {}", provider.name());
        if matches(&label) {
            choices.push((label, "Action".to_owned(), Command::Plugins(Some(provider))));
        }
    }
    let mut rows = Vec::new();
    let requests = &collection.read().requests;
    let include_requests = scope.read().as_str() != "commands";
    let recent = recent.read();
    let hits = hits.read();
    if needle.is_empty() && include_requests {
        for id in recent.iter() {
            if let Some(req) = requests.iter().find(|r| r.id == *id) {
                rows.push(Row::request(req, rows.is_empty().then_some("Recent")));
            }
        }
    }
    let first = rows.len();
    if include_requests {
        for &(i, _) in hits.iter().take(limit()) {
            let Some(req) = requests.get(i) else { continue };
            if needle.is_empty() && recent.contains(&req.id) {
                continue;
            }
            rows.push(Row::request(
                req,
                (rows.len() == first).then_some("Requests"),
            ));
        }
    }
    let more = include_requests && hits.len() > limit();
    choices.sort_by_key(|(name, _, _)| std::cmp::Reverse(action_score(name, &needle)));
    let commands_first = needle.is_empty()
        || choices
            .first()
            .and_then(|(name, _, _)| action_score(name, &needle))
            >= hits.first().map(|(_, score)| *score);
    let insert_at = if commands_first { first } else { rows.len() };
    rows.splice(
        insert_at..insert_at,
        choices
            .into_iter()
            .enumerate()
            .map(|(i, (name, kind, action))| Row {
                name,
                kind,
                detail: String::new(),
                group: (i == 0).then_some("Commands"),
                action,
            }),
    );
    let count = rows.len();
    let active = cursor().min(count.saturating_sub(1));
    let selected = rows.get(active);
    let request_id = selected.and_then(|row| match &row.action {
        Command::Request(id) => Some(id.clone()),
        _ => None,
    });
    let is_request = request_id.is_some();
    let panel = secondary().filter(|_| is_request);
    let active_id = if let Some(i) = panel {
        Some(format!("secondary-{i}"))
    } else if count > 0 {
        Some(format!("choice-{active}"))
    } else {
        None
    };
    let toggle = use_callback(move |()| {
        secondary.set(if secondary().is_some() { None } else { Some(0) });
        focus_search();
    });
    let show_actions = use_callback(move |index: usize| {
        cursor.set(index);
        secondary.set(Some(0));
        focus_search();
    });
    let execute = use_callback({
        let selected = selected.map(|r| r.action.clone());
        move |()| {
            if let Some(action) = selected.clone() {
                match (action, secondary()) {
                    (Command::Request(id), Some(i)) => on_choose.call(request_action(id, i)),
                    (action, _) => on_choose.call(action),
                }
            }
        }
    });
    let selected_name = selected.map_or_else(String::new, |row| row.name.clone());
    rsx! {
        div {
            class: "modal-bg command-bg",
            onclick: move |_| on_choose.call(Command::Close),
            div {
                class: "modal commands",
                role: "dialog",
                aria_modal: "true",
                aria_label: "Quick actions",
                onclick: move |e| e.stop_propagation(),
                // Keep the search field focused when clicking labels or list padding.
                onmousedown: move |e| e.prevent_default(),
                onkeydown: {
                    let id = request_id.clone();
                    move |e| {
                        let modifier = e.modifiers().meta() || e.modifiers().ctrl();
                        match e.key() {
                            Key::Tab if panel.is_some() => {
                                secondary.set(None);
                            }
                            Key::Escape => {
                                e.prevent_default();
                                if panel.is_some() { toggle.call(()); }
                                else { on_choose.call(Command::Close); }
                            }
                            Key::Character(key) if modifier && key.eq_ignore_ascii_case("k") => {
                                e.prevent_default();
                                if is_request { toggle.call(()); }
                            }
                            Key::Character(key) if modifier && e.modifiers().shift() && key.eq_ignore_ascii_case("c") => {
                                if let Some(id) = id.clone() {
                                    e.prevent_default();
                                    on_choose.call(Command::Copy(id, CopyFormat::Curl));
                                }
                            }
                            _ => {}
                        }
                    }
                },
                div { class: "command-query",
                    Icon { symbol: Symbol::Search }
                    input {
                        id: "command-search",
                        onmousedown: move |e| e.stop_propagation(),
                        autofocus: true,
                        role: "combobox",
                        aria_expanded: "true",
                        aria_autocomplete: "list",
                        aria_controls: if panel.is_some() { "request-actions" } else { "command-options" },
                        aria_activedescendant: active_id,
                        aria_label: "Search requests and actions",
                        placeholder: match scope.read().as_str() {
                            "commands" => "Search commands…",
                            "requests" => "Search requests…",
                            _ => "Search requests and commands…",
                        },
                        oninput: move |e| {
                            query.set(e.value());
                            secondary.set(None);
                            limit.set(PAGE);
                            cursor.set(0);
                            reveal(0);
                        },
                        onkeydown: move |e| {
                            if count == 0 || e.modifiers().meta() || e.modifiers().ctrl() { return; }
                            match e.key() {
                                Key::Enter => { e.prevent_default(); execute.call(()); }
                                Key::ArrowDown | Key::ArrowUp => {
                                    e.prevent_default();
                                    let down = e.key() == Key::ArrowDown;
                                    if let Some(i) = panel {
                                        let len = ACTIONS.len();
                                        secondary.set(Some((i + if down { 1 } else { len - 1 }) % len));
                                    } else {
                                        let next = if down && more && active + 1 == count {
                                            limit += PAGE;
                                            active + 1
                                        } else {
                                            (active + if down { 1 } else { count - 1 }) % count
                                        };
                                        cursor.set(next);
                                        reveal(next);
                                    }
                                }
                                _ => {}
                            }
                        },
                    }
                    div { class: "command-filter",
                        select {
                            class: "command-scope",
                            onmousedown: move |e| e.stop_propagation(),
                            aria_label: "Search in",
                            onchange: move |e| {
                                scope.set(e.value());
                                cursor.set(0);
                                limit.set(PAGE);
                                secondary.set(None);
                                reveal(0);
                                focus_search();
                            },
                            option { value: "all", "All" }
                            option { value: "requests", "Requests" }
                            option { value: "commands", "Commands" }
                        }
                        Icon { symbol: Symbol::Down }
                    }
                }
                div { class: "command-list", id: "command-options", role: "listbox", aria_label: "Results",
                    if count == 0 {
                        div { class: "command-empty", role: "status",
                            Icon { symbol: Symbol::Search }
                            strong { "No matches" }
                            if scope.read().as_str() != "all" {
                                span { "Try another search or switch to All." }
                            } else {
                                span { "Try a request name, method or command." }
                            }
                        }
                    }
                    for (index, Row { name, kind, detail, group, action }) in rows.into_iter().enumerate() {
                        if let Some(label) = group {
                            div { class: "command-heading", role: "presentation", "{label}" }
                        }
                        button {
                            id: "choice-{index}",
                            role: "option",
                            tabindex: "-1",
                            aria_selected: active == index,
                            class: "command-row",
                            oncontextmenu: {
                                let request = matches!(action, Command::Request(_));
                                move |e| {
                                    if request {
                                        e.prevent_default();
                                        show_actions.call(index);
                                    }
                                }
                            },
                            onclick: {
                                let choice = action.clone();
                                move |_| on_choose.call(choice.clone())
                            },
                            if let Command::Request(_) = action {
                                small { class: "method-{kind}", "{kind.to_uppercase()}" }
                            } else {
                                Icon {
                                    symbol: match action {
                                        Command::New => Symbol::Plus,
                                        Command::Curl => Symbol::Terminal,
                                        Command::OpenApi => Symbol::File,
                                        Command::Save => Symbol::Check,
                                        Command::Agent => Symbol::Agent,
                                        Command::Plugins(_) => Symbol::Plugins,
                                        Command::Environments => Symbol::Globe,
                                        _ => Symbol::Settings,
                                    },
                                }
                            }
                            span { class: "command-name", "{name}" }
                            if !detail.is_empty() {
                                span { class: "command-folder", "{detail}" }
                            }
                            if !action.shortcut().is_empty() {
                                kbd { "{action.shortcut()}" }
                            }
                        }
                        if let Command::Request(_) = action {
                            button {
                                class: "command-more-actions",
                                tabindex: "-1",
                                aria_label: "Actions for {name}",
                                title: "Actions for {name}",
                                onclick: move |_| show_actions.call(index),
                                Icon { symbol: Symbol::More }
                            }
                        }
                    }
                    if more {
                        button { class: "command-more", onclick: move |_| { limit += PAGE; focus_search(); }, "Show more requests" }
                    }
                }
                footer {
                    if !environment.is_empty() {
                        span { class: "command-environment", "data-production": super::is_production(&environment),
                            Icon { symbol: Symbol::Globe }
                            span { "{environment}" }
                        }
                    }
                    div { class: "command-buttons",
                        if panel.is_some() {
                            button { class: "command-back", onclick: move |_| toggle.call(()), "Back" kbd { "esc" } }
                        } else if count > 0 {
                            button {
                                class: "command-primary",
                                onclick: move |_| execute.call(()),
                                if is_request { "Open request" } else { "Run command" }
                                kbd { "↵" }
                            }
                        }
                        if is_request {
                            button {
                                class: "command-actions-toggle",
                                aria_expanded: panel.is_some(),
                                aria_haspopup: "listbox",
                                aria_keyshortcuts: "Meta+k Control+k",
                                onclick: move |_| toggle.call(()),
                                "Actions"
                                kbd { "⌘K" }
                            }
                        } else {
                            button { onclick: move |_| on_choose.call(Command::Close), "Close" kbd { "esc" } }
                        }
                    }
                }
                if let (Some(i), Some(id)) = (panel, request_id.clone()) {
                    div { class: "action-dismiss", onclick: move |_| toggle.call(()) }
                    div { id: "request-actions", class: "command-actions", role: "listbox", aria_label: "Actions for {selected_name}",
                        div { class: "command-heading", role: "presentation", "{selected_name}" }
                        for (j, (label, symbol, shortcut)) in ACTIONS.into_iter().enumerate() {
                            button {
                                id: "secondary-{j}",
                                role: "option",
                                tabindex: "-1",
                                aria_selected: i == j,
                                onmousemove: move |_| if i != j { secondary.set(Some(j)); },
                                onclick: {
                                    let id = id.clone();
                                    move |_| on_choose.call(request_action(id.clone(), j))
                                },
                                Icon { symbol }
                                "{label}"
                                if !shortcut.is_empty() { kbd { "{shortcut}" } }
                            }
                        }
                    }
                }
            }
        }
    }
}
