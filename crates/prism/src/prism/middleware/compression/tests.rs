use super::super::WasmProtocolSession;
use super::*;
use wasmtime::{Engine, Module, TypedFunc};

#[test]
fn compression_hosts_preserve_capacity_growth_and_overlap_rules() {
    let input = b"prism codec contract. ".repeat(5);
    let len = input.len() as i32;
    for (codec, mode, too_small) in [("deflate", 6, -2), ("lz4", 1, -3), ("lz4", 2, -3)] {
        let wat = format!(
            r#"(module
            (import "prism" "{codec}_compress"
                (func $encode (param i32 i32 i32 i32 i32) (result i32)))
            (import "prism" "{codec}_decompress"
                (func $decode (param i32 i32 i32 i32) (result i32)))
            (memory (export "memory") 1 2)
            (func (export "encode") (param i32 i32 i32 i32 i32) (result i32)
                (call $encode (local.get 0) (local.get 1) (local.get 2) (local.get 3) (local.get 4)))
            (func (export "decode") (param i32 i32 i32 i32) (result i32)
                (call $decode (local.get 0) (local.get 1) (local.get 2) (local.get 3)))
        )"#
        );
        let mut session = WasmProtocolSession::from_wat(wat).unwrap();
        let encode = session
            .get_typed_func::<(i32, i32, i32, i32, i32), i32>("encode")
            .unwrap();
        let decode = session
            .get_typed_func::<(i32, i32, i32, i32), i32>("decode")
            .unwrap();

        session.write_memory(0, &input).unwrap();
        for (args, expected) in [
            ((-1, 0, 0, 0, mode), -1),
            ((65535, len, 0, 1000, mode), -1),
            ((0, len, 0, 0, mode), -3),
            ((0, len, 65535, 1000, mode), -3),
        ] {
            assert_eq!(
                encode.call(session.store_mut(), args).unwrap(),
                expected,
                "{codec} {args:?}"
            );
        }
        let n = encode
            .call(session.store_mut(), (0, len, 256, 1000, mode))
            .unwrap();
        assert!(n > 0);
        for (args, expected) in [
            ((i32::MAX, 0, 0, 0), 0),
            ((0, 0, -1, 0), -1),
            ((65535, n, 0, len), -1),
            ((256, n, 0, -1), -1),
            ((256, n, 0, 1), too_small),
            ((256, n, i32::MAX, len), -3),
            ((256, n, 131072, len), -3),
            // Zero output capacity permits bounded growth only when decoding.
            ((256, n, 65535, 0), len),
            ((256, n, 256, len), len),
        ] {
            assert_eq!(
                decode.call(session.store_mut(), args).unwrap(),
                expected,
                "{codec} {args:?}"
            );
        }
        for offset in [256, 65535] {
            let mut bytes = vec![0; input.len()];
            session.read_memory(offset, &mut bytes).unwrap();
            assert_eq!(bytes, input);
        }
    }
}

