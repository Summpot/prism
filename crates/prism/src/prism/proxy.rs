use crate::prism::shutdown::wait_for_shutdown;
use std::{path::PathBuf, sync::Arc, time::Duration};

use anyhow::Context;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream, UdpSocket},
    time,
};

use dashmap::DashMap;

use crate::prism::{middleware, net, router, telemetry, tunnel};

#[derive(Clone)]
pub enum TcpHandler {
    Routing(Arc<TcpRoutingHandlerOptions>),
    Forward(Arc<TcpForwardHandlerOptions>),
}

impl TcpHandler {
    pub fn routing(opts: TcpRoutingHandlerOptions) -> Self {
        Self::Routing(Arc::new(opts))
    }

    pub fn forward(opts: TcpForwardHandlerOptions) -> Self {
        Self::Forward(Arc::new(opts))
    }

    async fn handle(&self, conn: TcpStream) {
        match self {
            TcpHandler::Routing(opts) => handle_routing(conn, opts.clone()).await,
            TcpHandler::Forward(opts) => handle_forward(conn, opts.clone()).await,
        }
    }
}

pub struct TcpRoutingHandlerOptions {
    pub router: Arc<router::Router>,
    pub sessions: telemetry::SharedSessions,

    pub tunnel_manager: Option<Arc<tunnel::manager::Manager>>,

    pub runtime: Arc<tokio::sync::RwLock<TcpRuntimeConfig>>,
    pub optimizer: Option<telemetry::SharedOptimizerRegistry>,
    pub middleware_dir: Option<PathBuf>,
}

pub struct TcpForwardHandlerOptions {
    pub upstream: String,
    pub sessions: telemetry::SharedSessions,

    pub tunnel_manager: Option<Arc<tunnel::manager::Manager>>,

    pub runtime: Arc<tokio::sync::RwLock<TcpRuntimeConfig>>,
    pub optimizer: Option<telemetry::SharedOptimizerRegistry>,
    pub middleware_dir: Option<PathBuf>,
}

#[derive(Debug, Clone)]
pub struct TcpRuntimeConfig {
    pub max_header_bytes: usize,
    pub handshake_timeout: Duration,
    pub idle_timeout: Duration,
    pub upstream_dial_timeout: Duration,
    pub buffer_size: usize,
    pub proxy_protocol_v2: bool,
}

#[allow(dead_code)]
pub async fn serve_tcp(listen_addr: &str, handler: TcpHandler) -> anyhow::Result<()> {
    // Backwards-compatible entrypoint: run until process shutdown.
    let (tx, rx) = tokio::sync::watch::channel(false);
    // Keep sender alive for the lifetime of the listener.
    let _tx = tx;
    serve_tcp_with_shutdown(listen_addr, handler, rx).await
}

pub async fn serve_tcp_with_shutdown(
    listen_addr: &str,
    handler: TcpHandler,
    mut shutdown: tokio::sync::watch::Receiver<bool>,
) -> anyhow::Result<()> {
    let bind_addr = net::normalize_bind_addr(listen_addr);
    let ln = TcpListener::bind(bind_addr.as_ref())
        .await
        .with_context(|| format!("bind tcp {listen_addr}"))?;

    tracing::info!(listen_addr = %listen_addr, "tcp: listening");

    loop {
        tokio::select! {
            _ = wait_for_shutdown(&mut shutdown) => break,
            res = ln.accept() => {
                let (conn, peer) = res?;
                let h = handler.clone();

                tokio::spawn(async move {
                    if tracing::enabled!(tracing::Level::DEBUG) {
                        tracing::debug!(client = %peer, "tcp: accepted");
                    }
                    h.handle(conn).await;
                });
            }
        }
    }

    Ok(())
}

pub struct UdpForwardOptions {
    pub upstream: String,
    pub sessions: telemetry::SharedSessions,
    pub tunnel_manager: Option<Arc<tunnel::manager::Manager>>,
    pub idle_timeout: Duration,
}

#[allow(dead_code)]
pub async fn serve_udp(listen_addr: &str, opts: UdpForwardOptions) -> anyhow::Result<()> {
    // Backwards-compatible entrypoint: run until process shutdown.
    let (tx, rx) = tokio::sync::watch::channel(false);
    // Keep sender alive for the lifetime of the listener.
    let _tx = tx;
    serve_udp_with_shutdown(listen_addr, opts, rx).await
}

