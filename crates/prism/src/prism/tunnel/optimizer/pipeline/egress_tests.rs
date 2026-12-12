use super::process_egress_unlocked;
use crate::prism::middleware::WasmProtocolSession;
use tokio::io::AsyncReadExt;

fn driver(action: u64, value: u64) -> WasmProtocolSession {
    let frame = (action << 32) | value;
    WasmProtocolSession::from_wat(format!(
        r#"(module
            (memory (export "memory") 1)
            ;; Rewrite header at 64 consumes two bytes and emits three at 128.
            (data (i32.const 64) "\02\00\00\00\80\00\00\00\03\00\00\00")
            (data (i32.const 128) "XYZ")
            (func (export "set_direction") (param i32)
                i32.const 0 local.get 0 i32.store)
            (func (export "poll") (param i32 i32 i32) (result i64)
                local.get 2 i32.const 2 i32.ne if unreachable end
                i64.const {frame}))"#
    ))
    .unwrap()
}

#[tokio::test]
async fn both_egress_paths_consume_input_and_count_output_the_same_way() {
    let mut session = driver(1, 2);
    let mut written = Vec::new();
    let mut pending = Vec::new();
    assert_eq!(
        session
            .process_egress_stream(&mut pending, &mut written)
            .await
            .unwrap(),
        0
    );
    assert_eq!(session.state(), super::SessionState::StreamingEgress);

    for (action, value, expected, remainder) in [
        (1, 2, "abcd", "e"),    // original frames
        (3, 64, "XYZXYZ", "e"), // rewritten frames
        (1, 0, "", "abcde"),    // no progress
        (1, 8, "", "abcde"),    // more than available
        (0, 0, "", "abcde"),    // incomplete
        (6, 0, "", "abcde"),    // blocked
        (42, 0, "abcde", ""),   // poll errors fall back to raw output
    ] {
        for shared in [false, true] {
            let mut session = driver(action, value);
            let mut pending = b"abcde".to_vec();
            let mut out = Vec::new();
            let count = if shared {
                let handle = session.into_shared("test-egress");
                let count = process_egress_unlocked(&handle, &mut pending, &mut out, true)
                    .await
                    .unwrap();
                let mut flag = [0; 4];
                handle.lock().unwrap().read_memory(0, &mut flag).unwrap();
                assert_eq!(i32::from_le_bytes(flag), 1);
                count
            } else {
                session
                    .process_egress_stream(&mut pending, &mut out)
                    .await
                    .unwrap()
            };
            assert_eq!(out, expected.as_bytes());
            assert_eq!(count, out.len());
            assert_eq!(pending, remainder.as_bytes());
        }
    }
}

#[tokio::test]
async fn blocked_egress_writer_never_holds_the_session_or_commits_a_partial_drain() {
    let handle = driver(1, 2).into_shared("test-blocked-egress");
    let (mut writer, mut reader) = tokio::io::duplex(1);
    let mut pending = b"abcd".to_vec();
    let check = async {
        let mut data = [0; 3];
        reader.read_exact(&mut data).await.unwrap();
        assert_eq!(&data, b"abc");
        assert!(handle.try_lock().is_ok());
        drop(reader);
    };
    let write = process_egress_unlocked(&handle, &mut pending, &mut writer, false);
    let (_, result) = tokio::time::timeout(std::time::Duration::from_secs(3), async {
        tokio::join!(check, write)
    })
    .await
    .unwrap();
    assert!(result.is_err());
    assert_eq!(pending, b"abcd");
}
