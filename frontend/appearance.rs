//! Shared tint controls for the API window and the floating notebook.
use crate::{
    api,
    icons::{Icon, Symbol},
    types::{NotesPreferences, Tint},
};
use dioxus::prelude::*;

#[component]
pub fn Tints(selected: Tint, disabled: bool, choose: EventHandler<Tint>) -> Element {
    rsx! {
        div { class: "tint-picker", role: "group", aria_label: "Window tint",
            for tint in [Tint::Linen, Tint::Rose, Tint::Sage, Tint::Sky, Tint::Graphite] {
                button {
                    class: "tint-choice",
                    title: "{tint:?}",
                    aria_label: "{tint:?}",
                    aria_pressed: selected == tint,
                    disabled,
                    onclick: move |_| choose.call(tint),
                    span { class: "swatch", "data-color": "{tint:?}",
                        if selected == tint {
                            Icon { symbol: Symbol::Check }
                        }
                    }
                    span { class: "tint-name", "{tint:?}" }
                }
            }
        }
    }
}

#[component]
pub fn Appearance(
    preferences: Signal<NotesPreferences>,
    on_error: EventHandler<String>,
) -> Element {
    let mut busy = use_signal(|| false);
    let save = use_callback(move |next: NotesPreferences| {
        if *busy.peek() || *preferences.peek() == next {
            return;
        }
        busy.set(true);
        spawn(async move {
            if let Err(message) = api::save_notes_preferences(&next).await {
                on_error.call(message);
            }
            busy.set(false);
        });
    });
    rsx! {
        h4 { "Appearance" }
        div { class: "appearance", role: "group", aria_label: "Appearance",
            for (mode, label) in [("system", "System"), ("light", "Light"), ("dark", "Dark")] {
                button {
                    aria_pressed: preferences.read().appearance() == mode,
                    onclick: move |_| {
                        let mut next = preferences();
                        next.set_appearance(mode);
                        save.call(next);
                    },
                    span { class: "scheme {mode}", aria_hidden: "true" }
                    "{label}"
                }
            }
        }
        h4 { "Window tint" }
        Tints {
            selected: preferences.read().tint,
            disabled: false,
            choose: move |tint| {
                let mut next = preferences();
                next.tint = tint;
                save.call(next);
            },
        }
    }
}
