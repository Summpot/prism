use std::time::Duration;

use prism_native::prism::tunnel::transport::{
    TransportListenOptions, TransportSession, transport_by_name, websocket::YamuxSession,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::time::timeout;

#[tokio::test]
async fn tcp_streams() -> anyhow::Result<()> {
    exercise("tcp").await
}

#[tokio::test]
async fn kcp_streams() -> anyhow::Result<()> {
    exercise("udp").await
}

#[tokio::test]
async fn websocket_streams() -> anyhow::Result<()> {
    exercise("ws").await
}

async fn exercise(name: &str) -> anyhow::Result<()> {
    timeout(Duration::from_secs(5), async {
        let transport = transport_by_name(name)?;
        let listener = transport.listen("127.0.0.1:0", Default::default()).await?;
        let addr = listener.local_addr().unwrap();

        // KCP needs traffic before accept succeeds. WebSocket needs both ends
        // driving the handshake. Keep the first stream open through the reply.
        let dial = async {
            let session = transport
                .dial(&addr.to_string(), Default::default())
                .await?;
            let mut stream = session.open_stream().await?;
            stream.write_all(b"first").await?;
            stream.flush().await?;
            anyhow::Ok((session, stream))
        };
        let ((client, mut first), server) = tokio::try_join!(dial, listener.accept())?;
        assert_eq!(client.remote_addr(), Some(addr));
        assert_eq!(server.local_addr(), Some(addr));
        assert!(server.remote_addr().unwrap().ip().is_loopback());
        if name == "tcp" {
            assert_eq!(client.local_addr(), server.remote_addr());
        } else {
            assert_eq!(client.local_addr(), None);
        }

        let mut incoming = server.accept_stream().await?;
        let mut buf = [0; 5];
        incoming.read_exact(&mut buf).await?;
        assert_eq!(&buf, b"first");

        let mut reverse = server.open_stream().await?;
        reverse.write_all(b"other").await?;
        reverse.flush().await?;
        incoming.write_all(b"reply").await?;
        incoming.flush().await?;
        client.accept_stream().await?.read_exact(&mut buf).await?;
        assert_eq!(&buf, b"other");
        first.read_exact(&mut buf).await?;
        assert_eq!(&buf, b"reply");

        client.close().await;
        assert!(client.open_stream().await.is_err());
        let err = client.accept_stream().await.err().unwrap();
        assert_eq!(err.to_string(), "tunnel: session closed");
        server.close().await;
        listener.close().await
    })
    .await?
}

#[tokio::test]
async fn boxed_session_constructors_remain_public() -> anyhow::Result<()> {
    let (a, b) = tokio::io::duplex(4096);
    let client = YamuxSession::client(Box::new(a), None, None);
    let server = YamuxSession::server(Box::new(b), None, None);
    timeout(Duration::from_secs(2), async {
        let mut stream = client.open_stream().await?;
        stream.write_u8(19).await?;
        stream.flush().await?;
        assert_eq!(server.accept_stream().await?.read_u8().await?, 19);
        client.close().await;
        server.close().await;
        anyhow::Ok(())
    })
    .await?
}

fn listen_options(protocol: &str, cert: &str, key: &str) -> TransportListenOptions {
    let mut opts = TransportListenOptions::default();
    if protocol == "quic" {
        opts.quic.cert_file = cert.into();
        opts.quic.key_file = key.into();
    } else {
        opts.websocket.cert_file = cert.into();
        opts.websocket.key_file = key.into();
    }
    opts
}

#[tokio::test]
async fn pem_paths_are_paired_and_trimmed_for_both_listeners() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let crt = dir.path().join("server.crt");
    let key = dir.path().join("server.key");
    let pair = rcgen::generate_simple_self_signed(["localhost".to_string()])?;
    std::fs::write(&crt, pair.cert.pem())?;
    std::fs::write(&key, pair.signing_key.serialize_pem())?;
    let padded_cert = format!(" {} ", crt.display());
    let padded_key = format!(" {} ", key.display());
    for (protocol, label) in [("quic", "quic"), ("ws", "websocket"), ("wss", "websocket")] {
        let tr = transport_by_name(protocol)?;
        for (c, k) in [("cert", "  "), ("", "key")] {
            let opts = listen_options(protocol, c, k);
            let err = tr.listen("127.0.0.1:0", opts).await.err().unwrap();
            assert_eq!(
                err.to_string(),
                format!(
                    "tunnel: {label} requires both cert_file and key_file (or neither to auto-generate)"
                )
            );
        }

        let opts = listen_options(protocol, &padded_cert, &padded_cert);
        let err = tr.listen("127.0.0.1:0", opts).await.err().unwrap();
        assert_eq!(
            err.to_string(),
            format!("tunnel: no private key found in {}", crt.display())
        );

        let opts = listen_options(protocol, &padded_cert, &padded_key);
        tr.listen("127.0.0.1:0", opts).await?.close().await?;
    }
    Ok(())
}

