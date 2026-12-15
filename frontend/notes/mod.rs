use crate::api;
mod onboarding;

use self::onboarding::Onboarding;
use dioxus::prelude::*;

static THEME: Asset = asset!("/assets/shared/theme.css");
static CSS: Asset = asset!("/assets/notes/notes.css");

enum NoteAction {
    Select(String),
    Create,
    Delete,
    Restore,
    DismissUndo,
}

#[derive(Clone, serde::Deserialize)]
struct ActionLine {
    id: String,
    text: String,
    done: bool,
    remind_at: Option<u64>,
}

#[derive(Clone, serde::Deserialize)]
struct NoteOutline {
    note_id: String,
    lines: Vec<ActionLine>,
}

async fn inspect_notes(notes: &[crate::types::SavedNote]) -> Result<Vec<NoteOutline>, String> {
    let mut script = document::eval(concat!(
        include_str!("../../assets/notes/note-content.js"),
        "\nconst notes = await dioxus.recv(); dioxus.send(notes.map(note => ({note_id: note.id, lines: noteContent.outline(note.html)})));"
    ));
    script.send(notes).map_err(|error| error.to_string())?;
    script.recv().await.map_err(|error| error.to_string())
}

#[component]
pub fn Notes() -> Element {
    let calls = crate::activity::use_activity();
    rsx! { Notebook { calls, floating: true, visible: true } }
}

