mod admission;

use super::*;
use crate::prism::tunnel::{protocol, transport::BoxedStream};
use std::net::SocketAddr;
use std::time::Duration;
use tokio::io::{AsyncReadExt, DuplexStream};
use tokio::sync::mpsc;
use tokio::time::timeout;

struct MockSession {
    accept_rx: tokio::sync::Mutex<mpsc::Receiver<BoxedStream>>,
    open_tx: tokio::sync::Mutex<Option<mpsc::Sender<BoxedStream>>>,
    close_tx: tokio::sync::watch::Sender<bool>,
}

impl MockSession {
    fn new(rx: mpsc::Receiver<BoxedStream>, tx: Option<mpsc::Sender<BoxedStream>>) -> Self {
        let (close_tx, _) = tokio::sync::watch::channel(false);
        Self {
            accept_rx: tokio::sync::Mutex::new(rx),
            open_tx: tokio::sync::Mutex::new(tx),
            close_tx,
        }
    }
}

#[async_trait::async_trait]
impl TransportSession for MockSession {
    async fn open_stream(&self) -> anyhow::Result<BoxedStream> {
        let (client_side, server_side) = tokio::io::duplex(64 * 1024);
        let guard = self.open_tx.lock().await;
        if let Some(tx) = guard.as_ref() {
            tx.send(Box::new(server_side))
                .await
                .map_err(|e| anyhow::anyhow!("{e}"))?;
        }
        Ok(Box::new(client_side))
    }

    async fn accept_stream(&self) -> anyhow::Result<BoxedStream> {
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
        self.close_tx.send_replace(true);
    }
    fn remote_addr(&self) -> Option<SocketAddr> {
        None
    }
    fn local_addr(&self) -> Option<SocketAddr> {
        None
    }
}

// Exercise the public wire format over two in-memory endpoints. Keep the
// registration stream separate: some cases deliberately drop it before an RPC.
struct Peer {
    session: Arc<MockSession>,
    send: mpsc::Sender<BoxedStream>,
    opened: mpsc::Receiver<BoxedStream>,
    task: tokio::task::JoinHandle<anyhow::Result<()>>,
}

impl Peer {
    async fn register(
        mgr: &Arc<Manager>,
        request: protocol::RegisterRequest,
        shared: &str,
        auth: Option<&Arc<AuthManager>>,
        control: Option<Arc<dyn ControlHandler>>,
        allow_unauthenticated: bool,
    ) -> (Self, DuplexStream) {
        let (send, rx) = mpsc::channel(16);
        let (out, opened) = mpsc::channel(16);
        let session = Arc::new(MockSession::new(rx, Some(out)));
        let mut catalog = mgr.subscribe();
        let task = tokio::spawn(handle_session(
            mgr.clone(),
            session.clone(),
            shared.into(),
            auth.cloned(),
            control,
            allow_unauthenticated,
        ));
        let peer = Self {
            session,
            send,
            opened,
            task,
        };
        let mut stream = peer.open(4096).await;
        timeout(
            Duration::from_secs(2),
            protocol::write_register_request(&mut stream, &request),
        )
        .await
        .expect("sending registration")
        .unwrap();
        if request.is_connector() {
            timeout(Duration::from_secs(2), catalog.changed())
                .await
                .expect("publishing connector services")
                .unwrap();
        }
        (peer, stream)
    }

    async fn open(&self, capacity: usize) -> DuplexStream {
        let (stream, incoming) = tokio::io::duplex(capacity);
        self.send.send(Box::new(incoming)).await.unwrap();
        stream
    }

    async fn close(self) {
        self.session.close().await;
        drop(self.send);
        timeout(Duration::from_secs(2), self.task)
            .await
            .expect("session cleanup")
            .unwrap()
            .unwrap();
    }
}

fn client_request(token: &str) -> protocol::RegisterRequest {
    protocol::RegisterRequest {
        client_type: "client".into(),
        token: token.into(),
        services: Vec::new(),
    }
}

