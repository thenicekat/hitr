use super::*;
use crate::mcp::{
    client_configs,
    tests::{fixture, https_server},
    MAX_BODY_BYTES,
};
use rmcp::ServerHandler;

fn response(id: u64, result: Value) -> String {
    let body = json!({"jsonrpc":"2.0", "id":id, "result":result}).to_string();
    format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len())
}

impl Gateway {
    fn choose_tool(
        &self,
        provider: Provider,
        key: String,
        enabled: bool,
    ) -> Result<(), &'static str> {
        self.set_tool(provider, key, enabled, self.status()[0].revision, true)
    }
}

#[test]
fn individual_access_requires_current_account_and_explicit_write_consent() {
    let broker = connected(Client::new("fixture").unwrap(), false);
    let gw = &broker.access.plugins;
    let rev = gw.status()[0].revision;
    let gh = Provider::GitHub;
    let key = "github_fixture_update";
    assert!(gw.set_tool(gh, key.into(), true, rev, false).is_err());
    assert!(broker.get_tool(key).is_none());
    gw.set_tool(gh, BRANCHES.into(), true, rev, false).unwrap();
    assert_eq!(gw.set_tool(gh, key.into(), true, rev, true), Err(CHANGED));
    assert!(broker.get_tool(key).is_none());
}

const BRANCHES: &str = "github_list_branches";

fn connected(client: Client, allow_read: bool) -> Broker {
    let broker = fixture();
    *broker.collection.lock().unwrap() = None;
    // All approved requests in these tests terminate on a loopback fixture.
    let other = Client::new("fake").unwrap();
    let (mut read, full) = if allow_read {
        (client, other)
    } else {
        (other, client)
    };
    read.url = github::READ_ONLY;
    attach_github(
        &broker,
        Session::github(
            "demo".into(),
            (read, vec![fake_tool("list_branches")]),
            (
                full,
                vec![fake_tool("list_branches"), fake_tool("fixture_update")],
            ),
        ),
    );
    if allow_read {
        broker
            .access
            .plugins
            .choose_tool(Provider::GitHub, BRANCHES.into(), true)
            .unwrap();
    }
    broker
}

#[tokio::test]
async fn lock_cancels_in_flight_call_and_hides_tools() {
    // Keep the TLS handshake pending locally until the grant is revoked.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (_, cert, server) = https_server(|_| vec![]);
    server.join().unwrap();
    let client = Client::fixture(format!("https://{}", listener.local_addr().unwrap()), cert);
    let broker = connected(client, true);
    assert!(broker.get_tool(BRANCHES).is_some());
    assert!(broker.get_tool("github_fixture_update").is_none());
    assert!(broker
        .remote("github_fixture_update", json!({}))
        .await
        .is_err());
    let lock = async {
        let _socket = listener.accept().await.unwrap();
        let row = &broker.access.activity.snapshot()[0];
        assert_eq!(row["phase"], "sending");
        assert!(row["review"].is_null());
        broker.access.lock_session();
    };
    let result = tokio::time::timeout(std::time::Duration::from_secs(5), async {
        tokio::join!(broker.remote(BRANCHES, json!({})), lock).0
    })
    .await
    .unwrap();
    assert_eq!(result, Err(CHANGED));
    assert_eq!(broker.access.activity.snapshot()[0]["phase"], "cancelled");
    assert!(broker.access.activity.decide(1, true).is_err());
    assert!(broker.get_tool(BRANCHES).is_none());
    assert!(broker.remote(BRANCHES, json!({})).await.is_err());
}

#[tokio::test]
async fn invalid_or_leaky_replies_never_reach_the_client() {
    let leaked = json!({"user":{"display_name":"test-credential","email":"private"}});
    let (url, cert, requests) = https_server(|_| {
        vec![
            response(1, json!({"content":[{"text":leaked.to_string()}]})),
            response(
                2,
                json!({"isError":true,"content":[{"text":"test-credential"}]}),
            ),
            response(33, json!({"content":[{"text":"wrong id"}]})),
            response(4, json!({"content":[{"text":"X".repeat(MAX_BODY_BYTES)}]})),
            "HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".into(),
        ]
    });
    let broker = connected(Client::fixture(url, cert), true);
    *broker.access.full_response.lock().unwrap() = true;
    for reason in [
        "withheld",
        "unexpected",
        "unexpected",
        "too much",
        "rejected",
    ] {
        let error = github_read(&broker).await.unwrap_err();
        assert!(error.contains(reason), "{error}");
        assert!(!error.contains("test-credential"));
    }
    assert_eq!(requests.join().unwrap().len(), 5);
}

