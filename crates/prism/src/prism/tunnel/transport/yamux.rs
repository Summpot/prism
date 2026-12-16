use std::net::SocketAddr;

use async_trait::async_trait;
use futures_util::StreamExt;
use tokio::sync::{Mutex, mpsc};
use tokio_yamux::{Control, Session, StreamHandle, session::SessionType};

use super::{AsyncStream, BoxedStream, TransportSession};

pub struct YamuxSession<Owner = ()> {
    _owner: Owner,
    control: Mutex<Control>,
    incoming: Mutex<mpsc::Receiver<StreamHandle>>,
    remote: Option<SocketAddr>,
    local: Option<SocketAddr>,
    task: tokio::task::JoinHandle<()>,
}

impl YamuxSession {
    pub fn server(
        stream: BoxedStream,
        remote: Option<SocketAddr>,
        local: Option<SocketAddr>,
    ) -> Self {
        Self::start(stream, SessionType::Server, remote, local)
    }

    pub fn client(
        stream: BoxedStream,
        remote: Option<SocketAddr>,
        local: Option<SocketAddr>,
    ) -> Self {
        Self::start(stream, SessionType::Client, remote, local)
    }

    // Keep TCP and KCP concrete. Only WebSocket needs a boxed stream for TLS.
    pub(super) fn start(
        stream: impl AsyncStream + Send + Unpin + 'static,
        role: SessionType,
        remote: Option<SocketAddr>,
        local: Option<SocketAddr>,
    ) -> Self {
        Self::start_owned(stream, role, remote, local, ())
    }
}

impl<Owner> YamuxSession<Owner> {
    // A userspace stream also needs its network to live for the session lifetime.
    pub(super) fn start_owned(
        stream: impl AsyncStream + Send + Unpin + 'static,
        role: SessionType,
        remote: Option<SocketAddr>,
        local: Option<SocketAddr>,
        owner: Owner,
    ) -> Self {
        let mut session = Session::new(stream, Default::default(), role);
        let control = session.control();
        let (tx, rx) = mpsc::channel(64);
        let task = tokio::spawn(async move {
            while let Some(Ok(stream)) = session.next().await {
                if tx.send(stream).await.is_err() {
                    break;
                }
            }
        });

        Self {
            _owner: owner,
            control: Mutex::new(control),
            incoming: Mutex::new(rx),
            remote,
            local,
            task,
        }
    }
}

#[async_trait]
impl<Owner: Send + Sync> TransportSession for YamuxSession<Owner> {
    async fn open_stream(&self) -> anyhow::Result<BoxedStream> {
        let mut ctrl = self.control.lock().await;
        let st = ctrl.open_stream().await?;
        Ok(Box::new(st))
    }

    async fn accept_stream(&self) -> anyhow::Result<BoxedStream> {
        let mut rx = self.incoming.lock().await;
        let st = rx
            .recv()
            .await
            .ok_or_else(|| anyhow::anyhow!("tunnel: session closed"))?;
        Ok(Box::new(st))
    }

    async fn close(&self) {
        self.task.abort();
        let mut ctrl = self.control.lock().await;
        ctrl.close().await;
    }

    fn remote_addr(&self) -> Option<SocketAddr> {
        self.remote
    }

    fn local_addr(&self) -> Option<SocketAddr> {
        self.local
    }
}