pub async fn serve_udp_with_shutdown(
    listen_addr: &str,
    opts: UdpForwardOptions,
    mut shutdown: tokio::sync::watch::Receiver<bool>,
) -> anyhow::Result<()> {
    let bind_addr = net::normalize_bind_addr(listen_addr);
    let sock = UdpSocket::bind(bind_addr.as_ref())
        .await
        .with_context(|| format!("bind udp {listen_addr}"))?;

    tracing::info!(listen_addr = %listen_addr, "udp: listening");

    pub const MAX_UDP_SESSIONS: usize = 10_000;

    let sock = Arc::new(sock);
    let sessions: Arc<DashMap<std::net::SocketAddr, Arc<UdpSession>>> = Arc::new(DashMap::new());

    let sweep_idle_timeout = if opts.idle_timeout > Duration::from_millis(0) {
        opts.idle_timeout
    } else {
        Duration::from_secs(30)
    };

    let sessions_sweep = sessions.clone();
    let shutdown2 = shutdown.clone();
    tokio::spawn(async move {
        udp_sweep_loop(sessions_sweep, sweep_idle_timeout, shutdown2).await;
    });

    let mut buf = vec![0u8; 64 * 1024];
    loop {
        tokio::select! {
            _ = wait_for_shutdown(&mut shutdown) => break,
            res = sock.recv_from(&mut buf) => {
                let (n, src) = res?;
                if n == 0 {
                    continue;
                }

                if !sessions.contains_key(&src) && sessions.len() >= MAX_UDP_SESSIONS {
                    tracing::warn!(src = %src, "udp: max session limit reached ({MAX_UDP_SESSIONS}), dropping datagram");
                    continue;
                }

                let payload = buf[..n].to_vec();

                let mut sess = sessions
                    .get(&src)
                    .map(|s| s.value().clone())
                    .unwrap_or_else(|| {
                        let s = Arc::new(UdpSession::new(
                            telemetry::new_session_id(),
                            src,
                            opts.upstream.clone(),
                            sock.clone(),
                            opts.sessions.clone(),
                            opts.tunnel_manager.clone(),
                        ));
                        sessions.insert(src, s.clone());
                        s
                    });

                sess.touch();

                if sess.tx.try_send(payload).is_err() {
                    // Session is likely closed or congested; recreate once.
                    let _ = sessions.remove(&src);
                    sess = Arc::new(UdpSession::new(
                        telemetry::new_session_id(),
                        src,
                        opts.upstream.clone(),
                        sock.clone(),
                        opts.sessions.clone(),
                        opts.tunnel_manager.clone(),
                    ));
                    sessions.insert(src, sess.clone());
                    // Best-effort re-send.
                    let _ = sess.tx.try_send(buf[..n].to_vec());
                }
            }
        }
    }

    Ok(())
}

struct UdpSession {
    sid: String,
    src: std::net::SocketAddr,
    upstream: String,
    sock: Arc<UdpSocket>,
    sessions: telemetry::SharedSessions,
    tunnel_manager: Option<Arc<tunnel::manager::Manager>>,
    last_seen_unix_ms: std::sync::atomic::AtomicU64,
    tx: tokio::sync::mpsc::Sender<Vec<u8>>,
}

impl UdpSession {
    fn new(
        sid: String,
        src: std::net::SocketAddr,
        upstream: String,
        sock: Arc<UdpSocket>,
        sessions: telemetry::SharedSessions,
        tunnel_manager: Option<Arc<tunnel::manager::Manager>>,
    ) -> Self {
        let (tx, rx) = tokio::sync::mpsc::channel::<Vec<u8>>(128);

        let s = Self {
            sid: sid.clone(),
            src,
            upstream: upstream.clone(),
            sock,
            sessions,
            tunnel_manager,
            last_seen_unix_ms: std::sync::atomic::AtomicU64::new(telemetry::now_unix_ms()),
            tx,
        };

        s.spawn(rx);
        s
    }

    fn touch(&self) {
        self.last_seen_unix_ms.store(
            telemetry::now_unix_ms(),
            std::sync::atomic::Ordering::Relaxed,
        );
    }

    fn last_seen(&self) -> u64 {
        self.last_seen_unix_ms
            .load(std::sync::atomic::Ordering::Relaxed)
    }

    fn spawn(&self, rx: tokio::sync::mpsc::Receiver<Vec<u8>>) {
        let sid = self.sid.clone();
        let src = self.src;
        let upstream = self.upstream.clone();
        let sock = self.sock.clone();
        let tunnel_manager = self.tunnel_manager.clone();

        let registration = self.sessions.track_scoped(
            telemetry::SessionInfo::new(sid.clone(), src.to_string(), String::new(), upstream.clone()),
            false,
        );

        tokio::spawn(async move {
            let res = udp_session_loop(sock, src, upstream, tunnel_manager, rx).await;
            drop(registration);
            if let Err(err) = res
                && tracing::enabled!(tracing::Level::DEBUG)
            {
                tracing::debug!(sid=%sid, err=%err, "udp: session ended");
            }
        });
    }
}

