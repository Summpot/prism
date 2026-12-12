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