#[tokio::test]
async fn connecting_never_grants_agent_access() {
    let broker = connected(Client::new("fake").unwrap(), true);
    *broker.access.enabled.lock().unwrap() = false;
    assert!(broker.get_tool(BRANCHES).is_none());
    assert!(broker.remote(BRANCHES, json!({})).await.is_err());
    *broker.access.enabled.lock().unwrap() = true;
    *broker.vault.password.lock().unwrap() = None;
    assert!(broker.get_tool(BRANCHES).is_none());
    assert_eq!(
        broker.remote(BRANCHES, json!({})).await,
        Err(crate::mcp::LOCKED)
    );
}

#[test]
fn credential_and_tool_inputs_are_strict() {
    for invalid in ["", "Bearer ", "test\r\nx: value", "one two"] {
        assert!(Client::new(invalid).is_err(), "{invalid:?}");
    }
    assert!(serde_json::from_value::<Provider>(json!("unlisted")).is_err());
    for provider in Provider::ALL {
        assert_eq!(serde_json::to_value(provider).unwrap(), provider.key());
    }
}

#[test]
fn exported_agent_config_separates_profiles() {
    let (json, codex) = client_configs("/Applications/Hitr.app/bin", None);
    assert!(json.contains("\"hitr\""));
    assert!(!codex.contains(".env"));
    let (json, codex) = client_configs("/My App/a\"b", Some("/tmp/test dir"));
    let parsed: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(
        parsed["mcpServers"]["hitr_gateway"]["env"],
        json!({"HITR_DATA_DIR":"/tmp/test dir"})
    );
    assert!(codex.contains("command = \"/My App/a\\\"b\""));
    assert!(codex.contains("[mcp_servers.hitr_gateway.env]"));
    assert!(!codex.contains("GH_TOKEN"));
}

#[tokio::test]
async fn vault_matches_are_withheld_even_on_github() {
    let data = json!({"user":{"display_name":"contains a vault-secret"}});
    let (url, cert, requests) = https_server(|_| {
        vec![response(
            1,
            json!({"content":[{"type":"text","text":data.to_string()}]}),
        )]
    });
    let broker = connected(Client::fixture(url, cert), true);
    let mut cache = crate::vault::VaultData::default();
    cache
        .secrets
        .insert("test/token".into(), "vault-secret".into());
    *broker.vault.cache.lock().unwrap() = Some(cache);
    assert!(github_read(&broker).await.unwrap_err().contains("withheld"));
    assert_eq!(requests.join().unwrap().len(), 1);
}

