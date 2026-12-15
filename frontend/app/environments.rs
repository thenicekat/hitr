use crate::api;
use crate::types::{Env, EnvVar};
use dioxus::prelude::*;

#[component]
pub(super) fn EnvironmentManager(
    envs: Vec<Env>,
    active: Option<String>,
    on_edit: EventHandler<Env>,
    on_new: EventHandler<()>,
    on_close: EventHandler<()>,
) -> Element {
    rsx! {
        div { class: "modal-bg", div { class: "modal environment-manager", role: "dialog", aria_modal: "true", aria_label: "Manage environments",
            h3 { "Environments" }
            p { class: "muted", "Editing an environment does not switch the active one." }
            div { class: "environment-manager-list",
                if envs.is_empty() { p { class: "list-empty", "No environments yet. You can send a complete URL without one." } }
                for env in envs {
                    div { class: "environment-manager-row",
                        div { strong { "data-production":"{super::is_production(&env.name)}","{env.name}" } small { "{env.variables.len()} variables" } }
                        if active.as_ref() == Some(&env.name) { span { class: "environment-active", "Current" } }
                        button { class: "btn", aria_label: "Edit {env.name}", onclick: { let env = env.clone(); move |_| on_edit.call(env.clone()) }, "Edit" }
                    }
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
