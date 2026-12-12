use prism_native::prism::storage::{ClientConfigPatch, StorageEngine};
use redb::TableDefinition;
use serde_json::json;

// Use the literal legacy table names, not today's declarations.
fn write_legacy_data(store: &StorageEngine) {
    let db = store.db();
    let tx = db.begin_write().unwrap();
    {
        let mut settings = tx
            .open_table(TableDefinition::<&str, &str>::new("settings"))
            .unwrap();
        settings.insert("device_id", "  old-id  ").unwrap();
        settings
            .insert(
                "app_settings",
                r#"{"active_profile_id":"second","device_id":"other-id","auto_connect":false,"update_channel":"dev","management_url":"legacy"}"#,
            )
            .unwrap();
        let mut profiles = tx
            .open_table(TableDefinition::<&str, &[u8]>::new("profiles"))
            .unwrap();
        profiles.insert("broken", b"incomplete".as_slice()).unwrap();
        for id in ["second", "first"] {
            let bytes = serde_json::to_vec(&json!({
                "id": id, "name": id, "server_addr": "127.0.0.1:7000",
                "auth_token": format!("original-{id}")
            }))
            .unwrap();
            profiles.insert(id, bytes.as_slice()).unwrap();
        }
    }
    tx.commit().unwrap();
}

#[test]
fn legacy_keys_selection_and_partial_update_survive_reopen() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("prism.redb");
    {
        let store = StorageEngine::open(&path).unwrap();
        write_legacy_data(&store);
        let before = store.get_client_config_snapshot();
        assert_eq!(before.device_id, "old-id");
        assert_eq!(before.active_profile_id, None);
        assert_eq!(before.profiles.len(), 2);
        assert_eq!(before.active_config.profile_name, "first");
        assert_eq!(before.active_config.transport, "quic");
        assert!(!before.active_config.auto_connect);
        assert!(before.active_config.auto_check_update);
        assert_eq!(before.active_config.update_channel, "dev");
        assert!(store.load_profile("broken").is_err());

        store.save_active_profile_id("missing").unwrap();
        assert_eq!(
            store.load_active_config().unwrap().profile_name,
            "Default Realm"
        );
        store
            .apply_config_patch(
                Some(" second "),
                &ClientConfigPatch {
                    auth_token: Some("***cond".into()),
                    optimizer_enabled: Some(false),
                    ..Default::default()
                },
            )
            .unwrap();
    }

    let store = StorageEngine::open(&path).unwrap();
    let after = store.get_client_config_snapshot();
    assert_eq!(after.device_id, "old-id");
    assert_eq!(after.active_profile_id.as_deref(), Some("second"));
    assert_eq!(after.active_config.auth_token, "original-second");
    assert_eq!(after.active_config.profile_name, "second");
    assert!(!after.active_config.optimizer_enabled);
    assert!(!after.active_config.auto_connect);
    assert_eq!(after.active_config.management_url, "legacy");
    assert_eq!(after.active_config.update_channel, "dev");
    assert_eq!(after.profiles[0].auth_token, "original-first");
    let settings = store.load_app_settings().unwrap();
    assert_eq!(settings.device_id, "other-id");
    assert_eq!(settings.active_profile_id.as_deref(), Some("second"));
}

#[test]
fn empty_patch_still_selects_and_materializes_a_default_profile() {
    let temp = tempfile::tempdir().unwrap();
    let store = StorageEngine::open(&temp.path().join("prism.redb")).unwrap();
    store
        .apply_config_patch(None, &ClientConfigPatch::default())
        .unwrap();
    assert_eq!(
        store.load_active_profile_id().unwrap().as_deref(),
        Some("default")
    );
    assert_eq!(
        store.load_profile("default").unwrap().unwrap().name,
        "Default Realm"
    );
}
