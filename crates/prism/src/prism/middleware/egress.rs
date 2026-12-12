use super::{MiddlewareError, PollResult, SessionState, StreamResult, WasmProtocolSession};
use tokio::io::{AsyncWrite, AsyncWriteExt};

impl WasmProtocolSession {
    /// Transform outgoing frames and return the number of bytes written.
    pub async fn process_egress_stream<W: AsyncWrite + Unpin>(
        &mut self,
        pending: &mut Vec<u8>,
        writer: &mut W,
    ) -> std::io::Result<usize> {
        self.set_state(SessionState::StreamingEgress);
        drain_egress(pending, writer, |input| self.poll(input)).await
    }
}

/// Poll synchronously so a shared session can be unlocked before any I/O.
/// The driver consumes original bytes. Accounting measures the emitted bytes.
pub(crate) async fn drain_egress<W: AsyncWrite + Unpin>(
    pending: &mut Vec<u8>,
    writer: &mut W,
    mut poll: impl FnMut(&[u8]) -> Result<PollResult, MiddlewareError>,
) -> std::io::Result<usize> {
    let mut written = 0;
    let mut offset = 0;
    while offset < pending.len() {
        let input = &pending[offset..];
        let (consumed, replacement) = match poll(input) {
            Ok(PollResult::Stream(StreamResult::Frame { len, payload, .. })) => {
                if len == 0 || len > input.len() {
                    break;
                }
                (len, payload)
            }
            Ok(PollResult::Stream(StreamResult::NeedMoreData | StreamResult::Blocked)) => break,
            Ok(PollResult::Handshake(_)) | Err(_) => (input.len(), None),
        };
        let output = replacement.as_deref().unwrap_or(&input[..consumed]);
        writer.write_all(output).await?;
        written += output.len();
        offset += consumed;
    }
    // Keep all input pending on write errors, including earlier complete frames.
    pending.drain(..offset);
    Ok(written)
}
