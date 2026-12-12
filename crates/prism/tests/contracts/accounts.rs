use super::admin::{admin, serve};
use prism_native::prism::{
    auth::{AuthConfig, AuthManager, TokenType, UserRecord, UserRole},
    control::{ControlCallContext, ControlHandler, ControlMethod},
    storage::StorageEngine,
};
use reqwest::{Client, StatusCode};
use serde_json::{Value, json};
use std::sync::Arc;

#[tokio::test]
async fn account_aliases_preserve_profile_fields_and_token_kinds() {
    let dir = tempfile::tempdir().unwrap();
    let storage = Arc::new(StorageEngine::open(&dir.path().join("accounts.redb")).unwrap());
    let manager = Arc::new(AuthManager::new(
        AuthConfig::default(),
        Some(storage.clone()),
    ));
    manager
        .upsert_user(UserRecord {
            id: "member".into(),
            username: "alice".into(),
            display_name: Some("Alice".into()),
            avatar_url: None,
            role: UserRole::Member,
            service_rules: vec!["web".into()],
            created_at_unix_ms: 10,
            last_login_unix_ms: 12,
        })
        .await
        .unwrap();
    let mut state = admin();
    state.auth_manager = Some(manager);
    let ctx = ControlCallContext {
        identity: Some(state.authenticate("test-panel").await.unwrap()),
        features: state.features(),
    };
    let (base, _shutdown) = serve(state.clone()).await;
    let http = Client::builder().no_proxy().build().unwrap();

    let updated = http
        .put(format!("{base}/managed/users/member"))
        .bearer_auth("test-panel")
        .json(&json!({"role":"disabled"}))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json::<Value>()
        .await
        .unwrap();
    assert_eq!(updated["service_rules"], json!([]));
    assert_eq!(updated["role"], "disabled");
    let restored = state
        .dispatch(
            ControlMethod::PutAuthUser {
                user_id: "member".into(),
                role: UserRole::Member,
                service_rules: vec!["site-*".into()],
            },
            &ctx,
        )
        .await
        .unwrap()
        .to_json_value();
    assert_eq!(restored["display_name"], "Alice");
    assert_eq!(restored["last_login_unix_ms"], 12);
    assert_eq!(restored["created_at_unix_ms"], 10);
    for prefix in ["auth", "managed"] {
        let users = http
            .get(format!("{base}/{prefix}/users"))
            .bearer_auth("test-panel")
            .send()
            .await
            .unwrap()
            .json::<Value>()
            .await
            .unwrap();
        assert_eq!(users, json!([restored]));
    }
    let persisted = AuthManager::new(AuthConfig::default(), Some(storage))
        .get_user("member")
        .await
        .unwrap();
    assert_eq!(persisted.service_rules, ["site-*"]);
    assert_eq!(persisted.role, UserRole::Member);

    let token = http
        .post(format!("{base}/auth/tokens"))
        .bearer_auth("test-panel")
        .json(&json!({"user_id":"member", "name":"test","token_type":"admin"}))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json::<Value>()
        .await
        .unwrap();
    assert_eq!(token["token"]["token_type"], "client");
    let generated = state
        .dispatch(
            ControlMethod::AuthCreateToken {
                user_id: "member".into(),
                name: "connector".into(),
                token_type: TokenType::Connector,
                expires_in_days: None,
            },
            &ctx,
        )
        .await
        .unwrap()
        .to_json_value();
    assert_eq!(generated["token"]["token_type"], "connector");
    let id = token["token"]["id"].as_str().unwrap();
    let revoked = state
        .dispatch(
            ControlMethod::AuthRevokeToken {
                token_id: id.into(),
            },
            &ctx,
        )
        .await
        .unwrap()
        .to_json_value();
    assert_eq!(revoked, json!({"revoked":true}));
    let again = http
        .delete(format!("{base}/auth/tokens/{id}"))
        .bearer_auth("test-panel")
        .send()
        .await
        .unwrap();
    assert_eq!(again.status(), StatusCode::OK);
    assert_eq!(
        again.json::<Value>().await.unwrap(),
        json!({"revoked":false})
    );
}

#[tokio::test]
async fn missing_users_and_missing_manager_keep_distinct_errors() {
    for (auth, message) in [
        (None, "auth manager not configured"),
        (
            Some(Arc::new(AuthManager::new(AuthConfig::default(), None))),
            "user not found",
        ),
    ] {
        let mut state = admin();
        state.auth_manager = auth;
        let ctx = ControlCallContext {
            identity: Some(state.authenticate("test-panel").await.unwrap()),
            features: state.features(),
        };
        let (base, _shutdown) = serve(state.clone()).await;
        let http = Client::builder().no_proxy().build().unwrap();
        let response = http
            .put(format!("{base}/auth/users/missing"))
            .bearer_auth("test-panel")
            .json(&json!({"role":"member","service_rules":[]}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        assert_eq!(
            response.json::<Value>().await.unwrap(),
            json!({"error":message})
        );
        let error = state
            .dispatch(
                ControlMethod::PutAuthUser {
                    user_id: "missing".into(),
                    role: UserRole::Member,
                    service_rules: Vec::new(),
                },
                &ctx,
            )
            .await
            .unwrap_err();
        assert_eq!(error.http_status(), 404);
        assert_eq!(error.message, message);
    }
}
