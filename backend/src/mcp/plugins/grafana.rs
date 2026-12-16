use super::{
    api::{field, Api, Spec, INPUT},
    oauth::Tokens,
    *,
};
use secrecy::{ExposeSecret, SecretString};

pub(super) const TOOLS: &[Spec] = &[
    Spec {
        name: "search_dashboards",
        description: "Find dashboards by title. Optional page starts at 1, with up to 30 results.",
        permission: "dashboards:read",
        required: &[],
        optional: &["query", "page"],
        kind: ToolKind::Read,
    },
    Spec {
        name: "get_dashboard",
        description: "Read a dashboard by UID including its panels and queries.",
        permission: "dashboards:read",
        required: &["uid"],
        optional: &[],
        kind: ToolKind::Read,
    },
    Spec {
        name: "list_datasources",
        description: "List data source names, types and UIDs for queries.",
        permission: "datasources:read",
        required: &[],
        optional: &[],
        kind: ToolKind::Read,
    },
    Spec {
        name: "query_prometheus",
        description: "Run PromQL over a range of up to 24 hours. Use Unix milliseconds for from and to.",
        permission: "datasources:query",
        required: &["uid", "expr", "from", "to"],
        optional: &[],
        kind: ToolKind::Read,
    },
    Spec {
        name: "query_loki",
        description: "Run LogQL over a range of up to 24 hours. Use Unix milliseconds for from and to. Up to 100 lines.",
        permission: "datasources:query",
        required: &["uid", "expr", "from", "to"],
        optional: &[],
        kind: ToolKind::Read,
    },
    Spec {
        name: "list_annotations",
        description: "List up to 50 annotations, optionally filtered by dashboard UID and tag.",
        permission: "annotations:read",
        required: &[],
        optional: &["uid", "tag"],
        kind: ToolKind::Read,
    },
    Spec {
        name: "add_annotation",
        description: "Add an organization annotation at the current time with an optional tag.",
        permission: "annotations:create",
        required: &["text"],
        optional: &["tag"],
        kind: ToolKind::Full,
    },
];

const URL_ERROR: &str =
    "Enter your trusted Grafana HTTPS base URL without credentials, query or fragment.";
fn base_url(raw: &str) -> Result<String, &'static str> {
    let raw = raw.trim();
    let url = url::Url::parse(raw).map_err(|_| URL_ERROR)?;
    if !raw.starts_with("https://")
        || raw.len() > 512
        || raw.contains(['@', '\\', '%'])
        || raw.chars().any(char::is_whitespace)
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || raw.split('/').any(|s| matches!(s, "." | ".."))
    {
        return Err(URL_ERROR);
    }
    Ok(url.as_str().trim_end_matches('/').to_string())
}

pub(super) fn connect(
    method: SignIn,
    instance: Option<String>,
    token: Option<SecretString>,
) -> Result<Arc<Api>, &'static str> {
    if method != SignIn::Token {
        return Err("Use a Grafana service account token.");
    }
    let base = base_url(instance.as_deref().ok_or(URL_ERROR)?)?;
    let tokens = Tokens::new(token.ok_or(oauth::AUTH)?.expose_secret().trim(), None)?;
    Ok(Arc::new(Api {
        provider: Provider::Grafana,
        base,
        http: Client::http()?,
        credentials: tokio::sync::Mutex::new(tokens.into()),
    }))
}

pub(super) async fn discover(api: &Arc<Api>) -> Result<Session, &'static str> {
    let grants = api
        .send(
            api.http
                .get(format!("{}/api/access-control/user/permissions", api.base)),
        )
        .await?;
    let allowed = |key: &str| grants[key].as_array().is_some_and(|a| !a.is_empty());
    api.session(
        api.base.clone(),
        TOOLS.iter().filter(|s| {
            allowed(s.permission)
                && (s.permission != "datasources:query" || allowed("datasources:read"))
        }),
    )
}

fn uid(args: &Value) -> Result<&str, &'static str> {
    field(args, "uid").and_then(|s| {
        if s.len() <= 128
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
        {
            Ok(s)
        } else {
            Err(INPUT)
        }
    })
}

pub(super) async fn call(api: &Api, name: &str, args: &Value) -> Result<Value, &'static str> {
    let root = format!("{}/api", api.base);
    let get = |path: &str| api.http.get(format!("{root}/{path}"));
    let request = match name {
        "search_dashboards" => {
            let page = args["page"]
                .as_str()
                .unwrap_or("1")
                .parse::<u32>()
                .ok()
                .filter(|p| (1..=10000).contains(p))
                .ok_or(INPUT)?;
            get("search").query(&json!({
                "query":args["query"].as_str().unwrap_or_default(),
                "type":"dash-db","limit":30,"page":page
            }))
        }
        "get_dashboard" => get(&format!("dashboards/uid/{}", uid(args)?)),
        "list_datasources" => {
            let sources = api.send(get("datasources")).await?;
            return Ok(Value::Array(sources.as_array().ok_or(INVALID)?.iter().map(|s|
                json!({"name":s["name"],"uid":s["uid"],"type":s["type"],"isDefault":s["isDefault"]})).collect()));
        }
        "query_prometheus" | "query_loki" => {
            let id = uid(args)?;
            let millis = |key| field(args, key)?.parse::<u64>().map_err(|_| INPUT);
            let (from, to) = (millis("from")?, millis("to")?);
            if to <= from || to - from > 86_400_000 || to > i64::MAX as u64 {
                return Err(INPUT);
            }
            let kind = if name == "query_loki" {
                "loki"
            } else {
                "prometheus"
            };
            let ds = api.send(get(&format!("datasources/uid/{id}"))).await?;
            if ds["type"] != kind || ds["uid"] != id {
                return Err("Select a matching Grafana data source UID.");
            }
            api.http.post(format!("{root}/ds/query")).json(&json!({"from":from.to_string(),"to":to.to_string(),
              "queries":[{"refId":"A","datasource":{"uid":id,"type":kind},"expr":args["expr"],"range":true,
              "queryType":"range","maxDataPoints":300,"intervalMs":((to-from)/300).max(1000),"maxLines":100}]}))
        }
        "list_annotations" => get("annotations").query(&[
            ("limit", Some("50")),
            ("dashboardUID", args["uid"].as_str()),
            ("tags", args["tag"].as_str()),
        ]),
        "add_annotation" => api.http.post(format!("{root}/annotations")).json(&json!({
            "time":crate::http::now_ms(),
            "text":args["text"],
            "tags":args["tag"].as_str().into_iter().collect::<Vec<_>>()
        })),
        _ => return Err(INPUT),
    };
    let result = api.send(request).await?;
    if name.starts_with("query_") && !result["results"]["A"]["error"].is_null() {
        return Err("Grafana rejected the query. Check the expression and time range.");
    }
    Ok(result)
}
