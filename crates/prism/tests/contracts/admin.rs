use std::{path::PathBuf, sync::Arc};

use prism_native::prism::{
    admin::{AdminAuth, AdminState, serve_listener_with_shutdown},
    auth::{AuthConfig, AuthManager, GitHubOAuthConfig},
    control::{ControlCallContext, ControlHandler, ControlMethod, ControlPayload},
    telemetry::{OptimizerStatsRegistry, ReloadSignal, SessionRegistry},
};
use reqwest::{Client, StatusCode};
use serde_json::{Value, json};
use tokio::{net::TcpListener, sync::watch};

pub(super) fn admin() -> AdminState {
    AdminState {
        sessions: Arc::new(SessionRegistry::new()),
        optimizer: Arc::new(OptimizerStatsRegistry::new()),
        config_path: PathBuf::from("prism.toml"),
        reload_tx: watch::channel(ReloadSignal::new()).0,
        tunnel: None,
        auth: AdminAuth {
            panel_token: Some("test-panel".into()),
        },
        client: None,
        auth_manager: None,
        storage: None,
    }
}

pub(super) async fn serve(state: AdminState) -> (String, watch::Sender<bool>) {
    let (tx, rx) = watch::channel(false);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(serve_listener_with_shutdown(listener, state, rx));
    (base, tx)
}

#[tokio::test]
async fn http_gate_keeps_read_and_mutation_errors_distinct() {
    let state = admin();
    let reload = state.reload_tx.subscribe();
    let (base, _shutdown) = serve(state).await;
    let http = Client::builder().no_proxy().build().unwrap();

    for path in [
        "/config",
        "/conns",
        "/stats/optimizer",
        "/auth/users",
        "/managed/users",
        "/client/config",
        "/middlewares",
    ] {
        let response = http.get(format!("{base}{path}")).send().await.unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED, "{path}");
        assert_eq!(
            response.json::<Value>().await.unwrap(),
            json!({"error": "missing Authorization header"})
        );
    }
    for (req, message) in [
        (
            http.get(format!("{base}/conns")),
            "panel authentication required",
        ),
        (http.post(format!("{base}/reload")), "invalid bearer token"),
    ] {
        let denied = req.bearer_auth("invalid").send().await.unwrap();
        assert_eq!(denied.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(
            denied.json::<Value>().await.unwrap(),
            json!({"error": message})
        );
    }
    assert!(!reload.has_changed().unwrap());
    let session = http
        .get(format!("{base}/auth/session"))
        .bearer_auth("test-panel")
        .send()
        .await
        .unwrap()
        .json::<Value>()
        .await
        .unwrap();
    assert_eq!(session["display_name"], "System Admin");
    assert_eq!(session["is_admin"], true);
    let accepted = http
        .post(format!("{base}/reload"))
        .bearer_auth("test-panel")
        .send()
        .await
        .unwrap();
    assert_eq!(accepted.status(), StatusCode::OK);
    assert_eq!(
        accepted.json::<Value>().await.unwrap(),
        json!({"seq": reload.borrow().seq})
    );
    assert!(reload.has_changed().unwrap());
}

