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
async fn read_length(reader: &mut (impl AsyncRead + Unpin)) -> Result<usize, ProtocolError> {
    let n = reader.read_u32().await?;
    if n > MAX_DATAGRAM_BYTES {
        return Err(ProtocolError::PayloadTooLarge(n));
    }
    Ok(n as usize)
}

// The connector and auto-listener grow their buffers up to the wire limit.
// An oversized length ends their loop without consuming a body.
pub(super) async fn read_resizable(
    reader: &mut (impl AsyncRead + Unpin),
    buf: &mut Vec<u8>,
) -> Result<Option<usize>, ProtocolError> {
    let n = match read_length(reader).await {
        Ok(n) => n,
        Err(ProtocolError::PayloadTooLarge(_)) => return Ok(None),
        Err(err) => return Err(err),
    };
    if n > buf.len() {
        buf.resize(n, 0);
    }
    reader.read_exact(&mut buf[..n]).await?;
    Ok(Some(n))
}

pub(crate) async fn read(
    reader: &mut (impl AsyncRead + Unpin),
    out: &mut [u8],
) -> Result<usize, ProtocolError> {
    let n = read_length(reader).await?;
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

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::duplex;

    #[tokio::test]
    async fn datagram_wire_bytes_and_short_buffer_drain_are_stable() {
        let (left, mut right) = duplex(64);
        let mut conn = DatagramConn::new(left);
        conn.write_datagram(b"abc").await.unwrap();
        let mut header_and_body = [0; 7];
        right.read_exact(&mut header_and_body).await.unwrap();
        assert_eq!(&header_and_body, b"\0\0\0\x03abc");

        right
            .write_all(b"\0\0\0\x03abc\0\0\0\x01x\0\0\0\0")
            .await
            .unwrap();
        let mut out = [0; 1];
        let err = conn.read_datagram(&mut out).await.unwrap_err();
        assert!(
            matches!(err, ProtocolError::Io(e) if e.kind() == std::io::ErrorKind::InvalidInput)
        );
        assert_eq!(conn.read_datagram(&mut out).await.unwrap(), 1);
        assert_eq!(out, *b"x");
        assert_eq!(conn.read_datagram(&mut out).await.unwrap(), 0);
    }

    #[tokio::test]
    async fn datagram_readers_reject_oversize_before_allocating_a_body() {
        let n = MAX_DATAGRAM_BYTES + 1;
        let mut conn = DatagramConn::new(duplex(16).0);
        let err = conn.write_datagram(&vec![0; n as usize]).await.unwrap_err();
        assert!(matches!(err, ProtocolError::PayloadTooLarge(size) if size == n));

        let header = n.to_be_bytes();
        let mut fixed = [0; 4];
        assert!(matches!(
            read(&mut header.as_slice(), &mut fixed).await,
            Err(ProtocolError::PayloadTooLarge(size)) if size == n
        ));
        let mut buf = vec![0; 1];
        assert_eq!(
            read_resizable(&mut header.as_slice(), &mut buf)
                .await
                .unwrap(),
            None
        );
        assert_eq!(buf.len(), 1);
        let mut small = b"\0\0\0\x03abc".as_slice();
        assert_eq!(read_resizable(&mut small, &mut buf).await.unwrap(), Some(3));
        assert_eq!(buf, b"abc");
    }
}
