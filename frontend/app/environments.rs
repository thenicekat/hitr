use super::agent_access::McpSettings;
use crate::api;
use crate::types::{Env, EnvVar, McpMode, McpStatus};
use dioxus::prelude::*;

#[component]
pub(super) fn EnvironmentManager(
    envs: Vec<Env>,
    active: Option<String>,
    vault_locked: bool,
    on_unlock: EventHandler<()>,
    on_edit: EventHandler<Env>,
    on_new: EventHandler<()>,
) -> Element {
    let mut settings = use_context::<McpSettings>();
    let mut editing = use_signal(|| None::<String>);
    let mut mode = use_signal(|| McpMode::ApprovalRequired);
    let mut minutes = use_signal(|| Some(5_u64));
    let result = settings.status.read();
    let help = result
        .as_ref()
        .and_then(|result| result.as_ref().ok())
        .and_then(Option::as_ref)
        .filter(|help| !matches!(help.status, McpStatus::Unsupported));
    let access_error = help.and_then(|help| help.allowed_envs_error.as_deref());

    rsx! {
        section {
            class: "environment-section",
            aria_labelledby: "workspace-environments-title",
            header { class: "management-header",
                h2 { id: "workspace-environments-title", tabindex: "-1", "Environments" }
                if !vault_locked {
                    button { class: "btn small primary", onclick: move |_| on_new.call(()), "New environment" }
                }
            }
            if vault_locked {
                p { class: "muted", "Unlock the vault to edit variables and manage agent access." }
                button { class: "btn small", onclick: move |_| on_unlock.call(()), "Unlock vault" }
            } else if envs.is_empty() {
                p { class: "muted", "No environments in this collection." }
            } else {
                if let Some(error) = access_error {
                    p { class: "mcp-error", role: "alert", "MCP requests are blocked because environment restrictions could not be loaded: {error}" }
                } else if matches!(*result, Some(Err(_))) {
                    p { class: "mcp-error", role: "alert", "Couldn’t load agent access." }
                    button { class: "btn small ghost", onclick: move |_| settings.status.restart(), "Retry" }
                } else if help.is_some_and(|help| !help.enabled) {
                    p { class: "mcp-hint", "Enable MCP above to use environment grants." }
                }
                div { class: "environment-list",
                    for env in envs {
                        {
                            let name = env.name.clone();
                            let path = env.path.clone();
                            let grant = help.and_then(|help| help.allowed_envs.get(&path)).copied();
                            let open = editing.read().as_ref() == Some(&path);
                            let edit_path = path.clone();
                            let revoke_path = path.clone();
                            let can_set_access = help.is_some() && access_error.is_none();
                            let saving = (settings.saving)();
                            rsx! {
                                div { key: "{path}", class: "environment-row",
                                    div { class: "environment-heading",
                                        div { class: "environment-name",
                                            strong { "{name}" }
                                            div { class: "environment-meta",
                                                span { "{env.variables.len()} variables" }
                                                if active.as_ref() == Some(&name) {
                                                    span { class: "environment-current", "Current" }
                                                }
                                                if let Some(grant) = grant {
                                                    span { class: "mcp-env-summary", "data-unrestricted": grant.mode == McpMode::FullyApproved,
                                                        "{grant.mode.label()} · "
                                                        if let Some(left) = grant.seconds_left {
                                                            "{left / 60}m {left % 60}s left"
                                                        } else {
                                                            "Until revoked"
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                        div { class: "environment-actions",
                                            button {
                                                class: "btn small",
                                                aria_label: "Edit variables for {name}",
                                                onclick: move |_| on_edit.call(env.clone()),
                                                "Edit variables"
                                            }
                                            if can_set_access {
                                                button {
                                                    class: "btn small ghost",
                                                    disabled: saving,
                                                    aria_expanded: open,
                                                    aria_label: if open { format!("Cancel access changes for {name}") } else if grant.is_some() { format!("Edit access for {name}") } else { format!("Set access for {name}") },
                                                    onclick: move |_| {
                                                        settings.error.set(None);
                                                        if open {
                                                            editing.set(None);
                                                        } else {
                                                            mode.set(grant.map_or(McpMode::ApprovalRequired, |grant| grant.mode));
                                                            minutes.set(if grant.is_some_and(|grant| grant.seconds_left.is_none()) { None } else { Some(5) });
                                                            editing.set(Some(edit_path.clone()));
                                                        }
                                                    },
                                                    if open { "Cancel" } else if grant.is_some() { "Edit access" } else { "Set access" }
                                                }
                                                if grant.is_some() {
                                                    button {
                                                        class: "btn small ghost",
                                                        disabled: saving,
                                                        aria_label: "Revoke access for {name}",
                                                        onclick: move |_| settings.save(
                                                            api::set_mcp_env_access(revoke_path.clone(), None, None),
                                                            move || editing.set(None),
                                                        ),
                                                        "Revoke"
                                                    }
                                                }
                                            }
                                        }
                                    }
                                    if open && can_set_access {
                                        fieldset { class: "environment-access-form", disabled: saving,
                                            legend { "Agent access for {name}" }
                                            div { class: "mcp-modes", role: "group", aria_label: "Approval mode",
                                                for option in [McpMode::ApprovalRequired, McpMode::FullyApproved] {
                                                    button {
                                                        r#type: "button", aria_pressed: mode() == option,
                                                        onclick: move |_| mode.set(option),
                                                        "{option.label()}"
                                                    }
                                                }
                                            }
                                            p { class: "mcp-hint", "data-unrestricted": mode() == McpMode::FullyApproved,
                                                if mode() == McpMode::ApprovalRequired {
                                                    "Review every request, including GET and HEAD. Unanswered requests expire after 60 seconds."
                                                } else {
                                                    "All local clients can run saved requests without asking, including writes and deletes."
                                                }
                                            }
                                            div { class: "mcp-expiry",
                                                label { r#for: "mcp-expiry", "Expires" }
                                                select {
                                                    id: "mcp-expiry",
                                                    value: minutes().map_or_else(|| "never".to_owned(), |n| n.to_string()),
                                                    onchange: move |event| match event.value().as_str() {
                                                        "never" => minutes.set(None),
                                                        value => if let Ok(n) = value.parse() { minutes.set(Some(n)); },
                                                    },
                                                    option { value: "5", "In 5 minutes" }
                                                    option { value: "10", "In 10 minutes" }
                                                    option { value: "30", "In 30 minutes" }
                                                    option { value: "60", "In 1 hour" }
                                                    option { value: "never", "Until revoked" }
                                                }
                                                button {
                                                    class: "btn small primary",
                                                    onclick: move |_| settings.save(
                                                        api::set_mcp_env_access(path.clone(), Some(mode()), minutes()),
                                                        move || editing.set(None),
                                                    ),
                                                    if grant.is_some() { "Save access" } else { "Grant access" }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

impl McpMode {
    fn label(self) -> &'static str {
        match self {
            Self::FullyApproved => "Fully approved",
            Self::ApprovalRequired => "Approval required",
        }
    }
}

#[component]
pub(super) fn NewEnvModal(on_close: EventHandler<()>, envs: Vec<Env>) -> Element {
    let mut name = use_signal(String::new);
    let mut template = use_signal(|| envs.first().map(|e| e.name.clone()));
    let mut err = use_signal(|| None::<String>);

    rsx! {
        div { class: "modal-bg",
            div { class: "modal",
                h3 { "New environment" }
                label { "Name" }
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
                    button { class: "btn", onclick: move |_| on_close.call(()), "Cancel" }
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
                        "Create"
                    }
                }
            }
        }
    }
}

#[component]
pub(super) fn EditEnvModal(env: Env, on_close: EventHandler<()>) -> Element {
    let mut vars = use_signal(|| env.variables.clone());
    let mut secret_values = use_signal(std::collections::HashMap::<String, String>::new);
    let mut err = use_signal(|| None::<String>);
    let mut new_name = use_signal(|| env.name.clone());
    let env_name = env.name.clone();
    let env_path = env.path.clone();
    let deleted_env = env.clone();

    let mut checking_secrets = use_signal(|| true);
    let mut secret_load_failed = use_signal(|| false);
    let en = env_name.clone();
    use_hook(move || {
        let vs = vars.peek().clone();
        spawn(async move {
            for v in vs.iter().filter(|v| v.secret) {
                match api::get_secret(&en, &v.name).await {
                    Ok(Some(value)) => {
                        secret_values.write().entry(v.name.clone()).or_insert(value);
                    }
                    Ok(None) => {}
                    Err(message) => {
                        err.set(Some(message));
                        secret_load_failed.set(true);
                        break;
                    }
                }
            }
            checking_secrets.set(false);
        });
    });

    rsx! {
        div { class: "modal-bg",
            div { class: "modal wide",
                h3 { "Environment settings" }
                label { "Name" }
                input {
                    value: "{new_name}",
                    oninput: move |e| new_name.set(e.value()),
                }
                div { class: "env-path muted small", "{env_path}" }
                p { class:"muted small", "Secret values stay in the vault. Other values are saved in the collection file." }
                table { class: "vars",
                    thead { tr {
                        th { "Name" } th { "Value" } th { "Secret" } th { "" }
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
                                                aria_label:"Variable {idx+1}",value: "{v.name}",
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
                                                aria_label:"Value of variable {idx+1}",r#type: if is_secret { "password" } else { "text" },
                                                value: "{value}",
                                                placeholder: if !is_secret { "" } else if checking_secrets() { "Checking…" } else if secret_load_failed() { "Unavailable" } else { "Not set" },
                                                disabled: is_secret && (checking_secrets() || secret_load_failed()),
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
                                                aria_label:"Store variable {idx+1} in the vault",checked: is_secret,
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
                                                class: "btn small danger", aria_label:"Remove variable {idx+1}",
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
                div { class: "modal-actions",
                    button { class: "btn ghost danger", onclick: move |_| { let env = deleted_env.clone(); spawn(async move { match api::delete_env(&env).await { Ok(()) => on_close.call(()), Err(message) => err.set(Some(message)) } }); }, "Move to deleted files" }
                    button { class: "btn", onclick: move |_| on_close.call(()), "Cancel" }
                    button {
                        class: "btn primary",
                        disabled: checking_secrets() || secret_load_failed(),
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
                        "Save"
                    }
                }
            }
        }
    }
}
