//! Outgoing-only transport for tests that observe the peer end of each stream.

use super::{BoxedStream, TransportSession};
use std::{net::SocketAddr, sync::Arc};
use tokio::sync::mpsc;

pub(crate) fn outgoing_session(
    queue_size: usize,
    stream_capacity: usize,
) -> (Arc<dyn TransportSession>, mpsc::Receiver<BoxedStream>) {
    let (open_tx, open_rx) = mpsc::channel(queue_size);
    let session = OutgoingSession {
        open_tx,
        stream_capacity,
    };
    (Arc::new(session), open_rx)
}

struct OutgoingSession {
    open_tx: mpsc::Sender<BoxedStream>,
    stream_capacity: usize,
}

#[async_trait::async_trait]
impl TransportSession for OutgoingSession {
    async fn open_stream(&self) -> anyhow::Result<BoxedStream> {
        let (local, peer) = tokio::io::duplex(self.stream_capacity);
        self.open_tx
            .send(Box::new(peer))
            .await
            .map_err(|err| anyhow::anyhow!("{err}"))?;
        Ok(Box::new(local))
    }

    async fn accept_stream(&self) -> anyhow::Result<BoxedStream> {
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
