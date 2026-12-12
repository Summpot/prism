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
