use std::{
    net::SocketAddr,
    pin::Pin,
    sync::Arc,
    task::{Context, Poll},
};

use async_trait::async_trait;
use bytes::{Buf, Bytes};
use futures_util::{Sink, Stream};
use tokio::{
    io::{AsyncRead, AsyncWrite, ReadBuf},
    net::TcpListener,
};
use tokio_rustls::TlsAcceptor;
use tokio_tungstenite::tungstenite::Message;

use super::tls;
pub use super::yamux::YamuxSession;
use crate::prism::net;
use crate::prism::tunnel::transport::{
    BoxedStream, Transport, TransportDialOptions, TransportListenOptions, TransportListener,
    TransportSession,
};

pin_project_lite::pin_project! {
    pub struct WsByteStream<S> {
        #[pin]
        inner: S,
        read_buf: Bytes,
    }
}

impl<S> WsByteStream<S> {
    pub fn new(inner: S) -> Self {
        Self {
            inner,
            read_buf: Bytes::new(),
        }
    }
}

impl<S> AsyncRead for WsByteStream<S>
where
    S: Stream<Item = Result<Message, tokio_tungstenite::tungstenite::Error>> + Unpin,
{
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        loop {
            if self.read_buf.has_remaining() {
                let to_read = std::cmp::min(buf.remaining(), self.read_buf.remaining());
                buf.put_slice(&self.read_buf[..to_read]);
                self.read_buf.advance(to_read);
                return Poll::Ready(Ok(()));
            }

            match Pin::new(&mut self.inner).poll_next(cx) {
                Poll::Ready(Some(Ok(msg))) => match msg {
                    Message::Binary(bin) => {
                        self.read_buf = bin;
                    }
                    Message::Text(txt) => {
                        self.read_buf = Bytes::copy_from_slice(txt.as_bytes());
                    }
                    Message::Ping(_) | Message::Pong(_) => {
                        // Tungstenite automatically responds to Ping frames when polling the stream.
                    }
                    Message::Close(_) => {
                        return Poll::Ready(Ok(()));
                    }
                    Message::Frame(_) => {}
                },
                Poll::Ready(Some(Err(e))) => {
                    return Poll::Ready(Err(std::io::Error::new(
                        std::io::ErrorKind::ConnectionReset,
                        e,
                    )));
                }
                Poll::Ready(None) => {
                    return Poll::Ready(Ok(()));
                }
                Poll::Pending => return Poll::Pending,
            }
        }
    }
}

impl<S> AsyncWrite for WsByteStream<S>
where
    S: Sink<Message, Error = tokio_tungstenite::tungstenite::Error> + Unpin,
{
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        data: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        match Pin::new(&mut self.inner).poll_ready(cx) {
            Poll::Ready(Ok(())) => {}
            Poll::Ready(Err(e)) => {
                return Poll::Ready(Err(std::io::Error::new(std::io::ErrorKind::BrokenPipe, e)));
            }
            Poll::Pending => return Poll::Pending,
        }

        let msg = Message::Binary(Bytes::copy_from_slice(data));
        if let Err(e) = Pin::new(&mut self.inner).start_send(msg) {
            return Poll::Ready(Err(std::io::Error::new(std::io::ErrorKind::BrokenPipe, e)));
        }
        Poll::Ready(Ok(data.len()))
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.inner)
            .poll_flush(cx)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::BrokenPipe, e))
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.inner)
            .poll_close(cx)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::BrokenPipe, e))
    }
}

pub struct WsTransport {
    require_tls: bool,
}

impl WsTransport {
    pub fn new(require_tls: bool) -> Self {
        Self { require_tls }
    }
}

#[async_trait]
impl Transport for WsTransport {
    fn name(&self) -> &'static str {
        if self.require_tls { "wss" } else { "websocket" }
    }

    async fn listen(
        &self,
        addr: &str,
        opts: TransportListenOptions,
    ) -> anyhow::Result<Box<dyn TransportListener>> {
        let bind_addr = net::normalize_bind_addr(addr);
        let ln = TcpListener::bind(bind_addr.as_ref()).await?;
        let local = ln.local_addr().ok();

        let cert_file = opts.websocket.cert_file.trim();
        let key_file = opts.websocket.key_file.trim();

        let tls_acceptor = if self.require_tls || !cert_file.is_empty() || !key_file.is_empty() {
            let (certs, key) = tls::load_or_generate_cert("websocket", cert_file, key_file)?;
            let server_config = tls::server_crypto_config(certs, key, vec![b"http/1.1".to_vec()])?;
            Some(TlsAcceptor::from(Arc::new(server_config)))
        } else {
            None
        };

        Ok(Box::new(WsTransportListener {
            ln,
            local,
            tls_acceptor,
        }))
    }

    async fn dial(
        &self,
        addr: &str,
        opts: TransportDialOptions,
    ) -> anyhow::Result<Arc<dyn TransportSession>> {
        let url = normalize_ws_url(addr, self.require_tls)?;
        let is_wss = url.starts_with("wss://");

        let stream: BoxedStream = if is_wss && opts.websocket.insecure_skip_verify {
            // Keep the original tracing target for existing filters.
            tracing::warn!(
                target: concat!(module_path!(), "::ws_tls"),
                "websocket: TLS certificate verification is disabled (insecure_skip_verify=true). Connections are vulnerable to MITM attacks."
            );
            let client_config =
                tls::client_crypto_config(opts.websocket.insecure_skip_verify, Vec::new())?;
            let connector = tokio_tungstenite::Connector::Rustls(Arc::new(client_config));
            let (ws, _) = tokio_tungstenite::connect_async_tls_with_config(
                url.as_str(),
                None,
                false,
                Some(connector),
            )
            .await?;
            Box::new(WsByteStream::new(ws))
        } else {
            let (ws, _) = tokio_tungstenite::connect_async(url.as_str()).await?;
            Box::new(WsByteStream::new(ws))
        };

        let remote_addr = parse_socket_addr_from_url(&url);
        Ok(Arc::new(YamuxSession::client(stream, remote_addr, None)))
    }
}

