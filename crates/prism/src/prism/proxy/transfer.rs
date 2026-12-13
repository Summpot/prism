use std::time::Duration;

use anyhow::Context;
use tokio::{io::AsyncWriteExt, net::TcpStream, time};

use super::{LOG_TARGET, TcpRuntimeConfig, Upstream};
use crate::prism::{telemetry, tunnel};

/// Common post-dial path for direct forwarding and resolved routes.
pub(super) struct TcpTransfer<'a> {
    pub(super) sessions: &'a telemetry::SharedSessions,
    pub(super) runtime: &'a TcpRuntimeConfig,
    pub(super) optimizer: Option<&'a telemetry::SharedOptimizerRegistry>,
    pub(super) middleware_dir: Option<&'a std::path::Path>,
}

#[derive(Default)]
pub(super) struct RoutedPrelude {
    pub(super) host: String,
    pub(super) bytes: Vec<u8>,
}

impl TcpTransfer<'_> {
    pub(super) async fn run(
        self,
        mut conn: TcpStream,
        upstream: Upstream,
        sid: String,
        client: String,
        route: Option<RoutedPrelude>,
    ) {
        let Upstream {
            mut stream,
            label,
            service,
        } = upstream;
        let optimized = service.filter(tunnel::protocol::RegisteredService::optimizer_enabled);
        let routed = route.is_some();
        let RoutedPrelude { host, bytes } = route.unwrap_or_default();
        let registration = self.sessions.track_scoped(
            telemetry::SessionInfo::new(sid.clone(), client.clone(), host, label.clone()),
            optimized.is_some(),
        );
        let rt = self.runtime;

        let result = telemetry::run_session(Some(registration), |stats| async {
            if let Some(service) = optimized {
                // The optimizer sends the header and captured bytes as its initial payload.
                let initial = if rt.proxy_protocol_v2 {
                    match encode_proxy_proto_v2(&conn) {
                        Ok(mut header) => {
                            header.extend_from_slice(&bytes);
                            header
                        }
                        Err(err) => {
                            if routed {
                                tracing::warn!(target: LOG_TARGET, sid=%sid, err=%err, "proxy: proxy_protocol_v2 encode failed");
                            } else {
                                tracing::warn!(target: LOG_TARGET, sid=%sid, client=%client, upstream=%label, err=%err, "proxy: proxy_protocol_v2 encode failed");
                            }
                            let _ = conn.shutdown().await;
                            return Ok(());
                        }
                    }
                } else {
                    bytes
                };

                tunnel::connector::run_server_optimized_tcp_pipeline(
                    stream,
                    conn,
                    &initial,
                    service,
                    self.middleware_dir,
                    self.optimizer.cloned(),
                    rt.idle_timeout,
                    stats,
                )
                .await
            } else {
                if rt.proxy_protocol_v2
                    && let Err(err) = write_proxy_proto_v2(&mut *stream, &conn).await
                {
                    if routed {
                        tracing::warn!(target: LOG_TARGET, sid=%sid, err=%err, "proxy: proxy_protocol_v2 write failed");
                    } else {
                        tracing::warn!(target: LOG_TARGET, sid=%sid, client=%client, upstream=%label, err=%err, "proxy: proxy_protocol_v2 write failed");
                    }
                    let _ = conn.shutdown().await;
                    return Ok(());
                }

                if routed && let Err(err) = stream.write_all(&bytes).await {
                    tracing::debug!(target: LOG_TARGET, sid=%sid, err=%err, "proxy: failed writing prelude to upstream");
                    let _ = conn.shutdown().await;
                    return Ok(());
                }

                proxy_bidirectional(&mut conn, stream, rt.idle_timeout).await
            }
        }).await;

        if let Err(err) = result {
            if routed {
                tracing::debug!(target: LOG_TARGET, sid=%sid, err=%err, "proxy: session ended with error");
            } else {
                tracing::debug!(target: LOG_TARGET, sid=%sid, err=%err, "proxy: forward ended with error");
            }
        }
    }
}

// Preserve the existing whole-copy timeout. The public buffer_size setting
// has no effect on this path, which uses Tokio's default buffers.
async fn proxy_bidirectional(
    client: &mut TcpStream,
    mut upstream: tunnel::transport::BoxedStream,
    idle_timeout: Duration,
) -> anyhow::Result<()> {
    let copy = tokio::io::copy_bidirectional(client, &mut *upstream);
    if idle_timeout.is_zero() {
        copy.await?;
    } else {
        time::timeout(idle_timeout, copy)
            .await
            .context("idle timeout")??;
    }
    let _ = upstream.shutdown().await;
    Ok(())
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
