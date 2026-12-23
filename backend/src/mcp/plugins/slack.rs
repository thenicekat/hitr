use super::{
    api::{Api, Spec, DENIED, INPUT, RATE},
    oauth::{Tokens, AUTH},
    pkce::Flow,
    *,
};
use secrecy::{ExposeSecret, SecretString};

pub(super) const TOOLS: &[Spec] = &[
    Spec {
        name: "list_channels",
        description: "List public and private channels available to this app. Pass next_cursor as cursor.",
        permission: "channels:read,groups:read",
        required: &[],
        optional: &["cursor"],
        kind: ToolKind::Read,
    },
    Spec {
        name: "channel_history",
        description: "Read up to 15 recent channel messages by channel ID. Pass next_cursor as cursor.",
        permission: "channels:history,groups:history",
        required: &["channel"],
        optional: &["cursor", "oldest", "latest"],
        kind: ToolKind::Read,
    },
    Spec {
        name: "thread_replies",
        description: "Read up to 15 replies by channel ID and parent timestamp. Channel threads need a user token.",
        permission: "channels:history,groups:history",
        required: &["channel", "ts"],
        optional: &["cursor"],
        kind: ToolKind::Read,
    },
    Spec {
        name: "search_messages",
        description: "Search Slack messages with Slack search syntax and an optional page number.",
        permission: "search:read",
        required: &["query"],
        optional: &["page"],
        kind: ToolKind::Read,
    },
    Spec {
        name: "get_user",
        description: "Look up a Slack member by user ID.",
        permission: "users:read",
        required: &["user"],
        optional: &[],
        kind: ToolKind::Read,
    },
    Spec {
        name: "get_permalink",
        description: "Get the Slack permalink for a channel message timestamp.",
        permission: "channels:history,groups:history",
        required: &["channel", "message_ts"],
        optional: &[],
        kind: ToolKind::Read,
    },
    Spec {
        name: "post_message",
        description: "Send a message to a Slack channel ID or reply to thread_ts.",
        permission: "chat:write",
        required: &["channel", "text"],
        optional: &["thread_ts"],
        kind: ToolKind::Full,
    },
    Spec {
        name: "add_reaction",
        description: "Add an emoji reaction using its name without colons.",
        permission: "reactions:write",
        required: &["channel", "timestamp", "name"],
        optional: &[],
        kind: ToolKind::Full,
    },
];

pub(super) fn flow(id: String, write: bool) -> Result<Flow, &'static str> {
    if id.len() > 100
        || !id.split_once('.').is_some_and(|(a, b)| {
            [a, b]
                .iter()
                .all(|x| !x.is_empty() && x.bytes().all(|v| v.is_ascii_digit()))
        })
    {
        return Err("Enter a Slack app client ID from Basic Information.");
    }
    let mut scopes = "channels:read,channels:history,users:read".to_owned();
    if write {
        scopes.push_str(",chat:write,reactions:write");
    }
    Ok(Flow {
        authorize: "https://slack.com/oauth/v2/authorize".into(),
        endpoint: "https://slack.com/api/oauth.v2.access".into(),
        client_id: id,
        scopes,
        slack: true,
        options: Default::default(),
        issuer: None,
    })
}

pub(super) async fn connect(
    app: &tauri::AppHandle,
    method: SignIn,
    options: Option<BrowserOptions>,
    token: Option<SecretString>,
) -> Result<Arc<Api>, &'static str> {
    let http = Client::http()?;
    let credentials = match method {
        SignIn::Token => {
            let token = token.ok_or(AUTH)?;
            let raw = token.expose_secret().trim();
            if !["xoxb-", "xoxp-", "xoxe.xoxp-", "xoxe.xoxb-"]
                .iter()
                .any(|p| raw.starts_with(p))
            {
                return Err("Use an approved Slack bot or user OAuth token.");
            }
            Tokens::new(raw, None)?.into()
        }
        SignIn::Browser => {
            let options = options.ok_or(INPUT)?;
            let mut f = flow(options.client_id, options.write)?;
            if options.private_channels {
                f.scopes.push_str(",groups:read,groups:history");
            }
            if options.search {
                f.scopes.push_str(",search:read");
            }
            f.login(app, &http).await?
        }
        _ => return Err(INPUT),
    };
    Ok(Arc::new(Api {
        provider: Provider::Slack,
        http,
        credentials: tokio::sync::Mutex::new(credentials),
        base: "https://slack.com/api".into(),
    }))
}

