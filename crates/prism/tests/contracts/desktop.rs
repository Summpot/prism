use prism_native::{ClientConfigPatch, ClientProfile, PrismClientSession, SaveConfigRequest};

#[tokio::test]
async fn desktop_profile_patch_and_zero_timestamp_survive_reopen() {
    let temp = tempfile::tempdir().unwrap();
    let open =
        || PrismClientSession::new(Some(temp.path().to_string_lossy().into_owned())).unwrap();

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
        let cfg = client.client_get_config().unwrap();
        assert!(cfg.device_id.starts_with("prism_dev_"));
        // Status exposes a zero timestamp. The form represents it as absent.
        assert_eq!(cfg.cumulative_stats.last_session_at, None);
        assert_eq!(
            client
                .client_status()
                .await
                .unwrap()
                .cumulative_stats
                .unwrap()
                .last_session_at,
            Some(0)
        );

        client.client_save_profiles(vec![profile.clone()]).unwrap();
        client
            .client_save_config(SaveConfigRequest {
                active_profile_id: Some(profile.id.clone()),
                active_config: Some(ClientConfigPatch {
                    auto_connect: Some(false),
                    auth_token: Some("***alue".into()),
                    update_channel: Some("dev".into()),
                    optimizer_buffer_threshold: Some(12345),
                    ..Default::default()
                }),
            })
            .unwrap();
        assert_eq!(
            client.client_get_profiles().unwrap(),
            std::slice::from_ref(&profile)
        );
        cfg.device_id
    };

    let client = open();
    let cfg = client.client_get_config().unwrap();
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
    client.client_save_profile(renamed.clone()).unwrap();
    assert_eq!(client.client_get_profiles().unwrap(), [renamed]);
    client.client_delete_profile("profile".into()).unwrap();
    assert!(client.client_get_profiles().unwrap().is_empty());
}
