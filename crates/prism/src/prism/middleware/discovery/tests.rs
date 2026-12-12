use crate::prism::middleware::{MiddlewareError, WasmProtocolSession};

fn with_result(len: i32) -> WasmProtocolSession {
    WasmProtocolSession::from_wat(format!(
        r#"(module (memory (export "memory") 2)
            (func (export "discovery_targets") (export "discovery_template")
                (param i32 i32) (result i32) i32.const {len})
            (func (export "build_discovery_payload")
                (param i32 i32 i32 i32 i32 i32 i32) (result i32) i32.const {len}))"#
    ))
    .unwrap()
}

#[test]
fn discovery_distinguishes_absent_empty_and_negative_results() {
    let mut missing =
        WasmProtocolSession::from_wat(r#"(module (memory (export "memory") 1))"#).unwrap();
    assert_eq!(missing.discovery_targets().unwrap(), None);
    assert_eq!(missing.discovery_template().unwrap(), None);
    assert_eq!(missing.build_discovery_payload("a", 0, "b").unwrap(), None);

    for result in [0, -1] {
        let mut session = with_result(result);
        assert_eq!(session.discovery_targets().unwrap(), Some(Vec::new()));
        assert_eq!(session.discovery_template().unwrap(), None);
        let payload = session.build_discovery_payload("a", 0, "b");
        if result < 0 {
            assert!(
                matches!(payload, Err(MiddlewareError::Fatal(s)) if s == "wasm build_discovery_payload returned error")
            );
        } else {
            assert_eq!(payload.unwrap(), Some(Vec::new()));
        }
    }
}

#[test]
fn discovery_keeps_delimiter_rules_raw_templates_and_binary_payloads() {
    let text = " one, two\n three; ; 中 ";
    let mut session = with_result(text.len() as i32);
    session.write_memory(65536, text.as_bytes()).unwrap();
    assert_eq!(
        session.discovery_targets().unwrap().unwrap(),
        ["one", "two", "three", "中"]
    );
    assert_eq!(session.discovery_template().unwrap().as_deref(), Some(text));
    let binary = vec![0xff; text.len()];
    session.write_memory(4096, &binary).unwrap();
    assert_eq!(
        session
            .build_discovery_payload("name", 30, "prefix")
            .unwrap(),
        Some(binary)
    );
    let mut args = [0; 10];
    session.read_memory(0, &mut args).unwrap();
    assert_eq!(&args, b"nameprefix");
}

#[test]
fn discovery_bounds_and_invalid_text_use_export_specific_diagnostics() {
    let mut session = with_result(1);
    session.write_memory(65536, &[255]).unwrap();
    assert!(
        matches!(session.discovery_template(), Err(MiddlewareError::Fatal(s)) if s.starts_with("invalid utf-8 discovery_template:"))
    );
    assert!(
        matches!(session.discovery_targets(), Err(MiddlewareError::Fatal(s)) if s.starts_with("invalid utf-8 discovery_targets:"))
    );

    let mut short = with_result(131072);
    assert!(
        matches!(short.discovery_template(), Err(MiddlewareError::Fatal(s)) if s == "wasm read discovery_template failed: out of bounds memory access")
    );
    assert!(
        matches!(short.discovery_targets(), Err(MiddlewareError::Fatal(s)) if s == "wasm read discovery_targets failed: out of bounds memory access")
    );
    assert!(
        matches!(short.build_discovery_payload("x", 1, ""), Err(MiddlewareError::Fatal(s)) if s == "wasm read discovery payload failed: out of bounds memory access")
    );
}
