use super::*;

#[tokio::test]
async fn proxy_observes_shutdown_even_if_it_subscribes_late() {
    let (owner, _listener) = tokio::sync::watch::channel(false);
    owner.send(true).unwrap();
    let options = UdpForwardOptions {
        upstream: "127.0.0.1:0".into(),
        sessions: Arc::new(telemetry::SessionRegistry::new()),
        tunnel_manager: None,
        idle_timeout: Duration::from_secs(1),
    };
    let run = serve_udp_with_shutdown("127.0.0.1:0", options, owner.subscribe());
    time::timeout(Duration::from_secs(2), run)
        .await
        .expect("UDP listener missed shutdown")
        .unwrap();
}

async fn drain_udp_queue(upstream: String, manager: Option<Arc<tunnel::manager::Manager>>) {
    let socket = Arc::new(UdpSocket::bind("127.0.0.1:0").await.unwrap());
    let addr = socket.local_addr().unwrap();
    let (tx, rx) = tokio::sync::mpsc::channel(1);
    tx.send(b"queued".to_vec()).await.unwrap();
    drop(tx);

    time::timeout(
        Duration::from_secs(2),
        udp_session_loop(socket, addr, upstream, manager, rx),
    )
    .await
    .expect("a closed queue must not wait for an upstream datagram")
    .unwrap();
}

#[tokio::test]
async fn direct_udp_drains_and_stops_when_the_session_is_evicted() {
    let upstream = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    drain_udp_queue(upstream.local_addr().unwrap().to_string(), None).await;
    let mut packet = [0; 32];
    let size = time::timeout(Duration::from_secs(2), upstream.recv(&mut packet))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(&packet[..size], b"queued");
}

async fn udp_provider() -> (
    Arc<tunnel::manager::Manager>,
    tokio::sync::mpsc::Receiver<tunnel::transport::BoxedStream>,
) {
    let mgr = Arc::new(tunnel::manager::Manager::new());
    let (mock_sess, open_rx) = tunnel::transport::testing::outgoing_session(1, 64 * 1024);
    let service = tunnel::protocol::RegisteredService {
        name: "udp-test".into(),
        proto: "udp".into(),
        ..Default::default()
    };
    mgr.register_client("provider".into(), mock_sess, vec![service])
        .await
        .unwrap();
    (mgr, open_rx)
}

#[tokio::test]
async fn tunnel_udp_drains_and_stops_when_the_session_is_evicted() {
    let (mgr, mut open_rx) = udp_provider().await;
    drain_udp_queue("tunnel:udp-test".into(), Some(mgr)).await;
    let mut stream = open_rx.recv().await.unwrap();
    let (kind, service) = tunnel::protocol::read_proxy_stream_header(&mut stream)
        .await
        .unwrap();
    assert_eq!(kind, tunnel::protocol::ProxyStreamKind::Udp);
    assert_eq!(service, "udp-test");
    let mut datagrams = tunnel::datagram::DatagramConn::new(stream);
    let mut packet = [0; 32];
    let size = datagrams.read_datagram(&mut packet).await.unwrap();
    assert_eq!(&packet[..size], b"queued");
}

#[tokio::test]
async fn udp_listener_reuses_a_peer_then_releases_the_socket_on_shutdown() {
    let listener = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let peer = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let backend = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let sessions = Arc::new(telemetry::SessionRegistry::new());
    let options = UdpForwardOptions {
        upstream: backend.local_addr().unwrap().to_string(),
        sessions: sessions.clone(),
        tunnel_manager: None,
        idle_timeout: Duration::ZERO,
    };
    let (stop, shutdown) = tokio::sync::watch::channel(false);
    let task = tokio::spawn(serve_bound(listener, options, shutdown));
    time::timeout(Duration::from_secs(5), async {
        let mut first_id = None;
        for message in [b"one", b"two"] {
            peer.send_to(message, address).await.unwrap();
            let mut buf = [0; 16];
            let (n, sender) = backend.recv_from(&mut buf).await.unwrap();
            assert_eq!(&buf[..n], message);
            backend.send_to(&buf[..n], sender).await.unwrap();
            let (n, sender) = peer.recv_from(&mut buf).await.unwrap();
            assert_eq!(sender, address);
            assert_eq!(&buf[..n], message);

            let rows = sessions.snapshot();
            assert_eq!(rows.len(), 1);
            assert_eq!(
                rows[0].id,
                *first_id.get_or_insert_with(|| rows[0].id.clone())
            );
        }

        stop.send(true).unwrap();
        task.await.unwrap().unwrap();
        while !sessions.snapshot().is_empty() {
            tokio::task::yield_now().await;
        }
        UdpSocket::bind(address)
            .await
            .expect("listener socket was retained");
    })
    .await
    .expect("UDP forwarding or cleanup timed out");
}

