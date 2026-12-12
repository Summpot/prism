use crate::prism::shutdown::wait_for_shutdown;
use std::{
    collections::HashMap,
    net::SocketAddr,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

use anyhow::Context;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream, UdpSocket},
    sync::Mutex,
};

use crate::prism::tunnel::{manager::Manager, protocol};

#[derive(Debug, Clone)]
pub struct AutoListenOptions {
    /// How long to keep per-peer UDP flows alive without activity.
    pub udp_flow_idle_timeout: Duration,
    pub optimizer: Option<crate::prism::telemetry::SharedOptimizerRegistry>,
    pub sessions: Option<crate::prism::telemetry::SharedSessions>,
    pub middleware_dir: Option<PathBuf>,
    pub bind_ip: Option<String>,
}

impl Default for AutoListenOptions {
    fn default() -> Self {
        Self {
            udp_flow_idle_timeout: Duration::from_secs(60),
            optimizer: None,
            sessions: None,
            middleware_dir: None,
            bind_ip: None,
        }
    }
}

#[derive(Debug, Clone)]
struct DesiredSvc {
    client_id: String,
    name: String,
    proto: String,
    addr: String,
}

struct RunningListener {
    desired: DesiredSvc,
    stop: tokio::sync::watch::Sender<bool>,
    task: tokio::task::JoinHandle<()>,
}

fn validate_autolisten_addr(addr: &str, bind_ip: Option<&str>) -> Result<std::net::SocketAddr, String> {
    let trimmed = addr.trim();
    let normalized = if trimmed.starts_with(':') {
        let host = bind_ip.unwrap_or("127.0.0.1");
        format!("{host}{trimmed}")
    } else {
        crate::prism::net::normalize_bind_addr(trimmed).to_string()
    };
    let parsed: std::net::SocketAddr = normalized
        .parse()
        .map_err(|e| format!("invalid address '{addr}': {e}"))?;
    if parsed.port() > 0 && parsed.port() < 1024 {
        return Err(format!(
            "binding to privileged port {} is not allowed for auto-listen",
            parsed.port()
        ));
    }
    if parsed.ip().is_unspecified() && bind_ip != Some("0.0.0.0") && bind_ip != Some("::") {
        return Err(format!(
            "binding auto-listen services to unspecified address '{addr}' is not permitted; specify a specific interface or loopback address"
        ));
    }
    Ok(parsed)
}

/// Server-side auto listener manager for tunnel-registered services.
///
/// When enabled, Prism opens listeners for services that specify `remote_addr`.
///
/// Keying model matches the design: later registrations with the same service name
/// do not override routing, but can still be exposed via port, so auto-listen is
/// keyed by `client_id/service`.
pub struct AutoListener {
    mgr: Arc<Manager>,
    opts: AutoListenOptions,
    running: Mutex<HashMap<String, RunningListener>>,
}

impl std::fmt::Debug for AutoListener {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AutoListener").finish_non_exhaustive()
    }
}

impl AutoListener {
    pub fn new(mgr: Arc<Manager>, opts: AutoListenOptions) -> Self {
        Self {
            mgr,
            opts,
            running: Mutex::new(HashMap::new()),
        }
    }

    pub async fn run(
        &self,
        mut shutdown: tokio::sync::watch::Receiver<bool>,
    ) -> anyhow::Result<()> {
        let mut sub = self.mgr.subscribe();

        // Initial pass.
        self.reconcile().await;

        loop {
            tokio::select! {
                _ = wait_for_shutdown(&mut shutdown) => break,
                _ = sub.changed() => {
                    self.reconcile().await;
                }
            }
        }

        self.shutdown_all().await;
        Ok(())
    }

    pub async fn shutdown_all(&self) {
        let mut running = self.running.lock().await;
        for (_k, r) in running.drain() {
            let _ = r.stop.send(true);
            r.task.abort();
        }
    }

