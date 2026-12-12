//! Framing, public control delivery and stream-local ordering.
use prism_native::prism::tunnel::optimizer::{
    FRAME_FLAG_RAW, MAX_CHUNK_SIZE, OptimizedReader, encode_control_frame,
};
use prism_native::prism::tunnel::{
    optimizer::{
        OptimizerConfig,
        pipeline::{LocalRole, ParamsRole, PipelineOptions, run},
    },
    protocol::{OptimizerStreamParams, exchange_optimizer_params_acceptor},
};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

fn raw(wire: &mut Vec<u8>, data: &[u8]) {
    wire.extend((FRAME_FLAG_RAW | data.len() as u32).to_be_bytes());
    wire.extend(data);
}

#[tokio::test]
async fn public_reader_retains_first_64_and_forwards_each_before_stream_data() {
    let (mut sender, peer) = tokio::io::duplex(7);
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let mut reader = OptimizedReader::with_defaults(peer)
        .unwrap()
        .with_control_tx(tx);
    let send = async {
        for i in 0..70u8 {
            let mut frame = Vec::new();
            encode_control_frame(&[i; 8], &mut frame).unwrap();
            sender.write_all(&frame).await.unwrap();
            assert_eq!(rx.recv().await.unwrap(), [i; 8]);
        }
        let mut wire = Vec::new();
        raw(&mut wire, b"after");
        sender.write_all(&wire).await.unwrap();
    };
    let mut data = [0; 5];
    let (_, read) = tokio::time::timeout(Duration::from_secs(5), async {
        tokio::join!(send, reader.read_exact(&mut data))
    })
    .await
    .unwrap();
    read.unwrap();
    assert_eq!(&data, b"after");
    let retained: Vec<_> = (0..64u8).map(|i| vec![i; 8]).collect();
    assert_eq!(reader.take_control_frames(), retained);
    assert!(reader.take_control_frames().is_empty());
}

#[tokio::test]
async fn public_reader_rejects_truncation_and_oversize_but_skips_empty_frames() {
    use std::io::ErrorKind::{InvalidData, UnexpectedEof};
    for (wire, kind, message) in [
        (
            vec![1, 2, 3],
            UnexpectedEof,
            "unexpected EOF reading chunk header".into(),
        ),
        (
            vec![0, 0, 0, 2, 4],
            UnexpectedEof,
            "unexpected EOF reading chunk payload".into(),
        ),
        (
            ((MAX_CHUNK_SIZE + 1) as u32).to_be_bytes().to_vec(),
            InvalidData,
            format!(
                "chunk size {} exceeds limit {MAX_CHUNK_SIZE}",
                MAX_CHUNK_SIZE + 1
            ),
        ),
    ] {
        let mut reader = OptimizedReader::with_defaults(wire.as_slice()).unwrap();
        let error = reader.read_to_end(&mut Vec::new()).await.unwrap_err();
        assert_eq!((error.kind(), error.to_string()), (kind, message));
    }
    let mut wire = Vec::new();
    for part in [b"".as_slice(), b"ab", b"", b"cdef", b""] {
        raw(&mut wire, part);
    }
    let mut reader = OptimizedReader::with_defaults(wire.as_slice()).unwrap();
    let mut one = [0];
    for byte in b"abcdef" {
        reader.read_exact(&mut one).await.unwrap();
        assert_eq!(one[0], *byte);
    }
    assert_eq!(reader.read(&mut one).await.unwrap(), 0);
}

async fn check_peer_signal(initial: bool) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("await-event.wat"),
        r#"(module
        (memory (export "memory") 1)
        (global $ready (mut i32) (i32.const 0))
        (func (export "set_session_data") (param i32 i32) (result i32)
            local.get 0 i32.load8_u global.set $ready i32.const 0)
        (func (export "poll") (param i32 i32 i32) (result i64)
            global.get $ready i32.const 1 i32.ne
            if i64.const 25769803776 return end
            i64.const 4294967296 local.get 1 i64.extend_i32_u i64.or))"#,
    )
    .unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut local = TcpStream::connect(listener.local_addr().unwrap())
        .await
        .unwrap();
    let (socket, _) = listener.accept().await.unwrap();
    let (tunnel, mut peer) = tokio::io::duplex(1024);
    let options = PipelineOptions {
        optimizer: OptimizerConfig {
            enabled: true,
            ..Default::default()
        },
        middleware: Some("await-event".into()),
        middleware_dir: Some(dir.path().into()),
        stats: vec![],
        local_role: LocalRole::Player,
        params_role: ParamsRole::Opener,
        initial_bytes: if initial {
            b"early".to_vec()
        } else {
            Vec::new()
        },
        idle_timeout: Duration::ZERO,
        service_name: "await-event".into(),
    };
    let pipeline = tokio::spawn(run(Box::new(tunnel), socket, options));
    exchange_optimizer_params_acceptor(
        &mut peer,
        &OptimizerStreamParams {
            encode_window_log: 23,
            decode_window_log: 23,
            ..Default::default()
        },
    )
    .await
    .unwrap();

    let mut wire = Vec::new();
    if !initial {
        raw(&mut wire, b"first");
    }
    encode_control_frame(&[1], &mut wire).unwrap();
    peer.write_all(&wire).await.unwrap();

    let mut from_peer = OptimizedReader::with_defaults(peer).unwrap();
    let mut data = [0; 5];
    if initial {
        from_peer.read_exact(&mut data).await.unwrap();
        assert_eq!(&data, b"early");
    } else {
        local.read_exact(&mut data).await.unwrap();
        assert_eq!(&data, b"first");
    }
    local.write_all(b"later").await.unwrap();
    from_peer.read_exact(&mut data).await.unwrap();
    assert_eq!(&data, b"later");
    local.shutdown().await.unwrap();
    pipeline.await.unwrap().unwrap();
}

#[tokio::test]
async fn peer_signal_resumes_blocked_initial_bytes_without_extra_traffic() {
    tokio::time::timeout(Duration::from_secs(5), check_peer_signal(true))
        .await
        .unwrap();
}

#[tokio::test]
async fn peer_signal_resumes_egress_without_extra_stream_data() {
    tokio::time::timeout(Duration::from_secs(5), check_peer_signal(false))
        .await
        .unwrap();
}
