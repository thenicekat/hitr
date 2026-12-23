//! Provider contracts always terminate at a private TLS fixture.
use super::*;
use crate::mcp::tests::{fixture, https_server, HttpsServer};
use rmcp::ServerHandler;

fn reply(status: u16, value: Value) -> String {
    let body = value.to_string();
    format!("HTTP/1.1 {status} Fixture\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len())
}
pub(super) fn ok(value: Value) -> String {
    reply(200, value)
}
pub(super) fn local(provider: Provider, responses: Vec<String>) -> (Arc<api::Api>, HttpsServer) {
    let (base, cert, requests) = https_server(|_| responses);
    let http = reqwest::Client::builder()
        .no_proxy()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .add_root_certificate(cert)
        .build()
        .unwrap();
    (
        Arc::new(api::Api {
            provider,
            base,
            http,
            credentials: tokio::sync::Mutex::new(
                oauth::Tokens::new("fixture-credential", None)
                    .unwrap()
                    .into(),
            ),
        }),
        requests,
    )
}
pub(super) async fn attach(broker: &Broker, client: &Arc<api::Api>) {
    let session = client.discover().await.unwrap();
    let gw = &broker.access.plugins;
    let mut data = gw.data.lock().unwrap();
    data.sessions.insert(client.provider, session);
    gw.publish(&mut data, client.provider);
}
pub(super) fn enable(
    broker: &Broker,
    p: Provider,
    name: &str,
    confirmed: bool,
) -> Result<(), &'static str> {
    let gw = &broker.access.plugins;
    gw.set_tool(p, name.into(), true, gw.status()[0].revision, confirmed)
}

