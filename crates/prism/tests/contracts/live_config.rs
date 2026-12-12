use std::{
    collections::HashMap,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use prism_native::prism::middleware::{
    SessionHandle, WasmMiddleware, WasmProtocolSession, broadcast_session_config_update,
    get_all_dynamic_middleware_configs, get_dynamic_middleware_config,
    reset_dynamic_middleware_config, set_dynamic_middleware_config,
};
use serde_json::{Value, json};

const WAT: &str = r#"(module
    (memory (export "memory") 1)
    (func (export "set_limit") (param i32)
        i32.const 0 local.get 0 i32.store))"#;

fn config(limit: i32) -> HashMap<String, Value> {
    HashMap::from([("limit".to_owned(), json!(limit))])
}

fn read_limit(session: &SessionHandle) -> i32 {
    let mut bytes = [0; 4];
    session.lock().unwrap().read_memory(0, &mut bytes).unwrap();
    i32::from_le_bytes(bytes)
}

#[test]
fn busy_guest_does_not_block_config_reads_or_other_plugins() {
    // Once the first guest observes the update, the publisher must wait on
    // the second guest. The pipeline can read the config while holding it.
    let name = "busy-guest-test";
    let first = WasmProtocolSession::from_wat(WAT)
        .unwrap()
        .into_shared(name);
    let second = WasmProtocolSession::from_wat(WAT)
        .unwrap()
        .into_shared(name);
    let busy = second.lock().unwrap();
    let publish = thread::spawn(move || set_dynamic_middleware_config(name, config(7)));
    let deadline = Instant::now() + Duration::from_secs(5);
    while read_limit(&first) != 7 {
        assert!(Instant::now() < deadline, "first session was not updated");
        thread::sleep(Duration::from_millis(1));
    }

    let (send, recv) = mpsc::channel();
    let probe = thread::spawn(move || {
        let visible = get_dynamic_middleware_config(name);
        let other = "unrelated-guest-test";
        set_dynamic_middleware_config(other, config(19));
        let independent = get_dynamic_middleware_config(other);
        reset_dynamic_middleware_config(other);
        send.send((visible, independent)).unwrap();
    });
    let observed = recv.recv_timeout(Duration::from_secs(2));
    assert!(
        !publish.is_finished(),
        "updates must still wait for delivery"
    );
    drop(busy);
    publish.join().unwrap();
    probe.join().unwrap();
    reset_dynamic_middleware_config(name);

    assert_eq!(observed.unwrap(), (Some(config(7)), Some(config(19))));
    assert_eq!(read_limit(&second), 7);
}

#[test]
fn live_overrides_preserve_keys_registration_and_explicit_broadcast_semantics() {
    let name = "live-overrides-test";
    let mw = WasmMiddleware::from_wat(name, WAT).unwrap();
    set_dynamic_middleware_config("  LIVE-Overrides-Test  ", config(8));
    assert_eq!(get_all_dynamic_middleware_configs()[name], config(8));
    assert!(get_dynamic_middleware_config("live-overrides-test.wat").is_none());

    let shared = mw.create_shared_session().unwrap();
    assert_eq!(read_limit(&shared), 8);
    let registered = WasmProtocolSession::from_wat(WAT)
        .unwrap()
        .into_shared(name);
    assert_eq!(read_limit(&registered), 0);
    broadcast_session_config_update(name, &config(15));
    assert_eq!(read_limit(&shared), 15);
    assert_eq!(read_limit(&registered), 15);
    assert_eq!(get_dynamic_middleware_config(name), Some(config(8)));

    set_dynamic_middleware_config(name, config(3));
    assert_eq!(read_limit(&shared), 3);
    assert_eq!(read_limit(&registered), 3);
    reset_dynamic_middleware_config(" LIVE-OVERRIDES-test ");
    assert!(get_dynamic_middleware_config(name).is_none());
    assert_eq!(read_limit(&registered), 3);
    assert_eq!(read_limit(&mw.create_shared_session().unwrap()), 0);
}

#[test]
fn strict_references_file_names_and_persisted_keys_keep_distinct_grammars() {
    use prism_native::prism::{
        config::normalize_middleware_ref,
        middleware::{FsWasmMiddlewareProvider, MiddlewareProvider, get_default_middleware_wat},
        storage::StorageEngine,
    };

    let root = tempfile::tempdir().unwrap();
    let provider = FsWasmMiddlewareProvider::new(root.path().to_owned());
    assert_eq!(
        provider.get("  ").err().unwrap().to_string(),
        "middleware: empty name"
    );
    for invalid in ["../bad", "a/b", r"a\b", "a..b"] {
        assert!(normalize_middleware_ref(invalid).is_err());
        let error = provider.get(invalid).err().expect("invalid path");
        assert_eq!(
            error.to_string(),
            format!("invalid middleware name: {invalid}")
        );
    }
    assert_eq!(normalize_middleware_ref(" Hi-THERE ").unwrap(), "hi_there");
    assert!(normalize_middleware_ref("minecraft.wat").is_err());
    assert!(get_default_middleware_wat(" minecraft.wat").is_some());
    assert!(get_default_middleware_wat("minecraft.wat ").is_none());
    assert!(get_default_middleware_wat("MineCraft.wat").is_none());

    let store = StorageEngine::open(&root.path().join("keys.redb")).unwrap();
    let name = " Mixed-Case-Test.WAT ";
    let canonical = "mixed-case-test.wat";
    store.save_middleware_config(name, &config(70)).unwrap();
    set_dynamic_middleware_config(name, config(70));
    for probe in [name, canonical, "Mixed-Case-Test", "mixed_case_test.wat"] {
        let expected = [name, canonical].contains(&probe).then(|| config(70));
        assert_eq!(store.load_middleware_config(probe).unwrap(), expected);
        assert_eq!(get_dynamic_middleware_config(probe), expected);
    }
    store.delete_middleware_config(canonical).unwrap();
    reset_dynamic_middleware_config(canonical);
    assert!(store.load_middleware_config(name).unwrap().is_none());
    assert!(get_dynamic_middleware_config(name).is_none());
}
