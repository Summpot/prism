use std::{net::SocketAddr, sync::Arc};

use async_trait::async_trait;

/// A bidirectional async byte stream.
///
/// Rust trait objects can only have a single non-auto "principal" trait, so we
/// wrap `AsyncRead + AsyncWrite` into a single trait.
pub trait AsyncStream: tokio::io::AsyncRead + tokio::io::AsyncWrite {}
impl<T> AsyncStream for T where T: tokio::io::AsyncRead + tokio::io::AsyncWrite + ?Sized {}

pub type BoxedStream = Box<dyn AsyncStream + Unpin + Send>;

#[derive(Debug, Clone, Default)]
pub struct QuicListenOptions {
    pub cert_file: String,
    pub key_file: String,
    pub next_protos: Vec<Vec<u8>>,
}

#[derive(Debug, Clone, Default)]
pub struct QuicDialOptions {
    pub server_name: String,
    pub insecure_skip_verify: bool,
    pub next_protos: Vec<Vec<u8>>,
}

#[derive(Debug, Clone, Default)]
pub struct WebSocketListenOptions {
    pub cert_file: String,
    pub key_file: String,
}

#[derive(Debug, Clone, Default)]
pub struct WebSocketDialOptions {
    #[allow(dead_code)]
    pub server_name: String,
    pub insecure_skip_verify: bool,
}

#[derive(Debug, Clone, Default)]
pub struct WebTransportListenOptions {
    pub cert_file: String,
    pub key_file: String,
}

#[derive(Debug, Clone, Default)]
pub struct WebTransportDialOptions {
    #[allow(dead_code)]
    pub server_name: String,
    pub insecure_skip_verify: bool,
}

#[derive(Debug, Clone, Default)]
pub struct TransportListenOptions {
    pub yggdrasil: Option<Arc<yggdrasil::YggdrasilNetwork>>,
    pub quic: QuicListenOptions,
    pub websocket: WebSocketListenOptions,
    pub webtransport: WebTransportListenOptions,
}

#[derive(Debug, Clone, Default)]
pub struct TransportDialOptions {
    pub yggdrasil: Option<Arc<yggdrasil::YggdrasilNetwork>>,
    pub quic: QuicDialOptions,
    pub websocket: WebSocketDialOptions,
    pub webtransport: WebTransportDialOptions,
}

#[async_trait]
pub trait Transport: Send + Sync {
    fn name(&self) -> &'static str;
    async fn listen(
        &self,
        addr: &str,
        opts: TransportListenOptions,
    ) -> anyhow::Result<Box<dyn TransportListener>>;
    async fn dial(
        &self,
        addr: &str,
        opts: TransportDialOptions,
    ) -> anyhow::Result<Arc<dyn TransportSession>>;
}

#[async_trait]
pub trait TransportListener: Send + Sync {
    async fn accept(&self) -> anyhow::Result<Arc<dyn TransportSession>>;
    #[allow(dead_code)]
    fn local_addr(&self) -> Option<SocketAddr>;
    async fn close(&self) -> anyhow::Result<()>;
}

#[async_trait]
pub trait TransportSession: Send + Sync {
    async fn open_stream(&self) -> anyhow::Result<BoxedStream>;
    async fn accept_stream(&self) -> anyhow::Result<BoxedStream>;
    async fn close(&self);
    fn remote_addr(&self) -> Option<SocketAddr>;
    #[allow(dead_code)]
    fn local_addr(&self) -> Option<SocketAddr>;
}

pub fn parse_transport(name: &str) -> anyhow::Result<String> {
    let n = name.trim().to_ascii_lowercase();
    if n.is_empty() || n == "auto" {
        return Ok("auto".into());
    }
    match n.as_str() {
        "auto" => Ok("auto".into()),
        "tcp" | "udp" | "quic" | "yggdrasil" => Ok(n),
        "ws" | "websocket" => Ok("websocket".into()),
        "wss" => Ok("wss".into()),
        "webtransport" | "wt" => Ok("webtransport".into()),
        _ => anyhow::bail!(
            "tunnel: unknown transport {name:?} (expected auto|webtransport|wt|tcp|udp|quic|websocket|ws|wss|yggdrasil)"
        ),
    }
}

pub(super) const QUIC_ALPN: &str = "prism-tunnel";

pub fn default_alpn(next: &[Vec<u8>]) -> Vec<Vec<u8>> {
    if !next.is_empty() {
        return next.to_vec();
    }
    vec![QUIC_ALPN.as_bytes().to_vec()]
}

#[cfg(test)]
pub(crate) mod testing;

pub mod quic;
pub mod tcp;
mod tls;
pub mod udp;
pub mod websocket;
pub mod webtransport;
mod yamux;
pub mod yggdrasil;

pub fn transport_by_name(name: &str) -> anyhow::Result<Arc<dyn Transport>> {
    let n = parse_transport(name)?;
    match n.as_str() {
        "tcp" => Ok(Arc::new(tcp::TcpTransport::new())),
        "quic" => Ok(Arc::new(quic::QuicTransport::new())),
        "udp" => Ok(Arc::new(udp::UdpTransport::new())),
        "websocket" => Ok(Arc::new(websocket::WsTransport::new(false))),
        "wss" => Ok(Arc::new(websocket::WsTransport::new(true))),
        "webtransport" => Ok(Arc::new(webtransport::WebTransportTransport::new())),
        "yggdrasil" => Ok(Arc::new(yggdrasil::YggdrasilTransport)),
        _ => anyhow::bail!("tunnel: auto requires client-side negotiation"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_transport_websocket_variants() {
        assert_eq!(parse_transport("").unwrap(), "auto");
        assert_eq!(parse_transport("auto").unwrap(), "auto");
        assert_eq!(parse_transport("tcp").unwrap(), "tcp");
        assert_eq!(parse_transport("udp").unwrap(), "udp");
        assert_eq!(parse_transport("quic").unwrap(), "quic");
        assert_eq!(parse_transport("ws").unwrap(), "websocket");
        assert_eq!(parse_transport("websocket").unwrap(), "websocket");
        assert_eq!(parse_transport("  WebSocket  ").unwrap(), "websocket");
        assert_eq!(parse_transport("wss").unwrap(), "wss");
        assert_eq!(parse_transport("  WSS  ").unwrap(), "wss");
        assert_eq!(parse_transport("wt").unwrap(), "webtransport");
        assert_eq!(parse_transport("webtransport").unwrap(), "webtransport");
        assert_eq!(parse_transport("  Yggdrasil ").unwrap(), "yggdrasil");
        assert!(parse_transport("unknown").is_err());
    }

    #[test]
    fn transport_defaults_select_the_same_protocol_as_the_named_constructors() {
        fn check<T: Transport + Default>(explicit: T) {
            assert_eq!(T::default().name(), explicit.name());
        }

        check(tcp::TcpTransport::new());
        check(quic::QuicTransport::new());
        check(udp::UdpTransport::new());
        check(webtransport::WebTransportTransport::new());
    }

    #[test]
    fn test_transport_by_name_lookup() {
        assert_eq!(transport_by_name("yggdrasil").unwrap().name(), "yggdrasil");
        assert_eq!(transport_by_name("ws").unwrap().name(), "websocket");
        assert_eq!(transport_by_name("websocket").unwrap().name(), "websocket");
        assert_eq!(transport_by_name("wss").unwrap().name(), "wss");
        assert_eq!(transport_by_name("webtransport").unwrap().name(), "webtransport");
        assert_eq!(transport_by_name("wt").unwrap().name(), "webtransport");
    }
}