pub(super) async fn socket_read(b: &Broker, p: Provider, key: &str, args: Value, expected: &str) {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let (client, server) = tokio::net::UnixStream::pair().unwrap();
    let task = tokio::spawn(crate::mcp::serve_agent(b.clone(), server));
    let (reader, mut writer) = client.into_split();
    let mut lines = BufReader::new(reader).lines();
    let messages = [
        json!({"id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"computer","version":"1"}}}),
        json!({"method":"notifications/initialized"}),
        json!({"id":2,"method":"tools/list"}),
        json!({"id":3,"method":"tools/list"}),
        json!({"id":4,"method":"tools/call","params":{"name":key,"arguments":args}}),
        json!({"id":5,"method":"tools/list"}),
    ];
    for mut msg in messages {
        msg["jsonrpc"] = json!("2.0");
        if msg["id"] == 3 {
            enable(b, p, key, false).unwrap();
        }
        if msg["id"] == 5 {
            b.access.plugins.disconnect(p).unwrap();
        }
        if msg["id"] == 3 || msg["id"] == 5 {
            let line = tokio::time::timeout(std::time::Duration::from_secs(3), lines.next_line())
                .await
                .unwrap()
                .unwrap()
                .unwrap();
            assert_eq!(
                serde_json::from_str::<Value>(&line).unwrap()["method"],
                "notifications/tools/list_changed"
            );
        }
        writer
            .write_all(format!("{msg}\n").as_bytes())
            .await
            .unwrap();
        if msg["id"].is_null() {
            continue;
        }
        {
            let line = tokio::time::timeout(std::time::Duration::from_secs(3), lines.next_line())
                .await
                .unwrap()
                .unwrap()
                .unwrap();
            let reply: Value = serde_json::from_str(&line).unwrap();
            assert_eq!(reply["id"], msg["id"]);
            let r = &reply["result"];
            match msg["id"].as_u64().unwrap() {
                1 => assert_eq!(r["capabilities"]["tools"]["listChanged"], true),
                4 => assert!(r["content"][0]["text"].as_str().unwrap().contains(expected)),
                id => {
                    assert_eq!(
                        r["tools"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .any(|t| t["name"] == key),
                        id == 3
                    );
                }
            }
        }
    }
    task.abort();
}

#[tokio::test]
async fn grafana_mcp_socket() {
    let p = Provider::Grafana;
    let (api, server) = local(
        p,
        vec![
            ok(json!({"annotations:read":["*"]})),
            ok(json!([{"text":"fixture-note"}])),
        ],
    );
    let b = fixture();
    attach(&b, &api).await;
    socket_read(
        &b,
        p,
        "grafana_list_annotations",
        json!({"tag":"demo"}),
        "fixture-note",
    )
    .await;
    assert!(server.join().unwrap()[1].contains("tags=demo"));
}

pub(super) fn slack_auth(scopes: &str, bot: bool) -> String {
    let mut auth = json!({"ok":true,"team_id":"T123","user_id":"U123"});
    if bot {
        auth["bot_id"] = json!("B123");
    }
    ok(auth).replacen("\r\n", &format!("\r\nX-OAuth-Scopes: {scopes}\r\n"), 1)
}

#[tokio::test]
async fn slack_mcp_and_scope_filter() {
    let p = Provider::Slack;
    let (client, server) = local(
        p,
        vec![
            slack_auth("channels:read, channels:history,search:read", true),
            ok(json!({"ok":true,"channels":[{"name":"fixture-channel"}]})),
        ],
    );
    let b = fixture();
    attach(&b, &client).await;
    assert_eq!(b.access.plugins.tools(p).len(), 3);
    assert!(enable(&b, p, "slack_post_message", true).is_err());
    socket_read(
        &b,
        p,
        "slack_list_channels",
        json!({"cursor":"opaque+cursor"}),
        "fixture-channel",
    )
    .await;
    let requests = server.join().unwrap();
    assert!(requests[0].starts_with("POST /auth.test "));
    assert!(
        requests[1].contains("types=public_channel")
            && requests[1].contains("cursor=opaque%2Bcursor")
    );
}

#[tokio::test]
async fn slack_user_scope_and_write_contracts() {
    let p = Provider::Slack;
    let (client, server) = local(
        p,
        vec![
            slack_auth(
                "channels:history,channels:read,users:read,search:read,chat:write,reactions:write",
                false,
            ),
            ok(json!({"ok":true})),
            ok(json!({"ok":false,"error":"missing_scope"})),
            ok(json!({"ok":false,"error":"ratelimited"})),
            ok(json!({"ok":false,"error":"token_revoked"})),
        ],
    );
    let b = fixture();
    attach(&b, &client).await;
    assert_eq!(b.access.plugins.tools(p).len(), 8);
    let key = "slack_post_message";
    assert!(enable(&b, p, key, false).is_err());
    enable(&b, p, key, true).unwrap();
    assert!(b
        .remote(key, json!({"channel":"C","text":"test","token":"x"}))
        .await
        .is_err());
    b.remote(
        key,
        json!({"channel":"C","text":"private-message","thread_ts":"123.45"}),
    )
    .await
    .unwrap();
    assert!(!b
        .access
        .activity
        .snapshot()
        .to_string()
        .contains("private-message"));
    let key = "slack_channel_history";
    enable(&b, p, key, false).unwrap();
    for expected in [api::DENIED, api::RATE, oauth::AUTH] {
        assert_eq!(b.remote(key, json!({"channel":"C"})).await, Err(expected));
    }
    assert!(b.get_tool(key).is_none());
    let req = server.join().unwrap();
    assert!(
        req[1].starts_with("POST /chat.postMessage ") && req[1].contains("\"unfurl_links\":false")
    );
    assert!(req[2].contains("limit=15"));
}

#[tokio::test]
async fn slack_missing_permissions_and_invalid_login() {
    for auth in [
        slack_auth("", false),
        ok(json!({"ok":false,"error":"invalid_auth"})),
    ] {
        let (client, server) = local(Provider::Slack, vec![auth]);
        assert!(client.discover().await.is_err());
        assert_eq!(server.join().unwrap().len(), 1);
    }
    assert!(slack::flow("bad".into(), true).is_err());
    assert!(!slack::flow("1.2".into(), false)
        .unwrap()
        .scopes
        .contains("write"));
    assert!(slack::flow("1.2".into(), true)
        .unwrap()
        .scopes
        .contains("chat:write"));
}

const GUID: &str = "00000000-0000-4000-8000-000000000000";
fn profile() -> String {
    ok(json!({"id":GUID,"userPrincipalName":"fixture@example.invalid"}))
}

#[tokio::test]
async fn outlook_permissions_without_agent_access() {
    for (p, permission, read, write) in [
        (
            Provider::OutlookCalendar,
            "Calendars",
            "list_calendars",
            "create_event",
        ),
        (
            Provider::OutlookEmail,
            "Mail",
            "list_messages",
            "create_draft",
        ),
    ] {
        let mut options = BrowserOptions {
            client_id: GUID.into(),
            ..Default::default()
        };
        for change in [false, true] {
            options.write = change;
            let flow = outlook::flow(p, options.clone()).unwrap();
            assert!(flow.scopes.contains(&format!("{permission}.Read")));
            assert_eq!(flow.scopes.contains("Write"), change);
            assert!(!flow.scopes.contains("Send"));
        }
        options.tenant = "common/other".into();
        assert!(outlook::flow(p, options).is_err());
        let (api, server) = local(p, vec![profile(), ok(json!({"value":[{"id":"demo"}]}))]);
        api.credentials.lock().await.scopes = vec![format!("{permission}.Read")];
        let b = fixture();
        attach(&b, &api).await;
        assert!(enable(&b, p, &format!("{}_{write}", p.key()), true).is_err());
        let key = format!("{}_{read}", p.key());
        assert!(enable(&b, p, &key, false).is_err());
        assert!(b.get_tool(&key).is_none());
        api.call(json!({"name":read,"arguments":{}}), &b.vault)
            .await
            .unwrap();
        assert_eq!(server.join().unwrap().len(), 2);
    }
}

#[tokio::test]
async fn outlook_draft_grant_and_errors() {
    let p = Provider::OutlookEmail;
    let (api, server) = local(
        p,
        vec![
            profile(),
            ok(json!({"id":"fixture"})),
            reply(403, json!({})),
        ],
    );
    api.credentials.lock().await.scopes = vec!["Mail.ReadWrite".into()];
    let b = fixture();
    attach(&b, &api).await;
    let key = "outlookemail_create_draft";
    assert!(enable(&b, p, key, false).is_err());
    assert!(enable(&b, p, key, true).is_err());
    assert!(b.remote(key, json!({})).await.is_err());
    api.call(json!({"name":"create_draft","arguments":{"to":"user@example.invalid","subject":"sample","text":"local test"}}),&b.vault).await.unwrap();
    let get = |id: &str| json!({"name":"get_message","arguments":{"id":id}});
    assert!(api.call(get("../events"), &b.vault).await.is_err());
    assert_eq!(api.call(get("demo"), &b.vault).await, Err(api::DENIED));
    let req = server.join().unwrap();
    assert!(req[1].starts_with("POST /me/messages ") && req[1].contains("toRecipients"));
    assert!(req[2].starts_with("GET /me/messages/demo "));
}

#[tokio::test]
async fn independent_sessions_and_vault_lock() {
    let b = fixture();
    let gw = &b.access.plugins;
    let mut servers = Vec::new();
    for (p, discovery, key) in [
        (
            Provider::Slack,
            slack_auth("channels:read", false),
            "slack_list_channels",
        ),
        (
            Provider::Grafana,
            ok(json!({"dashboards:read":["*"]})),
            "grafana_get_dashboard",
        ),
    ] {
        let (api, server) = local(p, vec![discovery]);
        servers.push(server);
        api.credentials.lock().await.scopes = vec!["Mail.Read".to_owned()];
        attach(&b, &api).await;
        enable(&b, p, key, false).unwrap();
    }
    assert_eq!(gw.status().iter().filter(|s| s.enabled == 1).count(), 2);
    gw.disconnect(Provider::Grafana).unwrap();
    assert!(b.get_tool("grafana_get_dashboard").is_none());
    assert!(b.get_tool("slack_list_channels").is_some());
    let watches: Vec<_> = Provider::ALL
        .map(|p| gw.lifecycle(p).revoked.subscribe())
        .into();
    b.access.lock_session();
    assert!(watches.iter().all(|r| r.has_changed().unwrap()));
    assert!(gw.status().iter().all(|s| !s.connected && s.enabled == 0));
    for s in servers {
        assert_eq!(s.join().unwrap().len(), 1);
    }
}

#[tokio::test]
async fn retry_after_prevents_replay() {
    let (api, server) = local(
        Provider::Grafana,
        vec![reply(429, json!({})).replacen("\r\n", "\r\nRetry-After: 60\r\n", 1)],
    );
    assert_eq!(api.send(api.http.post(&api.base)).await, Err(api::RATE));
    assert_eq!(api.send(api.http.post(&api.base)).await, Err(api::RATE));
    assert_eq!(server.join().unwrap().len(), 1);
}

#[tokio::test]
async fn lost_permissions_close_the_session() {
    let p = Provider::Grafana;
    let (api, server) = local(p, vec![ok(json!({"dashboards:read":["*"]})), ok(json!({}))]);
    let b = fixture();
    attach(&b, &api).await;
    let gw = &b.access.plugins;
    let key = "grafana_search_dashboards";
    enable(&b, p, key, false).unwrap();
    assert_eq!(
        gw.refresh(p, gw.status()[0].revision).await,
        Err(api::NO_TOOLS)
    );
    assert!(b.get_tool(key).is_none());
    assert!(b.remote(key, json!({})).await.is_err());
    assert_eq!(server.join().unwrap().len(), 2);
}

#[tokio::test]
async fn remaining_api_routes_use_only_the_expected_method_and_resource() {
    let cases = [
        (
            Provider::OutlookCalendar,
            vec![
                (
                    "list_events",
                    json!({"start":"2026-01-01","end":"2026-01-02"}),
                    "GET /me/calendarView",
                ),
                ("get_event", json!({"id":"event"}), "GET /me/events/event"),
                (
                    "create_event",
                    json!({"subject":"demo","start":"2026-01-01T12:00:00","end":"2026-01-01T13:00:00"}),
                    "POST /me/events",
                ),
            ],
        ),
        (
            Provider::Slack,
            vec![
                (
                    "thread_replies",
                    json!({"channel":"c","ts":"123.123"}),
                    "GET /conversations.replies",
                ),
                (
                    "search_messages",
                    json!({"query":"demo"}),
                    "GET /search.messages",
                ),
                ("get_user", json!({"user":"u"}), "GET /users.info"),
                (
                    "get_permalink",
                    json!({"channel":"c","message_ts":"1.2"}),
                    "GET /chat.getPermalink",
                ),
                (
                    "add_reaction",
                    json!({"channel":"c","timestamp":"1.2","name":"eyes"}),
                    "POST /reactions.add",
                ),
            ],
        ),
        (
            Provider::OutlookEmail,
            vec![
                ("list_folders", json!({}), "GET /me/mailFolders"),
                ("mark_read", json!({"id":"item"}), "PATCH /me/messages/item"),
            ],
        ),
    ];
    let b = fixture();
    for (provider, cases) in cases {
        let (api, server) = local(
            provider,
            vec![ok(json!({"ok":true,"value":[]})); cases.len()],
        );
        for (name, args, _) in &cases {
            api.call(json!({"name":name,"arguments":args}), &b.vault)
                .await
                .unwrap();
        }
        for ((_, _, expected), request) in cases.iter().zip(server.join().unwrap()) {
            assert_eq!(
                request
                    .split(['?', ' '])
                    .take(2)
                    .collect::<Vec<_>>()
                    .join(" "),
                *expected
            );
        }
    }
}

#[tokio::test]
async fn cached_router_lookup_cost() {
    use std::hint::black_box;
    let broker = fixture();
    let gw = &broker.access.plugins;
    let measure = || {
        let router = broker.active_tools();
        let start = Instant::now();
        for _ in 0..50000 {
            assert!(black_box(broker.get_tool(black_box("github_list_branches"))).is_some());
        }
        assert!(Arc::ptr_eq(&router, &broker.active_tools()));
        start.elapsed()
    };
    let tool = Tool::new("list_branches", "fixture", serde_json::Map::new());
    let mut gh = Session::github(
        "fixture".into(),
        (Client::new("fixture").unwrap(), vec![tool]),
        (Client::new("fixture").unwrap(), vec![]),
    );
    gh.allowed.extend(gh.routes.keys().cloned());
    {
        let mut data = gw.data.lock().unwrap();
        data.sessions.insert(Provider::GitHub, gh);
        gw.publish(&mut data, Provider::GitHub);
    }
    let baseline = measure();
    for (p, specs) in [
        (Provider::Grafana, grafana::TOOLS),
        (Provider::Slack, slack::TOOLS),
        (Provider::OutlookEmail, outlook::EMAIL),
        (Provider::OutlookCalendar, outlook::CALENDAR),
    ] {
        let (api, server) = local(p, vec![]);
        server.join().unwrap();
        let mut session = api.session("fixture".into(), specs.iter()).unwrap();
        session.allowed.extend(session.routes.keys().cloned());
        let mut data = gw.data.lock().unwrap();
        data.sessions.insert(p, session);
        gw.publish(&mut data, p);
    }
    let native = measure();
    for p in Provider::ALL {
        if gw.data.lock().unwrap().sessions.contains_key(&p) {
            continue;
        }
        let mut session = Session::default();
        let client = Arc::new(Client::new("fixture").unwrap());
        for index in 0..25 {
            let tool = Tool::new(format!("list_{index}"), "fixture", serde_json::Map::new());
            session.add(
                p,
                tool,
                ToolKind::Read,
                catalog::Transport::Hosted(p, client.clone()),
            );
        }
        session.allowed.extend(session.routes.keys().cloned());
        let mut data = gw.data.lock().unwrap();
        data.sessions.insert(p, session);
        gw.publish(&mut data, p);
    }
    println!(
        "50k GitHub tool lookups: single {baseline:?}, native {native:?}, all providers {:?}",
        measure()
    );
}

#[test]
fn trusted_instance_and_signin() {
    for bad in [
        "http://example.org",
        "https://a@b",
        "https://a?q=secret",
        "https://a#x",
        "https://a/../b",
        "https://a\\b",
        "https://a/%2e",
        "",
    ] {
        assert!(grafana::connect(
            SignIn::Token,
            Some(bad.into()),
            Some("fake".to_owned().into())
        )
        .is_err());
    }
    let base = Some("https://example.org/monitor/".to_owned());
    assert!(grafana::connect(SignIn::Browser, base.clone(), None).is_err());
    assert!(grafana::connect(SignIn::Token, base.clone(), None).is_err());
    assert_eq!(
        grafana::connect(SignIn::Token, base, Some("fake".to_owned().into()))
            .unwrap()
            .base,
        "https://example.org/monitor"
    );
}

#[tokio::test]
async fn grafana_discovery_grants_refresh_and_disconnect() {
    let p = Provider::Grafana;
    let grants =
        json!({"dashboards:read":["*"],"annotations:create":["*"],"datasources:query":["*"]});
    let (api, server) = local(
        p,
        vec![
            ok(grants),
            ok(json!([])),
            ok(json!({"id":1})),
            ok(json!({"dashboards:read":["*"]})),
        ],
    );
    let b = fixture();
    attach(&b, &api).await;
    let gw = &b.access.plugins;
    let read = "grafana_search_dashboards";
    let write = "grafana_add_annotation";
    assert_eq!(gw.tools(p).len(), 3);
    assert!(b.get_tool(read).is_none());
    assert!(enable(&b, p, write, false).is_err());
    enable(&b, p, read, false).unwrap();
    enable(&b, p, write, true).unwrap();
    for args in [
        json!({"url":"bad"}),
        json!({"page":"0"}),
        json!({"page":2}),
        json!({"query":"fixture-credential"}),
    ] {
        assert!(b.remote(read, args).await.is_err());
    }
    b.remote(read, json!({"query":"a&b","page":"2"}))
        .await
        .unwrap();
    b.remote(write, json!({"text":"private-text"}))
        .await
        .unwrap();
    assert!(!b
        .access
        .activity
        .snapshot()
        .to_string()
        .contains("private-text"));
    gw.refresh(p, gw.status()[0].revision).await.unwrap();
    assert!(b.get_tool(read).is_some());
    assert!(b.get_tool(write).is_none());
    gw.disconnect(p).unwrap();
    assert!(b.remote(read, json!({})).await.is_err());
    let req = server.join().unwrap();
    assert!(req[0].starts_with("GET /api/access-control/user/permissions "));
    assert!(req[1].contains("query=a%26b"));
    assert!(req[2].starts_with("POST /api/annotations "));
    assert!(req.iter().all(|r| r
        .to_lowercase()
        .contains("authorization: bearer fixture-credential")));
}

#[tokio::test]
async fn grafana_metrics_and_logs_validate_source_type_and_time() {
    let p = Provider::Grafana;
    let (api, server) = local(
        p,
        vec![
            ok(json!({"datasources:read":["*"],"datasources:query":["*"]})),
            ok(json!([{"uid":"prom","password":"hidden"}])),
            ok(json!({"uid":"prom","type":"prometheus"})),
            ok(json!({"results":{"A":{}}})),
            ok(json!({"uid":"prom","type":"prometheus"})),
            ok(json!({"uid":"logs","type":"loki"})),
            ok(json!({"results":{"A":{"error":"private"}}})),
        ],
    );
    let b = fixture();
    attach(&b, &api).await;
    let metrics = "grafana_query_prometheus";
    let logs = "grafana_query_loki";
    let list = "grafana_list_datasources";
    for name in [metrics, logs, list] {
        enable(&b, p, name, false).unwrap();
    }
    assert!(!b
        .remote(list, json!({}))
        .await
        .unwrap()
        .to_string()
        .contains("hidden"));
    let mut args = json!({"uid":"prom","expr":"up","from":"1","to":"86400002"});
    assert!(b.remote(metrics, args.clone()).await.is_err());
    args["to"] = json!("10000");
    b.remote(metrics, args.clone()).await.unwrap();
    assert!(b.remote(logs, args.clone()).await.is_err());
    args["uid"] = json!("logs");
    assert!(!b.remote(logs, args).await.unwrap_err().contains("private"));
    let req = server.join().unwrap();
    assert!(req[3].starts_with("POST /api/ds/query "));
    assert!(req[6].contains("\"maxLines\":100"));
}

#[tokio::test]
async fn api_denials_expiration_limits_and_redaction() {
    let p = Provider::Grafana;
    let (api, server) = local(
        p,
        vec![
            ok(json!({"dashboards:read":["*"]})),
            reply(403, json!({})),
            reply(429, json!({})),
            reply(302, json!({})),
            reply(500, json!({"secret":"private"})),
            ok(json!({"secret":"fixture-credential"})),
            reply(401, json!({})),
        ],
    );
    let b = fixture();
    attach(&b, &api).await;
    let key = "grafana_get_dashboard";
    enable(&b, p, key, false).unwrap();
    assert!(b.remote(key, json!({"uid":"../bad"})).await.is_err());
    for reason in [
        "Access denied",
        "Rate limited",
        "Redirect",
        "failed",
        "withheld",
        "rejected",
    ] {
        let error = b.remote(key, json!({"uid":"demo"})).await.unwrap_err();
        assert!(error.contains(reason), "{error}");
        assert!(!error.contains("private"));
        let activity = b.access.activity.snapshot();
        assert_eq!(activity[0]["failure"], error);
        assert!(activity[0]["latency"].is_number());
        assert!(!activity.to_string().contains("fixture-credential"));
    }
    assert!(b.get_tool(key).is_none());
    assert_eq!(server.join().unwrap().len(), 7);
}

#[tokio::test]
async fn hosted_agent_lifecycle_for_every_namespace() {
    for p in Provider::ALL {
        if p.coming_soon() || matches!(p, Provider::GitHub | Provider::Slack) {
            continue;
        }
        let rpc = |id: u64, result: Value| ok(json!({"jsonrpc":"2.0","id":id,"result":result}));
        let long = "search.workspace.records_for_a_particular_customer_across_all_collections";
        let (base, cert, server) = https_server(|_| {
            vec![
                rpc(
                    1,
                    json!({"protocolVersion":"2025-06-18","capabilities":{"tools":{}}}),
                ),
                reply(202, json!({})),
                rpc(
                    3,
                    json!({"tools":[
                        {"name":long,"inputSchema":{"type":"object"},"annotations":{"readOnlyHint":true}},
                        {"name":"edit","inputSchema":{"type":"object"}},
                        {"name":"delete","inputSchema":{"type":"object"},"annotations":{"readOnlyHint":true,"destructiveHint":true}}
                    ]}),
                ),
                rpc(
                    4,
                    json!({"content":[{"type":"text","text":"offline result"}]}),
                ),
            ]
        });
        let b = fixture();
        let mut client = Client::fixture(base, cert);
        client.url = "https://fixture.invalid/mcp";
        let session = Session::hosted(p, client).await.unwrap();
        let items = session.entries();
        let key = &items[0].name;
        assert_eq!(items[0].kind, ToolKind::Read);
        assert!(key.starts_with(p.key()) && key.len() <= 64 && !key.contains('.'));
        assert!(items.iter().skip(1).all(|i| i.kind == ToolKind::Full));
        let gw = &b.access.plugins;
        {
            let mut data = gw.data.lock().unwrap();
            data.sessions.insert(p, session);
            gw.publish(&mut data, p);
        }
        assert!(enable(&b, p, &items[1].name, false).is_err());
        assert!(b.get_tool(key).is_none());
        socket_read(&b, p, key, json!({}), "offline result").await;
        assert!(b.get_tool(key).is_none());
        let sent = server.join().unwrap();
        assert!(sent[3].contains(long));
    }
}
#[tokio::test]
async fn drive_suite_routes_identical_names_to_separate_sessions() {
    let p = Provider::GoogleDrive;
    let mut servers = vec![];
    let clients=["drive","docs","sheets","slides"].map(|source|{
        let (base,cert,server)=https_server(|_|vec![
            ok(json!({"jsonrpc":"2.0","id":1,"result":{"protocolVersion":"2025-11-25","capabilities":{"tools":{}}}})),
            reply(202,json!({})),
            ok(json!({"jsonrpc":"2.0","id":3,"result":{"tools":[{"name":"find","inputSchema":{"type":"object"},"annotations":{"readOnlyHint":true}}]}})),
            ok(json!({"jsonrpc":"2.0","id":4,"result":{"content":[{"type":"text","text":source}]}})),
        ]);
        servers.push(server);
        Client::fixture(base,cert)
    });
    let session = Session::workspace(clients).await.unwrap();
    let b = fixture();
    let gw = &b.access.plugins;
    {
        let mut data = gw.data.lock().unwrap();
        data.sessions.insert(p, session);
        gw.publish(&mut data, p);
    }
    for source in ["drive", "docs", "sheets", "slides"] {
        let key = format!("googledrive_{source}_find");
        assert!(enable(&b, p, &key, false).is_err());
        assert!(b.remote(&key, json!({})).await.is_err());
        let client = gw.data.lock().unwrap().sessions[&p].routes[&key]
            .client
            .clone();
        assert_eq!(
            client
                .call(json!({"name":"find","arguments":{}}), &b.vault)
                .await
                .unwrap()["content"][0]["text"],
            source
        );
    }
    for server in servers {
        let requests = server.join().unwrap();
        assert!(requests[3]
            .to_lowercase()
            .contains("mcp-protocol-version: 2025-11-25"));
        assert!(requests[3].contains("\"name\":\"find\""));
    }
}

#[tokio::test]
async fn hosted_rate_limit_blocks_followup_calls() {
    let (base, cert, server) = https_server(|_| {
        vec![reply(429, json!({})).replacen("\r\n", "\r\nRetry-After: 60\r\n", 1)]
    });
    let mut client = Client::fixture(base, cert);
    client.url = "https://fixture.invalid/mcp";
    let b = fixture();
    for _ in 0..2 {
        assert_eq!(
            client
                .call(json!({"name":"edit","arguments":{}}), &b.vault)
                .await,
            Err(api::RATE)
        );
    }
    assert_eq!(server.join().unwrap().len(), 1);
}

// Manual OpenCode benchmark. No real collection, credentials or upstream traffic.
#[tokio::test]
#[ignore = "requires a private benchmark directory and an external MCP client"]
async fn opencode_fixture() {
    let dir = std::path::PathBuf::from(std::env::var_os("HITR_BENCH_DIR").unwrap());
    let rows: Value =
        serde_json::from_slice(&std::fs::read(dir.join("dashboards.json")).unwrap()).unwrap();
    let mut responses = vec![ok(json!({"dashboards:read":["*"]}))];
    responses.extend(vec![ok(rows); 128]);
    let (api, _server) = local(Provider::Grafana, responses);
    let b = fixture();
    *b.collection.lock().unwrap() = None;
    attach(&b, &api).await;
    enable(&b, Provider::Grafana, "grafana_search_dashboards", false).unwrap();
    let socket = tokio::net::UnixListener::bind(dir.join("bench.sock")).unwrap();
    loop {
        let (stream, _) = socket.accept().await.unwrap();
        tokio::spawn(crate::mcp::serve_agent(b.clone(), stream));
    }
}

// Run only against per-trial loopback providers. No desktop state, saved
// requests, real credentials, or writable tools reach this test broker.
#[tokio::test]
#[ignore = "private benchmark harness owns the loopback providers and socket"]
async fn paired_plugin_gateway() {
    let dir = std::path::PathBuf::from(std::env::var_os("HITR_BENCH_DIR").unwrap());
    let broker = fixture();
    *broker.collection.lock().unwrap() = None;
    let extra = std::env::var("PAIR_EXTRA_PORTS").unwrap_or_default();
    let ports = ["PAIR_GITHUB_PORT", "PAIR_GRAFANA_PORT"].map(|key| std::env::var(key).unwrap());
    let ports = ports
        .iter()
        .map(String::as_str)
        .chain(extra.split(',').filter(|p| !p.is_empty()));
    for (provider, port) in Provider::ALL
        .into_iter()
        .filter(|p| !p.coming_soon())
        .zip(ports)
    {
        let port = port.parse::<u16>().unwrap();
        let mut client = Client::fixture(
            format!("http://127.0.0.1:{port}/mcp"),
            reqwest::Certificate::from_der(
                rcgen::generate_simple_self_signed(vec!["127.0.0.1".into()])
                    .unwrap()
                    .cert
                    .der(),
            )
            .unwrap(),
        );
        let session = if provider == Provider::GitHub {
            client.url = github::READ_ONLY;
            let tools = client.verify().await.unwrap();
            Session::github(
                "fixture".into(),
                (client, tools),
                (Client::new("unused").unwrap(), vec![]),
            )
        } else {
            client.url = "https://mcp.grafana.com/mcp";
            Session::hosted(provider, client).await.unwrap()
        };
        // Never authorize a write or a tool with missing read-only hints.
        let mut session = session;
        for (name, route) in &session.routes {
            assert_eq!(route.kind, ToolKind::Read);
            session.allowed.insert(name.clone());
        }
        let gw = &broker.access.plugins;
        let mut data = gw.data.lock().unwrap();
        data.sessions.insert(provider, session);
        gw.publish(&mut data, provider);
    }
    let listener = tokio::net::UnixListener::bind(dir.join("pair.sock")).unwrap();
    loop {
        let (stream, _) = listener.accept().await.unwrap();
        tokio::spawn(crate::mcp::serve_agent(broker.clone(), stream));
    }
}