    pub async fn reconcile(&self) {
        let snaps = self.mgr.snapshot_services().await;

        let mut desired: HashMap<String, DesiredSvc> = HashMap::new();
        for s in snaps {
            let name = s.service.name.trim().to_string();
            if name.is_empty() {
                continue;
            }
            if s.service.route_only {
                continue;
            }
            let cid = s.client_id.trim().to_string();
            if cid.is_empty() {
                continue;
            }
            let mut proto = s.service.proto.trim().to_ascii_lowercase();
            if proto.is_empty() {
                proto = "tcp".into();
            }
            let remote = s.service.remote_addr.trim().to_string();
            if remote.is_empty() {
                continue;
            }
            let bind_ip = self.opts.bind_ip.as_deref();
            let parsed_addr = match validate_autolisten_addr(&remote, bind_ip) {
                Ok(a) => a.to_string(),
                Err(err) => {
                    tracing::warn!(service = %name, cid = %cid, remote = %remote, err = %err, "autolisten: rejected binding to restricted or invalid remote_addr");
                    continue;
                }
            };
            let key = format!("{cid}/{name}");
            desired.insert(
                key,
                DesiredSvc {
                    client_id: cid,
                    name,
                    proto,
                    addr: parsed_addr,
                },
            );
        }

        let mut running = self.running.lock().await;

        // Stop removed or changed.
        let keys: Vec<String> = running.keys().cloned().collect();
        for key in keys {
            let Some(cur) = running.get(&key) else {
                continue;
            };
            let want = desired.get(&key);
            let should_keep = want.is_some_and(|w| {
                w.client_id == cur.desired.client_id
                    && w.name == cur.desired.name
                    && w.proto == cur.desired.proto
                    && w.addr == cur.desired.addr
            });

            if !should_keep && let Some(old) = running.remove(&key) {
                let _ = old.stop.send(true);
                old.task.abort();
                tracing::info!(key=%key, "tunnel: stopped auto-listen");
            }
        }

        // Start new.
        for (key, svc) in desired {
            if running.contains_key(&key) {
                continue;
            }

            let (stop_tx, stop_rx) = tokio::sync::watch::channel(false);
            let mgr = self.mgr.clone();
            let opts = self.opts.clone();
            let svc2 = svc.clone();
            let task = tokio::spawn(async move {
                match svc2.proto.as_str() {
                    "tcp" => {
                        if let Err(err) = run_tcp_listener(mgr, svc2, opts, stop_rx).await {
                            tracing::warn!(err=%err, "tunnel: auto-listen tcp stopped");
                        }
                    }
                    "udp" => {
                        if let Err(err) = run_udp_listener(mgr, svc2, opts, stop_rx).await {
                            tracing::warn!(err=%err, "tunnel: auto-listen udp stopped");
                        }
                    }
                    _ => {}
                }
            });

            tracing::info!(key=%key, proto=%svc.proto, addr=%svc.addr, "tunnel: auto listening for service");
            running.insert(
                key,
                RunningListener {
                    desired: svc,
                    stop: stop_tx,
                    task,
                },
            );
        }
    }

    #[cfg(test)]
    async fn running_len(&self) -> usize {
        self.running.lock().await.len()
    }
}

async fn run_tcp_listener(
    mgr: Arc<Manager>,
    svc: DesiredSvc,
    opts: AutoListenOptions,
    mut stop: tokio::sync::watch::Receiver<bool>,
) -> anyhow::Result<()> {
    let ln = TcpListener::bind(&svc.addr)
        .await
        .with_context(|| format!("tunnel: auto-listen tcp bind {}", svc.addr))?;
    let local = ln.local_addr().ok();
    tracing::info!(service=%svc.name, cid=%svc.client_id, bind=%svc.addr, local=?local, "tunnel: auto-listen tcp ready");

    loop {
        tokio::select! {
            _ = wait_for_shutdown(&mut stop) => break,
            res = ln.accept() => {
                let (c, peer) = res?;
                let mgr = mgr.clone();
                let cid = svc.client_id.clone();
                let name = svc.name.clone();
                let optimizer = opts.optimizer.clone();
                let sessions = opts.sessions.clone();
                let middleware_dir = opts.middleware_dir.clone();
                tokio::spawn(async move {
                    if let Err(err) =
                        handle_tcp_conn(mgr, &cid, &name, c, peer, optimizer, sessions, middleware_dir)
                            .await
                    {
                        tracing::debug!(service=%name, cid=%cid, peer=%peer, err=%err, "tunnel: auto-listen tcp conn ended");
                    }
                });
            }
        }
    }

    Ok(())
}

