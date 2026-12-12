use prism_native::prism::auth::{
    AuthConfig, AuthIdentity, GitHubOAuthConfig, PersistedAuthState, UserRole,
};
use serde_json::json;

#[test]
fn old_identity_defaults_are_preserved_without_broadening_explicit_restrictions() {
    let old_user = json!({
        "id":"one", "username":"local", "role":"member",
        "created_at_unix_ms":1, "last_login_unix_ms":2
    });
    let mut restricted = old_user.clone();
    restricted["id"] = "two".into();
    restricted["service_rules"] = json!([]);
    let old: PersistedAuthState = serde_json::from_value(json!({
        "users":{"one":old_user, "two":restricted}
    }))
    .unwrap();
    assert_eq!(old.schema_version, 1);
    assert!(old.tokens.is_empty());
    assert_eq!(old.users["one"].service_rules, ["*"]);
    assert!(old.users["two"].service_rules.is_empty());

    let disabled = AuthIdentity {
        user_id: "two".into(),
        username: "local".into(),
        role: UserRole::Disabled,
        service_rules: vec!["*".into()],
        is_admin: true,
    };
    assert!(!disabled.can_access_service("example"));
}

#[test]
fn debug_output_omits_all_three_configured_secrets() {
    let cfg = AuthConfig {
        panel_token: Some("panel-private".into()),
        legacy_token: Some("legacy-private".into()),
        github: Some(GitHubOAuthConfig {
            enabled: true,
            client_id: "public-id".into(),
            client_secret: "oauth-private".into(),
            ..Default::default()
        }),
        ..Default::default()
    };
    let output = format!("{cfg:?}");
    assert!(output.contains("public-id"));
    assert!(!output.contains("private"));
    assert!(cfg.is_auth_configured());
}
