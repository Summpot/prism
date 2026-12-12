use crate::prism::middleware::{
    FramePriority, HandshakeResult, PollResult, StreamResult, WASM_INPUT_OFFSET,
    WasmProtocolSession,
};

#[test]
fn each_poll_replaces_the_complete_input_even_after_another_direction_used_scratch() {
    let mut session = WasmProtocolSession::from_wat(
        r#"(module
            (memory (export "memory") 1)
            (func (export "poll") (param i32 i32 i32) (result i64)
                local.get 2 i32.eqz
                if (result i64) i64.const 0
                else i64.const 0x0000_0001_0000_0002 end))"#,
    )
    .unwrap();
    let first = b"12345678abc";
    assert_eq!(
        session.poll(first).unwrap(),
        PollResult::Handshake(HandshakeResult::NeedMoreData)
    );
    for (egress, input) in [
        (false, first.as_slice()),
        (true, &b"12345678xyz"[..]),
        (false, &b"12345678xyz-continued"[..]),
        (true, &b"345678xyz-continued"[..]),
    ] {
        session
            .write_memory(WASM_INPUT_OFFSET, b"overwritten")
            .unwrap();
        let result = if egress {
            session.poll_egress(input)
        } else {
            session.poll_ingress(input)
        };
        assert_eq!(
            result.unwrap(),
            PollResult::Stream(StreamResult::Frame {
                len: 2,
                priority: FramePriority::Defer,
                payload: None,
                incompressible: false,
            })
        );
        let mut seen = vec![0; input.len()];
        session.read_memory(WASM_INPUT_OFFSET, &mut seen).unwrap();
        assert_eq!(seen, input);
    }
}

const CALLS: &str = r#"(module
    (memory (export "memory") 1)
    (func (export "set_session_data") (param i32 i32) (result i32)
        local.get 0)
    (func (export "set_data") (param i32 i32) (result i32)
        local.get 1)
    (func (export "poll") (param i32 i32 i32) (result i64)
        i64.const 0))"#;

#[test]
fn input_areas_keep_independent_minimums_offsets_and_trailing_space() {
    const PAGE: usize = 65536;
    let mut session = WasmProtocolSession::from_wat(CALLS).unwrap();
    let size = |s: &WasmProtocolSession| s.memory().data_size(s.store());
    assert_eq!(size(&session), PAGE);
    assert_eq!(session.set_data(&[]).unwrap(), 0);
    assert_eq!(size(&session), 4 * PAGE);
    assert_eq!(session.set_data(b"abc").unwrap(), 3);
    let mut buf = [0; 3];
    session.read_memory(0, &mut buf).unwrap();
    assert_eq!(buf, *b"abc");
    let offset = session.set_session_data(b"def").unwrap();
    assert_eq!(offset as usize, WASM_INPUT_OFFSET);
    assert_eq!(size(&session), WASM_INPUT_OFFSET + PAGE);
    session.read_memory(WASM_INPUT_OFFSET, &mut buf).unwrap();
    assert_eq!(buf, *b"def");
    session.poll(b"ghi").unwrap();
    assert_eq!(size(&session), WASM_INPUT_OFFSET + 2 * PAGE);
    session.read_memory(WASM_INPUT_OFFSET, &mut buf).unwrap();
    assert_eq!(buf, *b"ghi");
    session.read_memory(0, &mut buf).unwrap();
    assert_eq!(buf, *b"abc");

    let mut boundary = WasmProtocolSession::from_wat(CALLS).unwrap();
    boundary.set_session_data(&vec![7; PAGE - 64]).unwrap();
    assert_eq!(size(&boundary), WASM_INPUT_OFFSET + PAGE);
    boundary.set_session_data(&vec![7; PAGE - 63]).unwrap();
    assert_eq!(size(&boundary), WASM_INPUT_OFFSET + 2 * PAGE);
}

#[test]
fn input_capacity_and_absent_exports_keep_their_error_contracts() {
    use crate::prism::middleware::{MAX_WASM_MEMORY_BYTES, MiddlewareError};

    let mut missing =
        WasmProtocolSession::from_wat(r#"(module (memory (export "memory") 1))"#).unwrap();
    assert_eq!(missing.set_session_data(b"").unwrap(), -1);
    assert!(
        matches!(missing.set_data(b""), Err(MiddlewareError::Fatal(s)) if s == "wasm module missing 'set_data' export")
    );
    assert!(
        matches!(missing.poll(b""), Err(MiddlewareError::Fatal(s)) if s == "wasm module missing 'poll' export")
    );
    assert_eq!(missing.memory().data_size(missing.store()), 65536);

    let mut fixed =
        WasmProtocolSession::from_wat(CALLS.replace("memory\") 1)", "memory\") 1 1)")).unwrap();
    assert!(
        matches!(fixed.set_data(b"a"), Err(MiddlewareError::Fatal(s)) if s.starts_with("wasm memory grow failed:"))
    );
    assert!(
        matches!(fixed.poll(b"a"), Err(MiddlewareError::Fatal(s)) if s.starts_with("wasm memory grow failed:"))
    );

    let mut session = WasmProtocolSession::from_wat(CALLS).unwrap();
    let too_long = vec![0; MAX_WASM_MEMORY_BYTES + 1];
    assert!(
        matches!(session.set_data(&too_long), Err(MiddlewareError::Fatal(s)) if s == "wasm memory limit exceeded")
    );
    assert!(
        matches!(session.set_session_data(&too_long), Err(MiddlewareError::Fatal(s)) if s == "wasm memory limit exceeded")
    );
    assert!(
        matches!(session.poll(&too_long), Err(MiddlewareError::Fatal(s)) if s.starts_with("wasm memory limit exceeded: needed "))
    );
    assert_eq!(session.memory().data_size(session.store()), 65536);
}
