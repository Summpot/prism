use super::*;

fn profile() -> GitHubUser {
    GitHubUser {
        id: 41,
        login: "Alice".into(),
        name: Some("Alice Example".into()),
        avatar_url: None,
    }
}

fn manager(github: GitHubOAuthConfig) -> AuthManager {
    AuthManager::new(
        AuthConfig {
            github: Some(github),
            ..Default::default()
        },
        None,
    )
}

#[tokio::test]
async fn allowlist_is_checked_before_user_or_organization_admin_membership() {
    let auth = manager(GitHubOAuthConfig {
        allowed_users: vec!["other".into()],
        allowed_orgs: vec!["Allowed".into()],
        admin_users: vec!["ALICE".into()],
        ..Default::default()
    });
    let err = auth
        .on_oauth_success(profile(), &[], "test", None)
        .await
        .unwrap_err();
    assert_eq!(
        err.to_string(),
        "User 'Alice' is not in allowed users or orgs"
    );
    assert!(auth.list_users().await.is_empty());
    assert!(auth.list_tokens(None).await.is_empty());

    let (user, _, token) = auth
        .on_oauth_success(profile(), &["allowed".into()], "test", None)
        .await
        .unwrap();
    assert_eq!(user.role, UserRole::Admin);
    assert_eq!(user.service_rules, ["*"]);
    assert_eq!(token.token_type, TokenType::Admin);

    let auth = manager(GitHubOAuthConfig {
        allowed_users: vec!["alice".into()],
        admin_orgs: vec!["TEAM".into()],
        ..Default::default()
    });
    let (first, _, _) = auth
        .on_oauth_success(profile(), &[], "first", None)
        .await
        .unwrap();
    assert_eq!(first.role, UserRole::Member);
    let (again, _, _) = auth
        .on_oauth_success(profile(), &["team".into()], "again", None)
        .await
        .unwrap();
    assert_eq!(again.role, UserRole::Admin);
}

#[tokio::test]
async fn existing_roles_and_restricted_rules_override_the_default_role() {
    let auth = manager(GitHubOAuthConfig {
        default_role: "ADMIN".into(),
        ..Default::default()
    });
    let (first, _, _) = auth
        .on_oauth_success(profile(), &[], "new", None)
        .await
        .unwrap();
    assert_eq!(first.role, UserRole::Admin);
    for role in [UserRole::Member, UserRole::Disabled] {
        auth.update_user_access(&first.id, role, Vec::new())
            .await
            .unwrap()
            .unwrap();
        let mut refreshed = profile();
        refreshed.name = Some("Changed".into());
        let (user, raw, token) = auth
            .on_oauth_success(refreshed, &[], "existing", None)
            .await
            .unwrap();
        assert_eq!(user.created_at_unix_ms, first.created_at_unix_ms);
        assert_eq!(user.display_name.as_deref(), Some("Changed"));
        assert_eq!(user.role, role);
        assert!(user.service_rules.is_empty());
        assert_eq!(token.token_type, TokenType::Client);
        assert_eq!(
            auth.verify_token(&raw).await.is_some(),
            role != UserRole::Disabled
        );
    }
}

#[tokio::test]
async fn provider_presence_and_startup_readiness_are_distinct() {
    let auth = manager(GitHubOAuthConfig {
        enabled: true,
        ..Default::default()
    });
    assert!(!auth.config.is_auth_configured());
    assert!(auth.is_auth_enabled().await);
    let auth = AuthManager::new(AuthConfig::default(), None);
    assert!(!auth.is_auth_enabled().await);
    auth.create_admin_token("test", "test").await.unwrap();
    assert!(auth.is_auth_enabled().await);
}
