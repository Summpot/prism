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

#[test]
fn active_selection_uses_the_first_matching_embedded_id_in_table_order() {
    let dir = tempfile::tempdir().unwrap();
    let store = StorageEngine::open(&dir.path().join("legacy.redb")).unwrap();
    write_legacy_data(&store);
    let db = store.db();
    let tx = db.begin_write().unwrap();
    let profile = json!({"id": "second", "name": "old alias", "server_addr": "old.test:7000"});
    tx.open_table(TableDefinition::<&str, &[u8]>::new("profiles"))
        .unwrap()
        .insert("old-key", serde_json::to_vec(&profile).unwrap().as_slice())
        .unwrap();
    tx.commit().unwrap();

    store.save_active_profile_id(" second ").unwrap();
    let active = store.load_active_config().unwrap();
    assert_eq!(active.profile_name, "old alias");
    assert_eq!(store.get_client_config_snapshot().active_config, active);
    assert_eq!(
        store.load_profile("second").unwrap().unwrap().name,
        "second"
    );

    store
        .apply_config_patch(
            None,
            &ClientConfigPatch {
                profile_name: Some("saved".into()),
                ..Default::default()
            },
        )
        .unwrap();
    let saved = store.load_profile("second").unwrap().unwrap();
    assert_eq!(saved.name, "saved");
    assert_eq!(saved.server_addr, "old.test:7000");
    assert_eq!(
        store.load_active_config().unwrap().profile_name,
        "old alias"
    );
}

fn together<T: Send>(count: usize, action: impl Fn(usize) -> T + Sync) -> Vec<T> {
    let start = std::sync::Barrier::new(count);
    std::thread::scope(|scope| {
        let workers: Vec<_> = (0..count)
            .map(|index| {
                let (start, action) = (&start, &action);
                scope.spawn(move || {
                    start.wait();
                    action(index)
                })
            })
            .collect();
        workers
            .into_iter()
            .map(|thread| thread.join().unwrap())
            .collect()
    })
}

#[test]
fn independent_patches_are_not_lost_between_read_and_write() {
    let temp = tempfile::tempdir().unwrap();
    let store = StorageEngine::open(&temp.path().join("prism.redb")).unwrap();
    store
        .apply_config_patch(Some("active"), &ClientConfigPatch::default())
        .unwrap();
    let changes = [
        ClientConfigPatch {
            auto_connect: Some(false),
            ..Default::default()
        },
        ClientConfigPatch {
            update_channel: Some("dev".into()),
            ..Default::default()
        },
        ClientConfigPatch {
            optimizer_enabled: Some(false),
            ..Default::default()
        },
        ClientConfigPatch {
            transport: Some("tcp".into()),
            ..Default::default()
        },
    ];
    together(changes.len(), |index| {
        store.apply_config_patch(None, &changes[index]).unwrap()
    });
    let config = store.load_active_config().unwrap();
    assert!(!config.auto_connect);
    assert_eq!(config.update_channel, "dev");
    assert!(!config.optimizer_enabled);
    assert_eq!(config.transport, "tcp");
}

#[test]
fn selection_and_update_target_the_same_profile() {
    let temp = tempfile::tempdir().unwrap();
    let store = StorageEngine::open(&temp.path().join("prism.redb")).unwrap();
    write_legacy_data(&store);
    let ids = ["first", "second"];
    together(ids.len(), |i| {
        store
            .apply_config_patch(
                Some(ids[i]),
                &ClientConfigPatch {
                    profile_name: Some(format!("edited-{}", ids[i])),
                    ..Default::default()
                },
            )
            .unwrap();
    });
    for id in ids {
        let saved = store.load_profile(id).unwrap().unwrap();
        assert_eq!(saved.name, format!("edited-{id}"));
        assert_eq!(saved.auth_token, format!("original-{id}"));
    }
}

#[test]
fn simultaneous_first_use_has_a_single_persistent_device_id() {
    let temp = tempfile::tempdir().unwrap();
    let store = StorageEngine::open(&temp.path().join("prism.redb")).unwrap();
    let ids = together(4, |_| store.load_or_create_device_id().unwrap());
    let saved = store.load_or_create_device_id().unwrap();
    assert!(ids.iter().all(|id| *id == saved));
}