#[tokio::test]
async fn oauth_shares_providers_but_preserves_transport_state_rules() {
    let mut state = admin();
    let manager = Arc::new(AuthManager::new(
        AuthConfig {
            mode: "hybrid".into(),
            github: Some(GitHubOAuthConfig {
                enabled: true,
                client_id: "client".into(),
                redirect_uri: Some("https://example.org/callback".into()),
                ..Default::default()
            }),
            ..Default::default()
        },
        None,
    ));
    state.auth_manager = Some(manager.clone());
    let ctx = ControlCallContext {
        identity: None,
        features: state.features(),
    };
    let (base, _shutdown) = serve(state.clone()).await;
    let http = Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();

    let providers = http
        .get(format!("{base}/auth/providers"))
        .send()
        .await
        .unwrap()
        .json::<Value>()
        .await
        .unwrap();
    assert_eq!(
        providers,
        json!({"github_enabled": true, "github_client_id": "client", "mode": "hybrid", "providers": ["github"]})
    );
    assert_eq!(
        state
            .dispatch(ControlMethod::AuthProviders, &ctx)
            .await
            .unwrap()
            .to_json_value(),
        providers
    );
    let login = http
        .get(format!("{base}/auth/github/login?state=supplied"))
        .send()
        .await
        .unwrap()
        .json::<Value>()
        .await
        .unwrap();
    let url = url::Url::parse(login["url"].as_str().unwrap()).unwrap();
    let issued = url.query_pairs().find(|(key, _)| key == "state").unwrap().1;
    assert!(!issued.is_empty());
    assert_ne!(issued, "supplied");
    assert!(manager.verify_and_consume_oauth_state(&issued).await);
    assert!(!manager.verify_and_consume_oauth_state(&issued).await);

    let redirect = http
        .get(format!("{base}/auth/github/login?state=supplied"))
        .header("accept", "text/html")
        .send()
        .await
        .unwrap();
    assert_eq!(redirect.status(), StatusCode::TEMPORARY_REDIRECT);
    let location = url::Url::parse(redirect.headers()["location"].to_str().unwrap()).unwrap();
    let redirected = location
        .query_pairs()
        .find(|(key, _)| key == "state")
        .unwrap()
        .1;
    assert_ne!(issued, redirected);
    assert_ne!(redirected, "supplied");
    assert!(manager.verify_and_consume_oauth_state(&redirected).await);

    let response = http
        .post(format!("{base}/auth/github/exchange"))
        .json(&json!({"code": "unused"}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert!(response.text().await.unwrap().contains("CSRF protection"));

    let result = state
        .dispatch(
            ControlMethod::AuthGithubLogin {
                state: Some("in+band".into()),
            },
            &ctx,
        )
        .await
        .unwrap();
    let ControlPayload::AuthGithubLogin { url } = result else {
        panic!("unexpected login response")
    };
    assert!(url.contains("state=in%2Bband&redirect_uri=https://example.org/callback"));
    assert!(manager.verify_and_consume_oauth_state("in+band").await);
}

#[tokio::test]
async fn member_sessions_match_across_transports_without_granting_panel_access() {
    use prism_native::prism::auth::{UserRecord, UserRole};

    let mut state = admin();
    let auth = Arc::new(AuthManager::new(AuthConfig::default(), None));
    auth.upsert_user(UserRecord {
        id: "member".into(),
        username: "alice".into(),
        display_name: Some("Alice".into()),
        avatar_url: Some("https://example.org/member.png".into()),
        role: UserRole::Member,
        service_rules: vec!["site-*".into()],
        created_at_unix_ms: 1,
        last_login_unix_ms: 2,
    })
    .await
    .unwrap();
    let (token, _) = auth
        .create_client_token("member", "test", None)
        .await
        .unwrap();
    state.auth_manager = Some(auth);
    let (base, _shutdown) = serve(state.clone()).await;
    let http = Client::builder().no_proxy().build().unwrap();

    let member = state.authenticate(&token).await.unwrap();
    let context = ControlCallContext {
        identity: Some(member),
        features: state.features(),
    };
    let from_rpc = state
        .dispatch(ControlMethod::AuthSession, &context)
        .await
        .unwrap()
        .to_json_value();
    let from_http = http
        .get(format!("{base}/auth/session"))
        .bearer_auth(&token)
        .send()
        .await
        .unwrap()
        .json::<Value>()
        .await
        .unwrap();
    assert_eq!(from_rpc, from_http);
    assert_eq!(
        from_http,
        json!({
            "authenticated":true, "user_id":"member", "username":"alice", "display_name":"Alice",
            "avatar_url":"https://example.org/member.png", "role":"member",
            "service_rules":["site-*"], "is_admin":false
        })
    );
    for request in [
        http.get(format!("{base}/config")),
        http.post(format!("{base}/reload")),
    ] {
        assert_eq!(
            request.bearer_auth(&token).send().await.unwrap().status(),
            StatusCode::UNAUTHORIZED
        );
    }
    let panel = ControlCallContext {
        identity: Some(state.authenticate("test-panel").await.unwrap()),
        features: state.features(),
    };
    let panel_session = state
        .dispatch(ControlMethod::AuthSession, &panel)
        .await
        .unwrap()
        .to_json_value();
    assert!(panel_session["display_name"].is_null());
    assert_eq!(panel_session["is_admin"], true);
    assert_eq!(
        state.authenticate(" ").await.unwrap_err().message,
        "missing token"
    );
}

#[tokio::test]
async fn manager_panel_sessions_do_not_use_the_http_fallback_display_name() {
    let mut state = admin();
    state.auth_manager = Some(Arc::new(AuthManager::new(
        AuthConfig {
            panel_token: Some(" test-panel ".into()),
            ..Default::default()
        },
        None,
    )));
    let (base, _shutdown) = serve(state.clone()).await;
    let http = Client::builder().no_proxy().build().unwrap();

    for (header, token) in [
        ("Bearer    test-panel", Some(" test-panel ")),
        ("bearer test-panel", None),
        ("Bearer unknown", None),
    ] {
        let identity = match token {
            Some(raw) => Some(state.authenticate(raw).await.unwrap()),
            None => None,
        };
        let ctx = ControlCallContext {
            identity,
            features: state.features(),
        };
        let rpc = state
            .dispatch(ControlMethod::AuthSession, &ctx)
            .await
            .unwrap()
            .to_json_value();
        let response = http
            .get(format!("{base}/auth/session"))
            .header("Authorization", header)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let session = response.json::<Value>().await.unwrap();
        assert_eq!(rpc, session);
        assert_eq!(session["authenticated"], token.is_some());
        assert_eq!(session["is_admin"], token.is_some());
        assert!(session["display_name"].is_null());
        if token.is_some() {
            assert_eq!(session["user_id"], "panel_admin");
            assert_eq!(session["username"], "Panel Admin");
            assert_eq!(session["service_rules"], json!(["*"]));
        }
    }
}

#[tokio::test]
async fn callback_escapes_deep_links_and_provider_errors_with_restrictive_headers() {
    let (base, _shutdown) = serve(admin()).await;
    let http = Client::builder().no_proxy().build().unwrap();
    for (query, expected) in [
        (
            "code=a%26b%22%3C&state=x%2By",
            "prism://auth/callback?code=a%26b%22%3C&amp;state=x%2By",
        ),
        (
            "error=fallback&error_description=%3Cbad%3E%26",
            "<p>&lt;bad&gt;&amp;</p>",
        ),
    ] {
        let response = http
            .get(format!("{base}/auth/github/callback?{query}"))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let headers = response.headers();
        assert_eq!(headers["content-type"], "text/html; charset=utf-8");
        assert_eq!(headers["x-content-type-options"], "nosniff");
        assert_eq!(headers["x-frame-options"], "DENY");
        assert_eq!(
            headers["content-security-policy"],
            "default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; frame-ancestors 'none';"
        );
        let html = response.text().await.unwrap();
        assert!(html.contains(expected));
        if query.starts_with("code=") {
            assert!(html.contains("data-code=\"a&amp;b&quot;&lt;\""));
        }
    }
}

#[tokio::test]
async fn login_errors_and_provider_discovery_match_across_transports() {
    let http = Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();
    for (manager, message) in [
        (None, "auth manager not configured"),
        (
            Some(Arc::new(AuthManager::new(AuthConfig::default(), None))),
            "GitHub OAuth not enabled",
        ),
    ] {
        let mut state = admin();
        state.auth_manager = manager;
        let ctx = ControlCallContext {
            identity: None,
            features: state.features(),
        };
        let (base, _shutdown) = serve(state.clone()).await;
        let providers = http
            .get(format!("{base}/auth/providers"))
            .send()
            .await
            .unwrap()
            .json::<Value>()
            .await
            .unwrap();
        assert_eq!(
            providers,
            state
                .dispatch(ControlMethod::AuthProviders, &ctx)
                .await
                .unwrap()
                .to_json_value()
        );
        assert_eq!(providers["github_enabled"], false);
        assert_eq!(providers["providers"], json!([]));
        let error = state
            .dispatch(ControlMethod::AuthGithubLogin { state: None }, &ctx)
            .await
            .unwrap_err();
        assert_eq!(error.message, message);
        assert_eq!(error.http_status(), 400);
        let denied = http
            .get(format!("{base}/auth/github/login"))
            .send()
            .await
            .unwrap();
        assert_eq!(denied.status(), StatusCode::BAD_REQUEST);
        assert_eq!(
            denied.json::<Value>().await.unwrap(),
            json!({"error":message})
        );
    }
}
