use super::super::{
    ActiveSession, Client, Listeners, RegisteredService, TunnelClientConfig, protocol,
};
use crate::prism::tunnel::transport::{BoxedStream, testing::outgoing_session};
use std::{sync::Arc, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
    sync::{mpsc, watch},
};

async fn connected_client(middleware: Option<&str>) -> (Client, mpsc::Receiver<BoxedStream>) {
    let (mock_sess, server_open_rx) = outgoing_session(16, 4096);

    let client = Client::new(TunnelClientConfig {
        server_addr: "127.0.0.1:12345".into(),
        transport: "tcp".into(),
        auth_token: "".into(),
        listen_addr: "127.0.0.1:0".into(),
        middleware: middleware.map(String::from),
        fake_lan_broadcast: false,
        motd_prefix: "".into(),
        optimizer: None,
        websocket: None,
        doh_servers: Vec::new(),
    })
    .unwrap();

    // Inject active session
    client.connection.write().await.active = Some(ActiveSession {
        session: mock_sess,
        transport: "tcp".into(),
    });

    (client, server_open_rx)
}

#[tokio::test]
async fn test_client_open_control_stream() {
    let (client, mut server_open_rx) = connected_client(None).await;
    // Spawn task to read from server side of opened stream
    let reader = tokio::spawn(async move {
        let mut st = server_open_rx.recv().await.expect("stream opened");
        let (kind, svc, flags) = protocol::read_proxy_stream_header_with_flags(&mut st)
            .await
            .expect("header read");
        assert_eq!(kind, protocol::ProxyStreamKind::Tcp);
        assert_eq!(svc, protocol::CONTROL_SERVICE_NAME);
        assert_eq!(flags, protocol::FLAG_RAW);
    });

    let _control_stream = client
        .open_control_stream()
        .await
        .expect("open_control_stream success");
    reader.await.expect("reader passed");
}

#[tokio::test]
async fn local_ingress_prefers_a_handshake_host_and_preserves_the_first_packet() {
    let (client, mut streams) = connected_client(Some("minecraft")).await;
    let catalog = ["one", "two"].map(|name| RegisteredService {
        name: name.into(),
        ..Default::default()
    });
    client.connection.write().await.services = Arc::from(catalog);
    let listeners = Listeners::bind(&client).await.unwrap();
    let addr = (std::net::Ipv4Addr::LOCALHOST, listeners.port());

    // The loopback address maps to "one". Only the Minecraft host selects "two".
    let packet = b"\x09\x00\x2f\x03two\x63\xdd\x01";
    let mut player = TcpStream::connect(addr).await.unwrap();
    player.write_all(packet).await.unwrap();
    tokio::time::timeout(Duration::from_secs(5), async {
        let mut stream = streams.recv().await.expect("stream opened");
        let (kind, svc, flags) = protocol::read_proxy_stream_header_with_flags(&mut stream)
            .await
            .unwrap();
        assert_eq!(kind, protocol::ProxyStreamKind::Tcp);
        assert_eq!(svc, "two");
        assert_eq!(flags, protocol::FLAG_RAW);
        let mut received = [0; 10];
        stream.read_exact(&mut received).await.unwrap();
        assert_eq!(&received, packet);
        listeners.close().await;
        assert!(tokio::net::TcpListener::bind(addr).await.is_ok());
    })
    .await
    .expect("player did not reach the tunnel or the listener did not stop");
}

async fn catalog_pair() -> anyhow::Result<(
    Client,
    Box<dyn crate::prism::tunnel::transport::TransportListener>,
)> {
    use crate::prism::tunnel::transport::transport_by_name;

    let transport = transport_by_name("tcp")?;
    let listener = transport.listen("127.0.0.1:0", Default::default()).await?;
    let client = Client::new(TunnelClientConfig {
        server_addr: listener.local_addr().unwrap().to_string(),
        fake_lan_broadcast: false,
        auth_token: String::new(),
        listen_addr: "127.0.0.1:0".into(),
        ..super::client_config(None)
    })?;
    Ok((client, listener))
}

