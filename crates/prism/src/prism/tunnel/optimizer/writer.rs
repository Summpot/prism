//! Priority-aware and AsyncWrite entry points share lane encoders and pending bytes.

use pin_project_lite::pin_project;
use std::future::poll_fn;
use std::io;
use std::pin::Pin;
use std::task::{Context, Poll, ready};
use std::time::{Duration, Instant};
use tokio::io::AsyncWrite;

use super::{
    BatcherConfig, CompressorConfig, DEFAULT_FLUSH_INTERVAL_MAX, DEFAULT_FLUSH_INTERVAL_MIN,
    FramePriority, LANE_COUNT, LaneFlush, LaneQueue, OptimizerStats, RAW_URGENT_MAX,
    SharedOptimizerStats, TrafficDirection, ZstdStreamCompressor, adaptive_flush_interval,
    encode_batch_into, encode_control_frame, encode_dict_control, lane_compressors, lane_of,
    unix_ms,
};

// Only the transport needs pinning. Both write APIs operate on this same state.
struct Output {
    compressors: [ZstdStreamCompressor; LANE_COUNT],
    buffer: Vec<u8>,
    offset: usize,
    stats: Vec<SharedOptimizerStats>,
    direction: TrafficDirection,
}

impl Output {
    fn record_raw(&self, bytes: usize) {
        let now = unix_ms();
        for stats in &self.stats {
            stats.add_direction_raw_bytes(self.direction, bytes as u64, now);
        }
    }

    fn record_flush(&self, increment: fn(&OptimizerStats)) {
        for stats in &self.stats {
            increment(stats);
        }
    }

    fn encode(
        &mut self,
        lane: u32,
        bytes: &[u8],
        raw: bool,
        queue_delay_us: u64,
    ) -> io::Result<()> {
        let start = Instant::now();
        let framed = encode_batch_into(
            &mut self.compressors[lane as usize],
            bytes,
            &mut self.buffer,
            lane,
            raw,
        )?;
        // Framed size includes the header. The reader accounts for the same bytes.
        let compression_us = start.elapsed().as_micros() as u64;
        let now = unix_ms();
        for stats in &self.stats {
            stats.record_batch(
                self.direction,
                framed as u64,
                queue_delay_us,
                compression_us,
                now,
            );
        }
        Ok(())
    }

    fn encode_segment(&mut self, flush: LaneFlush) -> io::Result<()> {
        self.encode(flush.lane, &flush.bytes, false, flush.queue_delay_us)
    }

    fn remaining(&self) -> usize {
        self.buffer.len() - self.offset
    }

    fn record_link(&self, bytes: usize, busy: Duration) {
        if bytes == 0 {
            return;
        }
        let now = unix_ms();
        let busy_us = busy.as_micros() as u64;
        for stats in &self.stats {
            stats.record_link_sample_at(now, bytes as u64, busy_us);
        }
    }

    fn poll_bytes<W: AsyncWrite>(
        &mut self,
        mut inner: Pin<&mut W>,
        cx: &mut Context<'_>,
    ) -> Poll<io::Result<()>> {
        while self.offset < self.buffer.len() {
            let n = ready!(inner.as_mut().poll_write(cx, &self.buffer[self.offset..]))?;
            if n == 0 {
                return Poll::Ready(Err(io::Error::new(
                    io::ErrorKind::WriteZero,
                    "failed to write compressed data",
                )));
            }
            self.offset += n;
        }
        self.buffer.clear();
        self.offset = 0;
        Poll::Ready(Ok(()))
    }

    // AsyncWrite measures progress per poll, excluding time asleep.
    fn poll_drain<W: AsyncWrite>(
        &mut self,
        inner: Pin<&mut W>,
        cx: &mut Context<'_>,
    ) -> Poll<io::Result<()>> {
        let pending = self.remaining();
        let start = Instant::now();
        let result = self.poll_bytes(inner, cx);
        self.record_link(pending.saturating_sub(self.remaining()), start.elapsed());
        result
    }
}

pin_project! {
    /// Transparent async writer that batches and compresses data using [`Batcher`](super::Batcher)
    /// and [`ZstdStreamCompressor`].
    ///
    /// Can be used as a standard [`tokio::io::AsyncWrite`] stream, or directly via
    /// priority-aware methods like [`Self::write_frame`].
    ///
    /// Each [`FramePriority`] has its own zstd context. Frames are emitted in
    /// arrival order so a later Urgent/High frame cannot overtake earlier Bulk.
    pub struct OptimizedWriter<W> {
        #[pin]
        inner: W,
        queue: LaneQueue,
        output: Output,
        flush_interval: Duration,
        flush_interval_min: Duration,
        flush_interval_max: Duration,
        adaptive_flush: bool,
    }
}

