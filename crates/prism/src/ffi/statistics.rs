//! Projections shared by both directions of native traffic.

use super::{ClientOptimizerStats, CumulativeStats, DirectionQuantiles, DirectionStatsSnapshotFfi};
use crate::prism::{
    storage::ClientCumulativeStats,
    telemetry::optimizer::{DirectionStatsSnapshot, OptimizerStatsSnapshot, Quantiles},
};

impl DirectionQuantiles {
    pub(super) fn from_native(value: Quantiles) -> Self {
        Self {
            p50_us: value.p50_us,
            p90_us: value.p90_us,
            p99_us: value.p99_us,
            max_us: value.max_us,
        }
    }
}

impl DirectionStatsSnapshotFfi {
    pub(super) fn from_native(value: DirectionStatsSnapshot) -> Self {
        Self {
            raw_bytes: value.raw_bytes,
            wire_bytes: value.wire_bytes,
            saved_bytes: value.saved_bytes,
            saved_ratio: value.saved_ratio,
            batches: value.batches,
            batching_delay_us: value.batching_delay_us,
            compression_time_us: value.compression_time_us,
            decompression_time_us: value.decompression_time_us,
            link_rate_bps: value.link_rate_bps,
            batching_delay: DirectionQuantiles::from_native(value.batching_delay),
            compression_time: DirectionQuantiles::from_native(value.compression_time),
        }
    }
}

impl ClientOptimizerStats {
    pub(super) fn from_native(value: OptimizerStatsSnapshot) -> Self {
        Self {
            raw_bytes: value.raw_bytes,
            wire_bytes: value.wire_bytes,
            saved_bytes: value.saved_bytes,
            saved_ratio: value.saved_ratio,
            urgent_batches: value.urgent_batches,
            timer_batches: value.timer_batches,
            threshold_batches: value.threshold_batches,
            explicit_batches: value.explicit_batches,
            link_rate_bps: value.link_rate_bps,
            link_rate_measured: value.link_rate_measured,
            link_rate_bytes: value.link_rate_bytes,
            link_rate_busy_us: value.link_rate_busy_us,
            batching_delay_us: value.batching_delay_us,
            compression_time_us: value.compression_time_us,
            decompression_time_us: value.decompression_time_us,
            uplink: DirectionStatsSnapshotFfi::from_native(value.uplink),
            downlink: DirectionStatsSnapshotFfi::from_native(value.downlink),
        }
    }
}

impl CumulativeStats {
    pub(super) fn from_native(value: ClientCumulativeStats) -> Self {
        Self {
            raw_bytes: value.raw_bytes,
            wire_bytes: value.wire_bytes,
            saved_bytes: value.saved_bytes,
            saved_ratio: value.saved_ratio,
            sessions_count: value.sessions_count,
            last_session_at: Some(value.last_session_at),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_lane_retains_both_timing_distributions() {
        let lane = |bytes| DirectionStatsSnapshot {
            wire_bytes: bytes,
            batching_delay: Quantiles {
                p50_us: bytes + 1,
                p90_us: bytes + 2,
                p99_us: bytes + 3,
                max_us: bytes + 4,
            },
            compression_time: Quantiles {
                p50_us: bytes + 5,
                ..Default::default()
            },
            ..Default::default()
        };
        let record = ClientOptimizerStats::from_native(OptimizerStatsSnapshot {
            uplink: lane(10),
            downlink: lane(20),
            explicit_batches: 7,
            ..Default::default()
        });
        assert_eq!(record.explicit_batches, 7);
        assert_eq!(record.uplink.wire_bytes, 10);
        assert_eq!(record.uplink.batching_delay.p50_us, 11);
        assert_eq!(record.uplink.batching_delay.p90_us, 12);
        assert_eq!(record.uplink.batching_delay.p99_us, 13);
        assert_eq!(record.uplink.batching_delay.max_us, 14);
        assert_eq!(record.uplink.compression_time.p50_us, 15);
        assert_eq!(record.downlink.batching_delay.p50_us, 21);
        assert_eq!(record.downlink.compression_time.p50_us, 25);
    }
}