async fn udp_session_loop(
    sock: Arc<UdpSocket>,
    src: std::net::SocketAddr,
    upstream: String,
    tunnel_manager: Option<Arc<tunnel::manager::Manager>>,
    mut rx: tokio::sync::mpsc::Receiver<Vec<u8>>,
) -> anyhow::Result<()> {
    if upstream.trim().is_empty() {
        anyhow::bail!("udp upstream is empty");
    }

    if let Some(rest) = upstream.trim().strip_prefix("tunnel:") {
        let service = rest.trim();
        let mgr = tunnel_manager
            .context("tunnel upstream requested but tunnel manager is not configured")?;

        let st = mgr
            .dial_service_udp(service)
            .await
            .map_err(|e| anyhow::anyhow!("tunnel udp dial failed: {e}"))?;
        let mut up = tunnel::datagram::DatagramConn::new(st);

        let mut buf = vec![0u8; 64 * 1024];
        loop {
            tokio::select! {
                payload = rx.recv() => {
                    let Some(payload) = payload else { break };
                    up.write_datagram(&payload).await.map_err(|e| anyhow::anyhow!("tunnel udp write failed: {e}"))?;
                }
                res = up.read_datagram(&mut buf) => {
                    let n = res.map_err(|e| anyhow::anyhow!("tunnel udp read failed: {e}"))?;
                    let _ = sock.send_to(&buf[..n], src).await;
                }
            }
        }

        return Ok(());
    }

    // Direct UDP forwarding.
    let up = UdpSocket::bind("0.0.0.0:0").await?;
    up.connect(upstream.trim()).await?;
    let up = Arc::new(up);

    let mut buf = vec![0u8; 64 * 1024];
    loop {
        tokio::select! {
            payload = rx.recv() => {
                let Some(payload) = payload else { break };
                let _ = up.send(&payload).await;
            }
            res = up.recv(&mut buf) => {
                let n = res?;
                let _ = sock.send_to(&buf[..n], src).await;
            }
        }
    }

    Ok(())
}

async fn udp_sweep_loop(
    sessions: Arc<DashMap<std::net::SocketAddr, Arc<UdpSession>>>,
    idle_timeout: Duration,
    mut shutdown: tokio::sync::watch::Receiver<bool>,
) {
    let mut tick = tokio::time::interval(Duration::from_secs(1));
    loop {
        tokio::select! {
            _ = wait_for_shutdown(&mut shutdown) => break,
            _ = tick.tick() => {}
        }

        if idle_timeout <= Duration::from_millis(0) {
            continue;
        }

        let now = telemetry::now_unix_ms();
        let idle_ms = idle_timeout.as_millis() as u64;

        let mut to_remove = Vec::new();
        for s in sessions.iter() {
            let last = s.value().last_seen();
            if now.saturating_sub(last) > idle_ms {
                to_remove.push(*s.key());
            }
        }

        for k in to_remove {
            if let Some((_k, sess)) = sessions.remove(&k) {
                // Dropping the sender closes the session loop eventually.
                drop(sess);
            }
        }
    }
}

async fn handle_forward(mut conn: TcpStream, opts: Arc<TcpForwardHandlerOptions>) {
    let sid = telemetry::new_session_id();
    let client = conn.peer_addr().map(|a| a.to_string()).unwrap_or_default();

    let upstream = opts.upstream.trim().to_string();
    if upstream.is_empty() {
        let _ = conn.shutdown().await;
        return;
    }

    let rt = { opts.runtime.read().await.clone() };

    let (up, upstream_used, _tunnel_masquerade_host, matched_svc) = match dial_upstream(
        &upstream,
        None,
        rt.upstream_dial_timeout,
        opts.tunnel_manager.as_ref(),
    )
    .await
    {
        Ok(v) => v,
        Err(err) => {
            tracing::warn!(sid = %sid, client = %client, upstream = %upstream, err = %err, "proxy: forward dial failed");
            let _ = conn.shutdown().await;
            return;
        }
    };

    let optimizer_enabled = matched_svc
        .as_ref()
        .and_then(|s| s.optimizer.as_ref())
        .is_some_and(|to| to.enabled);

    let registration = opts.sessions.track_scoped(
        telemetry::SessionInfo::new(
            sid.clone(),
            client.clone(),
            "".into(),
            upstream_used.clone(),
        ),
        optimizer_enabled,
    );

    let res = if optimizer_enabled {
        let mut initial_bytes = Vec::new();
        if rt.proxy_protocol_v2 {
            match encode_proxy_proto_v2(&conn) {
                Ok(pp2) => initial_bytes.extend_from_slice(&pp2),
                Err(err) => {
                    tracing::warn!(sid = %sid, client = %client, upstream = %upstream_used, err = %err, "proxy: proxy_protocol_v2 encode failed");
                    let _ = conn.shutdown().await;
                    return;
                }
            }
        }

        tunnel::connector::run_server_optimized_tcp_pipeline(
            up,
            conn,
            &initial_bytes,
            matched_svc.unwrap(),
            opts.middleware_dir.as_deref(),
            opts.optimizer.clone(),
            rt.idle_timeout,
            registration.stats(),
        )
        .await
    } else {
        let mut up = up;
        if rt.proxy_protocol_v2
            && let Err(err) = write_proxy_proto_v2(&mut *up, &conn).await
        {
            tracing::warn!(sid = %sid, client = %client, upstream = %upstream_used, err = %err, "proxy: proxy_protocol_v2 write failed");
            let _ = conn.shutdown().await;
            return;
        }

        proxy_bidirectional(&mut conn, up, rt.buffer_size, rt.idle_timeout)
            .await
            .map(|_| ())
    };

    drop(registration);

    if let Err(err) = res {
        tracing::debug!(sid = %sid, err = %err, "proxy: forward ended with error");
    }
}

