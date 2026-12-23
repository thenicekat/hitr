use super::{Icon, NoteAction, NoteOutline, Symbol};
use crate::types::NoteDetails;
use dioxus::prelude::*;
use std::collections::BTreeSet;

// Search the body, but only send a short excerpt to the sidebar.
fn preview(title: &str, plain: &str, query: &str) -> Option<String> {
    let mut lines = plain.lines().map(str::trim).filter(|line| !line.is_empty());
    if query.is_empty() || title.to_lowercase().contains(query) {
        return Some(
            lines
                .find(|line| *line != title)
                .unwrap_or_default()
                .chars()
                .take(100)
                .collect(),
        );
    }
    lines.find_map(|line| {
        let lower = line.to_lowercase();
        let index = lower.find(query)?;
        let start = lower[..index].chars().count().saturating_sub(8);
        let excerpt: String = line.chars().skip(start).take(100).collect();
        Some(if start == 0 {
            excerpt
        } else {
            format!("…{excerpt}")
        })
    })
}

impl NoteOutline {
    fn matches_filter(&self, filter: &str) -> bool {
        match filter {
            "tasks" => self.lines.iter().any(|line| !line.done),
            "reminders" => self
                .lines
                .iter()
                .any(|line| !line.done && line.remind_at.is_some()),
            "pinned" => self.details.pinned,
            _ if let Some(folder) = filter.strip_prefix("folder:") => self.details.folder == folder,
            _ => true,
        }
    }
}

fn folder_names(notes: &[NoteOutline]) -> BTreeSet<&str> {
    notes
        .iter()
        .map(|n| n.details.folder.as_str())
        .filter(|name| !name.is_empty())
        .collect()
}

