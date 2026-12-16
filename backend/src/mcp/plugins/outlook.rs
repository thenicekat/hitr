//! Delegated Graph access for the signed-in user's mailbox and calendar.
use super::{
    api::{field, Api, Spec, INPUT},
    pkce::Flow,
    *,
};
pub(super) const EMAIL: &[Spec] = &[
    Spec {
        name: "list_messages",
        description:
            "List recent mail. Optionally search by keyword or continue with a numeric offset.",
        permission: "Mail.Read",
        required: &[],
        optional: &["search", "offset"],
        kind: ToolKind::Read,
    },
    Spec {
        name: "get_message",
        description: "Read a message by ID in plain text.",
        permission: "Mail.Read",
        required: &["id"],
        optional: &[],
        kind: ToolKind::Read,
    },
    Spec {
        name: "list_folders",
        description: "List top-level mail folders.",
        permission: "Mail.Read",
        required: &[],
        optional: &[],
        kind: ToolKind::Read,
    },
    Spec {
        name: "create_draft",
        description: "Save an email draft for one recipient without sending it.",
        permission: "Mail.ReadWrite",
        required: &["to", "subject", "text"],
        optional: &[],
        kind: ToolKind::Full,
    },
    Spec {
        name: "mark_read",
        description: "Mark a message as read.",
        permission: "Mail.ReadWrite",
        required: &["id"],
        optional: &[],
        kind: ToolKind::Full,
    },
];
pub(super) const CALENDAR: &[Spec] = &[
    Spec {
        name: "list_calendars",
        description: "Find calendars and their IDs.",
        permission: "Calendars.Read",
        required: &[],
        optional: &[],
        kind: ToolKind::Read,
    },
    Spec {
        name: "list_events",
        description: "List events between ISO 8601 start and end dates with time zones.",
        permission: "Calendars.Read",
        required: &["start", "end"],
        optional: &["offset"],
        kind: ToolKind::Read,
    },
    Spec {
        name: "get_event",
        description: "Read event details by event ID.",
        permission: "Calendars.Read",
        required: &["id"],
        optional: &[],
        kind: ToolKind::Read,
    },
    Spec {
        name: "create_event",
        description:
            "Add a personal event. Supply UTC start and end as YYYY-MM-DDTHH:MM:SS. No guests.",
        permission: "Calendars.ReadWrite",
        required: &["subject", "start", "end"],
        optional: &["text"],
        kind: ToolKind::Full,
    },
];
pub(super) fn tools(provider: Provider) -> &'static [Spec] {
    match provider {
        Provider::OutlookEmail => EMAIL,
        Provider::OutlookCalendar => CALENDAR,
        _ => &[],
    }
}
fn guid(s: &str) -> bool {
    s.len() == 36
        && s.bytes().enumerate().all(|(i, c)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                c == b'-'
            } else {
                c.is_ascii_hexdigit()
            }
        })
}

pub(super) fn flow(provider: Provider, options: BrowserOptions) -> Result<Flow, &'static str> {
    let tenant = if options.tenant.is_empty() {
        "common"
    } else {
        &options.tenant
    };
    if !guid(&options.client_id) || (tenant != "common" && !guid(tenant)) {
        return Err("Enter the Entra application ID and optional tenant ID as UUIDs.");
    }
    let issuer = format!("https://login.microsoftonline.com/{tenant}/oauth2/v2.0");
    let resource = match provider {
        Provider::OutlookEmail => "Mail",
        Provider::OutlookCalendar => "Calendars",
        _ => return Err(INPUT),
    };
    let mode = if options.write { "ReadWrite" } else { "Read" };
    let scopes = format!("offline_access User.Read {resource}.{mode}");
    Ok(Flow {
        issuer: None,
        options: Default::default(),
        authorize: format!("{issuer}/authorize"),
        endpoint: format!("{issuer}/token"),
        client_id: options.client_id,
        scopes,
        slack: false,
    })
}

pub(super) async fn connect(
    provider: Provider,
    app: &tauri::AppHandle,
    method: SignIn,
    options: Option<BrowserOptions>,
) -> Result<Arc<Api>, &'static str> {
    if method != SignIn::Browser {
        return Err("Sign in with a Microsoft account.");
    }
    let http = Client::http()?;
    let credentials = flow(provider, options.ok_or(INPUT)?)?
        .login(app, &http)
        .await?;
    Ok(Arc::new(Api {
        provider,
        base: "https://graph.microsoft.com/v1.0".into(),
        http,
        credentials: tokio::sync::Mutex::new(credentials),
    }))
}