async fn handle_routing(mut conn: TcpStream, opts: Arc<TcpRoutingHandlerOptions>) {
    let sid = telemetry::new_session_id();
    let client = conn.peer_addr().map(|a| a.to_string()).unwrap_or_default();

    let rt = { opts.runtime.read().await.clone() };

    let max_header = if rt.max_header_bytes == 0 {
        64 * 1024
    } else {
        rt.max_header_bytes
    };

    // Capture prelude.
    let mut captured: Vec<u8> = Vec::with_capacity(4096.min(max_header));
    let mut tmp = vec![0u8; 4096];

    let res = {
        let read_fut = async {
            loop {
                if captured.len() >= max_header {
                    break Ok::<Option<router::Resolution>, middleware::MiddlewareError>(None);
                }
                let n = conn
                    .read(&mut tmp)
                    .await
                    .map_err(|e| middleware::MiddlewareError::Fatal(format!("read failed: {e}")))?;
                if n == 0 {
                    break Ok(None);
                }

                let need = (max_header - captured.len()).min(n);
                captured.extend_from_slice(&tmp[..need]);

                match opts.router.resolve_prelude(&captured) {
                    Ok(Some(r)) => break Ok(Some(r)),
                    Ok(None) => {
                        tracing::debug!(
                            sid = %sid,
                            client = %client,
                            prelude_len = captured.len(),
                            "proxy: router returned no match for current prelude"
                        );
                        break Ok(None);
                    }
                    Err(middleware::MiddlewareError::NeedMoreData) => {
                        tracing::trace!(
                            sid = %sid,
                            client = %client,
                            prelude_len = captured.len(),
                            "proxy: router needs more handshake bytes"
                        );
                        continue;
                    }
                    Err(e) => break Err(e),
                }
            }
        };

        if rt.handshake_timeout > Duration::from_millis(0) {
            match time::timeout(rt.handshake_timeout, read_fut).await {
                Ok(Ok(r)) => r,
                Ok(Err(e)) => {
                    tracing::warn!(sid=%sid, client=%client, err=%e, "proxy: routing header parse failed");
                    let _ = conn.shutdown().await;
                    return;
                }
                Err(_) => {
                    tracing::debug!(sid=%sid, client=%client, "proxy: handshake timeout");
                    let _ = conn.shutdown().await;
                    return;
                }
            }
        } else {
            match read_fut.await {
                Ok(r) => r,
                Err(e) => {
                    tracing::warn!(sid=%sid, client=%client, err=%e, "proxy: routing header parse failed");
                    let _ = conn.shutdown().await;
                    return;
                }
            }
        }
    };

    let Some(res) = res else {
        tracing::warn!(
            sid = %sid,
            client = %client,
            prelude_len = captured.len(),
            "proxy: no route matched prelude (check host patterns, wildcard captures, and middleware host extraction; enable RUST_LOG=prism=debug for details)"
        );
        let _ = conn.shutdown().await;
        return;
    };

    let router::Resolution {
        host: resolved_host,
        upstreams,
        matched_host,
        middleware,
        prelude_override,
        captures,
    } = res;

    let host = router::normalize_routing_host(&resolved_host);
    if host.is_empty() {
        tracing::warn!(sid = %sid, client = %client, "proxy: empty host after route resolution");
        let _ = conn.shutdown().await;
        return;
    }

    let default_port = conn.local_addr().ok().map(|a| a.port());

    // Dial upstream candidates with failover.
    let mut last_err: Option<anyhow::Error> = None;
    let mut upstream_used = String::new();
    let mut up_conn: Option<tunnel::transport::BoxedStream> = None;
    let mut tunnel_masquerade_host: Option<String> = None;
    let mut matched_svc: Option<tunnel::protocol::RegisteredService> = None;

    tracing::debug!(
        sid = %sid,
        client = %client,
        host = %host,
        matched_host = %matched_host,
        captures = ?captures,
        candidates = ?upstreams,
        "proxy: dialing route upstreams"
    );

    for cand in &upstreams {
        let addr = cand.trim().to_string();
        match dial_upstream(
            &addr,
            default_port,
            rt.upstream_dial_timeout,
            opts.tunnel_manager.as_ref(),
        )
        .await
        {
            Ok((c, label, masq, svc_meta)) => {
                tracing::info!(
                    sid = %sid,
                    client = %client,
                    host = %host,
                    matched_host = %matched_host,
                    upstream = %label,
                    captures = ?captures,
                    "proxy: upstream dial ok"
                );
                upstream_used = label;
                up_conn = Some(c);
                tunnel_masquerade_host = masq;
                matched_svc = svc_meta;
                break;
            }
            Err(err) => {
                tracing::warn!(
                    sid = %sid,
                    client = %client,
                    host = %host,
                    candidate = %addr,
                    err = %err,
                    "proxy: upstream candidate dial failed"
                );
                last_err = Some(err);
            }
        }
    }

    let Some(mut up) = up_conn else {
        tracing::warn!(
            sid = %sid,
            client = %client,
            host = %host,
            matched_host = %matched_host,
            captures = ?captures,
            candidates = ?upstreams,
            err = %last_err.map(|e| e.to_string()).unwrap_or_default(),
            "proxy: all upstream candidates failed (for tunnel:$1 wildcards, service name must equal capture and be registered)"
        );
        let _ = conn.shutdown().await;
        return;
    };

    // Apply any middleware prelude overrides from parse phase, then allow a rewrite pass based on
    // the selected upstream.
    let mut prelude = prelude_override.unwrap_or(captured);

    let selected_for_rewrite = if let Some(tpl) = tunnel_masquerade_host.as_ref() {
        let v = router::substitute_params(tpl, &captures);
        let v = v.trim().to_ascii_lowercase();
        if v.is_empty() {
            upstream_used.clone()
        } else {
            v
        }
    } else {
        upstream_used.clone()
    };

    let rewrite_eligible = should_rewrite_prelude(&selected_for_rewrite);
    let mut rewrite_applied = false;
    if rewrite_eligible {
        if let Some(rw) = middleware.rewrite(&prelude, &selected_for_rewrite) {
            prelude = rw;
            rewrite_applied = true;
        }
    }

    if tracing::enabled!(tracing::Level::DEBUG) {
        tracing::debug!(
            sid=%sid,
            client=%client,
            host=%host,
            matched_host=%matched_host,
            upstream=%upstream_used,
            upstream_candidates=?upstreams,
            captures=?captures,
            masquerade_host=?tunnel_masquerade_host,
            selected_for_rewrite=%selected_for_rewrite,
            rewrite_eligible=%rewrite_eligible,
            rewrite_applied=%rewrite_applied,
            prelude_len=prelude.len(),
            "proxy: routed"
        );
    }

    let optimizer_enabled = matched_svc
        .as_ref()
        .and_then(|s| s.optimizer.as_ref())
        .is_some_and(|to| to.enabled);

    let registration = opts.sessions.track_scoped(
        telemetry::SessionInfo::new(
            sid.clone(),
            client.clone(),
            host.clone(),
            upstream_used.clone(),
        ),
        optimizer_enabled,
    );

    let res = if optimizer_enabled {
        let mut initial_bytes = Vec::new();
        if rt.proxy_protocol_v2 {
            match encode_proxy_proto_v2(&conn) {
                Ok(pp2) => initial_bytes.extend_from_slice(&pp2),
                Err(err) => {
                    tracing::warn!(sid=%sid, err=%err, "proxy: proxy_protocol_v2 encode failed");
                    let _ = conn.shutdown().await;
                    return;
                }
            }
        }
        initial_bytes.extend_from_slice(&prelude);

        tunnel::connector::run_server_optimized_tcp_pipeline(
            up,
            conn,
            &initial_bytes,
            matched_svc.unwrap(),
            opts.middleware_dir.as_deref(),
            opts.optimizer.clone(),
            rt.idle_timeout,
            registration.stats(),
        )
        .await
    } else {
        if rt.proxy_protocol_v2
            && let Err(err) = write_proxy_proto_v2(&mut *up, &conn).await
        {
            tracing::warn!(sid=%sid, err=%err, "proxy: proxy_protocol_v2 write failed");
            let _ = conn.shutdown().await;
            return;
        }

        if let Err(err) = (*up).write_all(&prelude).await {
            tracing::debug!(sid=%sid, err=%err, "proxy: failed writing prelude to upstream");
            let _ = conn.shutdown().await;
            return;
        }

        proxy_bidirectional(&mut conn, up, rt.buffer_size, rt.idle_timeout)
            .await
            .map(|_| ())
    };

    drop(registration);

    if let Err(err) = res {
        tracing::debug!(sid=%sid, err=%err, "proxy: session ended with error");
    }
}