async fn handle_tcp_conn(
    mgr: Arc<Manager>,
    client_id: &str,
    service: &str,
    mut c: TcpStream,
    peer: SocketAddr,
    optimizer: Option<crate::prism::telemetry::SharedOptimizerRegistry>,
    sessions: Option<crate::prism::telemetry::SharedSessions>,
    middleware_dir: Option<PathBuf>,
) -> anyhow::Result<()> {
    crate::prism::net::set_nodelay(&c);
    let (st, svc) = mgr
        .dial_service_tcp_from_client_with_meta(client_id, service)
        .await
        .map_err(|_| anyhow::anyhow!("tunnel: service not found"))?;

    let optimizer_enabled = svc.optimizer.as_ref().is_some_and(|to| to.enabled);

    let sid = crate::prism::telemetry::new_session_id();
    let session_stats = sessions.as_ref().and_then(|reg| {
        reg.track(
            crate::prism::telemetry::SessionInfo::new(
                sid.clone(),
                peer.to_string(),
                svc.name.clone(),
                format!("tunnel:{service}"),
            ),
            optimizer_enabled,
        )
    });

    let res = if optimizer_enabled {
        crate::prism::tunnel::connector::run_server_optimized_tcp_pipeline(
            st,
            c,
            &[],
            svc,
            middleware_dir.as_deref(),
            optimizer,
            Duration::ZERO,
            session_stats,
        )
        .await
    } else {
        let mut st = st;
        let _ = tokio::io::copy_bidirectional(&mut c, &mut *st).await;
        let _ = c.shutdown().await;
        let _ = (*st).shutdown().await;
        Ok(())
    };

    if let Some(ref sessions) = sessions {
        sessions.remove(&sid);
    }
    res
}

struct UdpFlow {
    wr: Mutex<tokio::io::WriteHalf<crate::prism::tunnel::transport::BoxedStream>>,
    task: tokio::task::JoinHandle<()>,
    last: Instant,
}

