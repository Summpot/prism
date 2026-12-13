use prism_native::prism::control::{
    CONTROL_PROTO_V1, ControlMethod, ControlMsg, Envelope, FEATURE_AUTH, FEATURE_CLOSE_CONNECTION,
    FEATURE_EVENTS, FEATURE_MIDDLEWARE, FEATURE_PANEL, FEATURE_RPC,
};
use serde_json::json;

#[test]
fn v1_method_tags_features_and_session_policy() {
    // Postcard uses enum positions. Keep v1 tags stable even if declarations move.
    let payload = json!({
        "code": "test", "token": "test", "token_id": "id", "user_id": "id",
        "id": "s1", "name": "test", "role": "member", "config": {}
    });
    for (name, tag, feature, protected) in [
        ("health", 0, FEATURE_RPC, false),
        ("config_path", 1, FEATURE_PANEL, true),
        ("connections", 2, FEATURE_PANEL, true),
        ("tunnel_services", 3, FEATURE_PANEL, true),
        ("optimizer_stats", 4, FEATURE_PANEL, true),
        ("reload", 5, FEATURE_PANEL, true),
        ("auth.providers", 6, FEATURE_AUTH, false),
        ("auth.github.login", 7, FEATURE_AUTH, false),
        ("auth.github.exchange", 8, FEATURE_AUTH, false),
        ("auth.session", 9, FEATURE_AUTH, false),
        ("auth.tokens.list", 10, FEATURE_AUTH, true),
        ("auth.tokens.create", 11, FEATURE_AUTH, true),
        ("auth.tokens.revoke", 12, FEATURE_AUTH, true),
        ("auth.users", 13, FEATURE_AUTH, true),
        ("managed.users", 13, FEATURE_AUTH, true),
        ("auth.user.put", 14, FEATURE_AUTH, true),
        ("managed.user.put", 14, FEATURE_AUTH, true),
        ("middlewares.list", 15, FEATURE_MIDDLEWARE, true),
        ("middlewares.schema", 16, FEATURE_MIDDLEWARE, true),
        ("middlewares.config", 17, FEATURE_MIDDLEWARE, true),
        ("middlewares.config.put", 18, FEATURE_MIDDLEWARE, true),
        ("middlewares.config.reset", 19, FEATURE_MIDDLEWARE, true),
        ("subscribe", 20, FEATURE_EVENTS, true),
        ("authenticate", 21, FEATURE_AUTH, false),
        ("connections.close", 22, FEATURE_CLOSE_CONNECTION, true),
    ] {
        let method = ControlMethod::from_rpc(name, &payload).unwrap();
        assert_eq!(method.feature(), feature, "{name}");
        assert_eq!(method.requires_session(), protected, "{name}");
        assert_eq!(postcard::to_allocvec(&method).unwrap()[0], tag, "{name}");
    }
    let request = ControlMsg::Request {
        id: 7,
        method: ControlMethod::Reload,
    };
    let frame = Envelope {
        proto: CONTROL_PROTO_V1,
        msg: postcard::to_allocvec(&request).unwrap(),
    };
    assert_eq!(postcard::to_allocvec(&frame).unwrap(), [1, 3, 3, 7, 5]);
}

#[test]
fn desktop_session_json() {
    use prism_native::prism::control::{AuthSessionSnapshot, ControlPayload};
    let session = AuthSessionSnapshot {
        authenticated: true,
        user_id: Some("u17".into()),
        username: Some("test-user".into()),
        display_name: Some("Test User".into()),
        avatar_url: None,
        role: Some("admin".into()),
        service_rules: vec!["sandbox-*".into()],
        is_admin: true,
    };
    let fixture = include_str!("../../../../tests/contracts/auth_session.json");
    let expected: serde_json::Value = serde_json::from_str(fixture).unwrap();
    assert_eq!(
        ControlPayload::AuthSession(session).to_json_value(),
        expected
    );
}

#[test]
fn management_parameters_round_trip_on_the_typed_control_wire() {
    use prism_native::prism::auth::{TokenType, UserRole};
    use std::collections::HashMap;

    let cases: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../tests/contracts/admin_requests.json"
    ))
    .unwrap();
    let method = |name: &str| {
        let request = ControlMethod::from_rpc(name, &cases[name]).unwrap();
        let encoded = postcard::to_allocvec(&request).unwrap();
        let decoded: ControlMethod = postcard::from_bytes(&encoded).unwrap();
        assert_eq!(decoded, request);
        decoded
    };
    assert_eq!(
        method("auth.tokens.create"),
        ControlMethod::AuthCreateToken {
            name: "build".into(),
            user_id: "user-a".into(),
            token_type: TokenType::Connector,
            expires_in_days: Some(14)
        }
    );
    assert_eq!(
        method("auth.user.put"),
        ControlMethod::PutAuthUser {
            user_id: "user-a".into(),
            role: UserRole::Member,
            service_rules: vec!["site-*".into(), "tools".into()]
        }
    );
    assert_eq!(
        method("auth.github.exchange"),
        ControlMethod::AuthGithubExchange {
            code: "abc123".into(),
            device_id: Some("prism_dev_test".into())
        }
    );
    assert_eq!(
        method("middlewares.config.put"),
        ControlMethod::PutMiddlewareConfig {
            name: "example".into(),
            config: HashMap::from([
                ("limit".into(), json!("256")),
                ("enabled".into(), json!("true"))
            ])
        }
    );
}