async fn dial_tcp_stream(
    addr: &str,
    timeout: Duration,
) -> anyhow::Result<tunnel::transport::BoxedStream> {
    let c = if timeout > Duration::from_millis(0) {
        time::timeout(timeout, TcpStream::connect(addr))
            .await
            .with_context(|| format!("dial timeout {addr}"))??
    } else {
        TcpStream::connect(addr).await?
    };
    Ok(Box::new(c))
}

fn should_rewrite_prelude(selected_upstream: &str) -> bool {
    let selected_upstream = selected_upstream.trim();
    !selected_upstream.is_empty()
        && !selected_upstream
            .get(..7)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("tunnel:"))
}

async fn dial_upstream(
    upstream: &str,
    default_port: Option<u16>,
    timeout: Duration,
    tunnel_manager: Option<&Arc<tunnel::manager::Manager>>,
) -> anyhow::Result<(
    tunnel::transport::BoxedStream,
    String,
    Option<String>,
    Option<tunnel::protocol::RegisteredService>,
)> {
    let mut addr = upstream.trim().to_string();
    if addr.is_empty() {
        anyhow::bail!("empty upstream");
    }

    if let Some(rest) = addr.strip_prefix("tunnel:") {
        let service = rest.trim();
        if service.is_empty() {
            anyhow::bail!("tunnel upstream missing service name");
        }
        let mgr = tunnel_manager
            .context("tunnel upstream requested but tunnel manager is not configured")?;
        let (st, svc) = mgr
            .dial_service_tcp_with_meta(service)
            .await
            .map_err(|e| anyhow::anyhow!("tunnel dial failed: {e}"))?;

        let masq = svc.masquerade_host.trim().to_string();
        let masq = if masq.is_empty() { None } else { Some(masq) };

        return Ok((st, format!("tunnel:{service}"), masq, Some(svc)));
    }

    if let Some(p) = default_port
        && upstream_needs_port(&addr)
    {
        addr = format!("{addr}:{p}");
    }

    validate_ssrf_and_self_connect(&addr).await?;

    Ok((dial_tcp_stream(&addr, timeout).await?, addr, None, None))
}

