use crate::prism::middleware::WasmProtocolSession;
use serde_json::json;
use std::collections::HashMap;

fn bytes<const N: usize>(session: &WasmProtocolSession, offset: usize) -> [u8; N] {
    let mut data = [0; N];
    session.read_memory(offset, &mut data).unwrap();
    data
}

#[test]
fn typed_setters_keep_numeric_widths_optional_results_and_key_spelling() {
    let mut session = WasmProtocolSession::from_wat(
        r#"(module
            (memory (export "memory") 1)
            (func (export "set_int_32") (param i32)
                i32.const 0 local.get 0 i32.store)
            (func (export "set_status") (param i32) (result i32)
                i32.const 4 local.get 0 i32.store i32.const -1)
            (func (export "set_large") (param i64)
                i32.const 8 local.get 0 i64.store)
            (func (export "set_returning") (param i64) (result i32)
                i32.const 16 local.get 0 i64.store i32.const 1)
            (func (export "set_switch") (param i32) (result i32)
                i32.const 24 local.get 0 i32.store i32.const 1)
            (func (export "set_direction") (param i32) (result i32)
                i32.const 28 local.get 0 i32.store i32.const 1)
            (func (export "set_conn_state") (param i32) (result i32)
                i32.const 32 local.get 0 i32.store i32.const 1))"#,
    )
    .unwrap();
    let values = HashMap::from([
        ("int-32".into(), json!(4_294_967_297_i64)),
        ("status".into(), json!(-4)),
        ("large".into(), json!(5_000_000_000_i64)),
        ("returning".into(), json!(-6_000_000_000_i64)),
        ("switch".into(), json!(true)),
    ]);
    session.apply_config_map(&values).unwrap();
    assert_eq!(i32::from_le_bytes(bytes(&session, 0)), 1);
    assert_eq!(i32::from_le_bytes(bytes(&session, 4)), -4);
    assert_eq!(i64::from_le_bytes(bytes(&session, 8)), 5_000_000_000);
    assert_eq!(i64::from_le_bytes(bytes(&session, 16)), -6_000_000_000);
    assert_eq!(i32::from_le_bytes(bytes(&session, 24)), 1);
    session.update_config("switch", &json!(false)).unwrap();
    assert_eq!(i32::from_le_bytes(bytes(&session, 24)), 0);
    session.set_flow_direction(true);
    assert_eq!(i32::from_le_bytes(bytes(&session, 28)), 1);

    // The separate state transition only accepts a void setter.
    session.set_conn_state(5);
    assert_eq!(i32::from_le_bytes(bytes(&session, 32)), 0);
    for v in [
        json!(true),
        json!(1.5),
        json!(u64::MAX),
        json!(null),
        json!([]),
    ] {
        session.update_config("large", &v).unwrap();
    }
    assert_eq!(i64::from_le_bytes(bytes(&session, 8)), 5_000_000_000);
}

#[test]
fn string_setters_use_a_utf8_scratch_area_and_ignore_missing_or_failed_exports() {
    let mut session = WasmProtocolSession::from_wat(
        r#"(module
            (memory (export "memory") 1)
            (func (export "set_title") (param i32 i32) (result i32)
                i32.const 0 local.get 0 i32.store
                i32.const 4 local.get 1 i32.store
                i32.const 0)
            (func (export "set_short") (param i32 i32)
                i32.const 8 local.get 1 i32.store)
            (func (export "set_ignored") (param i32) unreachable))"#,
    )
    .unwrap();
    session.update_config("missing", &json!(2)).unwrap();
    session.update_config("ignored", &json!(2)).unwrap();
    session.update_config("title", &json!("中a")).unwrap();
    assert_eq!(i32::from_le_bytes(bytes(&session, 0)), 131072);
    assert_eq!(i32::from_le_bytes(bytes(&session, 4)), 4);
    assert_eq!(&bytes::<4>(&session, 131072), "中a".as_bytes());
    session.update_config("short", &json!("ice")).unwrap();
    assert_eq!(i32::from_le_bytes(bytes(&session, 8)), 3);
    session.update_config("short", &json!("")).unwrap();
    assert_eq!(i32::from_le_bytes(bytes(&session, 8)), 0);

    let mut limited = WasmProtocolSession::from_wat(
        r#"(module (memory (export "memory") 1 1)
            (func (export "set_title") (param i32 i32)
                i32.const 0 i32.const 1 i32.store))"#,
    )
    .unwrap();
    limited.update_config("title", &json!("test")).unwrap();
    assert_eq!(i32::from_le_bytes(bytes(&limited, 0)), 0);
}
