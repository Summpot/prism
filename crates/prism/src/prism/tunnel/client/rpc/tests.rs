use super::*;
use crate::prism::config::TunnelClientConfig;
use std::time::Duration;

struct HealthControl;

#[async_trait::async_trait]
impl control::ControlHandler for HealthControl {
    fn features(&self) -> u64 {
        control::FEATURE_RPC
    }
    fn auth_enabled(&self) -> bool {
        false
    }
    fn event_watches(&self) -> control::ControlEventWatches {
        control::ControlEventWatches::default()
    }
    async fn authenticate(
        &self,
        _token: &str,
    ) -> Result<crate::prism::auth::AuthIdentity, control::ControlRpcError> {
        Err(control::ControlRpcError::unauthorized("unused"))
    }
    async fn dispatch(
        &self,
        method: control::ControlMethod,
        _ctx: &control::ControlCallContext,
    ) -> Result<control::ControlPayload, control::ControlRpcError> {
        match method {
            control::ControlMethod::Health => Ok(control::ControlPayload::Health { ok: true }),
            _ => Err(control::ControlRpcError::not_found("unhandled")),
        }
    }
}

#[tokio::test]
async fn test_client_e2e_in_band_control_rpc() {
    use crate::prism::tunnel::manager::Manager;
    use crate::prism::tunnel::server::{QuicServerOptions, Server, ServerOptions};

    let server_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let server_addr = server_listener.local_addr().unwrap().to_string();
    drop(server_listener);

    let mgr = Arc::new(Manager::new());
    let control: Arc<dyn control::ControlHandler> = Arc::new(HealthControl);
    let server = Server::new(ServerOptions {
        listen_addr: server_addr.clone(),
        transport: "tcp".into(),
        auth_token: "secret".into(),
        allow_unauthenticated: false,
        quic: QuicServerOptions::default(),
        websocket: Default::default(),
        webtransport: Default::default(),
        manager: mgr.clone(),
        auth_manager: None,
        control: Some(control),
    })
    .unwrap();

    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let srv_shutdown = shutdown_rx.clone();
    tokio::spawn(async move {
        let _ = server.listen_and_serve(srv_shutdown).await;
    });

    let client_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let client_listen_addr = client_listener.local_addr().unwrap().to_string();
    drop(client_listener);

    let client = Arc::new(
        Client::new(TunnelClientConfig {
            server_addr: server_addr.clone(),
            transport: "tcp".into(),
            auth_token: "secret".into(),
            listen_addr: client_listen_addr,
            middleware: None,
            fake_lan_broadcast: false,
            motd_prefix: "".into(),
            optimizer: None,
            websocket: None,
            doh_servers: Vec::new(),
        })
        .unwrap(),
    );

    let c_clone = client.clone();
    let client_shutdown = shutdown_rx.clone();
    tokio::spawn(async move {
        let _ = c_clone.run(client_shutdown).await;
    });

    let mut connected = false;
    for _ in 0..160 {
        tokio::time::sleep(Duration::from_millis(50)).await;
        if client.status().await.state == "connected" {
            connected = true;
            break;
        }
    }
    assert!(connected, "client should be connected");

    let mut payload = None;
    for _ in 0..40 {
        tokio::time::sleep(Duration::from_millis(50)).await;
        if let Ok(p) = client.control_rpc(ControlMethod::Health).await {
            payload = Some(p);
            break;
        }
    }
    assert_eq!(
        payload,
        Some(ControlPayload::Health { ok: true }),
        "in-band $control RPC health"
    );

    // Simulate a closed/dropped control channel stream
    if let Some(ch) = client.control.lock().await.as_ref() {
        ch.close();
    }
    assert!(client.control.lock().await.as_ref().unwrap().is_closed());

    // The next control_rpc call must transparently self-heal and succeed!
    let recovered = client.control_rpc(ControlMethod::Health).await.unwrap();
    assert_eq!(
        recovered,
        ControlPayload::Health { ok: true },
        "should recover seamlessly after control channel was closed"
    );

    // Simultaneous retries must all observe the same negotiated replacement.
    let original = client.ensure_control_channel().await.unwrap();
    original.close();
    let channels =
        futures_util::future::try_join_all((0..8).map(|_| client.ensure_control_channel()))
            .await
            .unwrap();
    assert!(!Arc::ptr_eq(&original, &channels[0]));
    assert!(channels.iter().all(|ch| Arc::ptr_eq(&channels[0], ch)));
    assert_eq!(
        channels[0].call(ControlMethod::Health).await.unwrap(),
        ControlPayload::Health { ok: true }
    );

    shutdown_tx.send(true).unwrap();
}