#[component]
pub(super) fn Notebook(
    calls: Signal<Vec<crate::types::AgentCall>>,
    floating: bool,
    visible: bool,
    on_close_error: Option<EventHandler<String>>,
) -> Element {
    let waiting = crate::activity::pending(&calls.read());
    let mut activity_open = use_signal(|| false);
    let mut vault_status = use_signal(|| None::<(bool, bool)>);
    let mut unlocking = use_signal(|| false);
    let mut outlines = use_signal(Vec::<NoteOutline>::new);
    let mut reveal_line = use_signal(|| None::<String>);
    let mut now = use_signal(|| js_sys::Date::now() as u64);
    let mut window_error = use_signal(|| None::<String>);
    let mut notes = use_signal(Vec::<crate::types::SavedNote>::new);
    let mut deleted_title = use_signal(|| None::<String>);
    let mut active_id = use_signal(String::new);
    let mut preferences = use_signal(crate::types::NotesPreferences::default);
    let mut preferences_ready = use_signal(|| false);
    let mut preferences_busy = use_signal(|| false);
    let mut settings = use_signal(|| false);
    let mut expanded = use_signal(|| false);
    let mut plain_text = use_signal(String::new);
    let mut text = use_signal(String::new);
    let mut saved = use_signal(String::new);
    let mut status = use_signal(|| "Loading…".to_string());
    let mut ready = use_signal(|| false);
    let mut busy = use_signal(|| false);
    let mut leaving = use_signal(|| false);
    let mut onboarding_open = use_signal(|| false);
    let mut onboarding_pending = use_signal(|| false);
    let mut onboarding_step = use_signal(|| 0usize);

    let apply_book = use_callback(move |book: crate::types::NotesBook| {
        spawn(async move {
            onboarding_pending.set(!book.onboarding_complete);
            onboarding_open.set(!book.onboarding_complete);
            if let Some(warning) = book.warning {
                window_error.set(Some(warning));
            }
            match inspect_notes(&book.notes).await {
                Ok(index) => outlines.set(index),
                Err(error) => window_error.set(Some(format!("Couldn't read reminders: {error}"))),
            }
            if let Some(note) = book.notes.iter().find(|n| n.id == book.active_id) {
                active_id.set(note.id.clone());
                text.set(note.html.clone());
                saved.set(note.html.clone());
                plain_text.set(String::new());
                deleted_title.set(book.deleted_note.map(|deleted| deleted.note.title));
                notes.set(book.notes);
                ready.set(true);
                status.set("Saved".into());
            } else {
                status.set("Could not find the selected note".into());
            }
        });
    });

    let change_note = use_callback(move |action: NoteAction| {
        if *busy.peek() || !*ready.peek() {
            return;
        }
        if matches!(&action, NoteAction::Select(id) if id == &*active_id.peek()) {
            return;
        }
        busy.set(true);
        ready.set(false);
        settings.set(false);
        let id = active_id();
        let html = text();
        let title = notes
            .peek()
            .iter()
            .find(|note| note.id == id)
            .map(|note| note.title.clone())
            .unwrap_or_else(|| note_title(&plain_text()));
        let dirty = html != saved();
        let failure = match &action {
            NoteAction::Select(_) | NoteAction::Create => "Couldn't switch notes",
            NoteAction::Delete => "Couldn't delete note",
            NoteAction::Restore => "Couldn't restore note",
            NoteAction::DismissUndo => "Couldn't dismiss Undo",
        };
        spawn(async move {
            let result = async {
                // Delete captures this draft atomically. Other transitions save
                // it first, so Undo never overwrites work in the current note.
                if dirty && !matches!(&action, NoteAction::Delete) {
                    api::save_note(&id, &html, &title).await?;
                }
                match action {
                    NoteAction::Select(id) => api::select_note(&id).await,
                    NoteAction::Create => api::create_note().await,
                    NoteAction::Delete => api::delete_note(&id, &html, &title).await,
                    NoteAction::Restore => api::restore_deleted_note().await,
                    NoteAction::DismissUndo => api::dismiss_deleted_note().await,
                }
            }
            .await;
            match result {
                Ok(book) => {
                    window_error.set(None);
                    apply_book.call(book);
                }
                Err(e) => {
                    window_error.set(Some(format!("{failure}: {e}")));
                    ready.set(true);
                }
            }
            busy.set(false);
        });
    });

    let leave_note = use_callback(move |open_apis: bool| {
        if *leaving.peek() || (floating && *busy.peek()) {
            return;
        }
        leaving.set(true);
        spawn(async move {
            while *busy.peek() {
                gloo_timers::future::TimeoutFuture::new(25).await;
            }
            busy.set(true);
            let result = async {
                while ready() && text() != saved() {
                    let value = text();
                    api::save_note(&active_id(), &value, &note_title(&plain_text()))
                        .await
                        .map_err(|e| format!("Couldn't save note: {e}"))?;
                    saved.set(value);
                    status.set("Saved".into());
                }
                if !floating {
                    return api::close_workspace().await;
                }
                api::resize_notes(false).await?;
                expanded.set(false);
                activity_open.set(false);
                settings.set(false);
                if open_apis {
                    api::open_api_workspace()
                        .await
                        .map_err(|e| format!("Couldn't open APIs: {e}"))?;
                }
                Ok::<(), String>(())
            }
            .await;
            if let Err(error) = result {
                if let Some(report) = on_close_error {
                    report.call(error);
                } else {
                    window_error.set(Some(error));
                }
            }
            busy.set(false);
            leaving.set(false);
        });
    });

    let finish_tour = use_callback(move |()| {
        if *busy.peek() {
            return;
        }
        busy.set(true);
        spawn(async move {
            let result = if onboarding_pending() {
                api::finish_onboarding().await
            } else {
                Ok(())
            };
            match result {
                Ok(()) => {
                    onboarding_pending.set(false);
                    onboarding_open.set(false);
                    window_error.set(None);
                }
                Err(error) => {
                    window_error.set(Some(format!("Couldn't save your progress: {error}")))
                }
            }
            busy.set(false);
        });
    });

    let replay_tour = use_callback(move |()| {
        if *busy.peek() || !*ready.peek() || *preferences_busy.peek() {
            return;
        }
        busy.set(true);
        preferences_busy.set(true);
        spawn(async move {
            let result = async {
                while text() != saved() {
                    let value = text();
                    api::save_note(&active_id(), &value, &note_title(&plain_text()))
                        .await
                        .map_err(|e| format!("Couldn't save note: {e}"))?;
                    saved.set(value);
                    status.set("Saved".into());
                }
                api::save_notes_preferences(&preferences())
                    .await
                    .map_err(|e| format!("Couldn't save preferences: {e}"))?;
                Ok::<(), String>(())
            }
            .await;
            match result {
                Ok(()) => {
                    onboarding_step.set(0);
                    settings.set(false);
                    window_error.set(None);
                    onboarding_open.set(true);
                }
                Err(error) => window_error.set(Some(error)),
            }
            preferences_busy.set(false);
            busy.set(false);
        });
    });

    use_hook(move || {
        if !floating {
            spawn(async move {
                let mut events = document::eval(
                    "await window.__TAURI__.window.getCurrentWindow().onCloseRequested(event=>{event.preventDefault();dioxus.send(true);}); await new Promise(() => {});",
                );
                while events.recv::<bool>().await.is_ok() {
                    leave_note.call(false);
                }
            });
            return;
        }
        spawn(async move {
            let mut events = document::eval(
                "await window.__TAURI__.event.listen('vault-locked',()=>dioxus.send(true)); await window.__TAURI__.event.listen('vault-unlocked',()=>dioxus.send(true)); dioxus.send(true); await new Promise(()=>{});",
            );
            while events.recv::<bool>().await.is_ok() {
                match api::vault_status().await {
                    Ok(status) => vault_status.set(Some((status.unlocked, status.exists))),
                    Err(error) => {
                        vault_status.set(None);
                        window_error.set(Some(error));
                    }
                }
            }
        });
        spawn(async move {
            let mut sizes = document::eval(
                "const report = () => dioxus.send(window.innerWidth > 100); window.addEventListener('resize', report); report(); await new Promise(() => {});",
            );
            while let Ok(value) = sizes.recv::<bool>().await {
                expanded.set(value);
            }
        });
        spawn(async move {
            let mut events = document::eval(
                "await window.__TAURI__.event.listen('floating-notes-shown',()=>dioxus.send(true)); await new Promise(() => {});",
            );
            while events.recv::<bool>().await.is_ok() {
                ready.set(false);
                match api::load_notes().await {
                    Ok(book) => apply_book.call(book),
                    Err(error) => status.set(error),
                }
            }
        });
    });

    use_hook(move || {
        if floating {
            document::eval(include_str!("../../assets/shared/theme.js"));
            document::eval(include_str!("../../assets/shared/dialogs.js"));
            document::eval(include_str!("../../assets/notes/notes-drag.js"));
        }
        spawn(async move {
            loop {
                gloo_timers::future::TimeoutFuture::new(1000).await;
                now.set(js_sys::Date::now() as u64);
            }
        });
        spawn(async move {
            match api::load_notes_preferences().await {
                Ok(value) => {
                    preferences.set(value);
                    preferences_ready.set(true);
                }
                Err(e) => window_error.set(Some(format!("Couldn't load preferences: {e}"))),
            }
            match api::load_notes().await {
                Ok(book) => apply_book.call(book),
                Err(e) => status.set(e),
            }
        });
    });

    use_effect(move || {
        let theme = preferences().appearance();
        if floating
            && let Some(root) = web_sys::window()
                .and_then(|w| w.document())
                .and_then(|d| d.document_element())
        {
            let _ = root.set_attribute("data-appearance", theme);
            let _ = root.set_attribute("data-tint", &format!("{:?}", preferences.read().tint));
        }
    });

    use_hook(move || {
        spawn(async move {
            let mut events = document::eval(
                "await window.__TAURI__.event.listen('notes-preferences-changed', event => dioxus.send(event.payload)); await new Promise(() => {});",
            );
            while let Ok(value) = events.recv::<crate::types::NotesPreferences>().await {
                preferences.set(value);
            }
        });
    });

    // Save only the latest quiet edit. Saved changes retrigger this effect if
    // typing continued while the previous write was in flight.
    use_effect(move || {
        let value = text();
        let id = active_id();
        if !ready() || value == saved() {
            return;
        }
        spawn(async move {
            gloo_timers::future::TimeoutFuture::new(600).await;
            if *busy.peek() || *text.peek() != value || *active_id.peek() != id || !*ready.peek() {
                return;
            }
            busy.set(true);
            status.set("Saving…".into());
            let title = note_title(&plain_text());
            match api::save_note(&id, &value, &title).await {
                Ok(()) => {
                    saved.set(value);
                    status.set("Saved".into());
                }
                Err(e) => status.set(format!("Couldn't save: {e}")),
            }
            busy.set(false);
        });
    });

    let mut due: Vec<_> = outlines()
        .into_iter()
        .flat_map(|note| {
            note.lines
                .into_iter()
                .filter(|line| !line.done && line.remind_at.is_some_and(|time| time <= now()))
                .map(move |line| (note.note_id.clone(), line))
        })
        .collect();
    due.sort_by_key(|(_, line)| line.remind_at);
    let due_count = due.len();
    let first_due = due.first().cloned();
    let footer_due = first_due.clone();

    rsx! {
        if floating {
            link { rel: "stylesheet", href: THEME }
            link { rel: "stylesheet", href: crate::activity::CSS }
        }
        link { rel: "stylesheet", href: CSS }
        if floating && !expanded() {
            div { class: "bubble-wrap",
                button {
                    class: if due_count > 0 { "bubble is-due" } else { "bubble" },
                    "data-waiting": waiting,
                    "data-active": calls.read().iter().any(|c| c.phase == "sending"),
                    title: if waiting > 0 { format!("Review {waiting} pending MCP request(s)") } else if due_count > 0 { format!("{due_count} reminder(s) due — click to return to the note") } else { "Click to open notes, drag to move".into() },
                    aria_label: if waiting > 0 { format!("Review {waiting} pending MCP request(s)") } else if due_count > 0 { format!("Open notes, {due_count} reminders due") } else { "Open notes".into() },
                    onclick: move |_| {
                        activity_open.set(waiting > 0);
                        if waiting == 0 && let Some((note_id, line)) = first_due.clone() {
                            reveal_line.set(Some(line.id));
                            change_note.call(NoteAction::Select(note_id));
                        }
                        spawn(async move {
                            match api::resize_notes(true).await {
                                Ok(()) => expanded.set(true),
                                Err(e) => window_error.set(Some(e)),
                            }
                        });
                    },
                    span { class: "note-icon", aria_hidden: "true" }
                }
            }
        } else {
            section { class: "pad",
                if floating && activity_open() {
                    header { class: "pad-header", "data-tauri-drag-region": "",
                        button { class: "open-apis", onclick: move |_| activity_open.set(false), "‹ Notes" }
                        strong { class: "activity-title", "Agent activity" }
                        button { class: "close", aria_label: "Collapse activity", disabled: busy(), onclick: move |_| leave_note.call(false), "×" }
                    }
                    div { class: "activity-scroll", crate::activity::Activity { calls } }
                    if let Some(message) = window_error() { div { class: "workspace-error", role: "alert", "{message}" } }
                    footer {
                        button { class: "open-apis", disabled: busy(), onclick: move |_| leave_note.call(true), "Open APIs" }
                        if let Some((true, _)) = vault_status() {
                        button { class: "agent-pause", disabled: busy(), onclick: move |_| {
                            busy.set(true);
                            spawn(async move {
                                if let Err(e) = api::vault_lock().await { window_error.set(Some(e)); }
                                else { window_error.set(None); }
                                busy.set(false);
                            });
                        }, "Lock vault & pause MCP" }
                        } else if let Some((false, _)) = vault_status() {
                            button { class: "agent-pause", disabled: busy(), onclick: move |_| unlocking.set(true), "Unlock vault" }
                        }
                    }
                    if unlocking() {
                        crate::app::UnlockModal {
                            exists: vault_status().is_some_and(|(_, exists)| exists),
                            on_unlocked: move |_| { unlocking.set(false); window_error.set(None); },
                            on_close: move |_| unlocking.set(false),
                        }
                    }
                } else if onboarding_open() && ready() {
                    Onboarding {
                        step: onboarding_step,
                        busy: busy(),
                        error: window_error(),
                        floating,
                        on_finish: move |_| finish_tour.call(()),
                        on_apis: move |_| leave_note.call(true),
                        on_collapse: move |_| leave_note.call(false),
                    }
                } else {
                    header { class: "pad-header", "data-tauri-drag-region": "",
                        div { class: "note-switcher",
                            select {
                                aria_label: "Select note",
                                title: "Switch notes",
                                value: "{active_id}",
                                disabled: !ready() || busy(),
                                onchange: move |e| {
                                    reveal_line.set(None);
                                    change_note.call(NoteAction::Select(e.value()));
                                },
                                for note in notes().iter() {
                                    option { key: "{note.id}", value: "{note.id}", "{note.title}" }
                                }
                            }
                        }
                        button {
                            class: "new-note",
                            title: "New note",
                            aria_label: "New note",
                            disabled: !ready() || busy(),
                            onclick: move |_| {
                                reveal_line.set(None);
                                change_note.call(NoteAction::Create);
                            },
                            "+"
                        }
                        if floating {
                            button {
                                class: "open-apis",
                                title: "Open APIs",
                                aria_label: "Open APIs",
                                disabled: busy(),
                                onclick: move |_| leave_note.call(true),
                                svg {
                                    width: "15",
                                    height: "15",
                                    view_box: "0 0 24 24",
                                    fill: "none",
                                    stroke: "currentColor",
                                    stroke_width: "1.6",
                                    stroke_linecap: "round",
                                    stroke_linejoin: "round",
                                    "aria-hidden": "true",
                                    path { d: "m8 7-5 5 5 5m8-10 5 5-5 5m-3-14-2 18" }
                                }
                                span { "APIs" }
                            }
                            button {
                                class: "activity-toggle",
                                title: "Agent activity",
                                aria_label: format!("Agent activity, {waiting} waiting"),
                                "data-waiting": waiting,
                                onclick: move |_| { settings.set(false); activity_open.set(true); },
                                svg { width: "16", height: "16", view_box: "0 0 24 24", stroke: "currentColor", fill: "none", stroke_width: "1.8", stroke_linejoin: "round",
                                    path { d: "M1 12h5l4-9 4 18 4-9h5" }
                                }
                            }
                        }
                        button {
                            class: "settings-button",
                            title: "Note options",
                            aria_label: "Note options",
                            aria_expanded: "{settings}",
                            onclick: move |_| settings.set(!settings()),
                            "···"
                        }
                        if floating {
                            button {
                                class: "close",
                                title: "Save and collapse",
                                aria_label: "Save and collapse",
                                disabled: busy(),
                                onclick: move |_| leave_note.call(false),
                                "×"
                            }
                        }
                    }
                    if let Some(message) = window_error() {
                        div { class: "workspace-error", role: "alert",
                            "{message}"
                            button {
                                r#type: "button",
                                aria_label: "Dismiss message",
                                onclick: move |_| window_error.set(None),
                                "×"
                            }
                        }
                    }
                    if settings() && visible {
                        div { class: "preferences", role:"dialog",aria_label:"Note preferences",
                            div { class: "preferences-title", "Preferences" }
                            label {
                                "Appearance"
                                select {
                                    value: preferences().appearance(),
                                    disabled: !preferences_ready() || preferences_busy(),
                                    onchange: move |e| preferences.write().set_appearance(&e.value()),
                                    option { value: "system", "System" }
                                    option { value: "light", "Light" }
                                    option { value: "dark", "Dark" }
                                }
                            }
                            crate::appearance::Tints {
                                selected: preferences().tint,
                                disabled: !preferences_ready() || preferences_busy(),
                                choose: move |tint| preferences.write().tint = tint,
                            }
                            label {
                                "Text size"
                                select {
                                    value: "{preferences().text_size}",
                                    disabled: !preferences_ready() || preferences_busy(),
                                    onchange: move |e| {
                                        if let Ok(size) = e.value().parse() {
                                            preferences.write().text_size = size;
                                        }
                                    },
                                    option { value: "13", "Small" }
                                    option { value: "15", "Medium" }
                                    option { value: "17", "Large" }
                                    option { value: "19", "Extra large" }
                                }
                            }
                            if floating {
                                label {
                                    "Stay on top"
                                    input {
                                        r#type: "checkbox",
                                        checked: preferences().always_on_top,
                                        disabled: !preferences_ready() || preferences_busy(),
                                        onchange: move |e| preferences.write().always_on_top = e.checked(),
                                    }
                                }
                            }
                            div { class: "preferences-actions",
                                button {
                                    class: "preferences-tour",
                                    disabled: !ready() || !preferences_ready() || preferences_busy() || busy(),
                                    onclick: move |_| replay_tour.call(()),
                                    "Quick tour"
                                }
                                button {
                                    class: "preferences-done",
                                    disabled: !preferences_ready() || preferences_busy(),
                                    onclick: move |_| {
                                        spawn(async move {
                                            preferences_busy.set(true);
                                            match api::save_notes_preferences(&preferences()).await {
                                                Ok(()) => {
                                                    settings.set(false);
                                                    status.set("Preferences saved".into());
                                                }
                                                Err(e) => {
                                                    window_error.set(Some(format!("Couldn't save preferences: {e}")))
                                                }
                                            }
                                            preferences_busy.set(false);
                                        });
                                    },
                                    "Done"
                                }
                            }
                            div { class: "note-actions",
                                button {
                                    class: "delete-note",
                                    disabled: !ready() || busy() || preferences_busy(),
                                    onclick: move |_| {
                                        reveal_line.set(None);
                                        change_note.call(NoteAction::Delete);
                                    },
                                    "Delete note"
                                }
                            }
                        }
                    }
                    if ready() {
                        for note_id in [active_id()] {
                            NoteEditor {
                                key: "{note_id}",
                                id: note_id,
                                initial: text(),
                                size: preferences().text_size,
                                hide_completed: preferences().hide_completed,
                                preferences_busy: !preferences_ready() || preferences_busy(),
                                on_toggle_completed: move |_| {
                                    preferences_busy.set(true);
                                    let previous = preferences().hide_completed;
                                    preferences.write().hide_completed = !previous;
                                    spawn(async move {
                                        if let Err(e) = api::save_notes_preferences(&preferences()).await {
                                            preferences.write().hide_completed = previous;
                                            window_error.set(Some(format!("Couldn't save preferences: {e}")));
                                        }
                                        preferences_busy.set(false);
                                    });
                                },
                                reveal: reveal_line(),
                                on_error: move |message| window_error.set(Some(message)),
                                on_change: move |(id, change): (String, EditorChange)| {
                                    if !*ready.peek() || id != *active_id.peek() {
                                        return;
                                    }
                                    let title = note_title(&change.plain);
                                    plain_text.set(change.plain);
                                    if let Some(note) = notes.write().iter_mut().find(|n| n.id == id) {
                                        note.title = title;
                                        note.html = change.html.clone();
                                    }
                                    let mut index = outlines.write();
                                    if let Some(note) = index.iter_mut().find(|note| note.note_id == id) {
                                        note.lines = change.lines;
                                    } else {
                                        index
                                            .push(NoteOutline {
                                                note_id: id,
                                                lines: change.lines,
                                            });
                                    }
                                    if text() != change.html {
                                        text.set(change.html);
                                        status.set("Editing…".into());
                                    }
                                },
                            }
                        }
                    }
                    if let Some(title) = deleted_title() {
                        div { class: "note-deleted",
                            span { class: "note-deleted-message", role: "status", title: "Deleted: {title}",
                                "Note deleted"
                            }
                            button {
                                class: "undo-delete",
                                disabled: !ready() || busy(),
                                title: "Restore {title}",
                                onclick: move |_| {
                                    reveal_line.set(None);
                                    change_note.call(NoteAction::Restore);
                                },
                                "Undo"
                            }
                            button {
                                class: "dismiss-undo",
                                aria_label: "Dismiss undo",
                                title: "Dismiss undo",
                                disabled: !ready() || busy(),
                                onclick: move |_| change_note.call(NoteAction::DismissUndo),
                                "×"
                            }
                        }
                    }
                    footer {
                        span { class: "status", "{status}" }
                        if let Some((note_id, line)) = footer_due {
                            button {
                                class: "reminders-due",
                                title: "{line.text}",
                                disabled: !ready() || busy(),
                                onclick: move |_| {
                                    reveal_line.set(Some(line.id.clone()));
                                    if note_id == active_id() {
                                        document::eval(
                                            "setTimeout(() => document.getElementById('note-editor')?.dispatchEvent(new Event('hitr-reveal-line')), 0);",
                                        );
                                    } else {
                                        change_note.call(NoteAction::Select(note_id.clone()));
                                    }
                                },
                                "{due_count} due"
                            }
                        } else {
                            span { class: "word-count", "{plain_text().split_whitespace().count()} words" }
                        }
                    }
                }
            }
        }
    }
}