#[test]
fn host_deflate_compress_decompress_direct_and_wasm() {
    let payload = b"Prism unified WASM protocol driver traffic optimizer compression test bytes!";

    // 1. Direct Rust compress and decompress:
    let compressed = deflate_compress(payload, 6).expect("compress");
    let decompressed = deflate_decompress(&compressed).expect("decompress");
    assert_eq!(&decompressed, payload);

    // 2. Direct raw deflate fallback:
    let raw_deflate = miniz_oxide::deflate::compress_to_vec(payload, 6);
    let raw_decompressed = deflate_decompress(&raw_deflate).expect("decompress raw");
    assert_eq!(&raw_decompressed, payload);

    // 3. Host function execution via WASM session:
    let test_wat = r#"(module
          (import "prism" "deflate_compress"
            (func $deflate_compress (param i32 i32 i32 i32 i32) (result i32)))
          (import "prism" "deflate_decompress"
            (func $deflate_decompress (param i32 i32 i32 i32) (result i32)))
          (memory (export "memory") 4)
          (func (export "test_compress") (param $ip i32) (param $il i32) (param $op i32) (param $omax i32) (param $lvl i32) (result i32)
            (call $deflate_compress (local.get $ip) (local.get $il) (local.get $op) (local.get $omax) (local.get $lvl))
          )
          (func (export "test_decompress") (param $ip i32) (param $il i32) (param $op i32) (param $omax i32) (result i32)
            (call $deflate_decompress (local.get $ip) (local.get $il) (local.get $op) (local.get $omax))
          )
        )"#;

    let engine = Engine::default();
    let module = Module::new(&engine, test_wat).expect("compile wat");
    let mut session = WasmProtocolSession::new(&engine, &module).expect("session");

    let in_offset = 1000usize;
    let comp_offset = 3000usize;
    let decomp_offset = 6000usize;

    session.write_memory(in_offset, payload).unwrap();

    let comp_fn: TypedFunc<(i32, i32, i32, i32, i32), i32> =
        session.get_typed_func("test_compress").unwrap();

    let decomp_fn: TypedFunc<(i32, i32, i32, i32), i32> =
        session.get_typed_func("test_decompress").unwrap();

    let comp_len = comp_fn
        .call(
            session.store_mut(),
            (
                in_offset as i32,
                payload.len() as i32,
                comp_offset as i32,
                1000,
                6,
            ),
        )
        .expect("call compress");
    assert!(comp_len > 0);

    let decomp_len = decomp_fn
        .call(
            session.store_mut(),
            (comp_offset as i32, comp_len, decomp_offset as i32, 1000),
        )
        .expect("call decompress");
    assert_eq!(decomp_len, payload.len() as i32);

    let mut read_decomp = vec![0u8; payload.len()];
    session
        .read_memory(decomp_offset, &mut read_decomp)
        .unwrap();
    assert_eq!(&read_decomp, payload);
}