#[tokio::test]
async fn idle_udp_eviction_releases_a_peer_while_the_listener_keeps_running() {
    let listener = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let peer = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let backend = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let sessions = Arc::new(telemetry::SessionRegistry::new());
    let options = UdpForwardOptions {
        upstream: backend.local_addr().unwrap().to_string(),
        sessions: sessions.clone(),
        tunnel_manager: None,
        idle_timeout: Duration::from_millis(50),
    };
    let (stop, shutdown) = tokio::sync::watch::channel(false);
    let task = tokio::spawn(serve_bound(listener, options, shutdown));
    time::timeout(Duration::from_secs(5), async {
        peer.send_to(b"1", address).await.unwrap();
        let mut buf = [0; 1];
        backend.recv_from(&mut buf).await.unwrap();
        assert_eq!(buf, *b"1");
        while !sessions.snapshot().is_empty() {
            time::sleep(Duration::from_millis(10)).await;
        }
        peer.send_to(b"2", address).await.unwrap();
        backend.recv_from(&mut buf).await.unwrap();
        assert_eq!(buf, *b"2");
        stop.send(true).unwrap();
        task.await.unwrap().unwrap();
    })
    .await
    .expect("idle peer was retained or could not reconnect");
}

#[tokio::test]
async fn outgoing_traffic_cannot_discard_a_partial_incoming_datagram() {
    use futures_util::FutureExt;
    use tokio::io::AsyncWriteExt;

    let (manager, mut incoming) = udp_provider().await;
    let peer = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let socket = Arc::new(UdpSocket::bind("127.0.0.1:0").await.unwrap());
    let (tx, rx) = tokio::sync::mpsc::channel(1);
    let transfer = udp_session_loop(
        socket,
        peer.local_addr().unwrap(),
        "tunnel:udp-test".into(),
        Some(manager),
        rx,
    );
    tokio::pin!(transfer);
    assert!(transfer.as_mut().now_or_never().is_none());
    let mut stream = incoming.try_recv().unwrap();
    tunnel::protocol::read_proxy_stream_header(&mut stream)
        .await
        .unwrap();

    // Make the reader consume a length and one byte before the local send.
    stream.write_all(b"\x00\x00\x00\x04p").await.unwrap();
    assert!(transfer.as_mut().now_or_never().is_none());
    tx.send(b"request".to_vec()).await.unwrap();
    assert!(transfer.as_mut().now_or_never().is_none());
    let mut packets = tunnel::datagram::DatagramConn::new(&mut stream);
    let mut buf = [0; 32];
    let n = time::timeout(Duration::from_secs(2), packets.read_datagram(&mut buf))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(&buf[..n], b"request");

    stream.write_all(b"ong").await.unwrap();
    time::timeout(Duration::from_secs(2), async {
        tokio::select! {
            result = &mut transfer => panic!("transfer ended before reply: {result:?}"),
            received = peer.recv(&mut buf) => assert_eq!(&buf[..received.unwrap()], b"pong"),
        }
    })
    .await
    .expect("the partial incoming packet was lost");
    drop(tx);
    time::timeout(Duration::from_secs(2), transfer)
        .await
        .unwrap()
        .unwrap();
}
