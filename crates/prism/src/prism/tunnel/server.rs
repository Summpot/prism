use crate::prism::shutdown::wait_for_shutdown;
use std::sync::Arc;

use tokio::io::AsyncWriteExt;
use tokio::sync::{Mutex, watch};

use crate::prism::auth::{AuthIdentity, AuthManager};
use crate::prism::control::{self, ControlHandler};
use crate::prism::tunnel::{
    manager::Manager,
    protocol,
    transport::{BoxedStream, TransportListenOptions, TransportSession, transport_by_name},
};

#[derive(Debug, Clone, Default)]
pub struct QuicServerOptions {
    pub cert_file: String,
    pub key_file: String,
}

#[derive(Debug, Clone, Default)]
pub struct WebSocketServerOptions {
    pub cert_file: String,
    pub key_file: String,
}

#[derive(Debug, Clone, Default)]
pub struct WebTransportServerOptions {
    pub cert_file: String,
    pub key_file: String,
}

#[derive(Clone)]
pub struct ServerOptions {
    pub listen_addr: String,
    pub transport: String,
    pub auth_token: String,
    pub allow_unauthenticated: bool,
    pub quic: QuicServerOptions,
    pub websocket: WebSocketServerOptions,
    pub webtransport: WebTransportServerOptions,
    pub manager: Arc<Manager>,
    pub auth_manager: Option<Arc<crate::prism::auth::AuthManager>>,
    pub control: Option<Arc<dyn ControlHandler>>,
}

pub struct Server {
    opts: ServerOptions,
}

impl Server {
    pub fn new(opts: ServerOptions) -> anyhow::Result<Self> {
        Ok(Self { opts })
    }

    #[allow(dead_code)]
    pub fn manager(&self) -> Arc<Manager> {
        self.opts.manager.clone()
    }

    pub async fn listen_and_serve(
        &self,
        ctx: tokio::sync::watch::Receiver<bool>,
    ) -> anyhow::Result<()> {
        let tr = transport_by_name(&self.opts.transport)?;

        let ln = tr
            .listen(
                &self.opts.listen_addr,
                TransportListenOptions {
                    quic: crate::prism::tunnel::transport::QuicListenOptions {
                        cert_file: self.opts.quic.cert_file.clone(),
                        key_file: self.opts.quic.key_file.clone(),
                        next_protos: vec![],
                    },
                    websocket: crate::prism::tunnel::transport::WebSocketListenOptions {
                        cert_file: self.opts.websocket.cert_file.clone(),
                        key_file: self.opts.websocket.key_file.clone(),
                    },
                    webtransport: crate::prism::tunnel::transport::WebTransportListenOptions {
                        cert_file: self.opts.webtransport.cert_file.clone(),
                        key_file: self.opts.webtransport.key_file.clone(),
                    },
                },
            )
            .await?;

        tracing::info!(
            addr = %self.opts.listen_addr,
            transport = %tr.name(),
            "tunnel: listening"
        );

        let mut shutdown = ctx.clone();
        let conn_semaphore = Arc::new(tokio::sync::Semaphore::new(1024));
        loop {
            tokio::select! {
                _ = wait_for_shutdown(&mut shutdown) => break,
                sess = ln.accept() => {
                    let sess = sess?;
                    let Ok(permit) = conn_semaphore.clone().try_acquire_owned() else {
                        tracing::warn!("tunnel: max concurrent sessions (1024) reached, rejecting new session");
                        let _ = sess.close().await;
                        continue;
                    };
                    let mgr = self.opts.manager.clone();
                    let token = self.opts.auth_token.clone();
                    let auth_mgr = self.opts.auth_manager.clone();
                    let control = self.opts.control.clone();
                    let allow_unauth = self.opts.allow_unauthenticated;
                    tokio::spawn(async move {
                        let _permit = permit;
                        if let Err(err) = handle_session(mgr, sess, token, auth_mgr, control, allow_unauth).await {
                            tracing::warn!(err=%err, "tunnel: session ended with error");
                        }
                    });
                }
            }
        }

        ln.close().await?;
        Ok(())
    }
}

async fn catalog_for_identity(
    mgr: &Manager,
    auth_mgr: &Option<Arc<AuthManager>>,
    identity: &Option<AuthIdentity>,
    allow_unauthenticated: bool,
    auth_token: &str,
) -> Vec<protocol::RegisteredService> {
    let auth_enabled = !auth_token.trim().is_empty()
        || match auth_mgr {
            Some(am) => am.is_auth_enabled().await,
            None => false,
        };
    if let (Some(am), Some(id)) = (auth_mgr, identity) {
        let all = mgr.active_services().await;
        am.filter_services(id, &all)
    } else if identity.is_some() {
        mgr.active_services().await
    } else if auth_enabled {
        Vec::new()
    } else if allow_unauthenticated {
        mgr.active_services().await
    } else {
        Vec::new()
    }
}

async fn receive_registration(
    session: &dyn TransportSession,
) -> anyhow::Result<(BoxedStream, protocol::RegisterRequest)> {
    // Each phase has its own deadline.
    const REGISTER_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);
    let mut stream = tokio::time::timeout(REGISTER_TIMEOUT, session.accept_stream())
        .await
        .map_err(|_| anyhow::anyhow!("tunnel: register stream accept timeout"))??;
    let request = tokio::time::timeout(REGISTER_TIMEOUT, protocol::read_register_request(&mut stream))
        .await
        .map_err(|_| anyhow::anyhow!("tunnel: register request read timeout"))??;
    Ok((stream, request))
}

