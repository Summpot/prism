use std::{net::SocketAddr, sync::Arc};

use async_trait::async_trait;
use tokio::sync::Mutex;
use tokio_kcp::{KcpConfig, KcpListener, KcpStream};
use tokio_yamux::session::SessionType;

use super::yamux::YamuxSession;
use crate::prism::net;
use crate::prism::tunnel::transport::{
    Transport, TransportDialOptions, TransportListenOptions, TransportListener, TransportSession,
};

/// UDP transport implemented as KCP (reliable UDP) + yamux multiplexing.
///
/// This matches the design intent of "udp" transport being KCP-based.
pub struct UdpTransport {
    kcp: KcpConfig,
}

impl UdpTransport {
    pub fn new() -> Self {
        Self {
            kcp: KcpConfig::default(),
        }
    }
}

#[async_trait]
impl Transport for UdpTransport {
    fn name(&self) -> &'static str {
        "udp"
    }

    async fn listen(
        &self,
        addr: &str,
        _opts: TransportListenOptions,
    ) -> anyhow::Result<Box<dyn TransportListener>> {
        let bind_addr = net::normalize_bind_addr(addr);
        let bind_addr: SocketAddr = bind_addr.parse()?;
        let ln = KcpListener::bind(self.kcp, bind_addr).await?;
        let local = ln.local_addr().ok();
        Ok(Box::new(UdpTransportListener {
            ln: Mutex::new(ln),
            local,
        }))
    }

    async fn dial(
        &self,
        addr: &str,
        _opts: TransportDialOptions,
    ) -> anyhow::Result<Arc<dyn TransportSession>> {
        let remote = resolve_socket_addr(addr).await?;
        let c = KcpStream::connect(&self.kcp, remote).await?;
        Ok(Arc::new(YamuxSession::start(
            c,
            SessionType::Client,
            Some(remote),
            None,
        )))
    }
}

pub struct UdpTransportListener {
    ln: Mutex<KcpListener>,
    local: Option<SocketAddr>,
}

#[async_trait]
impl TransportListener for UdpTransportListener {
    async fn accept(&self) -> anyhow::Result<Arc<dyn TransportSession>> {
        let mut ln = self.ln.lock().await;
        let (c, peer) = ln.accept().await?;
        Ok(Arc::new(YamuxSession::start(
            c,
            SessionType::Server,
            Some(peer),
            self.local,
        )))
    }

    fn local_addr(&self) -> Option<SocketAddr> {
        self.local
    }

    async fn close(&self) -> anyhow::Result<()> {
        Ok(())
    }
}

async fn resolve_socket_addr(addr: &str) -> anyhow::Result<SocketAddr> {
    if let Ok(sa) = addr.parse::<SocketAddr>() {
        return Ok(sa);
    }
    let mut it = tokio::net::lookup_host(addr).await?;
    it.next()
        .ok_or_else(|| anyhow::anyhow!("tunnel: could not resolve {addr:?}"))
}
