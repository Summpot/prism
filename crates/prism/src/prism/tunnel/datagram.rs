use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

use crate::prism::tunnel::protocol::{MAX_DATAGRAM_BYTES, ProtocolError};

/// Datagram framing over a tunnel stream.
///
/// Each datagram is encoded as: `u32be len` + `payload`.
///
/// This is used for UDP proxying over a multiplexed stream.
pub struct DatagramConn<RW> {
    inner: RW,
}

impl<RW> DatagramConn<RW> {
    pub fn new(inner: RW) -> Self {
        Self { inner }
    }

    #[allow(dead_code)]
    pub fn into_inner(self) -> RW {
        self.inner
    }
}

impl<RW> DatagramConn<RW>
where
    RW: AsyncRead + AsyncWrite + Unpin,
{
    pub async fn read_datagram(&mut self, out: &mut [u8]) -> Result<usize, ProtocolError> {
        read(&mut self.inner, out).await
    }

    pub async fn write_datagram(&mut self, payload: &[u8]) -> Result<(), ProtocolError> {
        write(&mut self.inner, payload).await
    }
}

// Internal callers also use split read and write halves independently.
pub(crate) async fn read(
    reader: &mut (impl AsyncRead + Unpin),
    out: &mut [u8],
) -> Result<usize, ProtocolError> {
    let n = reader.read_u32().await?;
    if n > MAX_DATAGRAM_BYTES {
        return Err(ProtocolError::PayloadTooLarge(n));
    }
    let n = n as usize;
    if n > out.len() {
        // Drain to keep stream aligned.
        let mut drain = vec![0u8; n];
        reader.read_exact(&mut drain).await?;
        return Err(ProtocolError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "short buffer",
        )));
    }
    reader.read_exact(&mut out[..n]).await?;
    Ok(n)
}

pub(crate) async fn write(
    writer: &mut (impl AsyncWrite + Unpin),
    payload: &[u8],
) -> Result<(), ProtocolError> {
    let n: u32 = payload
        .len()
        .try_into()
        .map_err(|_| ProtocolError::PayloadTooLarge(u32::MAX))?;
    if n > MAX_DATAGRAM_BYTES {
        return Err(ProtocolError::PayloadTooLarge(n));
    }
    writer.write_u32(n).await?;
    writer.write_all(payload).await?;
    Ok(())
}