#[component]
pub(super) fn NoteLibrary(
    notes: Signal<Vec<NoteOutline>>,
    active_id: Signal<String>,
    disabled: bool,
    compact: bool,
    on_action: EventHandler<NoteAction>,
    on_suggest: Option<EventHandler<()>>,
    on_close: EventHandler<()>,
) -> Element {
    let mut query = use_signal(String::new);
    let mut filter = use_signal(String::new);
    let needle = query.read().trim().to_lowercase();
    let notes = notes.read();
    let current = filter.read();
    // Keep the selected folder visible until the filter is cleared, even after moving its last note.
    let mut folders = folder_names(&notes);
    if let Some(name) = current.strip_prefix("folder:") {
        folders.insert(name);
    }
    let mut results: Vec<_> = notes
        .iter()
        .rev()
        .filter(|n| n.matches_filter(&current))
        .filter_map(|note| preview(&note.title, &note.plain, &needle).map(|line| (note, line)))
        .collect();
    results.sort_by_key(|(note, _)| !note.details.pinned);
    let mut choose = move |action| {
        query.set(String::new());
        if matches!(action, NoteAction::Create) {
            filter.set(String::new());
        }
        on_action.call(action);
    };
    rsx! {
        aside {
            class: if compact { "note-library" } else { "note-library sidebar" },
            aria_label: "Notes",
            onkeydown: move |e| {
                if e.key() == Key::Escape {
                    e.prevent_default();
                    query.set(String::new());
                    on_close.call(());
                }
            },
            div { class: "collection-name",
                span { class: "mark", Icon { symbol: Symbol::Notes } }
                "Notes"
                small { "{results.len()}" }
                if compact {
                    button { class: "close", aria_label: "Close note list", onclick: move |_| on_close.call(()),
                        Icon { symbol: Symbol::Close }
                    }
                }
            }
            label { class: "filter-bar",
                Icon { symbol: Symbol::Search }
                input {
                    id: "note-search", class: "search", r#type: "search",
                    aria_label: "Search notes", placeholder: "Search notes",
                    autofocus: compact, spellcheck: false,
                    value: "{query}", oninput: move |e| query.set(e.value()),
                }
                if needle.is_empty() { kbd { "⌘F" } }
            }
            div { class: "request-tools",
                button {
                    class: "btn ghost new-note", title: "New note", aria_label: "New note",
                    disabled, onclick: move |_| choose(NoteAction::Create),
                    Icon { symbol: Symbol::Plus }
                    "New note"
                }
                select {
                    aria_label: "Filter notes", value: "{filter}",
                    onchange: move |e| filter.set(e.value()),
                    option { value: "", "All notes" }
                    option { value: "pinned", "Pinned" }
                    option { value: "tasks", "Open tasks" }
                    option { value: "reminders", "Reminders" }
                    if !folders.is_empty() {
                        optgroup { label: "Folders",
                            for folder in folders { option { value: "folder:{folder}", "{folder}" } }
                        }
                    }
                }
            }
            if let Some(open) = on_suggest {
                button {
                    class: "btn ghost find-suggestions", disabled,
                    onclick: move |_| open.call(()),
                    Icon { symbol: Symbol::Agent }
                    "Find suggestions"
                }
            }
            div { class: "list note-results",
                if results.is_empty() && !notes.is_empty() {
                    p { role: "status", "No matching notes" }
                    button { class: "clear-notes", onclick: move |_| { query.set(String::new()); filter.set(String::new()); }, "Show all notes" }
                }
                for (note, line) in results {
                    {
                        let id = note.note_id.clone();
                        let open = note.lines.iter().filter(|line| !line.done).count();
                        rsx! {
                            button {
                                key: "{id}", class: "note-result",
                                aria_current: if *active_id.read() == id { "true" } else { "false" },
                                disabled, onclick: move |_| choose(NoteAction::Select(id.clone())),
                                Icon { symbol: if note.details.pinned { Symbol::Pin } else if open > 0 { Symbol::Checkbox } else { Symbol::File } }
                                span {
                                    strong { "{note.title}" }
                                    if !line.is_empty() { small { "{line}" } }
                                }
                                if open > 0 { small { title: "Open tasks", "{open}" } }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
pub(super) fn Organize(
    details: NoteDetails,
    notes: Signal<Vec<NoteOutline>>,
    saving: bool,
    on_save: EventHandler<NoteDetails>,
    on_close: EventHandler<()>,
) -> Element {
    let mut pinned = use_signal(|| details.pinned);
    let mut folder = use_signal(|| details.folder);
    let notes = notes.read();
    let folders = folder_names(&notes);
    rsx! {
        div { class: "modal-bg",
            form {
                class: "modal organize-note",
                onsubmit: move |event| {
                    event.prevent_default();
                    on_save.call(NoteDetails { pinned: pinned(), folder: folder.read().trim().to_string() });
                },
                h3 { "Organize note" }
                label { r#for: "note-folder", "Folder" }
                input { id: "note-folder", list: "folders", value: "{folder}", autofocus: true,
                    placeholder: "Choose or name a folder", oninput: move |e| folder.set(e.value()) }
                datalist { id: "folders", for name in folders { option { value: "{name}" } } }
                label { class: "pin-note",
                    input { r#type: "checkbox", checked: pinned(), onchange: move |e| pinned.set(e.checked()) }
                    "Pin to top"
                }
                div { class: "modal-actions",
                    button { r#type:"button", disabled: saving, onclick: move |_| on_close.call(()), "Cancel" }
                    button { class: "primary", disabled: saving, r#type:"submit", "Save" }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::preview;
    #[test]
    fn preview_skips_the_title_and_finds_nested_text() {
        let text = "Design\n\n  First idea  \nReview CAFE tomorrow";
        assert_eq!(preview("Design", text, "").as_deref(), Some("First idea"));
        assert_eq!(
            preview("Design", text, "sign").as_deref(),
            Some("First idea")
        );
        assert_eq!(
            preview("Design", text, "cafe").as_deref(),
            Some("Review CAFE tomorrow")
        );
        assert_eq!(preview("Design", text, "absent"), None);
        let body = format!("{}Coffee ☕", "日".repeat(200));
        assert!(
            preview("Design", &body, "coffee")
                .unwrap()
                .ends_with("Coffee ☕")
        );
    }
}
