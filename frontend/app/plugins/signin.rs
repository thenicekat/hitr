use super::*;

#[component]
pub(super) fn Choices(
    plugin: PluginStatus,
    busy: bool,
    on_run: EventHandler<Action>,
    on_toast: EventHandler<String>,
) -> Element {
    let id = plugin.provider;
    let mut method = use_signal(|| None::<SignIn>);
    rsx! {
        if id != Provider::GitHub {
            Setup {
                id,
                busy,
                configured: plugin.configured,
                write_scope: plugin.write_scope,
                on_run,
            }
        } else {
            section { class: "signin-options", aria_label: "Sign in to GitHub",
                if let Some(choice) = method() {
                    div { class: "signin-method",
                        div { class: "signin-method-heading",
                            if choice == SignIn::Cli {
                                h2 { Icon { symbol: Symbol::Terminal } "GitHub CLI" }
                            } else {
                                label { r#for: "github-token", Icon { symbol: Symbol::Key } "Personal access token" }
                            }
                            button {
                                class: "btn small",
                                disabled: busy,
                                onclick: move |_| method.set(None),
                                "Change method"
                            }
                        }
                        if choice == SignIn::Cli {
                            Accounts { on_run, busy, on_toast }
                        } else {
                            PersonalToken { on_run, busy }
                        }
                    }
                } else {
                    h2 { "Sign in to GitHub" }
                    if plugin.browser {
                        button {
                            class: "signin-choice",
                            disabled: busy,
                            onclick: move |_| on_run.call(Action::Connect(SignIn::Browser, None, None)),
                            Icon { symbol: Symbol::Globe }
                            span {
                                strong { "Continue in browser" }
                                small { "Enter a one-time code on GitHub to authorize HITR." }
                            }
                            Icon { symbol: Symbol::Back }
                        }
                    }
                    if plugin.cli {
                        button {
                            class: "signin-choice",
                            disabled: busy,
                            onclick: move |_| method.set(Some(SignIn::Cli)),
                            Icon { symbol: Symbol::Terminal }
                            span {
                                strong { "Use GitHub CLI" }
                                small { "Choose an account already signed in on this Mac." }
                            }
                            Icon { symbol: Symbol::Back }
                        }
                    }
                    button {
                        class: "signin-choice",
                        disabled: busy,
                        onclick: move |_| method.set(Some(SignIn::Token)),
                        Icon { symbol: Symbol::Key }
                        span {
                            strong { "Use a personal access token" }
                            small { "Choose specific repositories and permissions on GitHub." }
                        }
                        Icon { symbol: Symbol::Back }
                    }
                }
            }
        }
    }
}

#[component]
fn Setup(
    id: Provider,
    busy: bool,
    configured: bool,
    write_scope: bool,
    on_run: EventHandler<Action>,
) -> Element {
    use Provider::*;
    let mut instance = use_signal(String::new);
    let mut token = use_signal(String::new);
    let mut tenant = use_signal(String::new);
    let mut client_id = use_signal(String::new);
    let mut private_channels = use_signal(|| false);
    let mut search = use_signal(|| false);
    let mut editors = use_signal(|| false);
    let mut write = use_signal(|| false);
    let mut advanced = use_signal(|| false);
    let outlook = matches!(id, OutlookEmail | OutlookCalendar);
    let google = matches!(id, Gmail | GoogleDrive | GoogleCalendar);
    let hosted = !google && !outlook && id != Slack;
    let register = hosted && !configured && client_id.read().trim().is_empty();
    let credential = if id == Grafana {
        "Service account token"
    } else {
        "Slack user or bot token"
    };
    let ready = !busy
        && !token.read().trim().is_empty()
        && (id != Grafana || !instance.read().trim().is_empty());
    let guide = match id {
        Grafana => {
            "Sign in to Grafana Cloud and choose your stack. Your organization must enable Assistant and grant Cloud MCP access. Request read and query access to start."
        }
        Slack => {
            "Read public channels, history and profiles. Use a Slack app with PKCE enabled. Your workspace may require approval."
        }
        OutlookEmail => {
            "Read Outlook mail with a Microsoft account. Optional changes let you save drafts and mark messages as read."
        }
        OutlookCalendar => {
            "Read calendars and events. Optional changes let you create personal events."
        }
        Gmail | GoogleCalendar | GoogleDrive => {
            "Use your Google account. HITR uses Google’s limited tool set for clients without approval forms. Some shared data and sensitive actions may be unavailable."
        }
        Todoist => {
            "Todoist requests combined read and write permission. You decide which tools to enable after connecting."
        }
        _ if write_scope => {
            "Start with read access. Optional permissions may allow changes to your account."
        }
        _ => {
            "Review the permissions in your browser. The provider may grant read and write access together."
        }
    };
    rsx! {
        section { class: "signin-options", aria_label: "Connect {id.name()}",
            h2 { "Connect {id.name()}" }
            p { "{guide}" }
            div { class: "plugin-token setup",
                if !configured && !hosted {
                    if google {
                        p {
                            "Your administrator must configure a Google desktop client for AI agents and its secret in HITR."
                        }
                    }
                    if outlook {
                        p {
                            "Use a Microsoft Entra public desktop application. Your organization may require administrator consent."
                        }
                    }
                }
                if hosted || configured {
                    button {
                        class: "btn ghost",
                        aria_expanded: advanced(),
                        onclick: move |_| advanced.toggle(),
                        "OAuth settings"
                    }
                }
                if advanced() || (!hosted && !configured) {
                    label { r#for: "public-client",
                        if hosted || configured {
                            "Custom client ID (optional)"
                        } else {
                            "App client ID"
                        }
                    }
                    input {
                        id: "public-client",
                        placeholder: "Public client ID from your administrator",
                        value: "{client_id}",
                        disabled: busy,
                        autocomplete: "off",
                        oninput: move |e| client_id.set(e.value()),
                    }
                    p {
                        "Redirect URI "
                        code { "http://localhost:47831/oauth/callback" }
                    }
                    if outlook {
                        label { r#for: "tenant", "Directory ID (optional)" }
                        input {
                            id: "tenant",
                            placeholder: "Work, school or personal account",
                            value: "{tenant}",
                            disabled: busy,
                            oninput: move |e| tenant.set(e.value()),
                        }
                    }
                }
                if id == Slack {
                    label {
                        input {
                            r#type: "checkbox",
                            checked: private_channels(),
                            disabled: busy,
                            onchange: move |e| private_channels.set(e.checked()),
                        }
                        " Include private channels"
                    }
                    label {
                        input {
                            r#type: "checkbox",
                            checked: search(),
                            disabled: busy,
                            onchange: move |e| search.set(e.checked()),
                        }
                        " Search messages"
                    }
                }
                if id == GoogleDrive {
                    label {
                        input {
                            r#type: "checkbox",
                            checked: editors(),
                            disabled: busy,
                            onchange: move |e| editors.set(e.checked()),
                        }
                        " Include Docs, Sheets and Slides"
                    }
                    if editors() {
                        p {
                            "Enable all three editor MCP services in your Google project first. Permission to make changes will include editing documents, spreadsheets and presentations."
                        }
                    }
                }
                if write_scope {
                    label {
                        input {
                            r#type: "checkbox",
                            checked: write(),
                            disabled: busy,
                            onchange: move |e| write.set(e.checked()),
                        }
                        if id == Slack {
                            " Post messages and react"
                        } else {
                            " Request permission to make changes"
                        }
                    }
                }
                if register {
                    p {
                        "Continuing may register HITR as a public OAuth client with {id.name()}. You’ll review access in your browser."
                    }
                }
                button {
                    class: "btn plugin-action",
                    disabled: busy || (!hosted && !configured && client_id.read().trim().is_empty()),
                    onclick: move |_| {
                        on_run
                            .call(
                                Action::Browser(BrowserOptions {
                                    client_id: client_id().trim().into(),
                                    tenant: tenant().trim().into(),
                                    register,
                                    editors: editors(),
                                    write: write(),
                                    private_channels: private_channels(),
                                    search: search(),
                                }),
                            )
                    },
                    "Continue in browser"
                }
            }
            if matches!(id, Grafana | Slack) {
                details { class: "token-alternative",
                    summary {
                        if id == Grafana {
                            "Self-hosted Grafana or service account"
                        } else {
                            "Use an existing token"
                        }
                    }
                    p { "Use a trusted server and a token with the fewest permissions you need." }
                    form {
                        class: "plugin-token setup",
                        onsubmit: move |evt| {
                            evt.prevent_default();
                            if ready {
                                let value = std::mem::take(&mut *token.write());
                                on_run
                                    .call(
                                        Action::Connect(
                                            SignIn::Token,
                                            if id == Provider::Grafana { Some(instance()) } else { None },
                                            Some(value),
                                        ),
                                    );
                            }
                        },
                        if id == Provider::Grafana {
                            label { r#for: "instance-url", "Grafana base URL" }
                            input {
                                id: "instance-url",
                                r#type: "url",
                                placeholder: "https://grafana.example.com",
                                autocomplete: "off",
                                spellcheck: "false",
                                disabled: busy,
                                value: "{instance}",
                                oninput: move |evt| instance.set(evt.value()),
                            }
                        }
                        label { r#for: "provider-token", "{credential}" }
                        input {
                            id: "provider-token",
                            r#type: "password",
                            autocomplete: "off",
                            spellcheck: "false",
                            disabled: busy,
                            placeholder: "Paste token",
                            value: "{token}",
                            oninput: move |evt| token.set(evt.value()),
                        }
                        button {
                            class: "btn plugin-action",
                            r#type: "submit",
                            disabled: !ready,
                            "Connect {id.name()}"
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn Accounts(on_run: EventHandler<Action>, busy: bool, on_toast: EventHandler<String>) -> Element {
    let mut accounts = use_resource(api::github_accounts);
    let pending = *accounts.state().read() == UseResourceState::Pending;
    let result = accounts.read();
    let command = if matches!(result.as_ref(), Some(Err(_))) {
        "gh auth status --hostname github.com"
    } else {
        "gh auth login --hostname github.com"
    };
    let names = result
        .as_ref()
        .and_then(|r| r.as_deref().ok())
        .unwrap_or_default();
    rsx! {
        if pending {
            div { class: "plugin-wait", role: "status",
                span { class: "plugin-spinner", aria_hidden: "true" }
                "Checking GitHub CLI…"
            }
        } else if !names.is_empty() {
            p { "Choose an account to connect. Your active account in Terminal won’t change." }
            for account in names {
                button {
                    class: "signin-choice account-choice",
                    disabled: busy,
                    onclick: {
                        let login = account.clone();
                        move |_| on_run.call(Action::Connect(SignIn::Cli, Some(login.clone()), None))
                    },
                    Icon { symbol: Symbol::Terminal }
                    span {
                        strong { "Continue as @{account}" }
                    }
                    Icon { symbol: Symbol::Back }
                }
            }
        } else {
            if let Some(Err(message)) = result.as_ref() {
                p { class: "plugin-error", role: "alert", "{message}" }
            } else {
                p { role: "status", "No accounts found. Run this command in Terminal to sign in, then check again." }
            }
            div { class: "signin-cli-actions",
                button {
                    class: "signin-command",
                    title: "Copy command",
                    aria_label: "Copy command",
                    onclick: move |_| copy_to_clipboard(command, "Command copied", on_toast),
                    code { "{command}" }
                    Icon { symbol: Symbol::Copy }
                }
                button { class: "btn plugin-action", disabled: busy,
                    onclick: move |_| accounts.restart(),
                    Icon { symbol: Symbol::Refresh }
                    "Check again"
                }
            }
        }
    }
}

#[component]
fn PersonalToken(on_run: EventHandler<Action>, busy: bool) -> Element {
    let mut value = use_signal(String::new);
    let submit = use_callback(move |()| {
        if busy || value.peek().trim().is_empty() {
            return;
        }
        let token = std::mem::take(&mut *value.write());
        on_run.call(Action::Connect(SignIn::Token, None, Some(token)));
    });
    rsx! {
        p {
            "Use a fine-grained token with only the permissions you need."
        }
        div { class: "plugin-token",
            input {
                id: "github-token",
                r#type: "password",
                autocomplete: "off",
                spellcheck: "false",
                disabled: busy,
                placeholder: "Paste token",
                value: "{value}",
                oninput: move |event| value.set(event.value()),
                onmounted: move |el| async move {
                    let _ = el.data().set_focus(true).await;
                },
                onkeydown: move |e| {
                    if e.key() == Key::Enter {
                        e.prevent_default();
                        submit.call(())
                    }
                },
            }
            button {
                class: "btn plugin-action",
                disabled: busy || value.read().trim().is_empty(),
                onclick: move |_| submit.call(()),
                "Connect GitHub"
            }
        }
        button {
            class: "plugin-prompt",
            onclick: move |_| {
                spawn(async move {
                    let _ = api::open_note_link(
                            "https://github.com/settings/personal-access-tokens/new",
                        )
                        .await;
                });
            },
            "Create a fine-grained token on GitHub ↗"
        }
    }
}

#[component]
pub(super) fn Waiting(
    provider: Provider,
    method: SignIn,
    on_toast: EventHandler<String>,
) -> Element {
    let mut code = use_signal(|| None::<String>);
    use_future(move || async move {
        if provider == Provider::GitHub && method == SignIn::Browser {
            loop {
                if let Ok(Some(value)) = api::github_device_code().await {
                    code.set(Some(value));
                    break;
                }
                gloo_timers::future::TimeoutFuture::new(400).await;
            }
        }
    });
    rsx! {
        div { class: "plugin-wait", role: "status",
            span { class: "plugin-spinner", aria_hidden: "true" }
            div {
                if method == SignIn::Browser {
                    strong { "Continue in your browser" }
                    if let Some(value) = code() {
                        p { "Enter this code at github.com/login/device." }
                        button {
                            class: "plugin-prompt",
                            title: "Copy code",
                            onclick: move |_| copy_to_clipboard(&value, "Code copied", on_toast),
                            code { "{value}" }
                            Icon { symbol: Symbol::Copy }
                        }
                    } else {
                        p {
                            "Approve access in {provider.name()}. HITR will check your available tools."
                        }
                    }
                } else {
                    strong { "Connecting to {provider.name()}…" }
                    p { "Verifying your account and loading the tool catalog." }
                }
            }
        }
    }
}