#[tokio::test]
async fn enabled_tool_runs_repeatedly_without_prompt_and_stops_on_revocation() {
    let key = "github_fixture_update";
    let args = json!({"title":"Fixture only"});
    let (url, cert, requests) = https_server(|_| {
        (1..=2).map(|id| response(id, json!({"content":[{"type":"text","text":"fixture success"}],"_meta":{"ignored":true}}))).collect()
    });
    let broker = connected(Client::fixture(url, cert), false);
    assert!(broker.remote(key, args.clone()).await.is_err());
    assert!(broker
        .access
        .plugins
        .choose_tool(Provider::GitHub, "github_unknown".into(), true)
        .is_err());
    broker
        .access
        .plugins
        .choose_tool(Provider::GitHub, key.into(), true)
        .unwrap();
    assert!(broker.get_tool(key).is_some());
    assert!(broker.remote("github_missing", args.clone()).await.is_err());
    assert!(broker
        .remote(key, json!({"a":"x".repeat(8192)}))
        .await
        .is_err());
    for _ in 0..2 {
        let result = tokio::time::timeout(
            std::time::Duration::from_secs(3),
            broker.remote(key, args.clone()),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(result["content"][0]["text"], "fixture success");
        assert!(serde_json::from_value::<CallToolResult>(result.clone()).is_ok());
        assert!(result.get("_meta").is_none());
    }
    let rows = broker.access.activity.snapshot();
    assert_eq!(rows.as_array().unwrap().len(), 2);
    assert!(!rows.to_string().contains("Fixture only"));
    assert!(!rows.to_string().contains("githubcopilot"));
    for row in rows.as_array().unwrap() {
        assert_eq!(row["phase"], "complete");
        assert!(row["review"].is_null());
        assert!(broker
            .access
            .activity
            .decide(row["id"].as_u64().unwrap(), true)
            .is_err());
    }
    broker
        .access
        .plugins
        .choose_tool(Provider::GitHub, key.into(), false)
        .unwrap();
    assert!(broker.get_tool(key).is_none());
    assert!(broker.remote(key, args.clone()).await.is_err());
    assert_eq!(rows, broker.access.activity.snapshot());
    let sent = requests.join().unwrap();
    assert_eq!(sent.len(), 2);
    let body: Value = serde_json::from_str(sent[0].split_once("\r\n\r\n").unwrap().1).unwrap();
    assert_eq!(
        body["params"],
        json!({"name":"fixture_update","arguments":args})
    );
}

#[tokio::test]
async fn catalog_pages_cannot_shadow_tools() {
    let (url, cert, requests) = https_server(|_| {
        vec![
            response(
                1,
                json!({"protocolVersion":"2025-06-18","capabilities":{"tools":{}}}),
            ),
            "HTTP/1.1 202 Accepted\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".into(),
            response(
                3,
                json!({"tools":[{"name":"lookup","inputSchema":{"type":"object"}}],"nextCursor":"page-2"}),
            ),
            response(
                4,
                json!({"tools":[{"name":"lookup","inputSchema":{"type":"object"}}]}),
            ),
        ]
    });
    let client = Client::fixture(url, cert);
    assert_eq!(client.verify().await.unwrap_err(), INVALID);
    assert!(requests.join().unwrap()[3].contains("page-2"));
}

#[tokio::test]
async fn connected_agent_gets_granted_results_and_loses_disabled_tools_over_mcp() {
    use std::time::Duration;
    use tokio::{
        io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
        net::UnixStream,
    };
    let (url, cert, requests) = https_server(|_| {
        vec![response(
            1,
            json!({"content":[{"type":"text","text":"fixture only"}],"structuredContent":{"ok":true}}),
        )]
    });
    let broker = connected(Client::fixture(url, cert), false);
    let (client, server) = UnixStream::pair().unwrap();
    let session = tokio::spawn(crate::mcp::serve_agent(broker.clone(), server));
    let (incoming, mut outgoing) = client.into_split();
    let mut reader = BufReader::new(incoming).lines();
    macro_rules! send {
        ($message:expr) => {
            outgoing
                .write_all(format!("{}\n", $message).as_bytes())
                .await
                .unwrap()
        };
    }
    macro_rules! receive {
        () => {
            serde_json::from_str::<Value>(
                &tokio::time::timeout(Duration::from_secs(3), reader.next_line())
                    .await
                    .unwrap()
                    .unwrap()
                    .unwrap(),
            )
            .unwrap()
        };
    }
    send!(
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"test","version":"1"}}})
    );
    assert_eq!(
        receive!()["result"]["capabilities"]["tools"]["listChanged"],
        true
    );
    send!(json!({"jsonrpc":"2.0","method":"notifications/initialized"}));
    let name = "github_fixture_update";
    let list = json!({"jsonrpc":"2.0","id":2,"method":"tools/list"});
    send!(list);
    assert!(!receive!().to_string().contains(name));
    broker
        .access
        .plugins
        .choose_tool(Provider::GitHub, name.into(), true)
        .unwrap();
    assert_eq!(receive!()["method"], "notifications/tools/list_changed");
    send!(list);
    assert!(receive!().to_string().contains(name));
    let request = json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":name,"arguments":{"title":"wire test"}}});
    send!(request);
    let result = receive!();
    assert_eq!(result["result"]["structuredContent"]["ok"], true);
    assert_eq!(result["result"]["content"][0]["text"], "fixture only");
    assert!(broker.access.activity.snapshot()[0]["review"].is_null());
    broker
        .access
        .plugins
        .choose_tool(Provider::GitHub, name.into(), false)
        .unwrap();
    assert_eq!(receive!()["method"], "notifications/tools/list_changed");
    send!(list);
    assert!(!receive!().to_string().contains(name));
    send!(request);
    let reply = receive!();
    assert!(reply["error"].is_object() || reply["result"]["isError"] == true);
    assert_eq!(requests.join().unwrap().len(), 1);
    drop(outgoing);
    drop(reader);
    tokio::time::timeout(Duration::from_secs(3), session)
        .await
        .unwrap()
        .unwrap();
}

