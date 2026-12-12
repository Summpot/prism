use std::sync::Arc;

use super::*;
use crate::prism::auth::{AuthConfig, UserRecord};

#[tokio::test]
async fn test_token_generation_and_verification() {
    let auth = AuthManager::new(AuthConfig::default(), None);

    // Add a member user
    let user = UserRecord {
        id: "user_1".into(),
        username: "alice".into(),
        display_name: Some("Alice".into()),
        avatar_url: None,
        role: UserRole::Member,
        service_rules: vec!["minecraft-*".into(), "web".into()],
        created_at_unix_ms: now_unix_ms(),
        last_login_unix_ms: now_unix_ms(),
    };
    auth.upsert_user(user).await.unwrap();

    // Create client token
    let (raw_token, record) = auth
        .create_client_token("user_1", "Alice Laptop", None)
        .await
        .unwrap();
    assert!(raw_token.starts_with("prism_cl_"));
    assert_eq!(record.user_id, "user_1");

    // Verify token
    let ident = auth.verify_token(&raw_token).await.expect("valid token");
    assert_eq!(ident.username, "alice");
    assert_eq!(ident.role, UserRole::Member);
    assert!(!ident.is_admin);

    // Check ACL matching
    assert!(ident.can_access_service("minecraft-survival"));
    assert!(ident.can_access_service("minecraft-bedrock"));
    assert!(ident.can_access_service("web"));
    assert!(!ident.can_access_service("internal-db"));
    assert!(!ident.can_access_service("ssh"));

    // Revoke token
    assert!(auth.revoke_token(&record.id).await);
    assert!(auth.verify_token(&raw_token).await.is_none());
}

#[tokio::test]
async fn test_legacy_token_fallback() {
    let mut cfg = AuthConfig::default();
    cfg.legacy_token = Some("my-legacy-secret".into());
    let auth = AuthManager::new(cfg, None);

    let ident = auth
        .verify_token("my-legacy-secret")
        .await
        .expect("matches legacy token");
    assert!(ident.is_admin);
    assert!(ident.can_access_service("anything"));

    assert!(auth.verify_token("wrong-secret").await.is_none());
}

#[tokio::test]
async fn test_device_token_rotation_and_redb_persist() {
    let dir = tempfile::tempdir().unwrap();
    let storage_path = dir.path().join("prism.redb");
    let storage = Arc::new(crate::prism::storage::StorageEngine::open(&storage_path).unwrap());

    let auth = AuthManager::new(AuthConfig::default(), Some(storage.clone()));
    let user = UserRecord {
        id: "user_1".into(),
        username: "alice".into(),
        display_name: None,
        avatar_url: None,
        role: UserRole::Member,
        service_rules: vec!["*".into()],
        created_at_unix_ms: now_unix_ms(),
        last_login_unix_ms: now_unix_ms(),
    };
    auth.upsert_user(user).await.unwrap();

    let (tok1, rec1) = auth
        .issue_session_token(
            "user_1",
            TokenType::Client,
            "Alice PC",
            Some("prism_dev_aaa"),
            Some(90),
        )
        .await
        .unwrap();
    assert!(rec1.expires_at_unix_ms.is_some());
    assert_eq!(rec1.device_id.as_deref(), Some("prism_dev_aaa"));

    let (tok2, rec2) = auth
        .issue_session_token(
            "user_1",
            TokenType::Client,
            "Alice PC",
            Some("prism_dev_aaa"),
            Some(90),
        )
        .await
        .unwrap();
    assert_ne!(tok1, tok2);
    assert!(auth.verify_token(&tok1).await.is_none());
    assert!(auth.verify_token(&tok2).await.is_some());

    let (tok_b, _) = auth
        .issue_session_token(
            "user_1",
            TokenType::Client,
            "Alice Laptop",
            Some("prism_dev_bbb"),
            Some(90),
        )
        .await
        .unwrap();
    assert!(auth.verify_token(&tok2).await.is_some());
    assert!(auth.verify_token(&tok_b).await.is_some());

    drop(auth);
    let reloaded = AuthManager::new(AuthConfig::default(), Some(storage));
    assert!(reloaded.verify_token(&tok2).await.is_some());
    assert!(reloaded.verify_token(&tok_b).await.is_some());
    assert!(reloaded.get_user("user_1").await.is_some());
    assert_eq!(reloaded.list_tokens(Some("user_1")).await.len(), 2);
    assert_eq!(rec2.user_id, "user_1");
}

#[tokio::test]
async fn issuance_preserves_legacy_admin_and_session_metadata() {
    let auth = AuthManager::new(AuthConfig::default(), None);
    let (legacy, initial) = auth.create_admin_token("owner", "old").await.unwrap();
    assert!(legacy.starts_with("prism_adm_"));
    assert_eq!(initial.token_type, TokenType::Admin);
    assert_eq!(initial.last_used_unix_ms, 0);
    assert!(initial.expires_at_unix_ms.is_none());
    assert!(initial.device_id.is_none());
    assert_eq!(initial.service_rules, Some(vec!["*".into()]));
    assert_eq!(initial.token_hash, hash_token(&legacy));

    for (kind, prefix) in [
        (TokenType::Admin, "prism_adm_"),
        (TokenType::Client, "prism_cl_"),
        (TokenType::Connector, "prism_cn_"),
    ] {
        let (raw, row) = auth
            .issue_session_token("owner", kind, " named ", Some("  "), Some(2))
            .await
            .unwrap();
        assert!(raw.starts_with(prefix));
        assert_eq!(row.token_hash, hash_token(&raw));
        assert_eq!(row.id, format!("tok_{}", &row.token_hash[..12]));
        assert_eq!(row.token_type, kind);
        assert_eq!(row.user_id, "owner");
        assert_eq!(row.name, " named ");
        assert_eq!(row.device_id, None);
        assert_eq!(row.last_used_unix_ms, row.created_at_unix_ms);
        assert_eq!(
            row.expires_at_unix_ms,
            Some(row.created_at_unix_ms + 172_800_000)
        );
        let rules = (kind == TokenType::Admin).then(|| vec!["*".to_owned()]);
        assert_eq!(row.service_rules, rules);
        let saved = auth.list_tokens(Some("owner")).await;
        assert!(saved.iter().any(|t| t.token_hash == row.token_hash));
        let json = serde_json::to_string(&saved).unwrap();
        assert!(!json.contains(&raw));
        assert!(!json.contains(&legacy));
    }
    assert_eq!(auth.list_tokens(None).await.len(), 4);
    assert!(auth.revoke_token(&initial.id).await);
    assert!(!auth.revoke_token(&initial.id).await);
    assert_eq!(auth.list_tokens(Some("owner")).await.len(), 3);
}
