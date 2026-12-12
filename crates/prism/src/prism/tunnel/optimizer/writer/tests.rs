use crate::prism::middleware::FramePriority;
use crate::prism::tunnel::optimizer::{
    BatcherConfig, CompressorConfig, OptimizedWriter, OptimizerStats, TrafficDirection,
};
use std::io;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use tokio::io::{AsyncWrite, AsyncWriteExt};

#[derive(Default)]
struct ShortWrites {
    data: Vec<u8>,
    blocked: bool,
    zero: bool,
    closed: bool,
}

impl AsyncWrite for ShortWrites {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        input: &[u8],
    ) -> Poll<io::Result<usize>> {
        assert!(!self.closed);
        if self.zero {
            return Poll::Ready(Ok(0));
        }
        if self.blocked {
            self.blocked = false;
            cx.waker().wake_by_ref();
            return Poll::Pending;
        }
        let n = input.len().min(3);
        self.data.extend_from_slice(&input[..n]);
        self.blocked = true;
        Poll::Ready(Ok(n))
    }

    fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.closed = true;
        Poll::Ready(Ok(()))
    }
}

fn new_writer() -> OptimizedWriter<ShortWrites> {
    OptimizedWriter::new(
        ShortWrites::default(),
        BatcherConfig {
            buffer_threshold: 6,
            ..Default::default()
        },
        CompressorConfig::default(),
    )
    .unwrap()
}

#[tokio::test]
async fn both_writer_paths_resume_partial_frames_and_count_each_byte_once() {
    let mut expected = None;
    for (frame_first, frame_second) in [(true, true), (true, false), (false, true), (false, false)]
    {
        let first = Arc::new(OptimizerStats::new());
        let second = Arc::new(OptimizerStats::new());
        let mut writer = new_writer()
            .with_direction(TrafficDirection::Downlink)
            .with_stats(first.clone());
        writer.add_stats(second.clone());
        for (use_frame, data) in [(frame_first, b"abcdef".as_slice()), (frame_second, b"ghi")] {
            if use_frame {
                writer
                    .write_frame(data, FramePriority::Defer)
                    .await
                    .unwrap();
            } else {
                writer.write_all(data).await.unwrap();
            }
        }
        if frame_second {
            writer.flush_batch().await.unwrap();
        }
        writer.shutdown().await.unwrap();
        let sink = writer.into_inner();
        assert!(sink.closed);
        let n = sink.data.len() as u64;
        assert!(n > 8);
        for stats in [first, second] {
            let s = stats.snapshot();
            assert_eq!((s.raw_bytes, s.wire_bytes), (9, n));
            assert_eq!(s.link_rate_bytes, n);
            assert_eq!(
                (
                    s.downlink.raw_bytes,
                    s.downlink.wire_bytes,
                    s.downlink.batches
                ),
                (9, n, 2)
            );
            assert_eq!((s.uplink.raw_bytes, s.uplink.wire_bytes), (0, 0));
            assert_eq!(
                (s.threshold_batches, s.explicit_batches, s.urgent_batches),
                (1, 1, 0)
            );
        }
        assert_eq!(
            expected.get_or_insert_with(|| sink.data.clone()),
            &sink.data
        );
    }
}

#[tokio::test]
async fn both_writer_paths_report_zero_progress_without_losing_buffered_bytes() {
    for frame in [true, false] {
        let mut writer = new_writer();
        writer.get_mut().zero = true;
        let err = if frame {
            writer
                .write_frame(b"abcdef", FramePriority::Defer)
                .await
                .unwrap_err()
        } else {
            writer.write_all(b"abcdef").await.unwrap();
            writer.flush().await.unwrap_err()
        };
        assert_eq!(err.kind(), io::ErrorKind::WriteZero);
        assert_eq!(err.to_string(), "failed to write compressed data");
        writer.get_mut().zero = false;
        writer.flush().await.unwrap();
        let n = writer.get_ref().data.len();
        assert!(n > 4);
        writer.flush_batch().await.unwrap();
        assert_eq!(writer.get_ref().data.len(), n);
    }
}