#[tokio::test]
async fn missing_initial_catalog_releases_the_unpublished_session() -> anyhow::Result<()> {
    let (client, listener) = catalog_pair().await?;
    let mut listeners = Listeners::bind(&client).await?;
    let (_stop, shutdown) = watch::channel(false);

    let interrupt = async {
        let session = listener.accept().await?;
        let mut registration = session.accept_stream().await?;
        assert!(
            protocol::read_register_request(&mut registration)
                .await?
                .is_client()
        );
        registration.shutdown().await?;
        anyhow::Ok(session)
    };
    let (result, peer) = tokio::time::timeout(Duration::from_secs(3), async {
        tokio::join!(client.connect_and_sync(&mut listeners, shutdown), interrupt)
    })
    .await?;
    let session = peer?;
    let err = result.unwrap_err();
    assert!(
        err.to_string()
            .starts_with("registration rejected by server")
    );
    assert!(!client.is_connected().await);
    assert!(client.known_services().await.is_empty());
    let closed = tokio::time::timeout(Duration::from_secs(1), session.accept_stream()).await;
    session.close().await;
    assert!(matches!(closed, Ok(Err(_))));
    Ok(())
}

#[tokio::test]
async fn later_catalog_reuses_the_session_and_survives_disconnect() -> anyhow::Result<()> {
    let (client, listener) = catalog_pair().await?;
    let mut listeners = Listeners::bind(&client).await?;
    let (_stop, shutdown) = watch::channel(false);
    let publish = async {
        let session = listener.accept().await?;
        let mut registration = session.accept_stream().await?;
        protocol::read_register_request(&mut registration).await?;
        protocol::write_service_catalog(&mut registration, &[]).await?;

        // Close control without a reply. Another registration attempt on the
        // second catalog would block waiting for a fresh handshake.
        let mut control = session.accept_stream().await?;
        let (_, service) = protocol::read_proxy_stream_header(&mut control).await?;
        assert_eq!(service, protocol::CONTROL_SERVICE_NAME);
        drop(control);
        let echo = RegisteredService {
            name: "echo".into(),
            proto: "tcp".into(),
            ..Default::default()
        };
        protocol::write_service_catalog(&mut registration, &[echo]).await?;
        registration.shutdown().await?;
        anyhow::Ok(session)
    };

    let (result, peer) = tokio::time::timeout(Duration::from_secs(4), async {
        tokio::join!(client.connect_and_sync(&mut listeners, shutdown), publish)
    })
    .await?;
    let session = peer?;
    assert!(
        result
            .unwrap_err()
            .to_string()
            .starts_with("catalog stream closed or failed")
    );
    assert_eq!(
        client.status().await.actual_transport.as_deref(),
        Some("tcp")
    );
    let changes = client.subscribe_status();
    client.disconnect().await;
    assert!(changes.has_changed()?);
    assert!(!client.is_connected().await);
    let retained = client.known_services().await;
    assert_eq!(retained.len(), 1);
    assert_eq!(retained[0].name, "echo");
    session.close().await;
    Ok(())
}

#[tokio::test]
async fn shutdown_closes_a_stalled_control_handshake_and_releases_listeners() -> anyhow::Result<()>
{
    let (client, listener) = catalog_pair().await?;
    let mut listeners = Listeners::bind(&client).await?;
    let port = listeners.port();
    let (stop, shutdown) = watch::channel(false);
    let stall = async {
        let session = listener.accept().await?;
        let mut registration = session.accept_stream().await?;
        protocol::read_register_request(&mut registration).await?;
        stop.send(false)?;
        protocol::write_service_catalog(&mut registration, &[]).await?;
        let mut control = session.accept_stream().await?;
        let (_, service) = protocol::read_proxy_stream_header(&mut control).await?;
        assert_eq!(service, protocol::CONTROL_SERVICE_NAME);
        stop.send(true)?;
        assert!(session.accept_stream().await.is_err());
        anyhow::Ok(())
    };
    tokio::time::timeout(Duration::from_secs(4), async {
        tokio::try_join!(client.connect_and_sync(&mut listeners, shutdown), stall)
    })
    .await??;
    client.disconnect().await;
    listeners.close().await;
    assert!(
        tokio::net::TcpListener::bind(("127.0.0.1", port))
            .await
            .is_ok()
    );
    Ok(())
}