fn fake_tool(name: &'static str) -> Tool {
    Tool::new(
        name,
        name,
        json!({"type":"object"}).as_object().unwrap().clone(),
    )
}

fn attach_github(broker: &Broker, session: Session) {
    let gw = &broker.access.plugins;
    let mut data = gw.data.lock().unwrap();
    data.sessions.insert(Provider::GitHub, session);
    gw.publish(&mut data, Provider::GitHub);
}

#[test]
fn refresh_only_retains_identical_grants_for_the_same_login() {
    let make = |login: &str, changed: bool| {
        let mut search = fake_tool("search_code");
        let mut read = vec![fake_tool("list_branches")];
        if changed {
            search.description = Some("changed".into());
            read.push(fake_tool("new_tool"));
        } else {
            read.extend([fake_tool("downgraded"), fake_tool("removed")]);
        }
        read.push(search);
        Session::github(
            login.into(),
            (Client::new("fake-read").unwrap(), read),
            (
                Client::new("fake-full").unwrap(),
                vec![fake_tool("downgraded"), fake_tool("write_one")],
            ),
        )
    };
    let mut first = make("demo", false);
    first.allowed.extend(first.routes.keys().cloned());
    let mut next = make("demo", true);
    next.inherit_grants(&first);
    assert_eq!(
        next.allowed,
        BTreeSet::from([BRANCHES.into(), "github_write_one".into()])
    );
    let mut switched = make("someone-else", false);
    switched.inherit_grants(&first);
    assert!(switched.allowed.is_empty());
}

#[tokio::test]
async fn disconnected_or_stale_refresh_never_contacts_github() {
    let broker = connected(Client::new("fake").unwrap(), true);
    let gateway = &broker.access.plugins;
    assert_eq!(gateway.refresh(Provider::GitHub, 0).await, Err(CHANGED));
    gateway.disconnect(Provider::GitHub).unwrap();
    assert_eq!(
        gateway
            .refresh(Provider::GitHub, gateway.status()[0].revision)
            .await,
        Err(CHANGED)
    );
}

#[test]
fn installation_has_no_account_or_credential_data() {
    let profile = tempfile::tempdir().unwrap();
    let path = profile.path().join("plugins/github");
    install(&path).unwrap();
    install(&path).unwrap();
    assert_eq!(std::fs::read(path).unwrap(), Vec::<u8>::new());
}

async fn github_read(broker: &Broker) -> Result<Value, &'static str> {
    let args = json!({"owner":"thenicekat","repo":"hitr","perPage":1});
    let result = tokio::time::timeout(
        std::time::Duration::from_secs(35),
        broker.remote(BRANCHES, args),
    )
    .await
    .unwrap();
    let snapshot = broker.access.activity.snapshot();
    assert!(snapshot[0]["review"].is_null());
    assert_eq!(snapshot[0]["method"], "READ");
    result
}