async fn read_catalog(stream: &mut DuplexStream) -> Vec<protocol::RegisteredService> {
    timeout(
        Duration::from_secs(2),
        protocol::read_service_catalog(stream),
    )
    .await
    .expect("receiving service catalog")
    .unwrap()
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
    let conn_req = protocol::RegisterRequest {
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
    let (conn_sess, _) = Peer::register(&mgr, conn_req, "secret", None, None, false).await;
    assert!(mgr.has_service("test-svc").await);

    let active = mgr.active_services().await;
    assert_eq!(active.len(), 1);
    assert_eq!(active[0].name, "test-svc");
    conn_sess.close().await;
    assert!(mgr.active_services().await.is_empty());
}

#[tokio::test]
async fn cancelling_a_sidecar_also_cancels_its_blocked_catalog_write() -> anyhow::Result<()> {
    let mgr = Arc::new(Manager::new());
    let held = Arc::downgrade(&mgr);
    let (tx, rx) = mpsc::channel(1);
    let session = Arc::new(MockSession::new(rx, None));
    let (mut peer, stream) = tokio::io::duplex(1);
    tx.send(Box::new(stream)).await.unwrap();
    let task = tokio::spawn(handle_session(
        mgr,
        session,
        String::new(),
        None,
        None,
        true,
    ));
    tokio::time::timeout(Duration::from_secs(2), async {
        protocol::write_register_request(
            &mut peer,
            &protocol::RegisterRequest {
                client_type: "client".into(),
                ..Default::default()
            },
        )
        .await?;
        // Stop reading after the first byte. Even the empty catalog cannot
        // fit in the remaining transport buffer.
        peer.read_u8().await?;
        anyhow::Ok(())
    })
    .await??;
    task.abort();
    assert!(task.await.unwrap_err().is_cancelled());
    tokio::time::timeout(Duration::from_secs(1), tx.closed()).await?;
    assert!(held.upgrade().is_none());
    Ok(())
}

#[tokio::test]
async fn server_client_sidecar_receives_catalog_broadcast() {
    let mgr = Arc::new(Manager::new());
    let (client_sess, mut reg) =
        Peer::register(&mgr, client_request(""), "", None, None, true).await;
    let c1 = read_catalog(&mut reg).await;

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
    let (conn_sess, _) = Peer::register(&mgr, conn_req, "", None, None, true).await;
    let c2 = read_catalog(&mut reg).await;
    assert_eq!(c1.len(), 0);
    assert_eq!(c2.len(), 1);
    assert_eq!(c2[0].name, "dyn-svc");

    client_sess.close().await;
    conn_sess.close().await;
}

#[tokio::test]
async fn server_relays_raw_bytes_between_client_stream_and_connector_stream() {
    let mgr = Arc::new(Manager::new());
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
    let (mut conn_sess, _) = Peer::register(&mgr, conn_req, "", None, None, true).await;
    assert!(mgr.has_service("echo").await);

    let (client_sess, _) = Peer::register(&mgr, client_request(""), "", None, None, true).await;
    let mut client_stream_c = client_sess.open(4096).await;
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

    // Connector accepts stream opened by the manager
    let mut conn_stream_s = timeout(Duration::from_secs(2), conn_sess.opened.recv())
        .await
        .unwrap()
        .unwrap();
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
    let (mut conn_sess, _) =
        Peer::register(&mgr, conn_req, "conn_secret", Some(&auth), None, false).await;
    assert_eq!(mgr.active_services().await.len(), 2);

    let (client_sess, mut reg) = Peer::register(
        &mgr,
        client_request(&alice_token),
        "",
        Some(&auth),
        None,
        false,
    )
    .await;
    let catalog = read_catalog(&mut reg).await;
    drop(reg);
    assert_eq!(catalog.len(), 1);
    assert_eq!(catalog[0].name, "mc-survival");

    let mut dial_client = client_sess.open(4096).await;
    protocol::write_proxy_stream_header(
        &mut dial_client,
        protocol::ProxyStreamKind::Tcp,
        "secret-database",
    )
    .await
    .unwrap();
    dial_client.write_all(b"HACK").await.unwrap();
    // First observe rejection, then keep the no-forwarding assertion.
    let eof = timeout(Duration::from_secs(2), dial_client.read(&mut [0]))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(eof, 0);
    let dialed = timeout(Duration::from_millis(100), conn_sess.opened.recv()).await;
    assert!(dialed.is_err());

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
        Err(crate::prism::control::ControlRpcError::unauthorized(
            "unused",
        ))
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
            _ => Err(crate::prism::control::ControlRpcError::not_found(
                "unhandled",
            )),
        }
    }
}

