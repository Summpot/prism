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