#[test]
fn host_lz4_compress_decompress_direct_and_wasm() {
    let payload =
        b"Prism unified WASM protocol driver traffic optimizer LZ4 test bytes 1234567890!";

    // 1. Direct Rust tests across modes:
    // Mode 0 (raw block):
    let raw_comp = lz4_compress(payload, 0).expect("compress raw");
    let raw_decomp = lz4_decompress_with_limit(&raw_comp, Some(1000)).expect("decompress raw");
    assert_eq!(&raw_decomp, payload);

    // Mode 1 (prepended size block):
    let prep_comp = lz4_compress(payload, 1).expect("compress prepended");
    let prep_decomp = lz4_decompress(&prep_comp).expect("decompress prepended");
    assert_eq!(&prep_decomp, payload);

    // Mode 2 (standard LZ4 frame):
    let frame_comp = lz4_compress(payload, 2).expect("compress frame");
    let frame_decomp = lz4_decompress(&frame_comp).expect("decompress frame");
    assert_eq!(&frame_decomp, payload);

    // Empty and error cases:
    let empty_comp = lz4_compress(b"", 1).expect("compress empty prepended");
    let empty_decomp = lz4_decompress(&empty_comp).expect("decompress empty prepended");
    assert!(empty_decomp.is_empty());

    let invalid_res = lz4_decompress(b"not-a-valid-lz4-stream-at-all");
    assert!(invalid_res.is_err());

    // 2. Host function execution via WASM session:
    let test_wat = r#"(module
          (import "prism" "lz4_compress"
            (func $lz4_compress (param i32 i32 i32 i32 i32) (result i32)))
          (import "prism" "lz4_decompress"
            (func $lz4_decompress (param i32 i32 i32 i32) (result i32)))
          (import "prism" "lz4_block_compress"
            (func $lz4_block_compress (param i32 i32 i32 i32) (result i32)))
          (import "prism" "lz4_block_decompress"
            (func $lz4_block_decompress (param i32 i32 i32 i32) (result i32)))
          (memory (export "memory") 4)
          (func (export "test_compress") (param $ip i32) (param $il i32) (param $op i32) (param $omax i32) (param $mode i32) (result i32)
            (call $lz4_compress (local.get $ip) (local.get $il) (local.get $op) (local.get $omax) (local.get $mode))
          )
          (func (export "test_decompress") (param $ip i32) (param $il i32) (param $op i32) (param $omax i32) (result i32)
            (call $lz4_decompress (local.get $ip) (local.get $il) (local.get $op) (local.get $omax))
          )
          (func (export "test_block_compress") (param $ip i32) (param $il i32) (param $op i32) (param $omax i32) (result i32)
            (call $lz4_block_compress (local.get $ip) (local.get $il) (local.get $op) (local.get $omax))
          )
          (func (export "test_block_decompress") (param $ip i32) (param $il i32) (param $op i32) (param $omax i32) (result i32)
            (call $lz4_block_decompress (local.get $ip) (local.get $il) (local.get $op) (local.get $omax))
          )
        )"#;

    let engine = Engine::default();
    let module = Module::new(&engine, test_wat).expect("compile wat");
    let mut session = WasmProtocolSession::new(&engine, &module).expect("session");

    let in_offset = 1000usize;
    let comp_offset = 3000usize;
    let decomp_offset = 6000usize;

    session.write_memory(in_offset, payload).unwrap();

    let comp_fn: TypedFunc<(i32, i32, i32, i32, i32), i32> =
        session.get_typed_func("test_compress").unwrap();
    let decomp_fn: TypedFunc<(i32, i32, i32, i32), i32> =
        session.get_typed_func("test_decompress").unwrap();
    let block_comp_fn: TypedFunc<(i32, i32, i32, i32), i32> =
        session.get_typed_func("test_block_compress").unwrap();
    let block_decomp_fn: TypedFunc<(i32, i32, i32, i32), i32> =
        session.get_typed_func("test_block_decompress").unwrap();

    // 2a. WASM Mode 1 (prepended-size block roundtrip)
    let comp_len = comp_fn
        .call(
            session.store_mut(),
            (
                in_offset as i32,
                payload.len() as i32,
                comp_offset as i32,
                1000,
                1,
            ),
        )
        .expect("call lz4_compress mode 1");
    assert!(comp_len > 0);

    let decomp_len = decomp_fn
        .call(
            session.store_mut(),
            (comp_offset as i32, comp_len, decomp_offset as i32, 1000),
        )
        .expect("call lz4_decompress mode 1");
    assert_eq!(decomp_len, payload.len() as i32);

    let mut read_decomp = vec![0u8; payload.len()];
    session
        .read_memory(decomp_offset, &mut read_decomp)
        .unwrap();
    assert_eq!(&read_decomp, payload);

    // 2b. WASM Mode 2 (frame format roundtrip)
    let frame_len = comp_fn
        .call(
            session.store_mut(),
            (
                in_offset as i32,
                payload.len() as i32,
                comp_offset as i32,
                1000,
                2,
            ),
        )
        .expect("call lz4_compress mode 2");
    assert!(frame_len > 0);

    let frame_decomp_len = decomp_fn
        .call(
            session.store_mut(),
            (comp_offset as i32, frame_len, decomp_offset as i32, 1000),
        )
        .expect("call lz4_decompress mode 2");
    assert_eq!(frame_decomp_len, payload.len() as i32);

    session
        .read_memory(decomp_offset, &mut read_decomp)
        .unwrap();
    assert_eq!(&read_decomp, payload);

    // 2c. WASM block compress & block decompress (raw block roundtrip)
    let raw_len = block_comp_fn
        .call(
            session.store_mut(),
            (
                in_offset as i32,
                payload.len() as i32,
                comp_offset as i32,
                1000,
            ),
        )
        .expect("call lz4_block_compress");
    assert!(raw_len > 0);

    let raw_decomp_len = block_decomp_fn
        .call(
            session.store_mut(),
            (comp_offset as i32, raw_len, decomp_offset as i32, 1000),
        )
        .expect("call lz4_block_decompress");
    assert_eq!(raw_decomp_len, payload.len() as i32);

    session
        .read_memory(decomp_offset, &mut read_decomp)
        .unwrap();
    assert_eq!(&read_decomp, payload);

    // 2d. Error handling: buffer too small returns -3
    let too_small_res = comp_fn
        .call(
            session.store_mut(),
            (
                in_offset as i32,
                payload.len() as i32,
                comp_offset as i32,
                2,
                1,
            ),
        )
        .expect("call lz4_compress too small");
    assert_eq!(too_small_res, -3);

    // Invalid memory pointer returns -1
    let invalid_ptr_res = comp_fn
        .call(
            session.store_mut(),
            (-1, payload.len() as i32, comp_offset as i32, 1000, 1),
        )
        .expect("call lz4_compress invalid ptr");
    assert_eq!(invalid_ptr_res, -1);
}
