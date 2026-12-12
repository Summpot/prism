//! Direct and tunnel UDP forwarding. Auto-listen has its own pinned provider and timeout policy.

use std::{collections::HashMap, net::SocketAddr, sync::Arc, time::Duration};

use anyhow::Context;
use tokio::{net::UdpSocket, time};

use super::LOG_TARGET;
use crate::prism::{net, shutdown::wait_for_shutdown, telemetry, tunnel};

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
    shutdown: tokio::sync::watch::Receiver<bool>,
) -> anyhow::Result<()> {
    let bind_addr = net::normalize_bind_addr(listen_addr);
    let sock = UdpSocket::bind(bind_addr.as_ref())
        .await
        .with_context(|| format!("bind udp {listen_addr}"))?;

    tracing::info!(target: LOG_TARGET, listen_addr = %listen_addr, "udp: listening");

    serve_bound(sock, opts, shutdown).await
}

async fn serve_bound(
    sock: UdpSocket,
    opts: UdpForwardOptions,
    mut shutdown: tokio::sync::watch::Receiver<bool>,
) -> anyhow::Result<()> {
    let sock = Arc::new(sock);
    let mut sessions = HashMap::<SocketAddr, UdpSession>::new();
    let idle_timeout = if opts.idle_timeout.is_zero() {
        DEFAULT_IDLE_TIMEOUT
    } else {
        opts.idle_timeout
    };
    let idle_ms = idle_timeout.as_millis() as u64;
    let mut sweep = time::interval(Duration::from_secs(1));
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let (n, src) = tokio::select! {
            _ = wait_for_shutdown(&mut shutdown) => break,
            _ = sweep.tick() => {
                let now = telemetry::now_unix_ms();
                sessions.retain(|_, s| now.saturating_sub(s.last_seen_unix_ms) <= idle_ms);
                continue;
            }
            res = sock.recv_from(&mut buf) => res?,
        };
        if n == 0 {
            continue;
        }
        if sessions.len() >= MAX_UDP_SESSIONS && !sessions.contains_key(&src) {
            tracing::warn!(target: LOG_TARGET, src = %src, "udp: max session limit reached ({MAX_UDP_SESSIONS}), dropping datagram");
            continue;
        }

        let session = sessions
            .entry(src)
            .or_insert_with(|| UdpSession::start(&sock, src, &opts));
        session.last_seen_unix_ms = telemetry::now_unix_ms();
        if let Err(unsent) = session.tx.try_send(buf[..n].to_vec()) {
            // A closed or congested queue gets the same single best-effort retry.
            *session = UdpSession::start(&sock, src, &opts);
            let _ = session.tx.try_send(unsent.into_inner());
        }
    }
    Ok(())
}

const MAX_UDP_SESSIONS: usize = 10_000;
const DEFAULT_IDLE_TIMEOUT: Duration = Duration::from_secs(30);

/// The listener is the only owner of the per-peer queues. Removing a peer or
/// dropping the listener closes its sender, so the worker can drain and stop.
struct UdpSession {
    last_seen_unix_ms: u64,
    tx: tokio::sync::mpsc::Sender<Vec<u8>>,
}

impl UdpSession {
    fn start(sock: &Arc<UdpSocket>, src: SocketAddr, opts: &UdpForwardOptions) -> Self {
        let (tx, rx) = tokio::sync::mpsc::channel(128);
        let sid = telemetry::new_session_id();
        let registration = opts.sessions.track_scoped(
            telemetry::SessionInfo::new(
                sid.clone(),
                src.to_string(),
                String::new(),
                opts.upstream.clone(),
            ),
            false,
        );
        let sock = sock.clone();
        let upstream = opts.upstream.clone();
        let tunnel_manager = opts.tunnel_manager.clone();
        tokio::spawn(async move {
            let res = udp_session_loop(sock, src, upstream, tunnel_manager, rx).await;
            drop(registration);
            if let Err(err) = res {
                tracing::debug!(target: LOG_TARGET, sid = %sid, err = %err, "udp: session ended");
            }
        });

        Self {
            last_seen_unix_ms: telemetry::now_unix_ms(),
            tx,
        }
    }
}

async fn udp_session_loop(
    sock: Arc<UdpSocket>,
    src: SocketAddr,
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
        let (mut reader, mut writer) = tokio::io::split(st);
        // Keep one future alive per direction. Restarting a read whenever a
        // local packet arrives can discard a partially read length or payload.
        let send = async {
            while let Some(payload) = rx.recv().await {
                tunnel::datagram::write(&mut writer, &payload)
                    .await
                    .map_err(|e| anyhow::anyhow!("tunnel udp write failed: {e}"))?;
            }
            Ok(())
        };
        let receive = async {
            let mut buf = vec![0u8; 64 * 1024];
            loop {
                let n = match tunnel::datagram::read(&mut reader, &mut buf).await {
                    Ok(n) => n,
                    Err(e) => break Err(anyhow::anyhow!("tunnel udp read failed: {e}")),
                };
                let _ = sock.send_to(&buf[..n], src).await;
            }
        };
        return tokio::select! {
            result = send => result,
            result = receive => result,
        };
    }

    // Direct UDP forwarding.
    let up = UdpSocket::bind("0.0.0.0:0").await?;
    up.connect(upstream.trim()).await?;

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

#[cfg(test)]
mod tests;
