use crate::{
    api,
    icons::{Icon, Symbol},
};
mod library;
mod onboarding;
mod suggestions;

use self::{library::NoteLibrary, onboarding::Onboarding};
use dioxus::prelude::*;

static THEME: Asset = asset!("/assets/shared/theme.css");
static CSS: Asset = asset!("/assets/notes/notes.css");
static APP_ICON: Asset = asset!("/backend/icons/128x128.png");

#[derive(Clone, Copy, PartialEq)]
enum Unlock {
    Manual,
    Mcp,
    McpTemporary,
}

enum NoteAction {
    Select(String),
    Create,
    Accept(crate::types::Suggestion),
    Delete,
    Restore,
    DismissUndo,
}

#[derive(Clone, PartialEq, serde::Deserialize)]
struct ActionLine {
    id: String,
    text: String,
    done: bool,
    remind_at: Option<u64>,
}

#[derive(Clone, serde::Deserialize)]
struct NoteOutline {
    note_id: String,
    title: String,
    plain: String,
    details: crate::types::NoteDetails,
    lines: Vec<ActionLine>,
}

async fn inspect_notes(notes: &[crate::types::SavedNote]) -> Result<Vec<NoteOutline>, String> {
    let mut script = document::eval(concat!(
        include_str!("../../assets/notes/note-content.js"),
        "\nconst notes = await dioxus.recv(); dioxus.send(notes.map(note => ({note_id: note.id, title: note.title, details: note.details, ...noteContent.inspect(note.html)})));"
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
    let mut unlocking = use_signal(|| None::<Unlock>);
    let mut suggesting = use_signal(|| false);
    let mut drafts = use_signal(|| None::<Vec<crate::types::Suggestion>>);
    let mut organizing = use_signal(|| false);
    let mut saving_details = use_signal(|| false);
    let mut outlines = use_signal(Vec::<NoteOutline>::new);
    let mut reveal_line = use_signal(|| None::<String>);
    let mut now = use_signal(|| js_sys::Date::now() as u64);
    let mut window_error = use_signal(|| None::<String>);
    let mut browsing = use_signal(|| false);
    let mut deleted_title = use_signal(|| None::<String>);
    let mut active_id = use_signal(String::new);
    let mut preferences = use_signal(crate::types::NotesPreferences::default);
    let mut preferences_ready = use_signal(|| false);
    let mut preferences_busy = use_signal(|| false);
    let mut settings = use_signal(|| false);
    let mut expanded = use_signal(|| false);
    let active_title = use_memo(move || {
        let id = active_id.read();
        outlines
            .read()
            .iter()
            .find(|n| n.note_id == *id)
            .map(|n| n.title.clone())
            .unwrap_or_else(|| "Untitled".into())
    });
    let active_details = use_memo(move || {
        let id = active_id.read();
        outlines
            .read()
            .iter()
            .find(|n| n.note_id == *id)
            .map(|n| n.details.clone())
            .unwrap_or_default()
    });
    let mut words = use_signal(|| 0usize);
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
                Err(error) => {
                    window_error.set(Some(format!("Couldn't read reminders: {error}")));
                    outlines.set(
                        book.notes
                            .iter()
                            .map(|n| NoteOutline {
                                note_id: n.id.clone(),
                                title: n.title.clone(),
                                details: n.details.clone(),
                                plain: String::new(),
                                lines: vec![],
                            })
                            .collect(),
                    );
                }
            }
            if let Some(note) = book.notes.iter().find(|n| n.id == book.active_id) {
                active_id.set(note.id.clone());
                text.set(note.html.clone());
                saved.set(note.html.clone());
                words.set(0);
                deleted_title.set(book.deleted_note.map(|deleted| deleted.note.title));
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
        organizing.set(false);
        let id = active_id();
        let html = text();
        let title = active_title();
        let dirty = html != saved();
        let failure = match &action {
            NoteAction::Select(_) | NoteAction::Create => "Couldn't switch notes",
            NoteAction::Accept(_) => "Couldn’t create the suggested note",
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
                    NoteAction::Accept(draft) => {
                        let book = api::accept_suggestion(draft.clone()).await?;
                        if let Some(items) = drafts.write().as_mut() {
                            if let Some(index) = items.iter().position(|item| item == &draft) {
                                items.remove(index);
                            }
                            if items.is_empty() {
                                suggesting.set(false);
                            }
                        }
                        Ok(book)
                    }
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
            while *busy.peek() || *saving_details.peek() {
                gloo_timers::future::TimeoutFuture::new(25).await;
            }
            busy.set(true);
            let result = async {
                while ready() && text() != saved() {
                    let value = text();
                    api::save_note(&active_id(), &value, &active_title())
                        .await
                        .map_err(|e| format!("Couldn't save note: {e}"))?;
                    saved.set(value);
                    status.set("Saved".into());
                }
                if !floating {
                    return api::close_workspace().await;
                }
                api::resize_notes(false).await?;
                browsing.set(false);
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
                    api::save_note(&active_id(), &value, &active_title())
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

    let finish_unlock = use_callback(move |()| {
        let temporary = *unlocking.peek() == Some(Unlock::McpTemporary);
        unlocking.set(None);
        if temporary {
            expanded.set(false);
            spawn(async move {
                if let Err(error) = api::resize_notes(false).await {
                    expanded.set(true);
                    window_error.set(Some(error));
                }
            });
        }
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
                "const listen = window.__TAURI__.event.listen;
                 await listen('vault-locked',()=>dioxus.send(false));
                 await listen('vault-unlocked',()=>dioxus.send(false));
                 await listen('mcp-unlock-requested',()=>dioxus.send(true));
                 dioxus.send(false); await new Promise(()=>{});",
            );
            while let Ok(prompt) = events.recv::<bool>().await {
                match api::vault_status().await {
                    Ok(status) => {
                        vault_status.set(Some((status.unlocked, status.exists)));
                        if status.unlocked && unlocking.peek().is_some() {
                            finish_unlock.call(());
                        } else if prompt
                            && status.exists
                            && !status.unlocked
                            && unlocking.peek().is_none()
                        {
                            browsing.set(false);
                            unlocking.set(Some(if *expanded.peek() {
                                Unlock::Mcp
                            } else {
                                Unlock::McpTemporary
                            }));
                            if let Err(error) = api::resize_notes(true).await {
                                unlocking.set(None);
                                window_error.set(Some(error));
                            }
                        }
                    }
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
            let title = active_title();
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

    // A clock tick should only rerender the notebook when the displayed reminders change.
    let due = use_memo(move || {
        let notes = outlines.read();
        let mut current_time = None;
        let mut count = 0;
        let mut earliest = None;
        for note in notes.iter() {
            for line in &note.lines {
                if let Some(time) = line.remind_at
                    && !line.done
                    && time <= *current_time.get_or_insert_with(&*now)
                {
                    count += 1;
                    if earliest.is_none_or(|(_, _, first_time)| time < first_time) {
                        earliest = Some((&note.note_id, line, time));
                    }
                }
            }
        }
        (
            count,
            earliest.map(|(id, line, _)| (id.clone(), line.clone())),
        )
    });
    let (due_count, first_due) = due();
    let footer_due = first_due.clone();

    let close_library = use_callback(move |()| {
        browsing.set(false);
        document::eval(
            "requestAnimationFrame(() => document.getElementById('note-editor')?.focus())",
        );
    });
    let library_action = use_callback(move |action: NoteAction| {
        close_library.call(());
        reveal_line.set(None);
        change_note.call(action);
    });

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
                    img { src: APP_ICON, alt: "" }
                }
            }
        } else {
            if !floating {
                NoteLibrary {
                    notes: outlines, active_id, disabled: !ready() || busy() || onboarding_open() || organizing(), compact: false,
                    on_action: library_action, on_close: close_library,
                    on_suggest: move |_| {
                        settings.set(false);
                        drafts.set(None);
                        suggesting.set(true);
                    },
                }
            }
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
                            button { class: "agent-pause", disabled: busy(), onclick: move |_| unlocking.set(Some(Unlock::Manual)), "Unlock vault" }
                        }
                    }
                } else if onboarding_open() && ready() && unlocking() != Some(Unlock::McpTemporary) {
                    Onboarding {
                        step: onboarding_step,
                        busy: busy(),
                        error: window_error(),
                        floating,
                        on_finish: move |_| finish_tour.call(()),
                        on_apis: move |_| leave_note.call(true),
                        on_collapse: move |_| leave_note.call(false),
                    }
                } else if unlocking() != Some(Unlock::McpTemporary) {
                    // A temporary prompt must never mount a stale copy of the workspace draft.
                    if floating && browsing() {
                        dialog {
                            id: "note-picker",
                            aria_label: "Switch notes",
                            onmounted: move |_| { document::eval("document.getElementById('note-picker')?.showModal()"); },
                            oncancel: move |_| close_library.call(()),
                            NoteLibrary {
                                notes: outlines, active_id, disabled: !ready() || busy(), compact: true,
                                on_action: library_action, on_close: close_library,
                            }
                        }
                    }
                    header { class: "pad-header", "data-tauri-drag-region": "",
                        if floating {
                            button {
                                id: "browse-notes", class: "note-switcher",
                                aria_label: "Switch notes", title: "Switch notes (⌘F)", aria_haspopup: "dialog",
                                disabled: !ready() || busy(),
                                onclick: move |_| browsing.set(true),
                                span { "{active_title}" }
                                Icon { symbol: Symbol::Down }
                            }
                            button {
                                class: "new-note", title: "New note", aria_label: "New note",
                                disabled: !ready() || busy(),
                                onclick: move |_| library_action.call(NoteAction::Create),
                                Icon { symbol: Symbol::Plus }
                            }
                            button {
                                class: "open-apis",
                                title: "Open APIs",
                                aria_label: "Open APIs",
                                disabled: busy(),
                                onclick: move |_| leave_note.call(true),
                                "APIs"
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
                            class: "organize-button", title: "Organize note", aria_label: "Organize note",
                            disabled: !ready() || busy(),
                            onclick: move |_| { settings.set(false); organizing.set(true); },
                            Icon { symbol: if active_details.read().pinned { Symbol::Pin } else { Symbol::Folder } }
                            if !floating {
                                if active_details.read().folder.is_empty() { "Organize" }
                                else { span { "{active_details.read().folder}" } }
                            }
                        }
                        button {
                            class: "settings-button",
                            title: "Note options",
                            aria_label: "Note options",
                            aria_expanded: "{settings}",
                            onclick: move |_| settings.set(!settings()),
                            Icon { symbol: Symbol::More }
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
                    if suggesting() && visible && !floating {
                        suggestions::Suggestions {
                            drafts, saving: busy() || !ready(), save_error: window_error(),
                            on_accept: move |item| library_action.call(NoteAction::Accept(item)),
                            on_close: move |_| {
                                drafts.set(None);
                                suggesting.set(false);
                            },
                        }
                    }
                    if organizing() && visible {
                        library::Organize {
                            details: active_details(), notes: outlines, saving: saving_details(),
                            on_close: move |_| organizing.set(false),
                            on_save: move |details: crate::types::NoteDetails| {
                                if *saving_details.peek() { return; }
                                saving_details.set(true);
                                let id = active_id();
                                spawn(async move {
                                    match api::save_note_details(&id, &details).await {
                                        Ok(()) => {
                                            if let Some(note) = outlines.write().iter_mut().find(|n| n.note_id == id) {
                                                note.details = details;
                                            }
                                        }
                                        Err(error) => window_error.set(Some(format!("Couldn't organize note: {error}"))),
                                    }
                                    saving_details.set(false);
                                    organizing.set(false);
                                });
                            },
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
                            label {
                                "Hide completed tasks"
                                input {
                                    r#type: "checkbox",
                                    checked: preferences().hide_completed,
                                    disabled: !preferences_ready() || preferences_busy(),
                                    onchange: move |e| preferences.write().hide_completed = e.checked(),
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
                                reveal: reveal_line(),
                                on_error: move |message| window_error.set(Some(message)),
                                on_change: move |(id, change): (String, EditorChange)| {
                                    if !*ready.peek() || id != *active_id.peek() {
                                        return;
                                    }
                                    words.set(change.plain.split_whitespace().count());
                                    if let Some(note) = outlines.write().iter_mut().find(|n| n.note_id == id) {
                                        note.title = note_title(&change.plain);
                                        note.plain = change.plain;
                                        note.lines = change.lines;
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
                            span { class: "word-count",
                                if words() == 1 { "1 word" } else { "{words} words" }
                            }
                        }
                    }
                }
                if let Some(reason) = unlocking() {
                    crate::app::UnlockModal {
                        exists: vault_status().is_some_and(|(_, exists)| exists),
                        mcp: reason != Unlock::Manual,
                        on_unlocked: move |_| { finish_unlock.call(()); window_error.set(None); },
                        on_close: finish_unlock,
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
            div { class: "format-group", role: "group", aria_label: "Text styles",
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
                    "data-command": "strikeThrough", title: "Strikethrough", aria_label: "Strikethrough",
                    s { "S" }
                }
                button {
                    "data-action": "link",
                    title: "Add or edit a link (⌘K)",
                    aria_label: "Add or edit a link",
                    Icon { symbol: Symbol::Link }
                }
            }
            div { class: "format-group", role: "group", aria_label: "Headings and lists",
                button {
                    "data-command": "formatBlock",
                    "data-value": "h2",
                    title: "Heading",
                    aria_label: "Heading",
                    strong { "H" }
                }
                button {
                    "data-command": "formatBlock", "data-value": "pre",
                    title: "Code block", aria_label: "Code block",
                    Icon { symbol: Symbol::Braces }
                }
                button {
                    "data-command": "formatBlock", "data-value": "blockquote",
                    title: "Quote", aria_label: "Quote",
                    Icon { symbol: Symbol::Quote }
                }
                button {
                    "data-command": "insertUnorderedList",
                    title: "Bullet list",
                    aria_label: "Bullet list",
                    Icon { symbol: Symbol::BulletList }
                }
                button {
                    "data-command": "insertOrderedList",
                    title: "Numbered list",
                    aria_label: "Numbered list",
                    Icon { symbol: Symbol::NumberedList }
                }
            }
            div { class: "format-group", role: "group", aria_label: "Tasks and reminders",
                button {
                    "data-action": "task",
                    title: "Turn this line into a checkbox (⌘⇧L)",
                    aria_label: "Toggle task on this line",
                    Icon { symbol: Symbol::Checkbox }
                }
                button {
                    "data-action": "stack",
                    title: "Create a sequence of tasks",
                    aria_label: "Create a task stack",
                    Icon { symbol: Symbol::TaskStack }
                }
                button {
                    "data-action": "remind",
                    title: "Remind me about this line",
                    aria_label: "Remind me about this line",
                    Icon { symbol: Symbol::Bell }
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