pub(super) async fn discover(api: &Arc<Api>) -> Result<Session, &'static str> {
    let profile = api
        .send(
            api.http
                .get(format!("{}/me?$select=id,userPrincipalName", api.base)),
        )
        .await?;
    let user = field(&profile, "userPrincipalName")?;
    let id = field(&profile, "id")?;
    if id.is_empty()
        || id.len() > 128
        || !id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
        || user.is_empty()
        || user.len() > 256
        || user.chars().any(char::is_control)
    {
        return Err(INVALID);
    }
    let scopes = api.credentials.lock().await.scopes.clone();
    api.session(
        format!("{user} · {id}"),
        tools(api.provider).iter().filter(|s| {
            scopes.iter().any(|p| {
                let permission = p.trim_start_matches("https://graph.microsoft.com/");
                permission.eq_ignore_ascii_case(s.permission)
                    || (s.kind == ToolKind::Read
                        && permission.eq_ignore_ascii_case(&format!("{}Write", s.permission)))
            })
        }),
    )
}

pub(super) async fn call(api: &Api, name: &str, args: &Value) -> Result<Value, &'static str> {
    let me = format!("{}/me", api.base);
    let item = |collection: &str| -> Result<String, &'static str> {
        let id = field(args, "id")?;
        if id.len() > 1024
            || !id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_=-+".contains(&b))
        {
            return Err(INPUT);
        }
        Ok(format!("{me}/{collection}/{id}"))
    };
    let offset = args
        .get("offset")
        .map(|v| {
            v.as_str()
                .and_then(|v| v.parse::<u32>().ok())
                .filter(|n| *n <= 10000)
                .ok_or(INPUT)
        })
        .transpose()?;
    let http = &api.http;
    let request=match name{
        "list_folders"=>http.get(format!("{me}/mailFolders")),
        "list_calendars"=>http.get(format!("{me}/calendars")),
        "list_messages"=>{
            let req=http.get(format!("{me}/messages")).query(&[("$top","15"),("$select","id,subject,from,receivedDateTime,isRead,bodyPreview")]);
            if let Some(query)=args["search"].as_str(){
                if query.contains('"')||offset.is_some(){return Err(INPUT);}
                req.query(&[("$search",format!("\"{query}\""))])
            }else{req.query(&[("$skip",offset.unwrap_or(0))])}
        }
        "list_events"=>http.get(format!("{me}/calendarView")).query(&[("startDateTime",field(args,"start")?),("endDateTime",field(args,"end")?),("$top","15"),("$select","id,subject,start,end,location,organizer")]).query(&[("$skip",offset.unwrap_or(0))]),
        "get_event"=>http.get(item("events")?),
        "get_message"=>http.get(item("messages")?).header("Prefer","outlook.body-content-type=\"text\""),
        "mark_read"=>http.patch(item("messages")?).json(&json!({"isRead":true})),
        "create_draft"=>http.post(format!("{me}/messages")).json(&json!({
            "subject":args["subject"],"body":{"contentType":"Text","content":args["text"]},
            "toRecipients":[{"emailAddress":{"address":args["to"]}}]
        })),
        "create_event"=>http.post(format!("{me}/events")).json(&json!({
            "subject":args["subject"],"body":{"contentType":"Text","content":args["text"].as_str().unwrap_or_default()},
            "start":{"dateTime":args["start"],"timeZone":"UTC"},"end":{"dateTime":args["end"],"timeZone":"UTC"}
        })),
        _=>return Err(INPUT)
    };
    let mut result = api.send(request).await?;
    if let Some(object) = result.as_object_mut() {
        if object.remove("@odata.nextLink").is_some()
            && matches!(name, "list_messages" | "list_events")
            && args.get("search").is_none()
        {
            let count = object
                .get("value")
                .and_then(Value::as_array)
                .ok_or(INVALID)?
                .len();
            object.insert(
                "next_offset".into(),
                json!((offset.unwrap_or(0) as usize + count).to_string()),
            );
        }
    }
    Ok(result)
}