fn checked(v: Value) -> Result<Value, &'static str> {
    if v["ok"] == true {
        return Ok(v);
    }
    Err(match v["error"].as_str() {
        Some(
            "invalid_auth" | "token_expired" | "token_revoked" | "account_inactive" | "not_authed",
        ) => AUTH,
        Some("missing_scope" | "not_allowed_token_type" | "restricted_action") => DENIED,
        Some("channel_not_found" | "not_in_channel") => {
            "Check the channel ID and the app’s channel membership."
        }
        Some("ratelimited" | "rate_limited") => RATE,
        Some("invalid_arguments" | "invalid_cursor") => INPUT,
        _ => "Slack couldn’t complete the request. Check the destination before retrying.",
    })
}

pub(super) async fn discover(api: &Arc<Api>) -> Result<Session, &'static str> {
    let (v, header) = api
        .send_scoped(api.http.post(format!("{}/auth.test", api.base)))
        .await?;
    let v = checked(v)?;
    let id = |key: &str| {
        v[key]
            .as_str()
            .filter(|s| {
                !s.is_empty() && s.len() < 64 && s.bytes().all(|c| c.is_ascii_alphanumeric())
            })
            .ok_or(INVALID)
    };
    let account = format!("{} · {}", id("team_id")?, id("user_id")?);
    let bot = v["bot_id"].is_string();
    let mut scopes = api.credentials.lock().await.scopes.clone();
    if !header.is_empty() {
        scopes = header.split(',').map(|s| s.trim().to_owned()).collect();
    }
    api.credentials.lock().await.scopes = scopes.clone();
    let mut session = api.session(
        account,
        TOOLS.iter().filter(|s| {
            !(bot && matches!(s.name, "thread_replies" | "search_messages"))
                && s.permission
                    .split(',')
                    .any(|k| scopes.iter().any(|p| p == k))
        }),
    )?;
    if !bot {
        session.slack_user = Some(id("user_id")?.to_owned());
    }
    Ok(session)
}

pub(super) async fn call(api: &Api, name: &str, args: &Value) -> Result<Value, &'static str> {
    let mut params = args.clone();
    let method = match name {
        "list_channels" => {
            params["limit"] = json!(30);
            params["exclude_archived"] = json!(true);
            let scopes = api.credentials.lock().await.scopes.join(",");
            let mut types = vec![];
            if scopes.split(',').any(|x| x.trim() == "channels:read") {
                types.push("public_channel")
            }
            if scopes.split(',').any(|x| x.trim() == "groups:read") {
                types.push("private_channel")
            }
            if types.is_empty() {
                return Err(DENIED);
            }
            params["types"] = json!(types.join(","));
            "conversations.list"
        }
        "channel_history" => {
            params["limit"] = json!(15);
            "conversations.history"
        }
        "thread_replies" => {
            params["limit"] = json!(15);
            "conversations.replies"
        }
        "search_messages" => {
            params["count"] = json!(10);
            "search.messages"
        }
        "get_user" => "users.info",
        "get_permalink" => "chat.getPermalink",
        "post_message" => {
            params["unfurl_links"] = json!(false);
            params["unfurl_media"] = json!(false);
            "chat.postMessage"
        }
        "add_reaction" => "reactions.add",
        _ => return Err(INPUT),
    };
    let url = format!("{}/{method}", api.base);
    let request = if matches!(name, "post_message" | "add_reaction") {
        api.http.post(url).json(&params)
    } else {
        api.http.get(url).query(&params)
    };
    checked(api.send(request).await?)
}
