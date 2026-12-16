use super::*;
use crate::prism::tunnel::negotiator::resolve_candidates;
use crate::prism::tunnel::transport::transport_by_name;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[test]
fn identity_is_atomic_persistent_and_never_overwritten() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("keys").join("node.pem");
    let pem = std::thread::scope(|scope| {
        let other = scope.spawn(|| identity(&path).unwrap().private_key_pem().unwrap());
        let pem = identity(&path).unwrap().private_key_pem().unwrap();
        assert_eq!(pem, other.join().unwrap());
        pem
    });
    assert_eq!(pem, std::fs::read_to_string(&path).unwrap());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o077,
            0
        );
    }
    std::fs::write(&path, "malformed-key").unwrap();
    let error = identity(&path).unwrap_err();
    assert!(!format!("{error:#}").contains("malformed-key"));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "malformed-key");
}

#[tokio::test]
async fn virtual_addresses_are_explicit_and_never_discovered_via_dns() {
    for (addr, transport) in [
        ("[201::4]:9001", "Yggdrasil"),
        ("yggdrasil://[201::4]:9001", "auto"),
        ("YGGDRASIL://[201::4]:9001", "yggdrasil"),
    ] {
        let list = resolve_candidates(addr, Some(transport), None)
            .await
            .unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].protocol, "yggdrasil");
        assert_eq!(list[0].target_host, "201::4");
        assert_eq!(list[0].port, 9001);
        assert!(list[0].alpn.is_empty());
    }
    for invalid in [
        "example.invalid",
        "127.0.0.1:80",
        "[::1]:80",
        "[201::4]",
        "[201::4]:0",
        "[301::4]:7000",
        "[201::4%0]:7000",
        "[201::4%1]:7000",
        "tcp://[201::4]:80",
        "://[201::4]:80",
        "[201::4]:80/path",
    ] {
        assert!(
            resolve_candidates(invalid, Some("yggdrasil"), None)
                .await
                .is_err(),
            "{invalid}"
        );
    }
    assert!(target("yggdrasil://[201::4]:7000", "tcp").is_err());
    assert!(validate_dial("[201::4]:7000", "yggdrasil", None).is_err());
    let normal = resolve_candidates("127.0.0.1:80", None, None)
        .await
        .unwrap();
    assert!(!normal.iter().any(|c| c.protocol == "yggdrasil"));

    let local = "202::1".parse().unwrap();
    for addr in [":7000", "[::]:7000", "[202::1]:7000"] {
        assert_eq!(bind_port(addr, local).unwrap(), 7000);
    }
    for addr in [
        "[202::2]:7000",
        "127.0.0.1:7000",
        "localhost:7000",
        ":+7000",
        "[::%0]:7000",
        ":65536",
    ] {
        assert!(bind_port(addr, local).is_err());
    }
}

#[tokio::test]
async fn invalid_peering_settings_do_not_create_keys_or_expose_secrets() {
    let dir = tempfile::tempdir().unwrap();
    for text in [
        r#"peers = ["tcp://example.invalid:0?password=secret"]"#,
        r#"listen = ["bad://127.0.0.1:9000?password=secret"]"#,
        r#"listen = ["tcp://127.0.0.1:0"]
allowed_public_keys = ["aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", "secret"]"#,
    ] {
        let settings = toml::from_str(text).unwrap();
        let err = YggdrasilNetwork::start(&settings, dir.path())
            .await
            .unwrap_err();
        assert!(!format!("{err:#}").contains("secret"));
        assert!(!dir.path().join("yggdrasil.key").exists());
    }
}

fn edge_settings() -> YggdrasilConfig {
    YggdrasilConfig {
        listen: vec!["tcp://127.0.0.1:0".into()],
        group_password: "loopback".into(),
        ..Default::default()
    }
}

async fn pair(dir: &Path) -> Result<(Arc<YggdrasilNetwork>, Arc<YggdrasilNetwork>)> {
    let settings = edge_settings();
    let server = YggdrasilNetwork::start(&settings, &dir.join("server")).await?;
    let peering = server.0.node().links().get_listeners()[0];
    let client = YggdrasilNetwork::start(
        &YggdrasilConfig {
            peers: vec![format!("tcp://{peering}")],
            group_password: settings.group_password,
            ..Default::default()
        },
        &dir.join("client"),
    )
    .await?;
    Ok((server, client))
}

