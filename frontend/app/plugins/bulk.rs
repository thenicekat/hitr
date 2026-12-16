use super::*;
use crate::types::ToolGroup;

/// Counts always describe the selected category across the entire catalog.
/// Search and pagination only change which individual rows are visible.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct Scope {
    pub group: ToolGroup,
    pub total: usize,
    pub active: usize,
    pub new_writes: usize,
}

impl Scope {
    pub fn label(self) -> &'static str {
        match self.group {
            ToolGroup::All => "All tools",
            ToolGroup::Reads => "All read-only tools",
            ToolGroup::Writes => "All tools that may write",
        }
    }

    pub fn checked(self) -> &'static str {
        if self.active == 0 {
            "false"
        } else if self.active == self.total {
            "true"
        } else {
            "mixed"
        }
    }
}

#[derive(Clone, PartialEq)]
pub(super) enum Change {
    Group(Scope),
    Tool { name: String, label: String },
}

fn count_label(n: usize) -> String {
    if n == 1 {
        "1 tool".into()
    } else {
        format!("{n} tools")
    }
}

/// The normal dialog focus trap also restores focus to the invoking switch.
/// A mixed category offers both directions without enabling anything first.
#[component]
pub(super) fn ConfirmAccess(
    change: Change,
    revision: u32,
    on_cancel: EventHandler<()>,
    on_run: EventHandler<Action>,
) -> Element {
    let (title, message, turn_off, turn_on) = match &change {
        Change::Tool { label, .. } => (
            format!("Enable “{label}”?"),
            "This tool can change remote data. All local agents can use it without asking again."
                .to_string(),
            None,
            Some("Enable tool".to_string()),
        ),
        Change::Group(scope) => {
            let off = scope.active;
            let on = scope.total - off;
            let category = scope.label().to_lowercase();
            let title = if off == 0 {
                format!("Turn on {category}?")
            } else if on == 0 {
                format!("Turn off {category}?")
            } else {
                format!("Change access to {category}?")
            };
            let mut message =
                String::from("This applies across all pages, including tools outside your search.");
            if on > 0 {
                if off > 0 {
                    message.push_str(" Turning tools off removes agent access immediately.");
                }
                message.push_str(" All local agents can use enabled tools without asking again.");
                if scope.new_writes > 0 {
                    message.push_str(&format!(
                        " {} can change remote data.",
                        count_label(scope.new_writes)
                    ));
                }
            } else {
                message.push_str(
                    " Agents will lose access immediately. Requests already sent may still finish.",
                );
            }
            (
                title,
                message,
                (off > 0).then(|| format!("Turn off {}", count_label(off))),
                (on > 0).then(|| format!("Turn on {}", count_label(on))),
            )
        }
    };
    let apply = use_callback(move |enabled| {
        let action = match &change {
            Change::Tool { name, .. } => Action::Share {
                name: name.clone(),
                enabled: true,
                revision,
                confirmed: true,
            },
            Change::Group(scope) => Action::ShareGroup(GroupChange {
                group: scope.group,
                enabled,
                revision,
                confirmed: true,
            }),
        };
        on_cancel.call(());
        on_run.call(action);
    });
    rsx! {
        div { class: "modal-bg", onclick: move |_| on_cancel.call(()),
            div {
                class: "modal tool-confirm",
                role: "dialog",
                aria_modal: true,
                aria_labelledby: "access-title",
                aria_describedby: "access-message",
                onclick: move |e| e.stop_propagation(),
                h3 { id: "access-title", "{title}" }
                p { id: "access-message", "{message}" }
                div { class: "plugin-confirm",
                    button { class: "btn ghost", onclick: move |_| on_cancel.call(()), "Cancel" }
                    if let Some(label) = turn_off {
                        button {
                            class: "btn access-off",
                            onclick: move |_| apply.call(false),
                            "{label}"
                        }
                    }
                    if let Some(label) = turn_on {
                        button {
                            class: "btn plugin-action access-on",
                            onclick: move |_| apply.call(true),
                            "{label}"
                        }
                    }
                }
            }
        }
    }
}
