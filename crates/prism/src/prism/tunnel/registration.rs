//! The first transport stream belongs to registration. Until the request is
//! delivered there is no manager or client session to close a failed attempt.

use super::protocol::{self, RegisterRequest};
use super::transport::{BoxedStream, TransportSession};
use tokio::io::AsyncWriteExt;

pub(super) async fn send(
    session: &dyn TransportSession,
    request: RegisterRequest,
) -> anyhow::Result<BoxedStream> {
    let result = async {
        let mut stream = session.open_stream().await?;
        protocol::write_register_request(&mut stream, &request).await?;
        // Sidecars continue reading catalog updates. Connectors finish the
        // sending half and wait for new proxy streams.
        if request.is_connector() {
            stream.shutdown().await?;
        }
        anyhow::Ok(stream)
    }
    .await;
    if result.is_err() {
        session.close().await;
    }
    result
}

pub(super) async fn receive(
    session: &dyn TransportSession,
) -> anyhow::Result<(BoxedStream, RegisterRequest)> {
    // Each phase has its own deadline.
    const REGISTER_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);
    let result = async {
        let mut stream = tokio::time::timeout(REGISTER_TIMEOUT, session.accept_stream())
            .await
            .map_err(|_| anyhow::anyhow!("tunnel: register stream accept timeout"))??;
        let request = tokio::time::timeout(
            REGISTER_TIMEOUT,
            protocol::read_register_request(&mut stream),
        )
        .await
        .map_err(|_| anyhow::anyhow!("tunnel: register request read timeout"))??;
        anyhow::Ok((stream, request))
    }
    .await;
    if result.is_err() {
        session.close().await;
    }
    result
}