async fn handle_session(
    mgr: Arc<Manager>,
    sess: Arc<dyn TransportSession>,
    auth_token: String,
    auth_mgr: Option<Arc<crate::prism::auth::AuthManager>>,
    control: Option<Arc<dyn ControlHandler>>,
    allow_unauthenticated: bool,
) -> anyhow::Result<()> {
    let remote = sess
        .remote_addr()
        .map(|a| a.to_string())
        .unwrap_or_default();

    let (mut reg, req) = match receive_registration(sess.as_ref()).await {
        Ok(registration) => registration,
        Err(err) => {
            // The manager only owns sessions after registration. Dropping the
            // last handle here can leave the transport driver running.
            sess.close().await;
            return Err(err);
        }
    };

    let identity = if req.is_client() {
        let mut id = None;
        if let Some(ref am) = auth_mgr {
            if !req.token.trim().is_empty() {
                id = am.verify_token(&req.token).await;
            }
        }
        if id.is_none() && !auth_token.trim().is_empty() {
            if crate::prism::auth::constant_time_eq_str(&req.token, &auth_token) {
                id = Some(crate::prism::auth::AuthIdentity {
                    user_id: "client".to_string(),
                    username: "Tunnel Client".to_string(),
                    role: crate::prism::auth::UserRole::Member,
                    service_rules: vec!["*".to_string()],
                    is_admin: false,
                });
            }
        }
        id
    } else {
        // Connector mode: connectors publish services, verify against connector token if configured
        if let Some(ref am) = auth_mgr {
            match am.verify_token(&req.token).await {
                Some(ident) => Some(ident),
                None => {
                    if !auth_token.trim().is_empty() && crate::prism::auth::constant_time_eq_str(&req.token, &auth_token) {
                        Some(crate::prism::auth::AuthIdentity {
                            user_id: "connector".to_string(),
                            username: "Tunnel Connector".to_string(),
                            role: crate::prism::auth::UserRole::Member,
                            service_rules: vec!["*".to_string()],
                            is_admin: false,
                        })
                    } else if auth_token.trim().is_empty() && !am.is_auth_enabled().await {
                        if allow_unauthenticated {
                            None
                        } else {
                            tracing::warn!(connector=%remote, "tunnel: unauthenticated connector rejected");
                            sess.close().await;
                            return Ok(());
                        }
                    } else {
                        tracing::warn!(connector=%remote, "tunnel: bad token for connector");
                        sess.close().await;
                        return Ok(());
                    }
                }
            }
        } else if !auth_token.trim().is_empty() {
            if !crate::prism::auth::constant_time_eq_str(&req.token, &auth_token) {
                tracing::warn!(connector=%remote, "tunnel: bad token for connector");
                sess.close().await;
                return Ok(());
            }
            Some(crate::prism::auth::AuthIdentity {
                user_id: "connector".to_string(),
                username: "Tunnel Connector".to_string(),
                role: crate::prism::auth::UserRole::Member,
                service_rules: vec!["*".to_string()],
                is_admin: false,
            })
        } else if allow_unauthenticated {
            None
        } else {
            tracing::warn!(connector=%remote, "tunnel: unauthenticated connector rejected");
            sess.close().await;
            return Ok(());
        }
    };

    if req.is_client() {
        let cid = mgr.next_client_id("cs");
        mgr.register_client_session(cid.clone(), sess.clone())
            .await?;
        tracing::info!(
            cid = %cid,
            client = %remote,
            user = ?identity.as_ref().map(|i| &i.username),
            "tunnel: client sidecar connected"
        );

        let session_identity = Arc::new(Mutex::new(identity));
        let (ident_tx, _) = watch::channel(0u64);

        // Broadcast loop on reg stream sending active services whenever
        // services change or the sidecar authenticates on `$admin`.
        let mgr_broadcast = mgr.clone();
        let auth_mgr_broadcast = auth_mgr.clone();
        let identity_broadcast = session_identity.clone();
        let mut ident_rx = ident_tx.subscribe();

        let auth_token_broadcast = auth_token.clone();
        let broadcast_task = tokio::spawn(async move {
            let mut sub = mgr_broadcast.subscribe();
            let ident = identity_broadcast.lock().await.clone();
            let initial = catalog_for_identity(&mgr_broadcast, &auth_mgr_broadcast, &ident, allow_unauthenticated, &auth_token_broadcast).await;
            if protocol::write_service_catalog(&mut reg, &initial)
                .await
                .is_err()
            {
                return;
            }
            loop {
                tokio::select! {
                    changed = sub.changed() => {
                        if changed.is_err() {
                            break;
                        }
                    }
                    changed = ident_rx.changed() => {
                        if changed.is_err() {
                            break;
                        }
                    }
                }
                let ident = identity_broadcast.lock().await.clone();
                let services =
                    catalog_for_identity(&mgr_broadcast, &auth_mgr_broadcast, &ident, allow_unauthenticated, &auth_token_broadcast).await;
                if protocol::write_service_catalog(&mut reg, &services)
                    .await
                    .is_err()
                {
                    break;
                }
            }
        });

        // Accept streams from connected Client that writes a PRPX header.
        while let Ok(client_stream) = sess.accept_stream().await {
            let mgr = mgr.clone();
            let auth_mgr = auth_mgr.clone();
            let identity = session_identity.clone();
            let ident_tx = ident_tx.clone();
            let control = control.clone();
            let auth_token = auth_token.clone();
            tokio::spawn(async move {
                if let Err(err) = handle_client_stream(
                    mgr,
                    client_stream,
                    auth_mgr,
                    identity,
                    ident_tx,
                    control,
                    auth_token,
                    allow_unauthenticated,
                )
                .await
                {
                    tracing::debug!(err=%err, "tunnel: client stream relay ended");
                }
            });
        }

        broadcast_task.abort();
        mgr.unregister_client_session(&cid).await;
        tracing::info!(cid=%cid, client=%remote, "tunnel: client sidecar disconnected");
    } else {
        let cid = mgr.next_client_id("c");
        mgr.register_client(cid.clone(), sess.clone(), req.services)
            .await?;
        tracing::info!(cid=%cid, client=%remote, "tunnel: connector connected");

        // Hold an accept loop to detect disconnects and close unexpected streams.
        while let Ok(mut st) = sess.accept_stream().await {
            let _ = tokio::time::timeout(std::time::Duration::from_secs(1), st.shutdown()).await;
        }

        mgr.unregister_client(&cid).await;
        tracing::info!(cid=%cid, client=%remote, "tunnel: connector disconnected");
    }

    Ok(())
}