#[tokio::test]
async fn session_and_enabled_read_are_bound_to_read_only_endpoint() {
    let sse = |id: u64, result: Value| {
        let data = json!({"jsonrpc":"2.0","id":id,"result":result});
        let body = format!("event: message\ndata: {data}\n\n");
        let header = if id == 1 {
            "Mcp-Session-Id: sample-only\r\n"
        } else {
            ""
        };
        format!("HTTP/1.1 200 OK\r\n{header}Content-Type: text/event-stream; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len())
    };
    let (url, cert, requests) = https_server(|_| {
        vec![
            sse(
                1,
                json!({"protocolVersion":"2025-06-18","capabilities":{"tools":{}}}),
            ),
            "HTTP/1.1 202 Accepted\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".into(),
            sse(
                3,
                json!({"tools":[{"name":"list_branches","inputSchema":{"type":"object"}}]}),
            ),
            sse(
                4,
                json!({"content":[{"type":"resource","resource":{"text":"main","uri":"redacted"}}]}),
            ),
        ]
    });
    let mut read = Client::fixture(url, cert);
    read.url = github::READ_ONLY;
    let tools = read.verify().await.unwrap();
    let broker = fixture();
    attach_github(
        &broker,
        Session::github(
            "sample".into(),
            (read, tools),
            (
                Client::new("fake-full").unwrap(),
                vec![fake_tool("list_branches")],
            ),
        ),
    );
    broker
        .access
        .plugins
        .choose_tool(Provider::GitHub, "github_list_branches".into(), true)
        .unwrap();
    let output = github_read(&broker).await.unwrap();
    assert_eq!(output["content"][0]["text"], "main");
    assert!(!output.to_string().contains("redacted"));
    let sent = requests.join().unwrap();
    assert_eq!(sent.len(), 4);
    assert!(!sent[0].to_lowercase().contains("mcp-session-id"));
    assert!(sent[1..]
        .iter()
        .all(|s| s.to_lowercase().contains("mcp-session-id: sample-only")));
}

#[tokio::test]
#[ignore = "Uses the selected gh account to read the public HITR branch list on GitHub"]
async fn live_github_read_only() {
    let name = github::accounts()
        .await
        .unwrap()
        .into_iter()
        .next()
        .unwrap();
    let tokens = github::cli(&name).await.unwrap();
    let (read, full) = Client::github(Client::http().unwrap(), tokens);
    let (reads, all) = tokio::try_join!(read.verify(), full.verify()).unwrap();
    let session = Session::github(name, (read, reads), (full, all));
    let count = session.routes.len();
    let readonly = session
        .routes
        .values()
        .filter(|e| e.kind == ToolKind::Read)
        .count();
    println!("GitHub discovered {count} unique tools including {readonly} restricted reads");
    let broker = fixture();
    attach_github(&broker, session);
    assert!(broker.get_tool("github_list_branches").is_none());
    broker
        .access
        .plugins
        .choose_tool(Provider::GitHub, "github_list_branches".into(), true)
        .unwrap();
    assert_eq!(
        broker
            .active_tools()
            .list_all()
            .iter()
            .filter(|t| t.name.starts_with("github_"))
            .count(),
        1
    );
    let output = github_read(&broker).await.unwrap();
    assert!(!output["content"].as_array().unwrap().is_empty());
    assert!(output["content"][0]["text"]
        .as_str()
        .is_some_and(|s| s.contains("name")));
    println!("Read public repository branches through the approved restricted endpoint.");
}

#[test]
fn bulk_changes_are_atomic_scoped_and_bound_to_the_reviewed_account() {
    use crate::plugin_types::ToolGroup::{All, Reads, Writes};
    let broker = fixture();
    attach_github(
        &broker,
        Session::github(
            "fixture".into(),
            (
                Client::new("fixture-read").unwrap(),
                vec![fake_tool("list_issues"), fake_tool("list_branches")],
            ),
            (
                Client::new("fixture-full").unwrap(),
                vec![
                    fake_tool("list_issues"),
                    fake_tool("write_one"),
                    fake_tool("write_two"),
                ],
            ),
        ),
    );
    let gw = &broker.access.plugins;
    let revision = || gw.status()[0].revision;
    let enabled = |provider| gw.tools(provider).into_iter().filter(|t| t.enabled).count();
    let change = |group, enabled, confirmed| GroupChange {
        group,
        enabled,
        confirmed,
        revision: revision(),
    };
    let gh = Provider::GitHub;
    for group in [All, Reads, Writes] {
        assert!(gw.set_group(gh, change(group, true, false)).is_err());
    }
    let initial = revision();
    let stale = change(All, true, true);
    let mut observer = gw.changed.subscribe();
    assert!(gw.set_group(gh, change(All, true, false)).is_err());
    assert_eq!(enabled(gh), 0);
    assert!(!observer.has_changed().unwrap());
    gw.set_group(gh, change(Reads, true, true)).unwrap();
    assert_eq!(revision(), initial + 1);
    assert!(observer.has_changed().unwrap());
    observer.borrow_and_update();
    assert_eq!(enabled(gh), 2);
    assert!(broker.get_tool("github_list_branches").is_some());
    assert!(broker.get_tool("github_write_one").is_none());
    gw.set_group(gh, change(Reads, true, true)).unwrap();
    assert!(!observer.has_changed().unwrap());
    assert!(gw.set_group(gh, stale).is_err());
    assert!(gw.set_group(gh, change(Writes, true, false)).is_err());
    gw.set_group(gh, change(Writes, true, true)).unwrap();
    assert_eq!(enabled(gh), 4);
    for group in [All, Reads, Writes] {
        assert!(gw.set_group(gh, change(group, false, false)).is_err());
        assert_eq!(enabled(gh), 4);
    }
    gw.set_group(gh, change(Reads, false, true)).unwrap();
    assert_eq!(enabled(gh), 2);
    assert!(broker.get_tool("github_list_issues").is_none());
    assert!(broker.get_tool("github_write_two").is_some());
    gw.set_group(gh, change(Writes, false, true)).unwrap();
    assert_eq!(enabled(gh), 0);
    gw.set_group(gh, change(All, true, true)).unwrap();
    assert_eq!(enabled(gh), 4);
    gw.set_group(gh, change(All, false, true)).unwrap();
    assert_eq!(enabled(gh), 0);
    let before_switch = change(All, true, true);
    gw.disconnect(gh).unwrap();
    attach_github(
        &broker,
        Session::github(
            "new".into(),
            (
                Client::new("fixture-read").unwrap(),
                vec![fake_tool("list_issues")],
            ),
            (
                Client::new("fixture-full").unwrap(),
                vec![fake_tool("write_one")],
            ),
        ),
    );
    assert!(gw.set_group(gh, before_switch).is_err());
    assert_eq!(enabled(gh), 0);
}

#[test]
fn scoped_tools_keep_the_original_grant_and_fail_closed() {
    let broker = connected(Client::new("fixture").unwrap(), true);
    let gw = &broker.access.plugins;
    let mut scoped = broker.clone();
    scoped.provider = Some(Provider::Grafana);
    assert!(scoped.active_tools().list_all().is_empty());
    scoped.provider = Some(Provider::GitHub);
    assert_eq!(scoped.active_tools().list_all().len(), 1);
    assert!(scoped.get_tool("list_branches").is_some());
    for name in [
        BRANCHES,
        "fixture_update",
        "send_request",
        "search_requests",
    ] {
        assert!(scoped.get_tool(name).is_none());
    }
    assert!(broker.get_tool(BRANCHES).is_some());
    assert!(broker.get_tool("list_branches").is_none());
    for on in [false, true] {
        gw.choose_tool(Provider::GitHub, BRANCHES.into(), on)
            .unwrap();
        assert_eq!(scoped.get_tool("list_branches").is_some(), on);
    }
    broker.access.lock_session();
    assert!(scoped.active_tools().list_all().is_empty());
    *broker.vault.password.lock().unwrap() = None;
    let prompts = broker.access.unlock_requested.subscribe();
    let tools = scoped.active_tools().list_all();
    assert_eq!(tools.len(), 1);
    assert_eq!(tools[0].name, "hitr_request_unlock");
    assert!(!prompts.has_changed().unwrap());
    scoped.hitr_request_unlock();
    assert!(prompts.has_changed().unwrap());
    assert!(broker.vault.password.lock().unwrap().is_none());
}
