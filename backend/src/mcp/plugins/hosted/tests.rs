use super::super::contracts::ok;
use super::*;
use crate::mcp::tests::https_server;
use secrecy::ExposeSecret;

#[tokio::test]
async fn provider_metadata_and_pkce_contracts() {
    let docs: Value = serde_json::from_str(include_str!("../fixtures/oauth.json")).unwrap();
    let mut count = 0;
    for p in Provider::ALL {
        let Some(service) = service(p) else { continue };
        count += 1;
        let doc = &docs[p.key()];
        assert_eq!(doc["url"], service.url);
        let (resource, issuer) = service.resource(doc).unwrap();
        let auth = &doc["auth"];
        let prepare = |metadata: Value, options| {
            service.prepare(
                Discovery {
                    resource: resource.clone(),
                    issuer: issuer.clone(),
                    metadata,
                },
                options,
            )
        };
        let register_options = BrowserOptions {
            register: true,
            ..Default::default()
        };
        assert!(prepare(auth.clone(), BrowserOptions::default()).is_err());
        let (mut flow, registration) = prepare(auth.clone(), register_options.clone()).unwrap();
        let (_, body) = registration.unwrap();
        assert_eq!(body["token_endpoint_auth_method"], "none");
        assert_eq!(body["redirect_uris"][0], REDIRECT);
        let mut admin = BrowserOptions {
            client_id: "test-client".into(),
            write: true,
            ..Default::default()
        };
        let (full, no_registration) = prepare(auth.clone(), admin.clone()).unwrap();
        assert!(no_registration.is_none());
        if !service.write.is_empty() {
            assert!(!flow.scopes.contains(service.write));
            assert!(full.scopes.contains(service.write));
        }
        admin.client_id = "https://example.invalid/client.json".into();
        assert_eq!(
            prepare(auth.clone(), admin).is_ok(),
            auth["client_id_metadata_document_supported"] == true
        );
        for field in [
            "issuer",
            "authorization_endpoint",
            "token_endpoint",
            "registration_endpoint",
            "code_challenge_methods_supported",
            "token_endpoint_auth_methods_supported",
        ] {
            let mut altered = auth.clone();
            altered[field] = json!("https://example.invalid/changed");
            assert!(prepare(altered, register_options.clone()).is_err());
        }
        let mut altered = doc.clone();
        altered["resource"] = json!("https://example.invalid/other");
        assert!(service.resource(&altered).is_err());

        let (base, cert, server) = https_server(|_| {
            vec![
                ok(json!({"client_id":"test-client"})),
                ok(
                    json!({"access_token":"first-access","refresh_token":"rotate","expires_in":3600}),
                ),
                ok(json!({"access_token":"new-access","expires_in":3600})),
            ]
        });
        let http = reqwest::Client::builder()
            .no_proxy()
            .add_root_certificate(cert)
            .build()
            .unwrap();
        flow.client_id = register(&http, &base, &body).await.unwrap();
        let url = flow.url("nonce", "proof").unwrap();
        let params: BTreeMap<_, _> = url.query_pairs().collect();
        assert_eq!(params["resource"], resource);
        assert_eq!(params["code_challenge_method"], "S256");
        assert_eq!(params["client_id"], "test-client");
        assert_eq!(params["state"], "nonce");
        if p == Provider::Grafana {
            assert_eq!(params["scope"], "grafana:read grafana:query");
            assert_eq!(
                well_known(&issuer, "authorization-server").unwrap(),
                "https://mcp.grafana.com/.well-known/oauth-authorization-server/mcp"
            );
        }
        flow.endpoint = base;
        let mut credentials = flow.exchange(&http, "sample", "proof").await.unwrap();
        credentials.expire();
        assert_eq!(
            credentials.current(&http).await.unwrap().expose_secret(),
            "new-access"
        );
        let sent = server.join().unwrap();
        for req in &sent[1..] {
            assert!(req.contains("resource=https%3A"));
            assert!(!req.contains("client_secret"));
        }
    }
    assert_eq!(count, docs.as_object().unwrap().len());
}