async fn run_udp_listener(
    mgr: Arc<Manager>,
    svc: DesiredSvc,
    opts: AutoListenOptions,
    mut stop: tokio::sync::watch::Receiver<bool>,
) -> anyhow::Result<()> {
    let sock = UdpSocket::bind(&svc.addr)
        .await
        .with_context(|| format!("tunnel: auto-listen udp bind {}", svc.addr))?;
    let local = sock.local_addr().ok();
    tracing::info!(service=%svc.name, cid=%svc.client_id, bind=%svc.addr, local=?local, "tunnel: auto-listen udp ready");

    let sock = Arc::new(sock);

    let mut flows: HashMap<SocketAddr, UdpFlow> = HashMap::new();
    let mut buf = vec![0u8; 64 * 1024];
    let mut tick = tokio::time::interval(Duration::from_secs(5));

    loop {
        tokio::select! {
            _ = wait_for_shutdown(&mut stop) => break,
            _ = tick.tick() => {
                let now = Instant::now();
                let idle = if opts.udp_flow_idle_timeout > Duration::from_millis(0) {
                    opts.udp_flow_idle_timeout
                } else {
                    Duration::from_secs(60)
                };
                let dead: Vec<SocketAddr> = flows
                    .iter()
                    .filter_map(|(k, v)| if now.duration_since(v.last) > idle { Some(*k) } else { None })
                    .collect();
                for k in dead {
                    if let Some(f) = flows.remove(&k) {
                        f.task.abort();
                    }
                }
            }
            res = sock.recv_from(&mut buf) => {
                let (n, peer) = res?;
                let payload = &buf[..n];

                if n > protocol::MAX_DATAGRAM_BYTES as usize {
                    continue;
                }

                const MAX_AUTOLISTEN_UDP_FLOWS: usize = 10_000;
                if !flows.contains_key(&peer) && flows.len() >= MAX_AUTOLISTEN_UDP_FLOWS {
                    tracing::warn!(peer = %peer, "tunnel: auto-listen max udp flows reached, dropping datagram");
                    continue;
                }

                if let std::collections::hash_map::Entry::Vacant(e) = flows.entry(peer) {
                    let st = mgr
                        .dial_service_udp_from_client(&svc.client_id, &svc.name)
                        .await
                        .map_err(|_| anyhow::anyhow!("tunnel: service not found"))?;
                    let (mut rd, wr) = tokio::io::split(st);

                    let sock2 = sock.clone();
                    let name = svc.name.clone();
                    let cid = svc.client_id.clone();
                    let name_task = name.clone();
                    let cid_task = cid.clone();
                    let task = tokio::spawn(async move {
                        let mut dbuf = vec![0u8; 64 * 1024];
                        let res: anyhow::Result<()> = async {
                            loop {
                                let n = rd.read_u32().await?;
                                if n > protocol::MAX_DATAGRAM_BYTES {
                                    break;
                                }
                                let n = n as usize;
                                if n > dbuf.len() {
                                    dbuf.resize(n, 0);
                                }
                                rd.read_exact(&mut dbuf[..n]).await?;
                                let _ = sock2.send_to(&dbuf[..n], peer).await?;
                            }
                            Ok(())
                        }
                        .await;

                        if let Err(err) = res {
                            tracing::debug!(service=%name_task, cid=%cid_task, peer=%peer, err=%err, "tunnel: auto-listen udp flow ended");
                        }
                    });

                    e.insert(
                        UdpFlow {
                            wr: Mutex::new(wr),
                            task,
                            last: Instant::now(),
                        },
                    );

                    tracing::debug!(service=%name, cid=%cid, peer=%peer, "tunnel: auto-listen udp flow created");
                }

                if let Some(flow) = flows.get_mut(&peer) {
                    flow.last = Instant::now();
                    let mut wr = flow.wr.lock().await;
                    wr.write_u32(n as u32).await?;
                    wr.write_all(payload).await?;
                    wr.flush().await?;
                }
            }
        }
    }

    for (_k, f) in flows.drain() {
        f.task.abort();
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn auto_listener_observes_a_stop_that_precedes_reconciliation() {
        let listener = AutoListener::new(Arc::new(Manager::new()), Default::default());
        let (_owner, rx) = tokio::sync::watch::channel(true);
        tokio::time::timeout(Duration::from_secs(2), listener.run(rx))
            .await
            .expect("auto-listener missed shutdown")
            .unwrap();
    }

    struct FakeSession {
        remote: Option<SocketAddr>,
    }

    #[async_trait::async_trait]
    impl crate::prism::tunnel::transport::TransportSession for FakeSession {
        async fn open_stream(
            &self,
        ) -> anyhow::Result<crate::prism::tunnel::transport::BoxedStream> {
            anyhow::bail!("not implemented")
        }

        async fn accept_stream(
            &self,
        ) -> anyhow::Result<crate::prism::tunnel::transport::BoxedStream> {
            anyhow::bail!("not implemented")
        }

        async fn close(&self) {}

        fn remote_addr(&self) -> Option<SocketAddr> {
            self.remote
        }

        fn local_addr(&self) -> Option<SocketAddr> {
            None
        }
    }

    #[tokio::test]
    async fn reconcile_skips_route_only_even_with_remote_addr() {
        let mgr = Arc::new(Manager::new());
        let sess = Arc::new(FakeSession { remote: None });
        mgr.register_client(
            "c-1".into(),
            sess,
            vec![protocol::RegisteredService {
                name: "svc".into(),
                proto: "tcp".into(),
                local_addr: "127.0.0.1:25565".into(),
                route_only: true,
                remote_addr: "127.0.0.1:0".into(),
                masquerade_host: "".into(),
                ..Default::default()
            }],
        )
        .await
        .unwrap();

        let a = AutoListener::new(mgr, AutoListenOptions::default());
        a.reconcile().await;
        assert_eq!(a.running_len().await, 0);
        a.shutdown_all().await;
    }

    #[test]
    fn test_validate_autolisten_addr() {
        assert!(validate_autolisten_addr(":80", None).is_err());
        assert!(validate_autolisten_addr(":443", None).is_err());
        assert!(validate_autolisten_addr("0.0.0.0:25565", None).is_err());
        assert!(validate_autolisten_addr("[::]:25565", None).is_err());
        let parsed = validate_autolisten_addr(":25565", None).unwrap();
        assert_eq!(parsed, "127.0.0.1:25565".parse().unwrap());
        let parsed_loopback = validate_autolisten_addr("127.0.0.1:25565", None).unwrap();
        assert_eq!(parsed_loopback, "127.0.0.1:25565".parse().unwrap());
    }

    #[tokio::test]
    async fn reconcile_starts_remote_listener() {
        let mgr = Arc::new(Manager::new());
        let sess = Arc::new(FakeSession { remote: None });
        mgr.register_client(
            "c-1".into(),
            sess,
            vec![protocol::RegisteredService {
                name: "svc".into(),
                proto: "tcp".into(),
                local_addr: "127.0.0.1:25565".into(),
                route_only: false,
                remote_addr: "127.0.0.1:0".into(),
                masquerade_host: "svc.internal".into(),
                ..Default::default()
            }],
        )
        .await
        .unwrap();

        let a = AutoListener::new(mgr, AutoListenOptions::default());
        a.reconcile().await;

        let deadline = tokio::time::Instant::now() + Duration::from_millis(500);
        loop {
            if a.running_len().await == 1 {
                break;
            }
            if tokio::time::Instant::now() > deadline {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }

        assert_eq!(a.running_len().await, 1);
        a.shutdown_all().await;
        assert_eq!(a.running_len().await, 0);
    }

    #[tokio::test]
    async fn autolisten_tcp_optimized_pipeline() {
        // Backend server
        let backend_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let backend_addr = backend_listener.local_addr().unwrap().to_string();

        tokio::spawn(async move {
            if let Ok((mut sock, _)) = backend_listener.accept().await {
                let mut buf = [0u8; 1024];
                while let Ok(n) = sock.read(&mut buf).await {
                    if n == 0 {
                        break;
                    }
                    let mut reply = b"AL_ECHO: ".to_vec();
                    reply.extend_from_slice(&buf[..n]);
                    if sock.write_all(&reply).await.is_err() {
                        break;
                    }
                }
            }
        });

        // Find a free port for auto-listen
        let free_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let listen_addr = free_listener.local_addr().unwrap().to_string();
        drop(free_listener);

        let (open_tx, mut open_rx) = tokio::sync::mpsc::channel(1);
        struct MockAutolistenSession {
            open_tx: tokio::sync::Mutex<
                tokio::sync::mpsc::Sender<crate::prism::tunnel::transport::BoxedStream>,
            >,
        }
        #[async_trait::async_trait]
        impl crate::prism::tunnel::transport::TransportSession for MockAutolistenSession {
            async fn open_stream(
                &self,
            ) -> anyhow::Result<crate::prism::tunnel::transport::BoxedStream> {
                let (c, s) = tokio::io::duplex(64 * 1024);
                self.open_tx
                    .lock()
                    .await
                    .send(Box::new(s))
                    .await
                    .map_err(|e| anyhow::anyhow!("{e}"))?;
                Ok(Box::new(c))
            }
            async fn accept_stream(
                &self,
            ) -> anyhow::Result<crate::prism::tunnel::transport::BoxedStream> {
                anyhow::bail!("not implemented")
            }
            async fn close(&self) {}
            fn remote_addr(&self) -> Option<SocketAddr> {
                None
            }
            fn local_addr(&self) -> Option<SocketAddr> {
                None
            }
        }

        let mock_sess = Arc::new(MockAutolistenSession {
            open_tx: tokio::sync::Mutex::new(open_tx),
        });

        let mgr = Arc::new(Manager::new());
        let meta = protocol::RegisteredService {
            name: "mc-autolisten".into(),
            proto: "tcp".into(),
            local_addr: backend_addr.clone(),
            route_only: false,
            remote_addr: listen_addr.clone(),
            masquerade_host: "".into(),
            middleware: None,
            optimizer: Some(crate::prism::config::OptimizerConfig {
                enabled: true,
                flush_interval_ms: Some(20),
                zstd_window_log: Some(23),
                zstd_level: Some(3),
                ..Default::default()
            }),
        };

        let mut local_map = std::collections::HashMap::new();
        local_map.insert("mc-autolisten".to_string(), meta.clone());
        let local_map = Arc::new(local_map);

        mgr.register_client("c-1".into(), mock_sess, vec![meta])
            .await
            .unwrap();

        let conn_task = tokio::spawn(async move {
            if let Some(conn_st) = open_rx.recv().await {
                let _ =
                    crate::prism::tunnel::connector::handle_stream(local_map, None, None, None, conn_st)
                        .await;
            }
        });

        let opt_registry = Arc::new(crate::prism::telemetry::OptimizerStatsRegistry::new());
        let sessions = Arc::new(crate::prism::telemetry::SessionRegistry::new());
        let a = AutoListener::new(
            mgr,
            AutoListenOptions {
                udp_flow_idle_timeout: Duration::from_secs(60),
                optimizer: Some(opt_registry.clone()),
                sessions: Some(sessions.clone()),
                middleware_dir: None,
                bind_ip: None,
            },
        );
        a.reconcile().await;

        // Connect player to the auto-listened address
        let mut player_sock = None;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
        while tokio::time::Instant::now() < deadline {
            if let Ok(sock) = TcpStream::connect(&listen_addr).await {
                player_sock = Some(sock);
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }

        let mut player_sock = player_sock.expect("failed to connect to auto-listened port");
        player_sock.write_all(b"HELLO_AUTOLISTEN").await.unwrap();

        let mut reply = vec![0u8; b"AL_ECHO: HELLO_AUTOLISTEN".len()];
        player_sock.read_exact(&mut reply).await.unwrap();
        assert_eq!(&reply, b"AL_ECHO: HELLO_AUTOLISTEN");

        // Verify optimizer metrics recorded (global, per-service, and the live session)
        let (global_stats, service_stats) = opt_registry.snapshot();
        assert!(global_stats.raw_bytes > 0);
        assert!(service_stats.contains_key("mc-autolisten"));
        let conns = sessions.snapshot();
        assert_eq!(conns.len(), 1);
        assert!(
            conns[0].raw_bytes > 0,
            "optimizer-enabled auto-listen session should record raw_bytes"
        );

        drop(player_sock);
        a.shutdown_all().await;
        let _ = tokio::time::timeout(Duration::from_secs(2), conn_task).await;
    }
}