#[test]
fn concurrent_session_counters_accumulate_once_per_call_in_their_scope() {
    use prism_native::prism::tunnel::optimizer::OptimizerStatsSnapshot;

    let temp = tempfile::tempdir().unwrap();
    let store = StorageEngine::open(&temp.path().join("prism.redb")).unwrap();
    let delta = OptimizerStatsSnapshot {
        raw_bytes: 15,
        wire_bytes: 10,
        saved_bytes: 5,
        ..Default::default()
    };
    together(4, |_| {
        store
            .record_scoped_session_stats("parallel", &delta)
            .unwrap()
    });
    let sum = store.load_scoped_stats("parallel").unwrap();
    assert_eq!(sum.sessions_count, 4);
    assert_eq!(sum.raw_bytes, 60);
    assert_eq!(sum.wire_bytes, 40);
    assert_eq!(sum.saved_bytes, 20);
    assert_eq!(sum.saved_ratio, 1.0 / 3.0);
    assert_eq!(store.load_cumulative_stats().unwrap().sessions_count, 0);
}

#[test]
fn replacing_profiles_and_legacy_credentials_preserves_the_other_columns() {
    use prism_native::prism::storage::TunnelCredential;
    let temp = tempfile::tempdir().unwrap();
    let store = StorageEngine::open(&temp.path().join("prism.redb")).unwrap();
    write_legacy_data(&store);
    let profile = store.load_profile("first").unwrap().unwrap();
    store.save_profiles(std::slice::from_ref(&profile)).unwrap();
    assert_eq!(
        store.load_profiles().unwrap(),
        std::slice::from_ref(&profile)
    );
    assert!(store.load_profile("broken").unwrap().is_none());
    assert!(store.load_profile("second").unwrap().is_none());

    let mut credential = store.load_credential("first").unwrap().unwrap();
    credential.token = "replacement".into();
    store.upsert_credential(&credential).unwrap();
    assert_eq!(
        store.load_credential("first").unwrap().unwrap().token,
        "replacement"
    );
    store.delete_credential("first").unwrap();
    assert!(store.load_credential("first").unwrap().is_none());
    let mut expected = profile;
    expected.auth_token.clear();
    assert_eq!(store.load_profile("first").unwrap().unwrap(), expected);
    store
        .upsert_credential(&TunnelCredential {
            profile_id: "absent".into(),
            ..credential
        })
        .unwrap();
    assert!(store.load_profile("absent").unwrap().is_none());
}

#[test]
fn counters_saturate_and_scope_resets_do_not_clear_other_sessions() {
    use prism_native::prism::tunnel::optimizer::OptimizerStatsSnapshot;
    let temp = tempfile::tempdir().unwrap();
    let store = StorageEngine::open(&temp.path().join("prism.redb")).unwrap();
    let delta = OptimizerStatsSnapshot {
        raw_bytes: 1,
        wire_bytes: u64::MAX,
        ..Default::default()
    };
    store.record_session_stats(&delta).unwrap();
    let total = store.record_session_stats(&delta).unwrap();
    assert_eq!(total.wire_bytes, u64::MAX);
    assert_eq!(total.saved_ratio, 0.0);
    store
        .record_scoped_session_stats("other", &Default::default())
        .unwrap();
    store.reset_cumulative_stats().unwrap();
    assert_eq!(store.load_cumulative_stats().unwrap().sessions_count, 0);
    assert_eq!(store.load_scoped_stats("other").unwrap().sessions_count, 1);
}