#[tokio::test]
async fn server_admin_stream_dispatches_health() {
    let mgr = Arc::new(Manager::new());
    let control: Arc<dyn ControlHandler> = Arc::new(HealthControl);
    let (client_sess, _) = Peer::register(
        &mgr,
        client_request("admin_token"),
        "admin_token",
        None,
        Some(control),
        false,
    )
    .await;
    let mut client_stream_c = client_sess.open(64 * 1024).await;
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
    let control: Arc<dyn ControlHandler> = Arc::new(HealthControl);
    let (client_sess, _) = Peer::register(
        &mgr,
        client_request(&bob_token),
        "",
        Some(&auth),
        Some(control),
        false,
    )
    .await;
    let mut client_stream_c = client_sess.open(64 * 1024).await;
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
            _ => Err(crate::prism::control::ControlRpcError::not_found(
                "unhandled",
            )),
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
    let (conn_sess, _) =
        Peer::register(&mgr, conn_req, "conn_secret", Some(&auth), None, false).await;
    assert_eq!(mgr.active_services().await.len(), 1);

    let control: Arc<dyn ControlHandler> = Arc::new(TokenControl { auth: auth.clone() });
    let (client_sess, mut reg) = Peer::register(
        &mgr,
        client_request(""),
        "",
        Some(&auth),
        Some(control),
        false,
    )
    .await;
    let first = read_catalog(&mut reg).await;
    assert_eq!(first.len(), 0);

    let mut client_stream_c = client_sess.open(64 * 1024).await;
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
        .call(crate::prism::control::ControlMethod::Authenticate { token: alice_token })
        .await
        .expect("authenticate");
    match session {
        crate::prism::control::ControlPayload::AuthSession(s) => {
            assert!(s.authenticated);
            assert_eq!(s.username.as_deref(), Some("alice"));
        }
        other => panic!("{other:?}"),
    }

    let second = read_catalog(&mut reg).await;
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
    let (conn_sess, _) = Peer::register(&mgr, conn_req, "", Some(&auth), None, true).await;
    assert_eq!(mgr.active_services().await.len(), 1);

    let (client_sess, mut reg) =
        Peer::register(&mgr, client_request(""), "", Some(&auth), None, true).await;
    let catalog = read_catalog(&mut reg).await;
    drop(reg);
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
    let (mut conn_sess, _) =
        Peer::register(&mgr, conn_req, "conn_secret", Some(&auth), None, false).await;
    assert_eq!(mgr.active_services().await.len(), 1);

    let (client_sess, mut reg) =
        Peer::register(&mgr, client_request(""), "", Some(&auth), None, false).await;
    let catalog = read_catalog(&mut reg).await;
    drop(reg);
    assert_eq!(catalog.len(), 0);

    let mut dial_client = client_sess.open(4096).await;

    protocol::write_proxy_stream_header(
        &mut dial_client,
        protocol::ProxyStreamKind::Tcp,
        "mc-server",
    )
    .await
    .unwrap();
    dial_client.write_all(b"PING").await.unwrap();
    // First observe rejection, then keep the no-forwarding assertion.
    let eof = timeout(Duration::from_secs(2), dial_client.read(&mut [0]))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(eof, 0);
    let dialed = timeout(Duration::from_millis(100), conn_sess.opened.recv()).await;
    assert!(dialed.is_err());

    client_sess.close().await;
    conn_sess.close().await;
}

#[tokio::test]
async fn failed_outbound_registration_closes_the_session() {
    for kind in ["client", "connector"] {
        for fail_open in [false, true] {
            let (_tx, incoming) = mpsc::channel(1);
            // A closed outgoing queue fails open_stream. Omitting the queue
            // returns a stream whose peer is already gone, so writing fails.
            let (outgoing, peer) = mpsc::channel(1);
            drop(peer);
            let session = MockSession::new(incoming, fail_open.then_some(outgoing));
            let closed = session.close_tx.subscribe();
            let request = protocol::RegisterRequest {
                client_type: kind.into(),
                ..Default::default()
            };
            let attempt = crate::prism::tunnel::registration::send(&session, request).await;
            assert!(attempt.is_err());
            assert!(*closed.borrow());
        }
    }
}