impl<W> OptimizedWriter<W> {
    /// Creates a new `OptimizedWriter` with given configurations.
    pub fn new(
        inner: W,
        batcher_config: BatcherConfig,
        compressor_config: CompressorConfig,
    ) -> io::Result<Self> {
        let flush_interval = batcher_config.flush_interval;
        Ok(Self {
            inner,
            queue: LaneQueue::new(batcher_config),
            output: Output {
                compressors: lane_compressors(&compressor_config)?,
                buffer: Vec::new(),
                offset: 0,
                stats: Vec::new(),
                direction: TrafficDirection::Uplink,
            },
            flush_interval,
            flush_interval_min: DEFAULT_FLUSH_INTERVAL_MIN,
            flush_interval_max: DEFAULT_FLUSH_INTERVAL_MAX,
            adaptive_flush: true,
        })
    }

    /// Creates a new `OptimizedWriter` with default configurations.
    pub fn with_defaults(inner: W) -> io::Result<Self> {
        Self::new(inner, BatcherConfig::default(), CompressorConfig::default())
    }

    /// Configures the traffic direction for this writer.
    pub fn with_direction(mut self, direction: TrafficDirection) -> Self {
        self.output.direction = direction;
        self
    }

    /// Returns the configured traffic direction.
    pub fn direction(&self) -> TrafficDirection {
        self.output.direction
    }

    /// Attaches a shared traffic statistics collector to this writer.
    pub fn add_stats(&mut self, stats: SharedOptimizerStats) {
        self.output.stats.push(stats);
    }

    /// Builder method to attach a shared traffic statistics collector.
    pub fn with_stats(mut self, stats: SharedOptimizerStats) -> Self {
        self.output.stats.push(stats);
        self
    }

    /// Returns references to attached traffic statistics collectors.
    pub fn stats(&self) -> &[SharedOptimizerStats] {
        &self.output.stats
    }

    /// Returns a reference to the inner writer.
    pub fn get_ref(&self) -> &W {
        &self.inner
    }

    /// Returns a mutable reference to the inner writer.
    pub fn get_mut(&mut self) -> &mut W {
        &mut self.inner
    }

    /// Unwraps the inner writer, discarding any unwritten buffered data.
    pub fn into_inner(self) -> W {
        self.inner
    }

    /// Configures adaptive flush bounds. `base` is the configured interval.
    pub fn with_adaptive_flush(
        mut self,
        enabled: bool,
        base: Duration,
        min: Duration,
        max: Duration,
    ) -> Self {
        self.adaptive_flush = enabled;
        self.flush_interval = base;
        self.flush_interval_min = min;
        self.flush_interval_max = max;
        self.queue.set_flush_interval(base);
        self
    }

    fn apply_adaptive_flush(&mut self) {
        if !self.adaptive_flush {
            return;
        }
        let stats = self.output.stats.first().map(|s| s.as_ref());
        let next = adaptive_flush_interval(
            self.flush_interval,
            self.flush_interval_min,
            self.flush_interval_max,
            stats,
        );
        self.queue.set_flush_interval(next);
    }

    /// Returns the remaining duration until a time-based batch flush is due.
    pub fn time_until_flush(&self) -> Option<Duration> {
        self.time_until_flush_at(Instant::now())
    }

    fn time_until_flush_at(&self, now: Instant) -> Option<Duration> {
        self.queue.time_until_flush_at(now)
    }
}

impl<W: AsyncWrite + Unpin> OptimizedWriter<W> {
    /// Writes a frame with an explicit raw metric byte count.
    ///
    /// This is used when the incoming frame was decompressed from an upstream Deflate
    /// stream: `metric_raw_len` is the wire byte count of the incoming Deflate packet
    /// (preventing zip-bomb / raw uncompressed ratio inflation), while `frame` is the
    /// decompressed raw payload that [`Batcher`](super::Batcher) and [`ZstdStreamCompressor`] will
    /// aggregate and compress over the PRPX tunnel.
    pub async fn write_frame_with_metric(
        &mut self,
        metric_raw_len: usize,
        frame: &[u8],
        priority: FramePriority,
    ) -> io::Result<()> {
        self.write_frame_with_hints(metric_raw_len, frame, priority, false)
            .await
    }

    /// Writes a frame, optionally skipping zstd (RAW, no window update).
    pub async fn write_frame_with_hints(
        &mut self,
        metric_raw_len: usize,
        frame: &[u8],
        priority: FramePriority,
        incompressible: bool,
    ) -> io::Result<()> {
        self.flush_pending_write_buf().await?;
        self.apply_adaptive_flush();
        self.output.record_raw(metric_raw_len);

        let lane = lane_of(priority);
        let bypass = priority == FramePriority::Urgent || incompressible;
        let raw =
            incompressible || (priority == FramePriority::Urgent && frame.len() <= RAW_URGENT_MAX);
        if bypass {
            if priority == FramePriority::Urgent {
                self.output.record_flush(OptimizerStats::inc_urgent);
            } else {
                self.output.record_flush(OptimizerStats::inc_explicit);
            }
            if !self.queue.is_empty() {
                let pending = self.queue.flush();
                self.encode_flushed(pending).await?;
            }
            self.output.encode(lane, frame, raw, 0)?;
            return self.flush_pending_write_buf().await;
        }

        if let Some(flushed) = self.queue.push(frame, priority) {
            self.output.record_flush(OptimizerStats::inc_threshold);
            self.encode_flushed(flushed).await?;
        }
        Ok(())
    }

