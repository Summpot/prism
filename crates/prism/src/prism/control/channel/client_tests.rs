use super::*;
use crate::prism::control::ControlErrorCode;
use futures_util::FutureExt;

fn client_pair(capacity: usize) -> (Arc<ControlChannel>, tokio::io::DuplexStream) {
    let (client, peer) = tokio::io::duplex(capacity);
    let framed = Framed::new(Box::new(client) as BoxedStream, length_codec());
    (spawn_client_session(framed, FEATURE_RPC), peer)
}

#[tokio::test]
async fn cancelling_control_calls_releases_pending_requests() {
    let (ch, _peer) = client_pair(4096);
    // No yield to the writer. Cover cancellation both during the reply wait
    // and while blocked trying to send a request to a full queue.
    for _ in 0..=ch.write_tx.max_capacity() {
        {
            let call = ch.call(ControlMethod::Health);
            tokio::pin!(call);
            assert!(call.as_mut().now_or_never().is_none());
            assert_eq!(ch.pending.len(), 1);
        }
        assert_eq!(ch.pending.len(), 0);
    }
    assert_eq!(ch.write_tx.capacity(), 0);
}

#[tokio::test]
async fn closing_control_wakes_outstanding_calls_and_rejects_new_ones() {
    let (ch, _peer) = client_pair(4096);
    let call = ch.call(ControlMethod::Health);
    tokio::pin!(call);
    assert!(call.as_mut().now_or_never().is_none());
    ch.close();
    let err = tokio::time::timeout(Duration::from_secs(2), call)
        .await
        .unwrap()
        .unwrap_err();
    assert_eq!(err.code, ControlErrorCode::Unavailable);
    assert_eq!(err.message, "control channel closed");
    let next = ch.call(ControlMethod::Health).await.unwrap_err();
    assert_eq!(next.code, ControlErrorCode::Unavailable);
    assert_eq!(ch.pending.len(), 0);
}

#[tokio::test]
async fn control_close_releases_a_writer_blocked_on_a_full_socket() {
    use tokio::io::AsyncReadExt;

    let (ch, mut peer) = client_pair(1);
    let first = ch.call(ControlMethod::Health);
    tokio::pin!(first);
    assert!(first.as_mut().now_or_never().is_none());
    tokio::time::timeout(Duration::from_secs(2), peer.read_u8())
        .await
        .unwrap()
        .unwrap();
    // The writer is still flushing the first frame. Keep the peer connected
    // without reading any more bytes and fill the local queue.
    for id in 100..100 + ch.write_tx.max_capacity() as u32 {
        ch.write_tx
            .try_send(ControlMsg::Request {
                id,
                method: ControlMethod::Health,
            })
            .unwrap();
    }
    let queued = ch.call(ControlMethod::Health);
    tokio::pin!(queued);
    assert!(queued.as_mut().now_or_never().is_none());
    ch.close();
    tokio::time::timeout(Duration::from_secs(2), async {
        assert_eq!(first.await.unwrap_err().code, ControlErrorCode::Unavailable);
        assert_eq!(
            queued.await.unwrap_err().code,
            ControlErrorCode::Unavailable
        );
        ch.write_tx.closed().await;
    })
    .await
    .expect("shutdown must not wait for a remote reader");
}

#[tokio::test]
async fn late_responses_do_not_replace_other_calls_or_hide_peer_eof() {
    let (ch, peer) = client_pair(4096);
    let mut peer = Framed::new(peer, length_codec());

    // First request was queued but its caller is gone. Two others are waiting.
    assert!(ch.call(ControlMethod::Health).now_or_never().is_none());
    let current = ch.call(ControlMethod::Health);
    let last = ch.call(ControlMethod::Health);
    tokio::pin!(current, last);
    assert!(current.as_mut().now_or_never().is_none());
    assert!(last.as_mut().now_or_never().is_none());
    assert_eq!(ch.pending.len(), 2);

    tokio::time::timeout(Duration::from_secs(2), async {
        for ok in [Some(false), Some(true), None] {
            let bytes = peer.next().await.unwrap().unwrap();
            let ControlMsg::Request { id, .. } = decode_frame_or_reject(&bytes).unwrap() else {
                panic!("expected an RPC request");
            };
            if let Some(ok) = ok {
                let result = Ok(ControlPayload::Health { ok });
                peer.send(encode_msg(&ControlMsg::Response { id, result }).unwrap())
                    .await
                    .unwrap();
            }
        }
        drop(peer);
        assert_eq!(current.await.unwrap(), ControlPayload::Health { ok: true });
        assert_eq!(last.await.unwrap_err().code, ControlErrorCode::Unavailable);
    })
    .await
    .unwrap();
    assert!(ch.is_closed());
    assert_eq!(ch.pending.len(), 0);
}