pub fn is_forbidden_ssrf_host(host_port: &str) -> bool {
    let host = if let Some(idx) = host_port.rfind(':') {
        &host_port[..idx]
    } else {
        host_port
    };
    let host = host.trim().trim_start_matches('[').trim_end_matches(']');
    if let Ok(ip) = host.parse::<std::net::IpAddr>() {
        return crate::prism::net::is_forbidden_ssrf_ip(ip);
    }
    false
}

async fn validate_ssrf_and_self_connect(addr: &str) -> anyhow::Result<()> {
    if is_forbidden_ssrf_host(addr) {
        anyhow::bail!("connection to forbidden link-local/metadata address rejected: {addr}");
    }

    // If host is a DNS name, lookup and verify all resolved addresses
    if let Ok(addrs) = tokio::net::lookup_host(addr).await {
        for sa in addrs {
            if crate::prism::net::is_forbidden_ssrf_ip(sa.ip()) {
                anyhow::bail!("host '{addr}' resolved to forbidden link-local/metadata address '{sa}'");
            }
        }
    }

    Ok(())
}

async fn proxy_bidirectional(
    client: &mut TcpStream,
    mut upstream: tunnel::transport::BoxedStream,
    buffer_size: usize,
    idle_timeout: Duration,
) -> anyhow::Result<(u64, u64)> {
    // Apply optional idle timeout by bounding the whole copy operation.
    let copy_fut = async {
        let (a, b) = tokio::io::copy_bidirectional(client, &mut *upstream).await?;
        Ok::<(u64, u64), std::io::Error>((a, b))
    };

    let (ingress, egress) = if idle_timeout > Duration::from_millis(0) {
        time::timeout(idle_timeout, copy_fut)
            .await
            .context("idle timeout")??
    } else {
        copy_fut.await?
    };

    // `copy_bidirectional` doesn't allow tuning buffer sizes; keep the field for future improvements.
    let _ = buffer_size;

    // Best-effort shutdown.
    let _ = (*upstream).shutdown().await;
    Ok((ingress, egress))
}

fn encode_proxy_proto_v2(client: &TcpStream) -> anyhow::Result<Vec<u8>> {
    use std::net::{IpAddr, SocketAddr};

    let src: SocketAddr = client.peer_addr().context("proxy: peer_addr")?;
    let dst: SocketAddr = client.local_addr().context("proxy: local_addr")?;

    // Signature: "\r\n\r\n\0\r\nQUIT\n"
    const SIG: [u8; 12] = [13, 10, 13, 10, 0, 13, 10, 81, 85, 73, 84, 10];

    let mut out = Vec::with_capacity(16 + 36);
    out.extend_from_slice(&SIG);

    // ver=2 (0x2) | cmd=PROXY (0x1)
    out.push(0x21);

    match (src.ip(), dst.ip()) {
        (IpAddr::V4(sip), IpAddr::V4(dip)) => {
            // fam=INET(0x1) | proto=STREAM(0x1)
            out.push(0x11);
            out.extend_from_slice(&(12u16).to_be_bytes());
            out.extend_from_slice(&sip.octets());
            out.extend_from_slice(&dip.octets());
            out.extend_from_slice(&src.port().to_be_bytes());
            out.extend_from_slice(&dst.port().to_be_bytes());
        }
        (IpAddr::V6(sip), IpAddr::V6(dip)) => {
            // fam=INET6(0x2) | proto=STREAM(0x1)
            out.push(0x21);
            out.extend_from_slice(&(36u16).to_be_bytes());
            out.extend_from_slice(&sip.octets());
            out.extend_from_slice(&dip.octets());
            out.extend_from_slice(&src.port().to_be_bytes());
            out.extend_from_slice(&dst.port().to_be_bytes());
        }
        _ => {
            // Unknown / unsupported; encode as UNSPEC with zero length.
            out.push(0x00);
            out.extend_from_slice(&(0u16).to_be_bytes());
        }
    }

    Ok(out)
}

async fn write_proxy_proto_v2(
    upstream: &mut (dyn tokio::io::AsyncWrite + Send + Unpin),
    client: &TcpStream,
) -> anyhow::Result<()> {
    let out = encode_proxy_proto_v2(client)?;
    upstream.write_all(&out).await.context("proxy: write pp2")?;
    upstream.flush().await.ok();
    Ok(())
}

fn upstream_needs_port(addr: &str) -> bool {
    // Very small heuristic: if there is no ':' after the last ']' (IPv6 brackets), assume missing port.
    let s = addr.trim();
    if s.is_empty() {
        return false;
    }
    let after = if let Some(pos) = s.rfind(']') {
        &s[pos + 1..]
    } else {
        s
    };
    !after.contains(':')
}

