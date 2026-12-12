use super::*;

struct RewritingChain(String);

impl middleware::MiddlewareChain for RewritingChain {
    fn name(&self) -> &str {
        "test"
    }

    fn parse(
        &self,
        input: &[u8],
    ) -> Result<(String, Option<Vec<u8>>), middleware::MiddlewareError> {
        if input.len() < 5 {
            return Err(middleware::MiddlewareError::NeedMoreData);
        }
        assert_eq!(input, b"first");
        Ok(("Play.example.com".into(), Some(b"parsed".to_vec())))
    }

    fn rewrite(&self, prelude: &[u8], selected: &str) -> Option<Vec<u8>> {
        assert_eq!(prelude, b"parsed");
        assert_eq!(selected, self.0);
        Some(b"rewritten".to_vec())
    }
}

async fn exchange(routed: bool, proxy_header: bool) {
    let upstream = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let label = upstream.local_addr().unwrap().to_string();
    let (mut player, conn) = tcp_pair().await;
    let src = player.local_addr().unwrap();
    let dst = player.peer_addr().unwrap();
    let sessions = Arc::new(telemetry::SessionRegistry::new());
    let runtime = tcp_runtime(proxy_header);
    let handler = if routed {
        let route = crate::prism::config::RouteConfig {
            host: vec!["*.example.com".into()],
            upstreams: vec!["tunnel:missing".into(), label.clone()],
            strategy: "sequential".into(),
            middlewares: vec!["test".into()],
        };
        let chain = Arc::new(RewritingChain(label.clone()));
        TcpHandler::routing(TcpRoutingHandlerOptions {
            router: Arc::new(router::Router::new(vec![(route, chain)])),
            sessions: sessions.clone(),
            tunnel_manager: None,
            runtime,
            optimizer: None,
            middleware_dir: None,
        })
    } else {
        TcpHandler::forward(TcpForwardHandlerOptions {
            upstream: label.clone(),
            sessions: sessions.clone(),
            tunnel_manager: None,
            runtime,
            optimizer: None,
            middleware_dir: None,
        })
    };

    let transfer = tokio::spawn(async move { handler.handle(conn).await });
    player.write_all(b"first").await.unwrap();
    let (mut server, _) = upstream.accept().await.unwrap();

    let mut expected = vec![];
    if proxy_header {
        expected.extend_from_slice(b"\r\n\r\n\0\r\nQUIT\n\x21\x11\0\x0c");
        expected.extend_from_slice(&[127, 0, 0, 1, 127, 0, 0, 1]);
        expected.extend_from_slice(&src.port().to_be_bytes());
        expected.extend_from_slice(&dst.port().to_be_bytes());
    }
    expected.extend_from_slice(if routed { b"rewritten" } else { b"first" });
    let mut received = vec![0; expected.len()];
    server.read_exact(&mut received).await.unwrap();
    assert_eq!(received, expected);

    let rows = sessions.snapshot();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].client, src.to_string());
    assert_eq!(rows[0].upstream, label);
    assert_eq!(rows[0].host, if routed { "play.example.com" } else { "" });
    player.write_all(b"more").await.unwrap();
    let mut buf = [0; 4];
    server.read_exact(&mut buf).await.unwrap();
    assert_eq!(&buf, b"more");
    server.write_all(b"back").await.unwrap();
    player.read_exact(&mut buf).await.unwrap();
    assert_eq!(&buf, b"back");
    drop(server);
    drop(player);
    transfer.await.unwrap();
    assert!(sessions.snapshot().is_empty());
}

#[tokio::test]
async fn fixed_and_routed_transfers_keep_header_and_prelude_order() {
    for routed in [false, true] {
        for proxy_header in [false, true] {
            time::timeout(Duration::from_secs(5), exchange(routed, proxy_header))
                .await
                .unwrap_or_else(|_| panic!("stalled routed={routed}, proxy_header={proxy_header}"));
        }
    }
}

#[tokio::test]
async fn rewrite_uses_the_dialed_services_template_or_its_label() {
    let (stream, _peer) = tokio::io::duplex(32);
    let mut upstream = Upstream {
        stream: Box::new(stream),
        label: "tunnel:game".into(),
        service: None,
    };
    let captures = ["Lobby".into()];
    assert_eq!(upstream.rewrite_target(&captures), "tunnel:game");
    for (template, expected) in [("  $1.Backend  ", "lobby.backend"), ("  ", "tunnel:game")] {
        upstream.service = Some(tunnel::protocol::RegisteredService {
            masquerade_host: template.into(),
            ..Default::default()
        });
        assert_eq!(upstream.rewrite_target(&captures), expected);
    }
    upstream.service.as_mut().unwrap().masquerade_host = "$1".into();
    assert_eq!(upstream.rewrite_target(&["".into()]), "tunnel:game");
}
