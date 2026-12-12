//! Convert file and client settings into directional limits for the stream pipeline.

use super::{TrafficDirection, dictionary_id, resolve_dictionary};
use crate::prism::config::{
    OptimizerClientConfig, OptimizerConfig as PrismOptimizerConfig, optimizer_defaults as defaults,
};
use std::time::Duration;

pub const DEFAULT_FLUSH_INTERVAL: Duration = Duration::from_millis(defaults::FLUSH_MS);
pub const DEFAULT_FLUSH_INTERVAL_UPLINK: Duration =
    Duration::from_millis(defaults::FLUSH_UPLINK_MS);
pub const DEFAULT_FLUSH_INTERVAL_MIN: Duration = Duration::from_millis(defaults::MIN_FLUSH_MS);
pub const DEFAULT_FLUSH_INTERVAL_MAX: Duration = Duration::from_millis(defaults::MAX_FLUSH_MS);
pub const DEFAULT_FLUSH_INTERVAL_HIGH: Duration = Duration::from_millis(8);
pub const DEFAULT_FLUSH_INTERVAL_BULK: Duration = Duration::from_millis(40);
pub const DEFAULT_BUFFER_THRESHOLD: usize = defaults::BUFFER_BYTES; // 64 KB
pub const DEFAULT_BUFFER_THRESHOLD_UPLINK: usize = defaults::BUFFER_UPLINK_BYTES;
pub const DEFAULT_ZSTD_LEVEL: i32 = defaults::LEVEL;
pub const DEFAULT_ZSTD_WINDOW_LOG: u32 = defaults::WINDOW_LOG; // 8 MB sliding window
pub const DEFAULT_ZSTD_WINDOW_LOG_UPLINK: u32 = defaults::WINDOW_LOG_UPLINK; // 256 KB

/// Configuration for the Native Optimizer pipeline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OptimizerConfig {
    pub enabled: bool,
    pub flush_interval: Duration,
    pub flush_interval_uplink: Duration,
    pub flush_interval_min: Duration,
    pub flush_interval_max: Duration,
    pub adaptive_flush: bool,
    pub buffer_threshold: usize,
    pub buffer_threshold_uplink: usize,
    pub zstd_level: i32,
    pub zstd_window_log: u32,
    pub zstd_window_log_uplink: u32,
    pub zstd_window_log_downlink: u32,
    pub dictionary: Option<Vec<u8>>,
}

impl Default for OptimizerConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            flush_interval: DEFAULT_FLUSH_INTERVAL,
            flush_interval_uplink: DEFAULT_FLUSH_INTERVAL_UPLINK,
            flush_interval_min: DEFAULT_FLUSH_INTERVAL_MIN,
            flush_interval_max: DEFAULT_FLUSH_INTERVAL_MAX,
            adaptive_flush: defaults::ADAPTIVE_FLUSH,
            buffer_threshold: DEFAULT_BUFFER_THRESHOLD,
            buffer_threshold_uplink: DEFAULT_BUFFER_THRESHOLD_UPLINK,
            zstd_level: DEFAULT_ZSTD_LEVEL,
            zstd_window_log: DEFAULT_ZSTD_WINDOW_LOG,
            zstd_window_log_uplink: DEFAULT_ZSTD_WINDOW_LOG_UPLINK,
            zstd_window_log_downlink: DEFAULT_ZSTD_WINDOW_LOG,
            dictionary: None,
        }
    }
}

impl OptimizerConfig {
    pub fn window_log_for(&self, direction: TrafficDirection) -> u32 {
        let raw = match direction {
            TrafficDirection::Uplink => self.zstd_window_log_uplink,
            TrafficDirection::Downlink => self.zstd_window_log_downlink,
        };
        crate::prism::tunnel::protocol::clamp_window_log(raw)
    }

    pub fn buffer_threshold_for(&self, direction: TrafficDirection) -> usize {
        match direction {
            TrafficDirection::Uplink => self.buffer_threshold_uplink,
            TrafficDirection::Downlink => self.buffer_threshold,
        }
    }

    pub fn flush_interval_for(&self, direction: TrafficDirection) -> Duration {
        match direction {
            TrafficDirection::Uplink => self.flush_interval_uplink,
            TrafficDirection::Downlink => self.flush_interval,
        }
    }

    pub fn dictionary_id(&self) -> u32 {
        self.dictionary.as_deref().map(dictionary_id).unwrap_or(0)
    }
}

impl From<&PrismOptimizerConfig> for OptimizerConfig {
    fn from(cfg: &PrismOptimizerConfig) -> Self {
        let window = cfg.zstd_window_log();
        Self {
            enabled: cfg.enabled,
            flush_interval: Duration::from_millis(cfg.flush_interval_ms()),
            flush_interval_uplink: Duration::from_millis(cfg.flush_interval_uplink_ms()),
            flush_interval_min: Duration::from_millis(cfg.flush_interval_min_ms()),
            flush_interval_max: Duration::from_millis(cfg.flush_interval_max_ms()),
            adaptive_flush: cfg.adaptive_flush(),
            buffer_threshold: cfg.buffer_threshold(),
            buffer_threshold_uplink: cfg.buffer_threshold_uplink(),
            zstd_level: cfg.zstd_level(),
            zstd_window_log: window,
            zstd_window_log_uplink: cfg.zstd_window_log_uplink(),
            zstd_window_log_downlink: cfg.zstd_window_log_downlink(),
            dictionary: resolve_dictionary(cfg.zstd_dictionary.as_deref(), ""),
        }
    }
}

impl From<&OptimizerClientConfig> for OptimizerConfig {
    fn from(cfg: &OptimizerClientConfig) -> Self {
        let window = cfg.zstd_window_log();
        Self {
            enabled: cfg.enabled,
            zstd_window_log: window,
            zstd_window_log_uplink: cfg.zstd_window_log_uplink(),
            zstd_window_log_downlink: cfg.zstd_window_log_downlink(),
            dictionary: resolve_dictionary(cfg.zstd_dictionary.as_deref(), ""),
            zstd_level: cfg.zstd_level.unwrap_or(DEFAULT_ZSTD_LEVEL),
            flush_interval: Duration::from_millis(
                cfg.flush_interval_ms.unwrap_or(defaults::FLUSH_MS),
            ),
            adaptive_flush: cfg.adaptive_flush.unwrap_or(defaults::ADAPTIVE_FLUSH),
            buffer_threshold: cfg.buffer_threshold.unwrap_or(DEFAULT_BUFFER_THRESHOLD),
            ..Self::default()
        }
    }
}