async fn handle_client_stream(
    mgr: Arc<Manager>,
    mut client_stream: BoxedStream,
    auth_mgr: Option<Arc<crate::prism::auth::AuthManager>>,
    identity: Arc<Mutex<Option<AuthIdentity>>>,
    ident_tx: watch::Sender<u64>,
    control: Option<Arc<dyn ControlHandler>>,
    auth_token: String,
    allow_unauthenticated: bool,
) -> anyhow::Result<()> {
    let (kind, service_name, flags) =
        protocol::read_proxy_stream_header_with_flags(&mut client_stream).await?;

    if service_name == protocol::CONTROL_SERVICE_NAME {
        // Any sidecar may open `$control`. Public auth methods work without a
        // session; management methods still require an authorized identity on the channel.
        if let Some(handler) = control {
            if let Err(err) = control::serve_with_shared_identity(
                client_stream,
                handler,
                identity,
                Some(ident_tx),
            )
            .await
            {
                tracing::debug!(err = %err, "tunnel: $control control channel ended");
            }
        } else {
            tracing::warn!("tunnel: $control stream requested but control handler is not configured");
        }
        return Ok(());
    }

    let auth_configured = !auth_token.trim().is_empty()
        || if let Some(ref am) = auth_mgr {
            am.is_auth_enabled().await
        } else {
            false
        };

    if auth_configured && !allow_unauthenticated {
        let ident = identity.lock().await.clone();
        let Some(ref id) = ident else {
            tracing::warn!(
                service = %service_name,
                "tunnel: unauthenticated client stream blocked (login required)"
            );
            return Ok(());
        };

        if let Some(ref am) = auth_mgr {
            if !am.can_access_service(id, &service_name) {
                tracing::warn!(
                    user = %id.username,
                    service = %service_name,
                    "tunnel: unauthorized client stream blocked by ACL"
                );
                return Ok(());
            }
        }
    }

    match kind {
        protocol::ProxyStreamKind::Tcp => {
            let (mut conn_stream, _meta) = if flags != 0 {
                mgr.dial_service_tcp_with_flags(&service_name, flags)
                    .await?
            } else {
                mgr.dial_service_tcp_with_meta(&service_name).await?
            };
            let _ = tokio::io::copy_bidirectional(&mut client_stream, &mut conn_stream).await;
        }
        protocol::ProxyStreamKind::Udp => {
            let mut conn_stream = mgr.dial_service_udp(&service_name).await?;
            let _ = tokio::io::copy_bidirectional(&mut client_stream, &mut conn_stream).await;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::SocketAddr;
    use tokio::io::AsyncReadExt;
    use tokio::sync::mpsc;

    struct MockSession {
        accept_rx: tokio::sync::Mutex<mpsc::Receiver<crate::prism::tunnel::transport::BoxedStream>>,
        open_tx:
            tokio::sync::Mutex<Option<mpsc::Sender<crate::prism::tunnel::transport::BoxedStream>>>,
        close_tx: tokio::sync::watch::Sender<bool>,
    }

    impl MockSession {
        fn new(
            rx: mpsc::Receiver<crate::prism::tunnel::transport::BoxedStream>,
            tx: Option<mpsc::Sender<crate::prism::tunnel::transport::BoxedStream>>,
        ) -> Self {
            let (close_tx, _) = tokio::sync::watch::channel(false);
            Self {
                accept_rx: tokio::sync::Mutex::new(rx),
                open_tx: tokio::sync::Mutex::new(tx),
                close_tx,
            }
        }
    }

    #[async_trait::async_trait]
    impl crate::prism::tunnel::transport::TransportSession for MockSession {
        async fn open_stream(
            &self,
        ) -> anyhow::Result<crate::prism::tunnel::transport::BoxedStream> {
            let (client_side, server_side) = tokio::io::duplex(64 * 1024);
            let guard = self.open_tx.lock().await;
            if let Some(tx) = guard.as_ref() {
                tx.send(Box::new(server_side))
                    .await
                    .map_err(|e| anyhow::anyhow!("{e}"))?;
            }
            Ok(Box::new(client_side))
        }

        async fn accept_stream(
            &self,
        ) -> anyhow::Result<crate::prism::tunnel::transport::BoxedStream> {
            let mut close_rx = self.close_tx.subscribe();
            if *close_rx.borrow() {
                return Err(anyhow::anyhow!("closed"));
            }
            let mut guard = self.accept_rx.lock().await;
            tokio::select! {
                _ = close_rx.changed() => Err(anyhow::anyhow!("closed")),
                res = guard.recv() => res.ok_or_else(|| anyhow::anyhow!("channel closed")),
            }
        }

        async fn close(&self) {
            let _ = self.close_tx.send(true);
        }
        fn remote_addr(&self) -> Option<SocketAddr> {
            None
        }
        fn local_addr(&self) -> Option<SocketAddr> {
            None
        }
    }

    #[tokio::test]
    async fn accept_failure_closes_the_unregistered_session() {
        let (tx, rx) = mpsc::channel(1);
        drop(tx);
        let session = Arc::new(MockSession::new(rx, None));
        let closed = session.close_tx.subscribe();
        let result = handle_session(
            Arc::new(Manager::new()),
            session,
            String::new(),
            None,
            None,
            false,
        )
        .await;
        assert_eq!(result.unwrap_err().to_string(), "channel closed");
        assert!(*closed.borrow());
    }

    #[tokio::test]
    async fn interrupted_registration_releases_the_multiplexer() -> anyhow::Result<()> {
        use crate::prism::tunnel::transport::websocket::YamuxSession;
        use std::time::Duration;

        let mgr = Arc::new(Manager::new());
        let (outbound, inbound) = tokio::io::duplex(4096);
        let peer = YamuxSession::client(Box::new(outbound), None, None);
        let server = Arc::new(YamuxSession::server(Box::new(inbound), None, None));
        let mut stream = peer.open_stream().await?;
        stream.write_all(b"P").await?;
        stream.shutdown().await?;
        let result = handle_session(mgr.clone(), server, String::new(), None, None, false).await;
        assert!(result.is_err());
        assert_eq!(mgr.client_sessions_count().await, 0);
        assert!(mgr.active_services().await.is_empty());
        // No owner remains to service the registration. The driver must release
        // its socket without requiring the peer to initiate another stream.
        let closed = tokio::time::timeout(Duration::from_secs(1), peer.accept_stream()).await;
        peer.close().await;
        assert!(matches!(closed, Ok(Err(_))));
        Ok(())
    }

    #[tokio::test]
    async fn server_connector_registration_registers_services() {
        let mgr = Arc::new(Manager::new());
        let (accept_tx, accept_rx) = mpsc::channel(16);
        let sess = Arc::new(MockSession::new(accept_rx, None));

        let (mut reg_client, reg_server) = tokio::io::duplex(4096);
        accept_tx.send(Box::new(reg_server)).await.unwrap();

        // Write connector register request
        let req = protocol::RegisterRequest {
            client_type: "connector".into(),
            token: "secret".into(),
            services: vec![protocol::RegisteredService {
                name: "test-svc".into(),
                proto: "tcp".into(),
                local_addr: "127.0.0.1:8080".into(),
                route_only: false,
                remote_addr: "".into(),
                masquerade_host: "".into(),
                middleware: None,
                optimizer: None,
            }],
        };

        tokio::spawn(async move {
            protocol::write_register_request(&mut reg_client, &req)
                .await
                .unwrap();
        });

        let mgr_clone = mgr.clone();
        let sess_clone = sess.clone();
        let handle = tokio::spawn(async move {
            let _ = handle_session(mgr_clone, sess_clone, "secret".into(), None, None, false).await;
        });

        // Wait briefly for registration
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        assert!(mgr.has_service("test-svc").await);

        let active = mgr.active_services().await;
        assert_eq!(active.len(), 1);
        assert_eq!(active[0].name, "test-svc");

        drop(accept_tx);
        let _ = handle.await;
    }

    #[tokio::test]
    async fn server_client_sidecar_receives_catalog_broadcast() {
        let mgr = Arc::new(Manager::new());
        let (accept_tx, accept_rx) = mpsc::channel(16);
        let sess = Arc::new(MockSession::new(accept_rx, None));

        let (mut reg_client, reg_server) = tokio::io::duplex(4096);
        accept_tx.send(Box::new(reg_server)).await.unwrap();

        // Write client sidecar register request
        let req = protocol::RegisterRequest {
            client_type: "client".into(),
            token: "".into(),
            services: vec![],
        };

        let w_handle = tokio::spawn(async move {
            protocol::write_register_request(&mut reg_client, &req)
                .await
                .unwrap();
            // Read initial service catalog
            let catalog1 = protocol::read_service_catalog(&mut reg_client)
                .await
                .unwrap();
            // Wait for next catalog after service added
            let catalog2 = protocol::read_service_catalog(&mut reg_client)
                .await
                .unwrap();
            (catalog1, catalog2)
        });

        let mgr_clone = mgr.clone();
        let sess_clone = sess.clone();
        tokio::spawn(async move {
            let _ = handle_session(mgr_clone, sess_clone, "".into(), None, None, true).await;
        });

        // Initially empty
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;

        // Register a service on connector
        let (conn_tx, conn_rx) = mpsc::channel(16);
        let conn_sess = Arc::new(MockSession::new(conn_rx, None));
        let (mut conn_reg_c, conn_reg_s) = tokio::io::duplex(4096);
        conn_tx.send(Box::new(conn_reg_s)).await.unwrap();

        let conn_req = protocol::RegisterRequest {
            client_type: "connector".into(),
            token: "".into(),
            services: vec![protocol::RegisteredService {
                name: "dyn-svc".into(),
                proto: "tcp".into(),
                local_addr: "127.0.0.1:9090".into(),
                ..Default::default()
            }],
        };
        tokio::spawn(async move {
            protocol::write_register_request(&mut conn_reg_c, &conn_req)
                .await
                .unwrap();
        });

        let mgr_c = mgr.clone();
        let conn_sess_clone = conn_sess.clone();
        tokio::spawn(async move {
            let _ = handle_session(mgr_c, conn_sess_clone, "".into(), None, None, true).await;
        });

        let (c1, c2) = w_handle.await.unwrap();
        assert_eq!(c1.len(), 0);
        assert_eq!(c2.len(), 1);
        assert_eq!(c2[0].name, "dyn-svc");

        sess.close().await;
        conn_sess.close().await;
        drop(accept_tx);
        drop(conn_tx);
    }

    #[tokio::test]
    async fn server_relays_raw_bytes_between_client_stream_and_connector_stream() {
        let mgr = Arc::new(Manager::new());

        // 1. Setup connector session
        let (conn_accept_tx, conn_accept_rx) = mpsc::channel(16);
        let (conn_open_tx, mut conn_open_rx) = mpsc::channel(16);
        let conn_sess = Arc::new(MockSession::new(conn_accept_rx, Some(conn_open_tx)));

        let (mut conn_reg_c, conn_reg_s) = tokio::io::duplex(4096);
        conn_accept_tx.send(Box::new(conn_reg_s)).await.unwrap();
        let conn_req = protocol::RegisterRequest {
            client_type: "connector".into(),
            token: "".into(),
            services: vec![protocol::RegisteredService {
                name: "echo".into(),
                proto: "tcp".into(),
                local_addr: "127.0.0.1:80".into(),
                ..Default::default()
            }],
        };
        tokio::spawn(async move {
            protocol::write_register_request(&mut conn_reg_c, &conn_req)
                .await
                .unwrap();
        });
        let mgr_c = mgr.clone();
        let conn_sess_clone = conn_sess.clone();
        tokio::spawn(async move {
            let _ = handle_session(mgr_c, conn_sess_clone, "".into(), None, None, true).await;
        });

        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        assert!(mgr.has_service("echo").await);

        // 2. Setup client sidecar session
        let (client_accept_tx, client_accept_rx) = mpsc::channel(16);
        let client_sess = Arc::new(MockSession::new(client_accept_rx, None));
        let (mut client_reg_c, client_reg_s) = tokio::io::duplex(4096);
        client_accept_tx.send(Box::new(client_reg_s)).await.unwrap();
        let client_req = protocol::RegisterRequest {
            client_type: "client".into(),
            token: "".into(),
            services: vec![],
        };
        tokio::spawn(async move {
            protocol::write_register_request(&mut client_reg_c, &client_req)
                .await
                .unwrap();
        });
        let mgr_cs = mgr.clone();
        let client_sess_clone = client_sess.clone();
        tokio::spawn(async move {
            let _ = handle_session(mgr_cs, client_sess_clone, "".into(), None, None, true).await;
        });

        tokio::time::sleep(std::time::Duration::from_millis(50)).await;

        // 3. Client opens stream to server
        let (mut client_stream_c, client_stream_s) = tokio::io::duplex(4096);
        client_accept_tx
            .send(Box::new(client_stream_s))
            .await
            .unwrap();

        // Write PRPX header from client
        protocol::write_proxy_stream_header_with_flags(
            &mut client_stream_c,
            protocol::ProxyStreamKind::Tcp,
            "echo",
            0,
        )
        .await
        .unwrap();

        // Write client payload
        client_stream_c.write_all(b"PING").await.unwrap();

        // Connector accepts stream opened by manager.dial_service_tcp_with_meta
        let mut conn_stream_s = conn_open_rx.recv().await.unwrap();
        // Read header on connector
        let (kind, svc, flags) = protocol::read_proxy_stream_header_with_flags(&mut conn_stream_s)
            .await
            .unwrap();
        assert_eq!(kind, protocol::ProxyStreamKind::Tcp);
        assert_eq!(svc, "echo");
        assert_eq!(flags, 0);

        // Read payload on connector
        let mut buf = [0u8; 4];
        conn_stream_s.read_exact(&mut buf).await.unwrap();
        assert_eq!(&buf, b"PING");

        // Connector sends reply
        conn_stream_s.write_all(b"PONG").await.unwrap();

        // Client receives reply
        let mut reply = [0u8; 4];
        client_stream_c.read_exact(&mut reply).await.unwrap();
        assert_eq!(&reply, b"PONG");

        client_sess.close().await;
        conn_sess.close().await;
        drop(conn_accept_tx);
        drop(client_accept_tx);
    }

    #[tokio::test]
    async fn server_filters_catalog_and_blocks_unauthorized_dial_by_acl() {
        use crate::prism::auth::{AuthConfig, AuthManager, UserRecord, UserRole};

        let auth = Arc::new(AuthManager::new(AuthConfig::default(), None));
        let user = UserRecord {
            id: "u_alice".into(),
            username: "alice".into(),
            display_name: None,
            avatar_url: None,
            role: UserRole::Member,
            service_rules: vec!["mc-*".into()],
            created_at_unix_ms: 100,
            last_login_unix_ms: 100,
        };
        auth.upsert_user(user).await.unwrap();
        let (alice_token, _) = auth
            .create_client_token("u_alice", "Alice PC", None)
            .await
            .unwrap();

        let mgr = Arc::new(Manager::new());

        // 1. Connector registers two services: mc-survival and secret-database
        let (conn_tx, conn_rx) = mpsc::channel(16);
        let (conn_open_tx, mut conn_open_rx) = mpsc::channel(16);
        let conn_sess = Arc::new(MockSession::new(conn_rx, Some(conn_open_tx)));
        let (mut conn_reg_c, conn_reg_s) = tokio::io::duplex(4096);
        conn_tx.send(Box::new(conn_reg_s)).await.unwrap();

        let conn_req = protocol::RegisterRequest {
            client_type: "connector".into(),
            token: "conn_secret".into(),
            services: vec![
                protocol::RegisteredService {
                    name: "mc-survival".into(),
                    proto: "tcp".into(),
                    local_addr: "127.0.0.1:25565".into(),
                    ..Default::default()
                },
                protocol::RegisteredService {
                    name: "secret-database".into(),
                    proto: "tcp".into(),
                    local_addr: "127.0.0.1:3306".into(),
                    ..Default::default()
                },
            ],
        };
        tokio::spawn(async move {
            protocol::write_register_request(&mut conn_reg_c, &conn_req)
                .await
                .unwrap();
        });

        let mgr_c = mgr.clone();
        let conn_sess_c = conn_sess.clone();
        let auth_c = auth.clone();
        tokio::spawn(async move {
            let _ =
                handle_session(mgr_c, conn_sess_c, "conn_secret".into(), Some(auth_c), None, false).await;
        });

        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        assert_eq!(mgr.active_services().await.len(), 2);

        // 2. Alice connects as client with her token
        let (client_tx, client_rx) = mpsc::channel(16);
        let client_sess = Arc::new(MockSession::new(client_rx, None));
        let (mut client_reg_c, client_reg_s) = tokio::io::duplex(4096);
        client_tx.send(Box::new(client_reg_s)).await.unwrap();

        let client_req = protocol::RegisterRequest {
            client_type: "client".into(),
            token: alice_token,
            services: vec![],
        };

        let cat_handle = tokio::spawn(async move {
            protocol::write_register_request(&mut client_reg_c, &client_req)
                .await
                .unwrap();
            protocol::read_service_catalog(&mut client_reg_c)
                .await
                .unwrap()
        });

        let mgr_cs = mgr.clone();
        let client_sess_c = client_sess.clone();
        let auth_cs = auth.clone();
        tokio::spawn(async move {
            let _ = handle_session(mgr_cs, client_sess_c, "".into(), Some(auth_cs), None, false).await;
        });

        // 3. Verify that Alice ONLY sees mc-survival in catalog (secret-database filtered out)
        let catalog = cat_handle.await.unwrap();
        assert_eq!(catalog.len(), 1);
        assert_eq!(catalog[0].name, "mc-survival");

        // 4. Alice attempts to dial unauthorized "secret-database"
        let (mut dial_client, dial_server) = tokio::io::duplex(4096);
        client_tx.send(Box::new(dial_server)).await.unwrap();

        protocol::write_proxy_stream_header(
            &mut dial_client,
            protocol::ProxyStreamKind::Tcp,
            "secret-database",
        )
        .await
        .unwrap();
        dial_client.write_all(b"HACK").await.unwrap();

        // Connector should NOT receive any dial stream because server ACL blocked it!
        let dialed =
            tokio::time::timeout(std::time::Duration::from_millis(100), conn_open_rx.recv()).await;
        assert!(dialed.is_err()); // timed out = blocked!

        client_sess.close().await;
        conn_sess.close().await;
    }

    struct HealthControl;

    #[async_trait::async_trait]
    impl ControlHandler for HealthControl {
        fn features(&self) -> u64 {
            crate::prism::control::FEATURE_RPC
        }
        fn auth_enabled(&self) -> bool {
            false
        }
        fn event_watches(&self) -> crate::prism::control::ControlEventWatches {
            crate::prism::control::ControlEventWatches::default()
        }
        async fn authenticate(
            &self,
            _token: &str,
        ) -> Result<crate::prism::auth::AuthIdentity, crate::prism::control::ControlRpcError> {
            Err(crate::prism::control::ControlRpcError::unauthorized("unused"))
        }
        async fn dispatch(
            &self,
            method: crate::prism::control::ControlMethod,
            _ctx: &crate::prism::control::ControlCallContext,
        ) -> Result<crate::prism::control::ControlPayload, crate::prism::control::ControlRpcError> {
            match method {
                crate::prism::control::ControlMethod::Health => {
                    Ok(crate::prism::control::ControlPayload::Health { ok: true })
                }
                _ => Err(crate::prism::control::ControlRpcError::not_found("unhandled")),
            }
        }
    }

    #[tokio::test]
    async fn server_admin_stream_dispatches_health() {
        let mgr = Arc::new(Manager::new());
        let control: Arc<dyn ControlHandler> = Arc::new(HealthControl);

        let (client_accept_tx, client_accept_rx) = mpsc::channel(16);
        let client_sess = Arc::new(MockSession::new(client_accept_rx, None));
        let (mut client_reg_c, client_reg_s) = tokio::io::duplex(4096);
        client_accept_tx.send(Box::new(client_reg_s)).await.unwrap();

        let client_req = protocol::RegisterRequest {
            client_type: "client".into(),
            token: "admin_token".into(),
            services: vec![],
        };
        tokio::spawn(async move {
            protocol::write_register_request(&mut client_reg_c, &client_req)
                .await
                .unwrap();
        });

        let mgr_cs = mgr.clone();
        let client_sess_clone = client_sess.clone();
        tokio::spawn(async move {
            let _ = handle_session(
                mgr_cs,
                client_sess_clone,
                "admin_token".into(),
                None,
                Some(control),
                false,
            )
            .await;
        });

        tokio::time::sleep(std::time::Duration::from_millis(50)).await;

        let (mut client_stream_c, client_stream_s) = tokio::io::duplex(64 * 1024);
        client_accept_tx
            .send(Box::new(client_stream_s))
            .await
            .unwrap();

        protocol::write_proxy_stream_header(
            &mut client_stream_c,
            protocol::ProxyStreamKind::Tcp,
            protocol::CONTROL_SERVICE_NAME,
        )
        .await
        .unwrap();

        let ch = crate::prism::control::connect(
            Box::new(client_stream_c),
            crate::prism::control::FEATURE_RPC,
        )
        .await
        .expect("control handshake");
        let payload = ch
            .call(crate::prism::control::ControlMethod::Health)
            .await
            .expect("health");
        assert_eq!(
            payload,
            crate::prism::control::ControlPayload::Health { ok: true }
        );
        ch.close();
        client_sess.close().await;
    }

    #[tokio::test]
    async fn server_admin_stream_allows_member_session() {
        use crate::prism::auth::{AuthConfig, AuthManager, UserRecord, UserRole};

        let auth = Arc::new(AuthManager::new(AuthConfig::default(), None));
        let user = UserRecord {
            id: "u_bob".into(),
            username: "bob".into(),
            display_name: None,
            avatar_url: None,
            role: UserRole::Member,
            service_rules: vec!["*".into()],
            created_at_unix_ms: 100,
            last_login_unix_ms: 100,
        };
        auth.upsert_user(user).await.unwrap();
        let (bob_token, _) = auth
            .create_client_token("u_bob", "Bob PC", None)
            .await
            .unwrap();

        let mgr = Arc::new(Manager::new());

        let (client_accept_tx, client_accept_rx) = mpsc::channel(16);
        let client_sess = Arc::new(MockSession::new(client_accept_rx, None));
        let (mut client_reg_c, client_reg_s) = tokio::io::duplex(4096);
        client_accept_tx.send(Box::new(client_reg_s)).await.unwrap();

        let client_req = protocol::RegisterRequest {
            client_type: "client".into(),
            token: bob_token,
            services: vec![],
        };
        tokio::spawn(async move {
            protocol::write_register_request(&mut client_reg_c, &client_req)
                .await
                .unwrap();
        });

        let mgr_cs = mgr.clone();
        let client_sess_clone = client_sess.clone();
        let auth_clone = auth.clone();
        let control: Arc<dyn ControlHandler> = Arc::new(HealthControl);
        tokio::spawn(async move {
            let _ = handle_session(
                mgr_cs,
                client_sess_clone,
                "".into(),
                Some(auth_clone),
                Some(control),
                false,
            )
            .await;
        });

        tokio::time::sleep(std::time::Duration::from_millis(50)).await;

        let (mut client_stream_c, client_stream_s) = tokio::io::duplex(64 * 1024);
        client_accept_tx
            .send(Box::new(client_stream_s))
            .await
            .unwrap();

        protocol::write_proxy_stream_header(
            &mut client_stream_c,
            protocol::ProxyStreamKind::Tcp,
            protocol::CONTROL_SERVICE_NAME,
        )
        .await
        .unwrap();

        let ch = crate::prism::control::connect(
            Box::new(client_stream_c),
            crate::prism::control::FEATURE_RPC,
        )
        .await
        .expect("members may open $control");
        let payload = ch
            .call(crate::prism::control::ControlMethod::Health)
            .await
            .expect("health");
        assert_eq!(
            payload,
            crate::prism::control::ControlPayload::Health { ok: true }
        );
        ch.close();
        client_sess.close().await;
    }

    struct TokenControl {
        auth: Arc<crate::prism::auth::AuthManager>,
    }

    #[async_trait::async_trait]
    impl ControlHandler for TokenControl {
        fn features(&self) -> u64 {
            crate::prism::control::FEATURE_RPC | crate::prism::control::FEATURE_AUTH
        }
        fn auth_enabled(&self) -> bool {
            true
        }
        fn event_watches(&self) -> crate::prism::control::ControlEventWatches {
            crate::prism::control::ControlEventWatches::default()
        }
        async fn authenticate(
            &self,
            token: &str,
        ) -> Result<crate::prism::auth::AuthIdentity, crate::prism::control::ControlRpcError> {
            self.auth.verify_token(token).await.ok_or_else(|| {
                crate::prism::control::ControlRpcError::unauthorized("invalid bearer token")
            })
        }
        async fn dispatch(
            &self,
            method: crate::prism::control::ControlMethod,
            _ctx: &crate::prism::control::ControlCallContext,
        ) -> Result<crate::prism::control::ControlPayload, crate::prism::control::ControlRpcError> {
            match method {
                crate::prism::control::ControlMethod::Health => {
                    Ok(crate::prism::control::ControlPayload::Health { ok: true })
                }
                crate::prism::control::ControlMethod::AuthSession => {
                    Ok(crate::prism::control::ControlPayload::AuthSession(
                        crate::prism::control::AuthSessionSnapshot::unauthenticated(),
                    ))
                }
                _ => Err(crate::prism::control::ControlRpcError::not_found("unhandled")),
            }
        }
    }

    #[tokio::test]
    async fn server_catalog_updates_after_admin_authenticate() {
        use crate::prism::auth::{AuthConfig, AuthManager, UserRecord, UserRole};

        let auth = Arc::new(AuthManager::new(AuthConfig::default(), None));
        let user = UserRecord {
            id: "u_alice".into(),
            username: "alice".into(),
            display_name: None,
            avatar_url: None,
            role: UserRole::Member,
            service_rules: vec!["mc-*".into()],
            created_at_unix_ms: 100,
            last_login_unix_ms: 100,
        };
        auth.upsert_user(user).await.unwrap();
        let (alice_token, _) = auth
            .create_client_token("u_alice", "Alice PC", None)
            .await
            .unwrap();

        let mgr = Arc::new(Manager::new());

        let (conn_tx, conn_rx) = mpsc::channel(16);
        let conn_sess = Arc::new(MockSession::new(conn_rx, None));
        let (mut conn_reg_c, conn_reg_s) = tokio::io::duplex(4096);
        conn_tx.send(Box::new(conn_reg_s)).await.unwrap();
        let conn_req = protocol::RegisterRequest {
            client_type: "connector".into(),
            token: "conn_secret".into(),
            services: vec![protocol::RegisteredService {
                name: "mc-survival".into(),
                proto: "tcp".into(),
                local_addr: "127.0.0.1:25565".into(),
                ..Default::default()
            }],
        };
        tokio::spawn(async move {
            protocol::write_register_request(&mut conn_reg_c, &conn_req)
                .await
                .unwrap();
        });
        let mgr_c = mgr.clone();
        let conn_sess_c = conn_sess.clone();
        let auth_c = auth.clone();
        tokio::spawn(async move {
            let _ =
                handle_session(mgr_c, conn_sess_c, "conn_secret".into(), Some(auth_c), None, false).await;
        });
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        assert_eq!(mgr.active_services().await.len(), 1);

        let (client_tx, client_rx) = mpsc::channel(16);
        let client_sess = Arc::new(MockSession::new(client_rx, None));
        let (mut client_reg_c, client_reg_s) = tokio::io::duplex(4096);
        client_tx.send(Box::new(client_reg_s)).await.unwrap();

        let (first_tx, first_rx) = tokio::sync::oneshot::channel();
        let cat_handle = tokio::spawn(async move {
            let client_req = protocol::RegisterRequest {
                client_type: "client".into(),
                token: "".into(),
                services: vec![],
            };
            protocol::write_register_request(&mut client_reg_c, &client_req)
                .await
                .unwrap();
            let first = protocol::read_service_catalog(&mut client_reg_c)
                .await
                .unwrap();
            first_tx.send(first).unwrap();
            protocol::read_service_catalog(&mut client_reg_c)
                .await
                .unwrap()
        });

        let mgr_cs = mgr.clone();
        let client_sess_c = client_sess.clone();
        let auth_cs = auth.clone();
        let control: Arc<dyn ControlHandler> = Arc::new(TokenControl { auth: auth.clone() });
        tokio::spawn(async move {
            let _ = handle_session(mgr_cs, client_sess_c, "".into(), Some(auth_cs), Some(control), false)
                .await;
        });

        let first = tokio::time::timeout(std::time::Duration::from_secs(2), first_rx)
            .await
            .expect("initial catalog")
            .unwrap();
        assert_eq!(first.len(), 0);

        let (mut client_stream_c, client_stream_s) = tokio::io::duplex(64 * 1024);
        client_tx.send(Box::new(client_stream_s)).await.unwrap();
        protocol::write_proxy_stream_header(
            &mut client_stream_c,
            protocol::ProxyStreamKind::Tcp,
            protocol::CONTROL_SERVICE_NAME,
        )
        .await
        .unwrap();

        let ch = crate::prism::control::connect(
            Box::new(client_stream_c),
            crate::prism::control::FEATURE_RPC | crate::prism::control::FEATURE_AUTH,
        )
        .await
        .expect("control handshake");
        let session = ch
            .call(crate::prism::control::ControlMethod::Authenticate {
                token: alice_token,
            })
            .await
            .expect("authenticate");
        match session {
            crate::prism::control::ControlPayload::AuthSession(s) => {
                assert!(s.authenticated);
                assert_eq!(s.username.as_deref(), Some("alice"));
            }
            other => panic!("{other:?}"),
        }

        let second = tokio::time::timeout(std::time::Duration::from_secs(2), cat_handle)
            .await
            .expect("updated catalog")
            .unwrap();
        assert_eq!(second.len(), 1);
        assert_eq!(second[0].name, "mc-survival");

        ch.close();
        client_sess.close().await;
        conn_sess.close().await;
    }

    #[tokio::test]
    async fn server_unauthenticated_client_sees_catalog_when_auth_not_enabled() {
        use crate::prism::auth::{AuthConfig, AuthManager};

        let auth = Arc::new(AuthManager::new(AuthConfig::default(), None));
        let mgr = Arc::new(Manager::new());

        let (conn_tx, conn_rx) = mpsc::channel(16);
        let conn_sess = Arc::new(MockSession::new(conn_rx, None));
        let (mut conn_reg_c, conn_reg_s) = tokio::io::duplex(4096);
        conn_tx.send(Box::new(conn_reg_s)).await.unwrap();

        let conn_req = protocol::RegisterRequest {
            client_type: "connector".into(),
            token: "".into(),
            services: vec![protocol::RegisteredService {
                name: "mc-server".into(),
                proto: "tcp".into(),
                local_addr: "127.0.0.1:25565".into(),
                ..Default::default()
            }],
        };
        tokio::spawn(async move {
            protocol::write_register_request(&mut conn_reg_c, &conn_req)
                .await
                .unwrap();
        });

        let mgr_c = mgr.clone();
        let conn_sess_c = conn_sess.clone();
        let auth_c = auth.clone();
        tokio::spawn(async move {
            let _ = handle_session(mgr_c, conn_sess_c, "".into(), Some(auth_c), None, true).await;
        });

        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        assert_eq!(mgr.active_services().await.len(), 1);

        let (client_tx, client_rx) = mpsc::channel(16);
        let client_sess = Arc::new(MockSession::new(client_rx, None));
        let (mut client_reg_c, client_reg_s) = tokio::io::duplex(4096);
        client_tx.send(Box::new(client_reg_s)).await.unwrap();

        let client_req = protocol::RegisterRequest {
            client_type: "client".into(),
            token: "".into(),
            services: vec![],
        };

        let cat_handle = tokio::spawn(async move {
            protocol::write_register_request(&mut client_reg_c, &client_req)
                .await
                .unwrap();
            protocol::read_service_catalog(&mut client_reg_c)
                .await
                .unwrap()
        });

        let mgr_cs = mgr.clone();
        let client_sess_c = client_sess.clone();
        let auth_cs = auth.clone();
        tokio::spawn(async move {
            let _ = handle_session(mgr_cs, client_sess_c, "".into(), Some(auth_cs), None, true).await;
        });

        let catalog = cat_handle.await.unwrap();
        assert_eq!(catalog.len(), 1);
        assert_eq!(catalog[0].name, "mc-server");

        client_sess.close().await;
        conn_sess.close().await;
    }

    #[tokio::test]
    async fn server_unauthenticated_client_allowed_to_connect_but_blocked_from_services() {
        use crate::prism::auth::{AuthConfig, AuthManager, GitHubOAuthConfig};

        let auth = Arc::new(AuthManager::new(
            AuthConfig {
                github: Some(GitHubOAuthConfig {
                    enabled: true,
                    client_id: "test-id".into(),
                    client_secret: "test-secret".into(),
                    ..Default::default()
                }),
                ..Default::default()
            },
            None,
        ));
        let mgr = Arc::new(Manager::new());

        // 1. Connector registers a game service
        let (conn_tx, conn_rx) = mpsc::channel(16);
        let (conn_open_tx, mut conn_open_rx) = mpsc::channel(16);
        let conn_sess = Arc::new(MockSession::new(conn_rx, Some(conn_open_tx)));
        let (mut conn_reg_c, conn_reg_s) = tokio::io::duplex(4096);
        conn_tx.send(Box::new(conn_reg_s)).await.unwrap();

        let conn_req = protocol::RegisterRequest {
            client_type: "connector".into(),
            token: "conn_secret".into(),
            services: vec![protocol::RegisteredService {
                name: "mc-server".into(),
                proto: "tcp".into(),
                local_addr: "127.0.0.1:25565".into(),
                ..Default::default()
            }],
        };
        tokio::spawn(async move {
            protocol::write_register_request(&mut conn_reg_c, &conn_req)
                .await
                .unwrap();
        });

        let mgr_c = mgr.clone();
        let conn_sess_c = conn_sess.clone();
        let auth_c = auth.clone();
        tokio::spawn(async move {
            let _ =
                handle_session(mgr_c, conn_sess_c, "conn_secret".into(), Some(auth_c), None, false).await;
        });

        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        assert_eq!(mgr.active_services().await.len(), 1);

        // 2. Unauthenticated client connects without any token
        let (client_tx, client_rx) = mpsc::channel(16);
        let client_sess = Arc::new(MockSession::new(client_rx, None));
        let (mut client_reg_c, client_reg_s) = tokio::io::duplex(4096);
        client_tx.send(Box::new(client_reg_s)).await.unwrap();

        let client_req = protocol::RegisterRequest {
            client_type: "client".into(),
            token: "".into(), // No token!
            services: vec![],
        };

        let cat_handle = tokio::spawn(async move {
            protocol::write_register_request(&mut client_reg_c, &client_req)
                .await
                .unwrap();
            protocol::read_service_catalog(&mut client_reg_c)
                .await
                .unwrap()
        });

        let mgr_cs = mgr.clone();
        let client_sess_c = client_sess.clone();
        let auth_cs = auth.clone();
        tokio::spawn(async move {
            let _ = handle_session(mgr_cs, client_sess_c, "".into(), Some(auth_cs), None, false).await;
        });

        // 3. Verify unauthenticated client receives EMPTY service catalog
        let catalog = cat_handle.await.unwrap();
        assert_eq!(catalog.len(), 0);

        // 4. Client attempts to dial mc-server before login -> blocked!
        let (mut dial_client, dial_server) = tokio::io::duplex(4096);
        client_tx.send(Box::new(dial_server)).await.unwrap();

        protocol::write_proxy_stream_header(
            &mut dial_client,
            protocol::ProxyStreamKind::Tcp,
            "mc-server",
        )
        .await
        .unwrap();
        dial_client.write_all(b"PING").await.unwrap();

        let dialed =
            tokio::time::timeout(std::time::Duration::from_millis(100), conn_open_rx.recv()).await;
        assert!(dialed.is_err()); // Stream rejected!

        client_sess.close().await;
        conn_sess.close().await;
    }
}