#[derive(serde::Deserialize)]
struct EditorChange {
    html: String,
    plain: String,
    lines: Vec<ActionLine>,
}

#[derive(serde::Deserialize)]
#[serde(untagged)]
enum EditorEvent {
    Change(EditorChange),
    OpenLink { open_link: String },
}

#[component]
fn NoteEditor(
    id: String,
    initial: String,
    size: u8,
    hide_completed: bool,
    preferences_busy: bool,
    on_toggle_completed: EventHandler<()>,
    reveal: Option<String>,
    on_change: EventHandler<(String, EditorChange)>,
    on_error: EventHandler<String>,
) -> Element {
    rsx! {
        div {
            id: "note-format-toolbar",
            class: "format-toolbar",
            role: "toolbar",
            aria_label: "Text formatting and reminders",
            button {
                "data-command": "bold",
                title: "Bold (⌘B)",
                aria_label: "Bold",
                strong { "B" }
            }
            button {
                "data-command": "italic",
                title: "Italic (⌘I)",
                aria_label: "Italic",
                em { "I" }
            }
            button {
                "data-command": "underline",
                title: "Underline (⌘U)",
                aria_label: "Underline",
                u { "U" }
            }
            button {
                "data-action": "link",
                title: "Add or edit a link (⌘K)",
                aria_label: "Add or edit a link",
                svg {
                    width: "15", height: "15", view_box: "0 0 24 24",
                    fill: "none", stroke: "currentColor", stroke_width: "1.6",
                    stroke_linecap: "round", stroke_linejoin: "round", "aria-hidden": "true",
                    path { d: "M10 13a5 5 0 0 0 7 .1l3-3a5 5 0 0 0-7-7l-2 2M14 11a5 5 0 0 0-7-.1l-3 3a5 5 0 0 0 7 7l2-2" }
                }
            }
            span { class: "format-separator" }
            button {
                "data-command": "formatBlock",
                "data-value": "h2",
                title: "Heading",
                aria_label: "Heading",
                "H"
            }
            button {
                "data-command": "insertUnorderedList",
                title: "Bullet list",
                aria_label: "Bullet list",
                "• ≡"
            }
            button {
                "data-command": "insertOrderedList",
                title: "Numbered list",
                aria_label: "Numbered list",
                "1. ≡"
            }
            span { class: "format-separator" }
            button {
                "data-action": "task",
                title: "Turn this line into a checkbox (⌘⇧L)",
                aria_label: "Toggle task on this line",
                "☐"
            }
            button {
                "data-action": "stack",
                title: "Create a sequence of tasks",
                aria_label: "Create a task stack",
                "☐↓"
            }
            button {
                "data-action": "collapse-done",
                title: if hide_completed { "Show completed tasks" } else { "Hide completed tasks" },
                aria_label: if hide_completed { "Show completed tasks" } else { "Hide completed tasks" },
                aria_pressed: "{hide_completed}",
                disabled: preferences_busy,
                onclick: move |_| on_toggle_completed.call(()),
                "✓"
            }
            button {
                "data-action": "remind",
                title: "Remind me about this line",
                aria_label: "Remind me about this line",
                svg {
                    width: "15",
                    height: "15",
                    view_box: "0 0 24 24",
                    fill: "none",
                    stroke: "currentColor",
                    stroke_width: "1.6",
                    stroke_linecap: "round",
                    stroke_linejoin: "round",
                    "aria-hidden": "true",
                    path { d: "M18 8a6 6 0 0 0-12 0c0 7-3 7-3 9h18c0-2-3-2-3-9M10 21h4" }
                }
            }
        }
        div {
            id: "note-editor",
            class: if hide_completed { "note-editor hide-completed" } else { "note-editor" },
            contenteditable: "true",
            role: "textbox",
            aria_label: "Quick note",
            aria_multiline: "true",
            "data-placeholder": "Write a thought, a plan, or something to do…",
            "data-reveal-line": reveal.unwrap_or_default(),
            style: "font-size: {size}px",
            onmounted: move |_| {
                let initial = initial.clone();
                let id = id.clone();
                spawn(async move {
                    let mut editor = document::eval(
                        concat!(
                            include_str!("../../assets/notes/note-content.js"),
                            "\n",
                            include_str!("../../assets/notes/note-editor.js"),
                        ),
                    );
                    let _ = editor.send(initial);
                    while let Ok(event) = editor.recv::<EditorEvent>().await {
                        match event {
                            EditorEvent::Change(change) => on_change.call((id.clone(), change)),
                            EditorEvent::OpenLink { open_link } => {
                                spawn(async move {
                                    if let Err(message) = api::open_note_link(&open_link).await {
                                        on_error.call(format!("Couldn't open link: {message}"));
                                    }
                                });
                            }
                        }
                    }
                });
            },
        }
        div { id: "note-reminder-popup" }
    }
}

fn note_title(plain: &str) -> String {
    plain
        .lines()
        .find(|line| !line.trim().is_empty())
        .map(|line| line.trim().chars().take(60).collect())
        .unwrap_or_else(|| "Untitled".into())
}