#[tokio::test]
async fn one_node_serves_multiple_endpoints_and_sessions_own_their_networks() {
    tokio::time::timeout(Duration::from_secs(25), async {
        let dir = tempfile::tempdir().unwrap();
        let empty = YggdrasilConfig::default();
        assert!(YggdrasilNetwork::start(&empty, dir.path()).await.is_err());
        assert!(!dir.path().join("yggdrasil.key").exists());
        let (server, client) = pair(dir.path()).await.unwrap();
        let address = server.address();
        let client_addr = client.address();
        let transport = transport_by_name("yggdrasil").unwrap();
        let opts = TransportListenOptions {
            yggdrasil: Some(server),
            ..Default::default()
        };
        let listener = transport.listen(":7000", opts.clone()).await.unwrap();
        let other = transport.listen(":7001", opts).await.unwrap();
        assert_eq!(other.local_addr().unwrap().ip(), address);
        assert_eq!(other.local_addr().unwrap().port(), 7001);
        let addr = listener.local_addr().unwrap().to_string();
        assert!(transport.listen(":7000", Default::default()).await.is_err());
        assert!(transport.dial(&addr, Default::default()).await.is_err());
        let dial_opts = TransportDialOptions {
            yggdrasil: Some(client),
            ..Default::default()
        };
        let (dialed, accepted) = tokio::join!(transport.dial(&addr, dial_opts), listener.accept());
        let (dialed, accepted) = (dialed.unwrap(), accepted.unwrap());
        assert_eq!(dialed.remote_addr(), listener.local_addr());
        assert_eq!(accepted.remote_addr(), dialed.local_addr());
        assert_eq!(accepted.remote_addr().unwrap().ip(), client_addr);
        listener.close().await.unwrap();
        assert!(listener.accept().await.is_err());
        drop((listener, other));
        for (from, to) in [(&dialed, &accepted), (&accepted, &dialed)] {
            let mut tx = from.open_stream().await.unwrap();
            tx.write_all(b"prism").await.unwrap();
            tx.flush().await.unwrap();
            let mut rx = to.accept_stream().await.unwrap();
            let mut buf = [0; 5];
            rx.read_exact(&mut buf).await.unwrap();
            assert_eq!(&buf, b"prism");
        }
        dialed.close().await;
        accepted.close().await;
        drop((dialed, accepted));
        let again = YggdrasilNetwork::start(&edge_settings(), &dir.path().join("server"))
            .await
            .unwrap();
        assert_eq!(address, again.address());
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn connector_registers_and_proxies_both_service_protocols() -> Result<()> {
    use crate::prism::tunnel::{
        connector::{Connector, ConnectorOptions},
        datagram::DatagramConn,
        manager::Manager,
        protocol::RegisteredService,
        server::{Server, ServerOptions},
    };

    let dir = tempfile::tempdir()?;
    let (edge, peer) = pair(dir.path()).await?;
    let server_addr = format!("yggdrasil://[{}]:7000", edge.address());
    let manager = Arc::new(Manager::new());
    let mut changes = manager.subscribe();
    let server = Server::new_with_network(
        ServerOptions {
            listen_addr: ":7000".into(),
            transport: "yggdrasil".into(),
            auth_token: "test-token".into(),
            allow_unauthenticated: false,
            manager: manager.clone(),
            quic: Default::default(),
            websocket: Default::default(),
            webtransport: Default::default(),
            auth_manager: None,
            control: None,
        },
        Some(edge),
    )?;
    let tcp = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let udp = tokio::net::UdpSocket::bind("127.0.0.1:0").await?;
    let service = |proto: &str, addr: SocketAddr| RegisteredService {
        name: proto.into(),
        proto: proto.into(),
        local_addr: addr.to_string(),
        ..Default::default()
    };
    let connector = Connector::new_with_network(
        ConnectorOptions {
            server_addr,
            transport: "auto".into(),
            auth_token: "test-token".into(),
            services: vec![
                service("tcp", tcp.local_addr()?),
                service("udp", udp.local_addr()?),
            ],
            dial_timeout: Duration::from_secs(15),
            quic: Default::default(),
            websocket: Default::default(),
            middleware_dir: None,
            optimizer: None,
            sessions: None,
            doh_servers: Vec::new(),
        },
        Some(peer),
    )?;
    let (stop, shutdown) = tokio::sync::watch::channel(false);
    let exchange = async {
        while manager.active_services().await.len() != 2 {
            changes.changed().await?;
        }
        let mut stream = manager.dial_service_tcp("tcp").await?;
        let mut datagrams = DatagramConn::new(manager.dial_service_udp("udp").await?);
        stream.write_all(b"ping").await?;
        datagrams.write_datagram(b"data").await?;
        let (mut backend, _) = tcp.accept().await?;
        let mut buf = [0; 4];
        backend.read_exact(&mut buf).await?;
        assert_eq!(&buf, b"ping");
        backend.write_all(b"pong").await?;
        stream.read_exact(&mut buf).await?;
        assert_eq!(&buf, b"pong");
        let (n, src) = udp.recv_from(&mut buf).await?;
        assert_eq!(&buf[..n], b"data");
        udp.send_to(b"echo", src).await?;
        let n = datagrams.read_datagram(&mut buf).await?;
        assert_eq!(&buf[..n], b"echo");
        stop.send(true)?;
        anyhow::Ok(())
    };
    tokio::time::timeout(Duration::from_secs(25), async {
        tokio::try_join!(
            server.listen_and_serve(shutdown.clone()),
            connector.run_once(shutdown),
            exchange
        )
    })
    .await??;
    Ok(())
}