    /// Writes a frame with the specified priority.
    ///
    /// Urgent frames flush any pending earlier data first (preserving order), then
    /// write immediately on their own compression lane.
    pub async fn write_frame(&mut self, frame: &[u8], priority: FramePriority) -> io::Result<()> {
        self.write_frame_with_hints(frame.len(), frame, priority, false)
            .await
    }

    async fn encode_flushed(&mut self, flushed: Vec<LaneFlush>) -> io::Result<()> {
        for segment in flushed {
            self.output.encode_segment(segment)?;
            self.flush_pending_write_buf().await?;
        }
        Ok(())
    }

    /// Explicitly flushes any buffered frames through compression and writes them to `inner`.
    pub async fn flush_batch(&mut self) -> io::Result<()> {
        self.flush_pending_write_buf().await?;

        if !self.queue.is_empty() {
            self.output.record_flush(OptimizerStats::inc_explicit);
            let pending = self.queue.flush();
            self.encode_flushed(pending).await?;
        }

        tokio::io::AsyncWriteExt::flush(&mut self.inner).await?;
        Ok(())
    }

    /// Checks if a time-slice flush is due and writes the flushed batch to `inner`.
    /// Returns `true` if a batch was flushed.
    pub async fn flush_if_due(&mut self) -> io::Result<bool> {
        self.apply_adaptive_flush();
        let now = Instant::now();
        if let Some(flushed) = self.queue.check_timer_at(now) {
            self.flush_pending_write_buf().await?;
            self.output.record_flush(OptimizerStats::inc_timer);
            self.encode_flushed(flushed).await?;
            return Ok(true);
        }
        Ok(false)
    }

    /// Flushes pending batches, sends a dictionary control frame, then resets every
    /// encoder so subsequent compressed frames use `dict`.
    pub async fn install_dictionary(&mut self, dict: &[u8]) -> io::Result<()> {
        self.flush_batch().await?;
        encode_dict_control(dict, &mut self.output.buffer)?;
        self.flush_pending_write_buf().await?;
        for compressor in &mut self.output.compressors {
            compressor.set_dictionary(Some(dict.to_vec()))?;
        }
        Ok(())
    }

    /// Writes an opaque control payload immediately (not batched, not compressed).
    pub async fn write_control(&mut self, payload: &[u8]) -> io::Result<()> {
        self.flush_pending_write_buf().await?;
        encode_control_frame(payload, &mut self.output.buffer)?;
        self.flush_pending_write_buf().await?;
        Ok(())
    }

    // Direct frame writes measure the whole drain, including backpressure.
    async fn flush_pending_write_buf(&mut self) -> io::Result<()> {
        let pending = self.output.remaining();
        let start = Instant::now();
        poll_fn(|cx| self.output.poll_bytes(Pin::new(&mut self.inner), cx)).await?;
        self.output.record_link(pending, start.elapsed());
        Ok(())
    }
}

impl<W: AsyncWrite> AsyncWrite for OptimizedWriter<W> {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        let mut this = self.project();
        ready!(this.output.poll_drain(this.inner.as_mut(), cx))?;

        this.output.record_raw(buf.len());
        if let Some(flushed) = this.queue.push(buf, FramePriority::Defer) {
            this.output.record_flush(OptimizerStats::inc_threshold);
            for segment in flushed {
                this.output.encode_segment(segment)?;
            }
            // The input is accepted. Retain any unwritten suffix for the next
            // write or flush, so the caller never submits these bytes twice.
            let _ = this.output.poll_drain(this.inner, cx);
        }
        Poll::Ready(Ok(buf.len()))
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let mut this = self.project();
        ready!(this.output.poll_drain(this.inner.as_mut(), cx))?;
        if !this.queue.is_empty() {
            let flushed = this.queue.flush();
            this.output.record_flush(OptimizerStats::inc_explicit);
            for segment in flushed {
                this.output.encode_segment(segment)?;
            }
            ready!(this.output.poll_drain(this.inner.as_mut(), cx))?;
        }
        this.inner.poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        ready!(self.as_mut().poll_flush(cx))?;
        self.project().inner.poll_shutdown(cx)
    }
}

#[cfg(test)]
mod tests;
