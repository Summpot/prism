use super::super::{
    ActiveSession, Client, RegisteredService, TunnelClientConfig, ingress, protocol,
};
use crate::prism::tunnel::transport::{BoxedStream, TransportSession};
use std::{sync::Arc, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::{mpsc, watch},
};

struct MockSession {
    open_tx: mpsc::Sender<BoxedStream>,
}

#[async_trait::async_trait]
impl TransportSession for MockSession {
    async fn open_stream(&self) -> anyhow::Result<BoxedStream> {
        let (client_side, server_side) = tokio::io::duplex(4096);
        self.open_tx
            .send(Box::new(server_side))
            .await
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        Ok(Box::new(client_side))
    }

    async fn accept_stream(&self) -> anyhow::Result<BoxedStream> {
        Err(anyhow::anyhow!("not implemented"))
    }

    async fn close(&self) {}
    fn remote_addr(&self) -> Option<std::net::SocketAddr> {
        None
    }
    fn local_addr(&self) -> Option<std::net::SocketAddr> {
        None
    }
}

async fn connected_client(middleware: Option<&str>) -> (Client, mpsc::Receiver<BoxedStream>) {
    let (server_open_tx, server_open_rx) = mpsc::channel(16);
    let mock_sess = Arc::new(MockSession {
        open_tx: server_open_tx,
    });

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
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (stop, shutdown) = watch::channel(false);
    let mut listeners = ingress::start(&client, vec![listener], &shutdown);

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
        stop.send(true).unwrap();
        listeners.join_next().await.unwrap().unwrap();
        assert!(listeners.is_empty());
    })
    .await
    .expect("player did not reach the tunnel or the listener did not stop");
}
