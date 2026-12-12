use prism_native::prism::{
    admin::{ClientProfile, SaveConfigRequest, StartClientRequest},
    storage::{ClientAppSettings, ClientConfigPatch, ClientConfigState},
};
use serde_json::json;

#[test]
fn old_profiles_and_http_start_have_the_same_connection_defaults() {
    let profile: ClientProfile = serde_json::from_value(json!({
        "id": "p", "name": "old", "server_addr": "localhost:7000"
    }))
    .unwrap();
    let request: StartClientRequest = serde_json::from_value(json!({
        "server_addr": "localhost:7000"
    }))
    .unwrap();
    assert_eq!(profile.transport, "quic");
    assert_eq!(profile.listen_addr, "127.0.0.1:25565");
    assert!(profile.fake_lan_broadcast);
    assert!(profile.auth_token.is_empty());
    assert_eq!(profile.transport, request.transport);
    assert_eq!(profile.listen_addr, request.listen_addr);
    assert_eq!(profile.fake_lan_broadcast, request.fake_lan_broadcast);
    assert_eq!(request.motd_prefix, "[Prism] ");
    assert!(request.optimizer.is_none());
}

#[test]
fn old_settings_inherit_global_defaults_and_preserve_explicit_false() {
    let settings: ClientAppSettings = serde_json::from_str(r#"{"auto_connect":false}"#).unwrap();
    assert!(!settings.auto_connect);
    assert!(settings.auto_connect_panel && settings.auto_check_update);
    assert!(!settings.autostart && settings.silent_autostart);
    assert_eq!(settings.update_channel, "release");
    assert!(settings.optimizer_enabled && settings.optimizer_adaptive_flush);
    assert_eq!(settings.optimizer_zstd_level, 3);
    assert_eq!(settings.optimizer_flush_interval_ms, 20);
    assert_eq!(settings.optimizer_buffer_threshold, 65536);
}

#[test]
fn partial_patches_preserve_tokens_and_bound_optimizer_settings() {
    let original = ClientConfigState {
        auth_token: "original".into(),
        update_channel: "dev".into(),
        expires_at: Some(42),
        ..Default::default()
    };
    for token in [None, Some(""), Some("   "), Some("***inal")] {
        let mut active = original.clone();
        let patch = ClientConfigPatch {
            profile_name: Some(String::new()),
            auth_token: token.map(str::to_string),
            update_channel: Some(" ".into()),
            ..Default::default()
        };
        assert!(!patch.is_empty());
        active.apply_patch(&patch);
        assert_eq!(active, original);
    }

    let request: SaveConfigRequest = serde_json::from_value(json!({
        "active_config": {
            "optimizer_enabled": false,
            "optimizer_zstd_level": 23,
            "optimizer_flush_interval_ms": 0,
            "optimizer_buffer_threshold": 99999999
        }
    }))
    .unwrap();
    let mut active = original.clone();
    active.apply_patch(&request.active_config.unwrap());
    assert_eq!(
        active,
        ClientConfigState {
            optimizer_enabled: false,
            optimizer_zstd_level: 22,
            optimizer_flush_interval_ms: 1,
            optimizer_buffer_threshold: 16 * 1024 * 1024,
            ..original
        }
    );
    assert!(ClientConfigPatch::default().is_empty());
}

#[test]
fn flat_state_and_patch_keep_field_order_and_isolated_updates() {
    // Fixed independent samples for both the JSON order and the desktop record.
    let examples = [
        ("profile_name", json!("world")),
        ("server_addr", json!("example.test:9011")),
        ("transport", json!("ws")),
        ("auth_token", json!("synthetic")),
        ("listen_addr", json!("127.0.0.1:9999")),
        ("fake_lan_broadcast", json!(false)),
        ("auto_connect_panel", json!(false)),
        ("auto_connect", json!(false)),
        ("management_url", json!("https://example.test")),
        ("token_id", json!("test-id")),
        ("token_type", json!("client")),
        ("user_id", json!("test-user")),
        ("username", json!("tester")),
        ("expires_at", json!(u64::MAX)),
        ("auto_check_update", json!(false)),
        ("update_channel", json!("dev")),
        ("autostart", json!(true)),
        ("silent_autostart", json!(false)),
        ("optimizer_enabled", json!(false)),
        ("optimizer_zstd_level", json!(9)),
        ("optimizer_adaptive_flush", json!(false)),
        ("optimizer_flush_interval_ms", json!(834)),
        ("optimizer_buffer_threshold", json!(131071)),
    ];
    let state = ClientConfigState::default();
    let empty = ClientConfigPatch::default();
    for serialized in [
        serde_json::to_string(&state).unwrap(),
        serde_json::to_string(&empty).unwrap(),
    ] {
        let fields: serde_json::Value = serde_json::from_str(&serialized).unwrap();
        let ordered = examples
            .iter()
            .map(|(key, _)| format!("\"{key}\":{}", fields[key]))
            .collect::<Vec<_>>()
            .join(",");
        assert_eq!(serialized, format!("{{{ordered}}}"));
    }
    for (key, value) in examples {
        let patch = serde_json::from_value::<ClientConfigPatch>(json!({(key): value})).unwrap();
        let mut changed = state.clone();
        changed.apply_patch(&patch);
        let mut expected = serde_json::to_value(&state).unwrap();
        assert_ne!(expected[key], value, "choose a non-default value for {key}");
        expected[key] = value;
        assert_eq!(serde_json::to_value(changed).unwrap(), expected, "{key}");
    }
}