#[cfg(test)]
mod tests {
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

    #[tokio::test]
    async fn tunnel_udp_drains_and_stops_when_the_session_is_evicted() {
        let mgr = Arc::new(tunnel::manager::Manager::new());
        let (open_tx, mut open_rx) = tokio::sync::mpsc::channel(1);
        let mock_sess = Arc::new(MockTunnelSession {
            open_tx: tokio::sync::Mutex::new(open_tx),
        });
        let service = tunnel::protocol::RegisteredService {
            name: "udp-test".into(),
            proto: "udp".into(),
            ..Default::default()
        };
        mgr.register_client("provider".into(), mock_sess, vec![service])
            .await
            .unwrap();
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

    #[test]
    fn skips_prelude_rewrite_for_tunnel_labels() {
        assert!(!should_rewrite_prelude("tunnel:cti"));
        assert!(!should_rewrite_prelude("  TUNNEL:monifactory  "));
        assert!(!should_rewrite_prelude(""));
        assert!(should_rewrite_prelude("backend.local:25566"));
    }

    struct MockTunnelSession {
        open_tx: tokio::sync::Mutex<tokio::sync::mpsc::Sender<tunnel::transport::BoxedStream>>,
    }

    #[async_trait::async_trait]
    impl tunnel::transport::TransportSession for MockTunnelSession {
        async fn open_stream(&self) -> anyhow::Result<tunnel::transport::BoxedStream> {
            let (c, s) = tokio::io::duplex(64 * 1024);
            self.open_tx
                .lock()
                .await
                .send(Box::new(s))
                .await
                .map_err(|e| anyhow::anyhow!("{e}"))?;
            Ok(Box::new(c))
        }

        async fn accept_stream(&self) -> anyhow::Result<tunnel::transport::BoxedStream> {
            anyhow::bail!("not implemented")
        }

        async fn close(&self) {}
        fn remote_addr(&self) -> Option<std::net::SocketAddr> {
            None
        }
        fn local_addr(&self) -> Option<std::net::SocketAddr> {
            None
        }
    }

    async fn tcp_pair() -> (tokio::net::TcpStream, tokio::net::TcpStream) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let client = tokio::net::TcpStream::connect(addr).await.unwrap();
        let (server, _) = listener.accept().await.unwrap();
        (client, server)
    }

    fn tcp_runtime(proxy_protocol_v2: bool) -> Arc<tokio::sync::RwLock<TcpRuntimeConfig>> {
        Arc::new(tokio::sync::RwLock::new(TcpRuntimeConfig {
            max_header_bytes: 8192,
            handshake_timeout: Duration::from_secs(2),
            idle_timeout: Duration::ZERO,
            upstream_dial_timeout: Duration::from_secs(2),
            buffer_size: 4096,
            proxy_protocol_v2,
        }))
    }

    #[tokio::test]
    async fn cancelling_a_live_transfer_drops_its_session_row() {
        let sessions = Arc::new(telemetry::SessionRegistry::new());
        let backend = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let upstream = backend.local_addr().unwrap().to_string();
        let (mut player, socket) = tcp_pair().await;
        let opts = Arc::new(TcpForwardHandlerOptions {
            upstream: upstream.clone(),
            sessions: sessions.clone(),
            tunnel_manager: None,
            runtime: tcp_runtime(false),
            optimizer: None,
            middleware_dir: None,
        });
        let transfer = tokio::spawn(handle_forward(socket, opts));
        player.write_all(b"x").await.unwrap();
        // A byte at the upstream proves registration completed. Keep both
        // peers alive until the task is cancelled.
        let _up = time::timeout(Duration::from_secs(3), async {
            let (mut up, _) = backend.accept().await.unwrap();
            assert_eq!(up.read_u8().await.unwrap(), b'x');
            up
        })
        .await
        .expect("forwarding did not start");
        let live = sessions.snapshot();
        assert_eq!(live.len(), 1);
        assert_eq!(live[0].upstream, upstream);
        transfer.abort();
        assert!(transfer.await.unwrap_err().is_cancelled());
        assert!(sessions.snapshot().is_empty());
    }

