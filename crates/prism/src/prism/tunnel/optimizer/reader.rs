//! Incremental framed input. Only the transport is pinned. A pending read
//! leaves partial headers, payloads and undelivered data on the reader.

use pin_project_lite::pin_project;
use std::io;
use std::pin::Pin;
use std::task::{Context, Poll, ready};
use std::time::Instant;
use tokio::io::{AsyncRead, ReadBuf};

use super::{
    CONTROL_LANE_DICT, DICT_CONTROL_ALL_LANES, DecompressorConfig, FRAME_FLAG_CONTROL,
    FRAME_FLAG_RAW, LANE_COUNT, MAX_CHUNK_SIZE, SharedOptimizerStats, TrafficDirection,
    ZstdStreamDecompressor, lane_decompressors, parse_dict_control, unix_ms, unpack_frame_header,
};

#[derive(Default)]
struct Frame {
    header: [u8; 4],
    header_pos: usize,
    payload: Vec<u8>,
    payload_pos: usize,
}

// A short read is only a clean EOF at the start of a new header.
fn poll_fill<R: AsyncRead>(
    mut inner: Pin<&mut R>,
    cx: &mut Context<'_>,
    bytes: &mut [u8],
    pos: &mut usize,
) -> Poll<io::Result<bool>> {
    while *pos < bytes.len() {
        let mut buf = ReadBuf::new(&mut bytes[*pos..]);
        ready!(inner.as_mut().poll_read(cx, &mut buf))?;
        if buf.filled().is_empty() {
            return Poll::Ready(Ok(false));
        }
        *pos += buf.filled().len();
    }
    Poll::Ready(Ok(true))
}

impl Frame {
    fn poll_next<R: AsyncRead>(
        &mut self,
        mut inner: Pin<&mut R>,
        cx: &mut Context<'_>,
    ) -> Poll<io::Result<Option<(u32, u32)>>> {
        loop {
            if !ready!(poll_fill(
                inner.as_mut(),
                cx,
                &mut self.header,
                &mut self.header_pos
            ))? {
                if self.header_pos == 0 {
                    return Poll::Ready(Ok(None));
                }
                return Poll::Ready(Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "unexpected EOF reading chunk header",
                )));
            }
            let (len, flags, lane) = unpack_frame_header(self.header);
            if len > MAX_CHUNK_SIZE {
                return Poll::Ready(Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("chunk size {len} exceeds limit {MAX_CHUNK_SIZE}"),
                )));
            }
            if len == 0 {
                self.header_pos = 0;
                continue;
            }
            self.payload.resize(len, 0);
            if !ready!(poll_fill(
                inner.as_mut(),
                cx,
                &mut self.payload,
                &mut self.payload_pos
            ))? {
                return Poll::Ready(Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "unexpected EOF reading chunk payload",
                )));
            }
            return Poll::Ready(Ok(Some((flags, lane))));
        }
    }

    fn consume(&mut self) {
        self.header_pos = 0;
        self.payload_pos = 0;
    }
}

fn apply_dictionary(
    decoders: &mut [ZstdStreamDecompressor; LANE_COUNT],
    payload: &[u8],
) -> io::Result<()> {
    if let Some((lane, dict)) = parse_dict_control(payload) {
        if lane == DICT_CONTROL_ALL_LANES {
            for decoder in decoders {
                decoder.set_dictionary(Some(dict.clone()))?;
            }
        } else if let Some(decoder) = decoders.get_mut(lane as usize) {
            decoder.set_dictionary(Some(dict))?;
        }
    }
    Ok(())
}

pin_project! {
    /// Transparent async reader that decompresses framed continuous zstd streams
    /// using [`ZstdStreamDecompressor`].
    pub struct OptimizedReader<R> {
        #[pin]
        inner: R,
        decompressors: [ZstdStreamDecompressor; LANE_COUNT],
        decompressed_buf: Vec<u8>,
        decompressed_pos: usize,
        frame: Frame,
        stats: Vec<SharedOptimizerStats>,
        record_raw_metrics: bool,
        direction: TrafficDirection,
        pending_control: Vec<Vec<u8>>,
        control_tx: Option<tokio::sync::mpsc::UnboundedSender<Vec<u8>>>,
    }
}

impl<R> OptimizedReader<R> {
    /// Creates a new `OptimizedReader` with given configuration.
    pub fn new(inner: R, config: DecompressorConfig) -> io::Result<Self> {
        Ok(Self {
            inner,
            decompressors: lane_decompressors(&config)?,
            decompressed_buf: Vec::new(),
            decompressed_pos: 0,
            frame: Frame::default(),
            stats: Vec::new(),
            record_raw_metrics: true,
            direction: TrafficDirection::Downlink,
            pending_control: Vec::new(),
            control_tx: None,
        })
    }

    /// Creates a new `OptimizedReader` with default configuration.
    pub fn with_defaults(inner: R) -> io::Result<Self> {
        Self::new(inner, DecompressorConfig::default())
    }

    /// Configures the traffic direction for this reader.
    pub fn with_direction(mut self, direction: TrafficDirection) -> Self {
        self.direction = direction;
        self
    }

    /// Returns the configured traffic direction.
    pub fn direction(&self) -> TrafficDirection {
        self.direction
    }