pub struct WsTransportListener {
    ln: TcpListener,
    local: Option<SocketAddr>,
    tls_acceptor: Option<TlsAcceptor>,
}

#[async_trait]
impl TransportListener for WsTransportListener {
    async fn accept(&self) -> anyhow::Result<Arc<dyn TransportSession>> {
        loop {
            let (tcp_stream, peer) = self.ln.accept().await?;
            let local = self.local;

            if let Some(ref acceptor) = self.tls_acceptor {
                match acceptor.accept(tcp_stream).await {
                    Ok(tls_stream) => match tokio_tungstenite::accept_async(tls_stream).await {
                        Ok(ws) => {
                            let stream: BoxedStream = Box::new(WsByteStream::new(ws));
                            return Ok(Arc::new(YamuxSession::server(stream, Some(peer), local)));
                        }
                        Err(err) => {
                            tracing::debug!(err=%err, peer=%peer, "tunnel: websocket accept failed");
                            continue;
                        }
                    },
                    Err(err) => {
                        tracing::debug!(err=%err, peer=%peer, "tunnel: tls accept failed");
                        continue;
                    }
                }
            } else {
                match tokio_tungstenite::accept_async(tcp_stream).await {
                    Ok(ws) => {
                        let stream: BoxedStream = Box::new(WsByteStream::new(ws));
                        return Ok(Arc::new(YamuxSession::server(stream, Some(peer), local)));
                    }
                    Err(err) => {
                        tracing::debug!(err=%err, peer=%peer, "tunnel: websocket accept failed");
                        continue;
                    }
                }
            }
        }
    }

    fn local_addr(&self) -> Option<SocketAddr> {
        self.local
    }

    async fn close(&self) -> anyhow::Result<()> {
        Ok(())
    }
}

pub fn normalize_ws_url(addr: &str, default_tls: bool) -> anyhow::Result<String> {
    let raw = addr.trim();
    if raw.is_empty() {
        anyhow::bail!("tunnel: empty websocket target address");
    }

    if raw.starts_with("ws://") || raw.starts_with("wss://") {
        return Ok(raw.to_string());
    }

    let scheme = if default_tls { "wss://" } else { "ws://" };
    let rest = raw;

    let target = if let Some(stripped) = rest.strip_prefix(":") {
        format!("127.0.0.1:{stripped}")
    } else {
        rest.to_string()
    };

    if !target.contains('/') {
        Ok(format!("{scheme}{target}/"))
    } else {
        Ok(format!("{scheme}{target}"))
    }
}

