use std::{net::SocketAddr, sync::Arc};

use async_trait::async_trait;
use tokio::net::{TcpListener, TcpStream};
use tokio_yamux::session::SessionType;

use super::yamux::YamuxSession;
use crate::prism::net;
use crate::prism::tunnel::transport::{
    Transport, TransportDialOptions, TransportListenOptions, TransportListener, TransportSession,
};

#[derive(Default)]
pub struct TcpTransport;

impl TcpTransport {
    pub fn new() -> Self {
        Self
    }
}

#[async_trait]
impl Transport for TcpTransport {
    fn name(&self) -> &'static str {
        "tcp"
    }

    async fn listen(
        &self,
        addr: &str,
        _opts: TransportListenOptions,
    ) -> anyhow::Result<Box<dyn TransportListener>> {
        let bind_addr = net::normalize_bind_addr(addr);
        let ln = TcpListener::bind(bind_addr.as_ref()).await?;
        Ok(Box::new(TcpTransportListener { ln }))
    }

    async fn dial(
        &self,
        addr: &str,
        _opts: TransportDialOptions,
    ) -> anyhow::Result<Arc<dyn TransportSession>> {
        let c = TcpStream::connect(addr).await?;
        Ok(session(c, SessionType::Client))
    }
}

pub struct TcpTransportListener {
    ln: TcpListener,
}

#[async_trait]
impl TransportListener for TcpTransportListener {
    async fn accept(&self) -> anyhow::Result<Arc<dyn TransportSession>> {
        let (c, _) = self.ln.accept().await?;
        Ok(session(c, SessionType::Server))
    }

    fn local_addr(&self) -> Option<SocketAddr> {
        self.ln.local_addr().ok()
    }

    async fn close(&self) -> anyhow::Result<()> {
        // TcpListener doesn't have async close; drop closes.
        Ok(())
    }
}

fn session(stream: TcpStream, role: SessionType) -> Arc<dyn TransportSession> {
    net::set_nodelay(&stream);
    let remote = stream.peer_addr().ok();
    let local = stream.local_addr().ok();
    Arc::new(YamuxSession::start(stream, role, remote, local))
}