#[tokio::test]
async fn default_dials_reject_untrusted_listener_certificates() -> anyhow::Result<()> {
    // Match main's process default for the normal WebSocket client.
    let _ = rustls::crypto::ring::default_provider().install_default();
    for protocol in ["quic", "wss"] {
        let transport = transport_by_name(protocol)?;
        let listener = transport.listen("127.0.0.1:0", Default::default()).await?;
        let addr = listener.local_addr().unwrap().to_string();
        let result = timeout(Duration::from_secs(4), async {
            let dial = transport.dial(&addr, Default::default());
            tokio::pin!(dial);
            tokio::select! {
                result = &mut dial => result,
                _ = listener.accept() => dial.await,
            }
        })
        .await?;
        let err = result.err().expect("local issuer must not be trusted");
        let details = format!("{err:?}").to_ascii_lowercase().replace(' ', "");
        assert!(
            details.contains("unknownissuer"),
            "{protocol} returned {err:?}"
        );
        listener.close().await?;
    }
    Ok(())
}

#[tokio::test]
async fn portless_connector_registers_at_custom_doh_target() -> anyhow::Result<()> {
    use axum::{Json, Router, routing::get};
    use prism_native::prism::tunnel::{
        connector::{Connector, ConnectorOptions},
        protocol::read_register_request,
    };
    use tokio::sync::watch;

    let transport = transport_by_name("tcp")?;
    let listener = transport.listen("127.0.0.1:0", Default::default()).await?;
    let port = listener.local_addr().unwrap().port();
    let resolver = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let url = format!("http://{}/query", resolver.local_addr()?);
    let app = Router::new().route(
        "/query",
        get(move || async move {
            Json(serde_json::json!({"Answer": [
                {"type":65, "data":format!("1 . alpn=prism-tcp port={port}")}
            ]}))
        }),
    );
    let task = tokio::spawn(async move { axum::serve(resolver, app).await });
    let connector = Connector::new(ConnectorOptions {
        server_addr: "127.0.0.1".into(),
        transport: "auto".into(),
        auth_token: String::new(),
        services: Vec::new(),
        dial_timeout: Duration::from_secs(2),
        quic: Default::default(),
        websocket: Default::default(),
        middleware_dir: None,
        optimizer: None,
        sessions: None,
        doh_servers: vec![url],
    })?;
    let (stop, shutdown) = watch::channel(false);
    let registration = async {
        let session = listener.accept().await?;
        let mut stream = session.accept_stream().await?;
        let request = read_register_request(&mut stream).await?;
        assert_eq!(request.client_type, "connector");
        assert!(request.services.is_empty());
        assert_eq!(stream.read(&mut [0]).await?, 0);
        stop.send(true)?;
        anyhow::Ok(session)
    };
    let (session, ()) = timeout(Duration::from_secs(5), async {
        tokio::try_join!(registration, connector.run_once(shutdown))
    })
    .await??;
    session.close().await;
    task.abort();
    Ok(())
}