#[test]
fn desktop_snapshot_is_atomic_and_profile_identity_follows_only_its_credential() {
    use prism_native::prism::storage::{ClientAppSettings, ClientIdentity};
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("client.redb");
    let store = StorageEngine::open(&path).unwrap();
    let profile = serde_json::from_value(json!({
        "id":"first", "name":"One", "server_addr":"one.example:1234", "auth_token":"local-value"
    }))
    .unwrap();
    let mut settings = ClientAppSettings {
        active_profile_id: Some("first".into()),
        ..Default::default()
    };
    settings.identities.insert(
        "first".into(),
        ClientIdentity {
            username: "Alice".into(),
            token_id: "one".into(),
            ..Default::default()
        },
    );
    let profiles = vec![profile];
    store.save_client_state(&profiles, &settings).unwrap();
    let id = store.load_or_create_device_id().unwrap();
    let expected = (profiles.clone(), settings.clone());
    assert_eq!(store.load_client_state().unwrap(), expected);
    assert_eq!(store.load_active_config().unwrap().username, "Alice");
    assert!(store.save_client_state(&[], &settings).is_err());
    assert!(
        store
            .save_client_state(&[profiles[0].clone(), profiles[0].clone()], &settings)
            .is_err()
    );
    assert_eq!(store.load_client_state().unwrap(), expected);

    store
        .apply_config_patch(
            None,
            &ClientConfigPatch {
                auto_connect: Some(false),
                auth_token: Some("***masked".into()),
                ..Default::default()
            },
        )
        .unwrap();
    let mut renamed = profiles[0].clone();
    renamed.name = "Renamed".into();
    store.save_profiles(std::slice::from_ref(&renamed)).unwrap();
    assert_eq!(store.load_active_config().unwrap().token_id, "one");
    store
        .apply_config_patch(
            None,
            &ClientConfigPatch {
                auth_token: Some("different".into()),
                ..Default::default()
            },
        )
        .unwrap();
    assert!(store.load_app_settings().unwrap().identities.is_empty());

    store.save_client_state(&profiles, &settings).unwrap();
    store.delete_credential("first").unwrap();
    assert!(store.load_app_settings().unwrap().identities.is_empty());
    store.save_client_state(&profiles, &settings).unwrap();
    renamed.server_addr = "two.example:1234".into();
    store.upsert_profile(&renamed).unwrap();
    assert!(store.load_app_settings().unwrap().identities.is_empty());
    store
        .save_client_state(&[], &ClientAppSettings::default())
        .unwrap();
    drop(store);
    let db = StorageEngine::open(&path).unwrap();
    assert_eq!(
        db.load_client_state().unwrap(),
        (vec![], ClientAppSettings::default())
    );
    assert!(db.load_active_profile_id().unwrap().is_none());
    assert_eq!(db.load_or_create_device_id().unwrap(), id);
}

#[test]
fn desktop_editor_rejects_partial_legacy_lists_and_corrupt_settings_or_counters()
-> anyhow::Result<()> {
    use prism_native::prism::storage::{TABLE_CUMULATIVE_STATS, TABLE_PROFILES, TABLE_SETTINGS};
    let dir = tempfile::tempdir()?;
    let storage = StorageEngine::open(&dir.path().join("client.redb"))?;
    write_legacy_data(&storage);
    // A read-only list remains usable. Never let a partial list feed replacement.
    assert_eq!(storage.load_profiles()?.len(), 2);
    assert!(storage.load_client_state().is_err());
    let db = storage.db();
    let txn = db.begin_write()?;
    txn.open_table(TABLE_PROFILES)?.remove("broken")?;
    txn.open_table(TABLE_PROFILES)?.insert(
        "alias",
        br#"{"id":"first","name":"Other","server_addr":"a"}"#.as_slice(),
    )?;
    txn.commit()?;
    assert!(storage.load_client_state().is_err());
    let txn = db.begin_write()?;
    txn.open_table(TABLE_PROFILES)?.remove("alias")?;
    txn.open_table(TABLE_SETTINGS)?
        .insert("app_settings", "[")?;
    txn.open_table(TABLE_CUMULATIVE_STATS)?
        .insert("default", &b"?"[..])?;
    txn.commit()?;
    assert!(storage.load_client_state().is_err());
    assert!(storage.load_active_config().is_err());
    assert!(storage.load_app_settings().is_err());
    assert!(storage.record_session_stats(&Default::default()).is_err());
    assert!(storage.load_cumulative_stats().is_err());
    assert!(storage.load_profile("first")?.is_some());
    Ok(())
}
