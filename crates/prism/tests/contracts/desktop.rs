use prism_native::prism::storage::{ClientConfigPatch, ClientProfile, StorageEngine};

#[test]
fn desktop_profile_patch_and_zero_timestamp_survive_reopen() {
    let temp = tempfile::tempdir().unwrap();
    let open = || StorageEngine::open(&temp.path().join("prism.redb")).unwrap();

    let profile = ClientProfile {
        id: "profile".into(),
        name: "Example".into(),
        server_addr: "127.0.0.1:7002".into(),
        transport: "ws".into(),
        auth_token: "local-value".into(),
        listen_addr: "127.0.0.1:25560".into(),
        fake_lan_broadcast: false,
    };
    let id = {
        let client = open();
        let id = client.load_or_create_device_id().unwrap();
        assert!(id.starts_with("prism_dev_"));
        assert_eq!(client.load_cumulative_stats().unwrap().last_session_at, 0);
        let (_, mut settings) = client.load_client_state().unwrap();
        settings.active_profile_id = Some(profile.id.clone());
        client
            .save_client_state(std::slice::from_ref(&profile), &settings)
            .unwrap();
        client
            .apply_config_patch(
                Some(&profile.id),
                &ClientConfigPatch {
                    auto_connect: Some(false),
                    auth_token: Some("***alue".into()),
                    update_channel: Some("dev".into()),
                    optimizer_buffer_threshold: Some(12345),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(
            client.load_client_state().unwrap().0,
            std::slice::from_ref(&profile)
        );
        id
    };

    let client = open();
    let cfg = client.get_client_config_snapshot();
    assert_eq!(client.load_cumulative_stats().unwrap().last_session_at, 0);
    assert_eq!(cfg.device_id, id);
    assert_eq!(cfg.active_profile_id.as_deref(), Some("profile"));
    assert_eq!(cfg.profiles, std::slice::from_ref(&profile));
    assert_eq!(cfg.active_config.auth_token, profile.auth_token);
    assert_eq!(cfg.active_config.server_addr, profile.server_addr);
    assert_eq!(cfg.active_config.optimizer_buffer_threshold, 12345);
    assert!(!cfg.active_config.auto_connect);
    assert_eq!(cfg.active_config.update_channel, "dev");

    let mut renamed = profile;
    renamed.name = "Renamed".into();
    client.upsert_profile(&renamed).unwrap();
    assert_eq!(client.load_client_state().unwrap().0, [renamed]);
    client.delete_profile("profile").unwrap();
    assert!(client.load_client_state().unwrap().0.is_empty());
}
