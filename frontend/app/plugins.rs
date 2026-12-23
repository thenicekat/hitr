//! The catalog, connection state and pending sign-in survive request navigation.
//! Each detail page owns only its presentation and ephemeral input state.
mod bulk;
mod mark;
mod signin;
mod tools;

use super::{Icon, Symbol, api, copy_to_clipboard};
use crate::types::{
    BrowserOptions, GroupChange, McpHelp, McpStatus, PluginStatus, PluginTool, Provider, SignIn,
    ToolKind,
};
use dioxus::prelude::*;
use mark::Mark;

enum Action {
    Browser(BrowserOptions),
    Connect(SignIn, Option<String>, Option<String>),
    Disconnect,
    Remove,
    Share {
        name: String,
        enabled: bool,
        revision: u32,
        confirmed: bool,
    },
    ShareGroup(GroupChange),
    Refresh(u32),
    Enable,
}

#[component]
pub(super) fn Plugins(
    visible: Memo<bool>,
    mut page: Signal<Option<Provider>>,
    locked: bool,
    on_unlock: EventHandler<()>,
    on_toast: EventHandler<String>,
) -> Element {
    let mut help = use_signal(|| None::<McpHelp>);
    let mut error = use_signal(|| None::<(Option<Provider>, String)>);
    let mut busy = use_signal(|| false);
    let mut signing = use_signal(|| None::<(Provider, SignIn)>);
    let mut installed = use_signal(|| false);
    let mut query = use_signal(String::new);
    let mut category = use_signal(String::new);
    let mut adding = use_signal(|| false);
    let mut sequence = use_signal(|| 0u32);
    let refresh = use_callback(move |()| {
        if *busy.peek() {
            return;
        }
        let id = *sequence.peek();
        spawn(async move {
            let result = api::mcp_help().await;
            if id != *sequence.peek() {
                return;
            }
            match result {
                Ok(next) => {
                    let changed = help.peek().as_ref().is_none_or(|prev| {
                        prev.plugins != next.plugins
                            || prev.enabled != next.enabled
                            || std::mem::discriminant(&prev.status)
                                != std::mem::discriminant(&next.status)
                    });
                    if changed {
                        help.set(Some(next))
                    }
                }
                Err(message) => error.set(Some((None, message))),
            }
        });
    });
    use_effect(move || {
        if visible() {
            let _ = page();
            refresh.call(());
            document::eval(
                "requestAnimationFrame(()=>{const p=document.querySelector('.plugins-page');if(p){p.scrollTop=0;p.querySelector('h1')?.focus({preventScroll:true})}})",
            );
        }
    });
    use_resource(move || async move {
        if visible() {
            loop {
                gloo_timers::future::TimeoutFuture::new(3500).await;
                refresh.call(())
            }
        }
    });
    let run = use_callback(move |(provider, action): (Provider, Action)| {
        let cancelling = matches!(action, Action::Disconnect)
            && signing.peek().is_some_and(|(p, _)| p == provider);
        if *busy.peek() && !cancelling {
            return;
        }
        let id = *sequence.peek() + 1;
        sequence.set(id);
        busy.set(true);
        signing.set(if matches!(action, Action::Browser(_)) {
            Some((provider, SignIn::Browser))
        } else if let Action::Connect(method, ..) = &action {
            Some((provider, *method))
        } else {
            None
        });
        error.set(None);
        spawn(async move {
            let removing = matches!(action, Action::Remove);
            let refreshing = matches!(action, Action::Refresh(_));
            if refreshing {
                on_toast.call(format!("Refreshing {} tools…", provider.name()));
            }
            let result = match action {
                Action::Browser(options) => {
                    api::connect_plugin(provider, SignIn::Browser, None, None, Some(options)).await
                }
                Action::Connect(method, account, token) => {
                    api::connect_plugin(provider, method, account, token, None).await
                }
                Action::Refresh(revision) => api::refresh_plugin(provider, revision).await,
                Action::Share {
                    name,
                    enabled,
                    revision,
                    confirmed,
                } => api::set_plugin_tool(provider, name, enabled, revision, confirmed).await,
                Action::ShareGroup(change) => api::set_plugin_group(provider, change).await,
                Action::Enable => api::set_mcp_enabled(true).await,
                Action::Disconnect => api::disconnect_plugin(provider, false, cancelling).await,
                Action::Remove => api::disconnect_plugin(provider, true, false).await,
            };
            if id != *sequence.peek() {
                return;
            }
            match result {
                Err(message) => error.set(Some((Some(provider), message))),
                Ok(()) if refreshing => {
                    on_toast.call(format!("{} tools refreshed", provider.name()))
                }
                Ok(()) if removing => page.set(None),
                _ => (),
            }
            let next = api::mcp_help().await;
            if id != *sequence.peek() {
                return;
            }
            match next {
                Ok(next) => help.set(Some(next)),
                Err(message) => error.set(Some((None, message))),
            }
            busy.set(false);
            signing.set(None);
        });
    });
    if !visible() {
        return rsx! { main { id: "workspace-plugins", role: "tabpanel", aria_labelledby: "workspace-plugins-tab", hidden: true } };
    }
    let state = help.read();
    let plugins = state.as_ref().map_or(&[][..], |s| s.plugins.as_slice());
    let count = plugins.iter().filter(|p| p.installed).count();
    let needle = query().trim().to_lowercase();
    let mut groups = Vec::new();
    for p in Provider::ALL {
        if !groups.contains(&p.group()) {
            groups.push(p.group());
        }
    }
    let matches: Vec<_> = plugins
        .iter()
        .filter(|p| {
            let id = p.provider;
            (!installed() || p.installed)
                && (!adding() || !p.installed)
                && (category.read().is_empty() || category() == id.group())
                && (needle.is_empty()
                    || [id.name(), id.key(), id.summary(), id.group()]
                        .iter()
                        .any(|s| s.to_lowercase().contains(&needle)))
        })
        .collect();
    let selected = page().and_then(|id| plugins.iter().find(|p| p.provider == id));
    let unsupported = state
        .as_ref()
        .is_some_and(|s| matches!(s.status, McpStatus::Unsupported));
    let message = error().and_then(|(p, msg)| (p.is_none() || p == page()).then_some(msg));
    rsx! {
        main { id:"workspace-plugins", class: "plugins-page", role:"tabpanel", aria_labelledby: "workspace-plugins-tab", tabindex: "0",
            div { class: "plugin-content",
                if let (Some(plugin), Some(info)) = (selected, state.as_ref()) {
                    button {
                        class: "btn ghost plugin-back",
                        onclick: move |_| page.set(None),
                        Icon { symbol: Symbol::Back }
                        "Plugins"
                    }
                    {
                        let provider = plugin.provider;
                        rsx! {
                            Detail {
                                key: "{provider.key()}",
                                plugin: plugin.clone(),
                                locked,
                                enabled: info.enabled,
                                ready: matches!(info.status, McpStatus::Ready),
                                busy: busy(),
                                pending: signing().and_then(|(p, m)| (p == provider).then_some(m)),
                                error: message,
                                on_unlock,
                                on_toast,
                                on_run: move |action| run.call((provider, action)),
                            }
                        }
                    }
                } else {
                    header { class: "catalog-header",
                        h1 { tabindex: "-1", "Plugins" }
                        label { class: "plugin-search",
                            Icon { symbol: Symbol::Search }
                            input {
                                r#type: "search",
                                placeholder: "Search plugins",
                                aria_label: "Search plugins",
                                value: "{query}",
                                oninput: move |e| query.set(e.value()),
                            }
                        }
                        button {
                            class: "btn ghost",
                            title: "Refresh plugins",
                            aria_label: "Refresh plugins",
                            disabled: busy(),
                            onclick: move |_| {
                                error.set(None);
                                refresh.call(())
                            },
                            Icon { symbol: Symbol::Refresh }
                        }
                        button {
                            class: "btn catalog-add",
                            aria_pressed: adding(),
                            title: "Show available plugins",
                            onclick: move |_| {
                                installed.set(false);
                                adding.toggle();
                                query.set(String::new());
                                category.set(String::new());
                            },
                            if adding() {
                                "Done"
                            } else {
                                "Add ＋"
                            }
                        }
                    }
                    if let Some(msg) = message {
                        p { class: "plugin-error", role: "alert", "{msg}" }
                        button {
                            class: "btn ghost",
                            onclick: move |_| {
                                error.set(None);
                                refresh.call(())
                            },
                            "Retry"
                        }
                    }
                    if unsupported {
                        p { class: "plugin-empty", "MCP plugins are unavailable on this platform." }
                    } else if state.is_none() {
                        p { role: "status", class: "plugin-empty", "Loading plugins…" }
                    } else {
                        nav {
                            class: "plugin-tabs catalog-tabs",
                            aria_label: "Plugin catalog",
                            button {
                                aria_pressed: !installed(),
                                onclick: move |_| {
                                    installed.set(false);
                                    adding.set(false);
                                    category.set(String::new());
                                    query.set(String::new());
                                },
                                if adding() {
                                    "Available"
                                } else {
                                    "Plugins"
                                }
                            }
                            button {
                                aria_pressed: installed(),
                                onclick: move |_| {
                                    installed.set(true);
                                    adding.set(false);
                                    category.set(String::new());
                                    query.set(String::new());
                                },
                                "Manage"
                                small { "{count}" }
                            }
                            select {
                                aria_label: "Filter by category",
                                value: "{category}",
                                onchange: move |e| category.set(e.value()),
                                option { value: "", "All categories" }
                                for group in &groups {
                                    option { value: "{group}", "{group}" }
                                }
                            }
                        }
                        if matches.is_empty() {
                            div { class: "plugin-empty",
                                if installed() && count == 0 {
                                    h2 { "No installed plugins" }
                                    p { "Connect a service to keep it here, even after you sign out." }
                                } else {
                                    h2 { "No matching plugins" }
                                }
                                button {
                                    class: "btn plugin-action",
                                    onclick: move |_| {
                                        installed.set(false);
                                        adding.set(false);
                                        category.set(String::new());
                                        query.set(String::new());
                                    },
                                    "Browse plugins"
                                }
                            }
                        }
                        for group in groups {
                            if matches.iter().any(|p| p.provider.group() == group) {
                                section { class: "catalog-group", key: "{group}",
                                    h2 {
                                        button {
                                            title: "Filter by {group}",
                                            onclick: move |_| {
                                                category.set(if category() == group { String::new() } else { group.into() })
                                            },
                                            "{group}  ›"
                                        }
                                    }
                                    div { class: "catalog-grid",
                                        for plugin in matches.iter().filter(|p| p.provider.group() == group) {
                                            {
                                                let id = plugin.provider;
                                                let action = if id.coming_soon() {"Coming soon"} else if plugin.installed { "Manage" } else { "Add" };
                                                rsx! {
                                                    button {
                                                        key: "{id.key()}",
                                                        class: "catalog-item",
                                                        disabled:id.coming_soon(),
                                                        "data-plugin": id.key(),
                                                        title: "{action} {id.name()}",
                                                        onclick: move |_| page.set(Some(id)),
                                                        Mark { provider: id }
                                                        span { class: "catalog-copy",
                                                            strong { "{id.name()}" }
                                                            if id.coming_soon() {
                                                                span { if plugin.installed {"Unavailable · Installation kept"} else {"Sign-in unavailable"} }
                                                            } else if locked && plugin.installed {
                                                                span {"Vault locked · Unlock to check"}
                                                            } else if signing().is_some_and(|(p, _)| p == id) {
                                                                span { "Connecting…" }
                                                            } else if plugin.reauthenticate {
                                                                span {class:"catalog-alert","Sign in again"}
                                                            } else if plugin.issue.is_some() {
                                                                span {class:"catalog-alert","Needs attention"}
                                                            } else if plugin.saved && !plugin.connected {
                                                                span {"Restoring…"}
                                                            } else if plugin.connected && state.as_ref().is_some_and(|s|!s.enabled) {
                                                                span {"Connected · Agent access off"}
                                                            } else if plugin.connected {
                                                                span { class: "plugin-live", "Connected · {plugin.enabled} tools enabled" }
                                                            } else if plugin.installed {
                                                                span { "Disconnected · Reconnect" }
                                                            } else {
                                                                span { "{id.summary()}" }
                                                            }
                                                        }
                                                        span { class: "catalog-action", aria_label: "{action}",
                                                            if id.coming_soon() {
                                                                "–"
                                                            } else if plugin.installed {
                                                                "•••"
                                                            } else {
                                                                "＋"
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
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Confirm {
    Remove,
    Disconnect,
    Switch,
}

#[component]
fn Detail(
    plugin: PluginStatus,
    locked: bool,
    enabled: bool,
    ready: bool,
    busy: bool,
    pending: Option<SignIn>,
    error: Option<String>,
    on_unlock: EventHandler<()>,
    on_toast: EventHandler<String>,
    on_run: EventHandler<Action>,
) -> Element {
    let mut confirm = use_signal(|| None::<Confirm>);
    let id = plugin.provider;
    let name = id.name();
    rsx! {
        section { class: "plugin-provider", aria_label: name,
            div { class: "plugin-summary",
                Mark { provider: id }
                div { class: "provider-id",
                    h1 { tabindex: "-1",
                        "{name}"
                        if !locked && plugin.connected {
                            span { class: "plugin-live", "Connected" }
                        }
                    }
                    if !plugin.connected && !locked {
                        p { class: "plugin-description", "{id.summary()}" }
                    }
                    if let Some(login) = plugin.account.as_ref().filter(|_|!locked) {
                        span { class: "plugin-account",
                            if id == Provider::GitHub {
                                "@{login}"
                            } else {
                                "{login}"
                            }
                        }
                    }
                }
                if locked || id.coming_soon() {} else if pending.is_some() {
                    button {
                        class: "btn ghost plugin-cancel",
                        onclick: move |_| on_run.call(Action::Disconnect),
                        "Cancel sign-in"
                    }
                } else if plugin.connected || plugin.saved {
                    button {
                        class: "btn ghost plugin-switch-account",
                        disabled: busy,
                        onclick: move |_| confirm.set(Some(Confirm::Switch)),
                        "Switch account"
                    }
                    button {
                        class: "btn ghost plugin-remove",
                        disabled: busy,
                        onclick: move |_| confirm.set(Some(Confirm::Disconnect)),
                        "Disconnect"
                    }
                } else if plugin.installed {
                    button {
                        class: "btn ghost plugin-remove",
                        disabled: busy,
                        onclick: move |_| confirm.set(Some(Confirm::Remove)),
                        "Uninstall"
                    }
                }
            }
            if let Some(message) = error {
                p { class: "plugin-error", role: "alert", "{message}" }
            }
            if let Some(choice) = confirm().filter(|_| !locked && !id.coming_soon()) {
                div {
                    class: "plugin-next",
                    role: "group",
                    aria_label: "Confirm change",
                    div {
                        match choice {
                            Confirm::Disconnect => rsx! {
                                strong { "Disconnect {name}?" }
                                p { "This deletes the saved credentials and tool permissions. The plugin stays installed." }
                            },
                            Confirm::Remove => rsx! {
                                strong { "Remove {name} from Installed?" }
                                p { "Your account and data at {name} stay unchanged." }
                            },
                            Confirm::Switch => rsx! {
                                strong { "Sign out of this {name} account?" }
                                p { "You'll choose another sign-in. Tool permissions will reset for the new account." }
                            },
                        }
                    }
                    div { class: "plugin-confirm",
                        button {
                            class: "btn ghost",
                            onclick: move |_| confirm.set(None),
                            "Cancel"
                        }
                        button {
                            class: "btn plugin-action",
                            disabled: busy,
                            onclick: move |_| {
                                confirm.set(None);
                                on_run
                                    .call(
                                        if choice == Confirm::Remove {
                                            Action::Remove
                                        } else {
                                            Action::Disconnect
                                        },
                                    );
                            },
                            if choice == Confirm::Remove {
                                "Uninstall"
                            } else if choice == Confirm::Switch {
                                "Disconnect and switch"
                            } else {
                                "Disconnect"
                            }
                        }
                    }
                }
            }
            if id.coming_soon() {
                p { class:"plugin-empty", "Coming soon" }
            } else if locked {
                div {class:"plugin-next",
                    strong {"Vault locked"}
                    button {class:"btn plugin-action",onclick:move |_|on_unlock.call(()),"Unlock vault"}
                }
            } else if let Some(method) = pending {
                signin::Waiting { provider: id, method, on_toast }
            } else if plugin.saved && !plugin.connected && plugin.issue.is_none() {
                p { role:"status","Restoring connection…" }
            } else if !plugin.connected {
                if let Some(issue)=&plugin.issue {
                    div {class:"plugin-next",
                        p {role:"alert","{issue}"}
                        if !plugin.reauthenticate {
                            button {class:"btn ghost",disabled:busy,onclick:move |_|on_run.call(Action::Refresh(plugin.revision)),"Retry connection"}
                        }
                    }
                }
                signin::Choices { plugin: plugin.clone(), busy, on_run, on_toast }
            } else {
                if !enabled || !ready {
                    div { class: "plugin-next",
                        if !enabled {
                            div {
                                strong { "Agent access is off" }
                                p { "Enable MCP to let agents use the tools you choose." }
                            }
                            button {
                                class: "btn plugin-action",
                                disabled: busy,
                                onclick: move |_| on_run.call(Action::Enable),
                                "Enable MCP"
                            }
                        } else {
                            div {
                                strong { "Agent connection unavailable" }
                                p { "Check the server status in the Agent Access & Environments tab." }
                            }
                        }
                    }
                }
                tools::ToolList {
                    provider: id,
                    revision: plugin.revision,
                    busy,
                    on_run,
                    on_toast,
                }
            }
            if !id.coming_soon() {
                footer { class: "plugin-session",
                    if !locked && !plugin.connected {
                        p {
                            Icon { symbol: Symbol::Tune }
                            span {
                                if !plugin.saved { "Tools are off by default. " }
                                "All local agents can use enabled tools without asking again."
                            }
                        }
                    }
                    p {
                        Icon { symbol: Symbol::Locked }
                        if locked {
                            "Plugin access is paused until you unlock your vault."
                        } else if plugin.connected || plugin.saved {
                            "Lock your vault to pause access. Disconnect to remove saved credentials and permissions."
                        } else {
                            "HITR encrypts credentials and permissions in your vault. Lock it to pause access."
                        }
                    }
                }
            }
        }
    }
}