    #[tokio::test]
    async fn test_forward_tunnel_with_optimizer() {
        // 1. Backend server
        let backend_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let backend_addr = backend_listener.local_addr().unwrap().to_string();

        tokio::spawn(async move {
            if let Ok((mut sock, _)) = backend_listener.accept().await {
                let mut buf = [0u8; 1024];
                while let Ok(n) = sock.read(&mut buf).await {
                    if n == 0 {
                        break;
                    }
                    let mut reply = b"ECHO: ".to_vec();
                    reply.extend_from_slice(&buf[..n]);
                    if sock.write_all(&reply).await.is_err() {
                        break;
                    }
                }
            }
        });

        // 2. Tunnel manager + session
        let (open_tx, mut open_rx) = tokio::sync::mpsc::channel(1);
        let mock_sess = Arc::new(MockTunnelSession {
            open_tx: tokio::sync::Mutex::new(open_tx),
        });

        let mgr = Arc::new(tunnel::manager::Manager::new());
        let meta = tunnel::protocol::RegisteredService {
            name: "opt-forward-svc".into(),
            proto: "tcp".into(),
            local_addr: backend_addr.clone(),
            route_only: false,
            remote_addr: "".into(),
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
        local_map.insert("opt-forward-svc".to_string(), meta.clone());
        let local_map = Arc::new(local_map);

        mgr.register_client("c-1".into(), mock_sess, vec![meta])
            .await
            .unwrap();

        let conn_task = tokio::spawn(async move {
            if let Some(conn_st) = open_rx.recv().await {
                let _ = tunnel::connector::handle_stream(local_map, None, None, None, conn_st).await;
            }
        });

        // 3. TcpForwardHandlerOptions setup
        let sessions = Arc::new(telemetry::SessionRegistry::new());
        let opt_registry = Arc::new(telemetry::OptimizerStatsRegistry::new());
        let runtime = tcp_runtime(false);

        let opts = Arc::new(TcpForwardHandlerOptions {
            upstream: "tunnel:opt-forward-svc".into(),
            sessions: sessions.clone(),
            tunnel_manager: Some(mgr),
            runtime,
            optimizer: Some(opt_registry.clone()),
            middleware_dir: None,
        });

        // 4. Mock client connects to server
        let (client_sock, server_sock) = tcp_pair().await;

        let forward_task = tokio::spawn(async move {
            handle_forward(server_sock, opts).await;
        });

        // 5. Client sends request
        let mut client_sock = client_sock;
        client_sock.write_all(b"HELLO_TUNNEL").await.unwrap();

        // 6. Client reads echo reply
        let mut reply = vec![0u8; b"ECHO: HELLO_TUNNEL".len()];
        client_sock.read_exact(&mut reply).await.unwrap();
        assert_eq!(&reply, b"ECHO: HELLO_TUNNEL");

        // 7. Verify telemetry recorded (global, per-service, and the live session)
        let (global_stats, service_stats) = opt_registry.snapshot();
        assert!(global_stats.raw_bytes > 0);
        assert!(service_stats.contains_key("opt-forward-svc"));
        let conns = sessions.snapshot();
        assert_eq!(conns.len(), 1);
        assert!(
            conns[0].raw_bytes > 0,
            "optimizer-enabled connector session should record raw_bytes"
        );
        assert!(
            conns[0].uplink_raw_bytes > 0 || conns[0].downlink_raw_bytes > 0,
            "optimizer-enabled connector session should record directional bytes"
        );

        drop(client_sock);
        let _ = tokio::time::timeout(Duration::from_secs(2), forward_task).await;
        let _ = tokio::time::timeout(Duration::from_secs(2), conn_task).await;
    }

    #[tokio::test]
    async fn test_forward_tunnel_raw_fallback() {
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
                    let mut reply = b"RAW: ".to_vec();
                    reply.extend_from_slice(&buf[..n]);
                    if sock.write_all(&reply).await.is_err() {
                        break;
                    }
                }
            }
        });

        let (open_tx, mut open_rx) = tokio::sync::mpsc::channel(1);
        let mock_sess = Arc::new(MockTunnelSession {
            open_tx: tokio::sync::Mutex::new(open_tx),
        });

        let mgr = Arc::new(tunnel::manager::Manager::new());
        let meta = tunnel::protocol::RegisteredService {
            name: "raw-forward-svc".into(),
            proto: "tcp".into(),
            local_addr: backend_addr.clone(),
            route_only: false,
            remote_addr: "".into(),
            masquerade_host: "".into(),
            middleware: None,
            optimizer: None, // No optimizer!
        };

        let mut local_map = std::collections::HashMap::new();
        local_map.insert("raw-forward-svc".to_string(), meta.clone());
        let local_map = Arc::new(local_map);

        mgr.register_client("c-1".into(), mock_sess, vec![meta])
            .await
            .unwrap();

        let conn_task = tokio::spawn(async move {
            if let Some(conn_st) = open_rx.recv().await {
                let _ = tunnel::connector::handle_stream(local_map, None, None, None, conn_st).await;
            }
        });

        let sessions = Arc::new(telemetry::SessionRegistry::new());
        let runtime = tcp_runtime(false);

        let opts = Arc::new(TcpForwardHandlerOptions {
            upstream: "tunnel:raw-forward-svc".into(),
            sessions,
            tunnel_manager: Some(mgr),
            runtime,
            optimizer: None,
            middleware_dir: None,
        });

        let (client_sock, server_sock) = tcp_pair().await;
        let forward_task = tokio::spawn(async move {
            handle_forward(server_sock, opts).await;
        });

        let mut client_sock = client_sock;
        client_sock.write_all(b"HELLO_RAW").await.unwrap();

        let mut reply = vec![0u8; b"RAW: HELLO_RAW".len()];
        client_sock.read_exact(&mut reply).await.unwrap();
        assert_eq!(&reply, b"RAW: HELLO_RAW");

        drop(client_sock);
        let _ = tokio::time::timeout(Duration::from_secs(2), forward_task).await;
        let _ = tokio::time::timeout(Duration::from_secs(2), conn_task).await;
    }
}
