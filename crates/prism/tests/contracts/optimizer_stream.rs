//! Public reader framing, forwarding and retention.
use prism_native::prism::tunnel::optimizer::{
    FRAME_FLAG_RAW, MAX_CHUNK_SIZE, OptimizedReader, encode_control_frame,
};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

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