    /// Attaches a shared traffic statistics collector to this reader.
    pub fn add_stats(&mut self, stats: SharedOptimizerStats) {
        self.stats.push(stats);
    }

    /// Builder method to attach a shared traffic statistics collector.
    pub fn with_stats(mut self, stats: SharedOptimizerStats) -> Self {
        self.stats.push(stats);
        self
    }

    /// Builder method to attach a shared traffic statistics collector and configure
    /// whether raw decompressed bytes should be recorded as `raw_bytes` metric.
    /// When `record_raw` is false, only wire bytes are recorded on the reader, leaving
    /// raw metrics to be recorded after protocol recompression at egress.
    pub fn with_stats_and_raw_mode(
        mut self,
        stats: SharedOptimizerStats,
        record_raw: bool,
    ) -> Self {
        self.stats.push(stats);
        self.record_raw_metrics = record_raw;
        self
    }

    /// Sets whether this reader records raw decompressed byte counts to attached stats.
    pub fn set_record_raw_metrics(&mut self, record_raw: bool) {
        self.record_raw_metrics = record_raw;
    }

    /// Returns references to attached traffic statistics collectors.
    pub fn stats(&self) -> &[SharedOptimizerStats] {
        &self.stats
    }

    /// Returns a reference to the inner reader.
    pub fn get_ref(&self) -> &R {
        &self.inner
    }

    /// Returns a mutable reference to the inner reader.
    pub fn get_mut(&mut self) -> &mut R {
        &mut self.inner
    }

    /// Unwraps the inner reader.
    pub fn into_inner(self) -> R {
        self.inner
    }

    /// Drains control-frame payloads received since the last call.
    pub fn take_control_frames(&mut self) -> Vec<Vec<u8>> {
        std::mem::take(&mut self.pending_control)
    }

    /// Sends each incoming control payload on `tx` as soon as the frame is parsed,
    /// even if `poll_read` stays pending waiting for the next stream chunk.
    pub fn with_control_tx(mut self, tx: tokio::sync::mpsc::UnboundedSender<Vec<u8>>) -> Self {
        self.control_tx = Some(tx);
        self
    }
}

pub(super) enum Incoming {
    Data(usize),
    Control(Vec<u8>),
}

impl<R: AsyncRead> OptimizedReader<R> {
    // The bridge consumes controls in wire order, without accumulating a
    // second copy in the public reader's control queue.
    pub(super) async fn read_event(&mut self, bytes: &mut [u8]) -> io::Result<Incoming>
    where
        R: Unpin,
    {
        let mut buf = ReadBuf::new(bytes);
        std::future::poll_fn(|cx| Pin::new(&mut *self).poll_event(cx, &mut buf)).await
    }

    fn poll_event(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<Incoming>> {
        let mut this = self.project();
        loop {
            if *this.decompressed_pos < this.decompressed_buf.len() {
                let avail = &this.decompressed_buf[*this.decompressed_pos..];
                let n = avail.len().min(buf.remaining());
                buf.put_slice(&avail[..n]);
                *this.decompressed_pos += n;
                if *this.decompressed_pos == this.decompressed_buf.len() {
                    this.decompressed_buf.clear();
                    *this.decompressed_pos = 0;
                }
                return Poll::Ready(Ok(Incoming::Data(n)));
            }

            let Some((flags, lane)) = ready!(this.frame.poll_next(this.inner.as_mut(), cx))? else {
                return Poll::Ready(Ok(Incoming::Data(0)));
            };
            let payload = &this.frame.payload;
            if flags & FRAME_FLAG_CONTROL != 0 {
                if lane == CONTROL_LANE_DICT {
                    apply_dictionary(this.decompressors, payload)?;
                    this.frame.consume();
                    continue;
                }
                this.frame.consume();
                return Poll::Ready(Ok(Incoming::Control(this.frame.payload.clone())));
            }

            let start = Instant::now();
            if flags & FRAME_FLAG_RAW != 0 {
                this.decompressed_buf.extend_from_slice(payload);
            } else {
                let index = (lane as usize).min(LANE_COUNT - 1);
                this.decompressors[index].decompress_chunk_into(payload, this.decompressed_buf)?;
            }
            let decomp_us = start.elapsed().as_micros() as u64;
            let now_ms = unix_ms();
            for stats in this.stats.iter() {
                stats.record_chunk(
                    *this.direction,
                    (payload.len() + 4) as u64,
                    decomp_us,
                    now_ms,
                );
                if *this.record_raw_metrics {
                    stats.add_direction_raw_bytes(
                        *this.direction,
                        this.decompressed_buf.len() as u64,
                        now_ms,
                    );
                }
            }
            this.frame.consume();
        }
    }
}

impl<R: AsyncRead> AsyncRead for OptimizedReader<R> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        while let Incoming::Control(payload) = ready!(self.as_mut().poll_event(cx, buf))? {
            let this = self.as_mut().project();
            if this.pending_control.len() < 64 {
                this.pending_control.push(payload.clone());
            }
            if let Some(tx) = this.control_tx.as_ref() {
                let _ = tx.send(payload);
            }
        }
        Poll::Ready(Ok(()))
    }
}