#[tokio::test]
async fn google_scopes_and_secret_boundary() {
    for (p, host, scope) in [
        (Provider::Gmail, "gmailmcp", "gmail.readonly"),
        (Provider::GoogleDrive, "drivemcp", "drive.readonly"),
        (
            Provider::GoogleCalendar,
            "calendarmcp",
            "calendar.events.readonly",
        ),
    ] {
        let options = BrowserOptions {
            client_id: "fixture.apps.googleusercontent.com".into(),
            ..Default::default()
        };
        let (url, mut flow) = google(p, options.clone(), "google-test-secret".into()).unwrap();
        assert_eq!(url, format!("https://{host}.googleapis.com/mcp/v1self"));
        assert!(flow.scopes.contains(scope));
        let (_, full) = google(
            p,
            BrowserOptions {
                write: true,
                ..options
            },
            "test".into(),
        )
        .unwrap();
        assert_ne!(flow.scopes, full.scopes);
        let browser = flow.url("nonce", "proof").unwrap();
        assert!(!browser.as_str().contains("secret"));
        assert!(browser.as_str().contains("access_type=offline"));
        let (base, cert, server) = https_server(|_| {
            vec![
                ok(json!({"access_token":"access","refresh_token":"rotate","expires_in":3600})),
                ok(json!({"access_token":"renewed","expires_in":3600})),
            ]
        });
        flow.endpoint = base;
        let http = reqwest::Client::builder()
            .no_proxy()
            .add_root_certificate(cert)
            .build()
            .unwrap();
        let mut credentials = flow.exchange(&http, "sample", "proof").await.unwrap();
        credentials.expire();
        credentials.current(&http).await.unwrap();
        assert!(server
            .join()
            .unwrap()
            .iter()
            .all(|r| r.contains("client_secret=google-test-secret")));
    }
}

#[tokio::test]
async fn registration_cache_is_issuer_and_scope_specific() {
    let (url, cert, server) = https_server(|_| {
        vec![
            ok(json!({"client_id":"one"})),
            ok(json!({"client_id":"two"})),
            ok(json!({"client_id":"three"})),
            ok(json!({"client_id":"wrong","client_secret":"not-for-a-public-client"})),
        ]
    });
    let http = reqwest::Client::builder()
        .no_proxy()
        .add_root_certificate(cert)
        .build()
        .unwrap();
    let cache = Registrations::default();
    let read = json!({"scope":"read"});
    for _ in 0..2 {
        assert_eq!(
            cache
                .resolve(&http, "issuer".into(), &url, &read)
                .await
                .unwrap(),
            "one"
        );
    }
    assert_eq!(
        cache
            .resolve(&http, "other".into(), &url, &read)
            .await
            .unwrap(),
        "two"
    );
    assert_eq!(
        cache
            .resolve(&http, "issuer".into(), &url, &json!({"scope":"write"}))
            .await
            .unwrap(),
        "three"
    );
    assert_eq!(register(&http, &url, &read).await, Err(REGISTRATION));
    assert_eq!(server.join().unwrap().len(), 4);
}

#[test]
fn drive_editor_access_is_optional() {
    for enable in [false, true] {
        for write in [false, true] {
            let (_, flow) = google(
                Provider::GoogleDrive,
                BrowserOptions {
                    client_id: "demo.apps.googleusercontent.com".into(),
                    editors: enable,
                    write,
                    ..Default::default()
                },
                "demo".into(),
            )
            .unwrap();
            for scope in ["documents", "spreadsheets", "presentations"] {
                assert_eq!(flow.scopes.contains(&format!("/{scope}.readonly")), enable);
                assert_eq!(
                    flow.scopes.split_whitespace().any(|s| s.ends_with(scope)),
                    enable && write
                );
            }
        }
    }
}

#[tokio::test]
#[ignore = "Reads public OAuth metadata only, without registering or authenticating"]
async fn live_public_registration_metadata() {
    let mut checks = tokio::task::JoinSet::new();
    for provider in Provider::ALL {
        let Some(service) = service(provider) else {
            continue;
        };
        checks.spawn(async move {
            let http = Client::http().unwrap();
            let result = service.discover(&http).await.and_then(|doc| {
                service
                    .prepare(
                        doc,
                        BrowserOptions {
                            register: true,
                            ..Default::default()
                        },
                    )
                    .map(|_| ())
            });
            (provider, result)
        });
    }
    let mut failed = Vec::new();
    while let Some(result) = checks.join_next().await {
        let (provider, status) = result.unwrap();
        println!("{} {status:?}", provider.key());
        if status.is_err() {
            failed.push(provider);
        }
    }
    assert!(failed.is_empty(), "{failed:?}");
}