fn parse_socket_addr_from_url(url: &str) -> Option<SocketAddr> {
    let stripped = url
        .strip_prefix("ws://")
        .or_else(|| url.strip_prefix("wss://"))?;
    let host_port = stripped.split('/').next()?;
    host_port.parse::<SocketAddr>().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[test]
    fn test_normalize_ws_url() {
        assert_eq!(
            normalize_ws_url("127.0.0.1:7000", false).unwrap(),
            "ws://127.0.0.1:7000/"
        );
        assert_eq!(
            normalize_ws_url(":7000", false).unwrap(),
            "ws://127.0.0.1:7000/"
        );
        assert_eq!(
            normalize_ws_url("127.0.0.1:7000", true).unwrap(),
            "wss://127.0.0.1:7000/"
        );
        assert_eq!(
            normalize_ws_url("ws://example.com/custom", true).unwrap(),
            "ws://example.com/custom"
        );
        assert_eq!(
            normalize_ws_url("wss://example.com/path", false).unwrap(),
            "wss://example.com/path"
        );
        assert_eq!(
            normalize_ws_url("example.com:7000/tunnel", false).unwrap(),
            "ws://example.com:7000/tunnel"
        );
    }

    #[tokio::test]
    async fn test_ws_transport_listen_dial_roundtrip() -> anyhow::Result<()> {
        let transport = WsTransport::new(false);
        let ln = transport
            .listen("127.0.0.1:0", TransportListenOptions::default())
            .await?;
        let addr = ln.local_addr().unwrap();

        let srv_task = tokio::spawn(async move {
            let sess = ln.accept().await.unwrap();
            let mut st = sess.accept_stream().await.unwrap();
            let mut buf = [0u8; 5];
            st.read_exact(&mut buf).await.unwrap();
            assert_eq!(&buf, b"hello");
            st.write_all(b"world").await.unwrap();
            st.flush().await.unwrap();
        });

        let client_sess = transport
            .dial(&addr.to_string(), TransportDialOptions::default())
            .await?;
        let mut st = client_sess.open_stream().await?;
        st.write_all(b"hello").await?;
        st.flush().await?;

        let mut buf = [0u8; 5];
        st.read_exact(&mut buf).await?;
        assert_eq!(&buf, b"world");

        srv_task.await?;
        client_sess.close().await;
        Ok(())
    }

    #[tokio::test]
    async fn test_ws_transport_wss_roundtrip() -> anyhow::Result<()> {
        let transport = WsTransport::new(true);
        let ln = transport
            .listen("127.0.0.1:0", TransportListenOptions::default())
            .await?;
        let addr = ln.local_addr().unwrap();

        let srv_task = tokio::spawn(async move {
            let sess = ln.accept().await.unwrap();
            let mut st = sess.accept_stream().await.unwrap();
            let mut buf = [0u8; 4];
            st.read_exact(&mut buf).await.unwrap();
            assert_eq!(&buf, b"ping");
            st.write_all(b"pong").await.unwrap();
            st.flush().await.unwrap();
        });

        let mut dial_opts = TransportDialOptions::default();
        dial_opts.websocket.insecure_skip_verify = true;

        let client_sess = transport.dial(&addr.to_string(), dial_opts).await?;
        let mut st = client_sess.open_stream().await?;
        st.write_all(b"ping").await?;
        st.flush().await?;

        let mut buf = [0u8; 4];
        st.read_exact(&mut buf).await?;
        assert_eq!(&buf, b"pong");

        srv_task.await?;
        client_sess.close().await;
        Ok(())
    }

    #[tokio::test]
    async fn test_tunnel_server_and_connector_e2e_over_websocket() -> anyhow::Result<()> {
        use crate::prism::tunnel::connector::{Connector, ConnectorOptions};
        use crate::prism::tunnel::manager::Manager;
        use crate::prism::tunnel::protocol::RegisteredService;
        use crate::prism::tunnel::server::{Server, ServerOptions};

        // 1. Echo backend TCP server
        let backend = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let backend_addr = backend.local_addr()?.to_string();
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = backend.accept().await {
                tokio::spawn(async move {
                    let (mut rd, mut wr) = socket.split();
                    let _ = tokio::io::copy(&mut rd, &mut wr).await;
                });
            }
        });

        // 2. Tunnel server listening on websocket
        let srv_ln = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let srv_addr = srv_ln.local_addr()?.to_string();
        drop(srv_ln);

        let mgr = Arc::new(Manager::new());
        let server = Server::new(ServerOptions {
            listen_addr: srv_addr.clone(),
            transport: "websocket".into(),
            auth_token: "ws-secret".into(),
            allow_unauthenticated: false,
            quic: Default::default(),
            websocket: Default::default(),
            webtransport: Default::default(),
            manager: mgr.clone(),
            auth_manager: None,
            control: None,
        })?;

        let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
        let srv_shutdown = shutdown_rx.clone();
        tokio::spawn(async move {
            let _ = server.listen_and_serve(srv_shutdown).await;
        });

        tokio::time::sleep(std::time::Duration::from_millis(50)).await;

        // 3. Tunnel connector connecting via websocket
        let connector = Connector::new(ConnectorOptions {
            server_addr: format!("ws://{srv_addr}/ws"),
            transport: "websocket".into(),
            auth_token: "ws-secret".into(),
            services: vec![RegisteredService {
                name: "echo-ws".into(),
                proto: "tcp".into(),
                local_addr: backend_addr,
                route_only: false,
                remote_addr: "".into(),
                masquerade_host: "".into(),
                middleware: None,
                optimizer: None,
            }],
            dial_timeout: std::time::Duration::from_secs(3),
            quic: Default::default(),
            websocket: Default::default(),
            middleware_dir: None,
            optimizer: None,
            sessions: None,
            doh_servers: Vec::new(),
        })?;

        let conn_shutdown = shutdown_rx.clone();
        tokio::spawn(async move {
            let _ = connector.run(conn_shutdown).await;
        });

        // Wait for registration
        let mut registered = false;
        for _ in 0..50 {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            if mgr.has_service("echo-ws").await {
                registered = true;
                break;
            }
        }
        assert!(
            registered,
            "service echo-ws should be registered in tunnel manager"
        );

        // 4. Dial service from tunnel manager and test bidirectional data transfer
        let mut stream = mgr.dial_service_tcp("echo-ws").await?;
        stream.write_all(b"ping-via-websocket").await?;
        stream.flush().await?;

        let mut buf = [0u8; 18];
        stream.read_exact(&mut buf).await?;
        assert_eq!(&buf, b"ping-via-websocket");

        let _ = shutdown_tx.send(true);
        Ok(())
    }
}
