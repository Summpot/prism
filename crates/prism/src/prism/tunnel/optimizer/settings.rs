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
    /// Resolve settings after the stream has selected the optimizer. Service
    /// settings win as a group. An explicit client window still overrides the
    /// common and downlink windows, leaving the uplink window alone.
    pub(crate) fn for_stream(
        service: Option<&PrismOptimizerConfig>,
        client: Option<&OptimizerClientConfig>,
    ) -> Self {
        let mut settings = service
            .map(Self::from)
            .or_else(|| client.map(Self::from))
            .unwrap_or_default();
        settings.enabled = true;
        if let Some(client) = client {
            if let Some(window) = client.zstd_window_log {
                settings.zstd_window_log = window;
                settings.zstd_window_log_downlink = window;
            }
            // Client-only conversion already loaded the same dictionary.
            if service.is_some()
                && let Some(path) = &client.zstd_dictionary
            {
                settings.dictionary = resolve_dictionary(Some(path), "");
            }
        }
        settings
    }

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stream_uses_service_tuning_and_only_the_existing_client_overrides() {
        let dir = tempfile::tempdir().unwrap();
        let dictionary = dir.path().join("client.dict");
        std::fs::write(&dictionary, b"local").unwrap();
        let service = PrismOptimizerConfig {
            enabled: false,
            zstd_window_log: Some(19),
            zstd_window_log_uplink: Some(15),
            zstd_window_log_downlink: Some(18),
            zstd_level: Some(2),
            buffer_threshold: Some(8192),
            ..Default::default()
        };
        let client = OptimizerClientConfig {
            enabled: true,
            zstd_window_log: Some(20),
            zstd_window_log_uplink: Some(16),
            zstd_window_log_downlink: Some(17),
            zstd_level: Some(4),
            zstd_dictionary: Some(dictionary.to_string_lossy().into_owned()),
            ..Default::default()
        };
        let settings = OptimizerConfig::for_stream(Some(&service), Some(&client));
        assert!(settings.enabled);
        assert_eq!(settings.zstd_window_log, 20);
        assert_eq!(settings.zstd_window_log_downlink, 20);
        assert_eq!(settings.zstd_window_log_uplink, 15);
        assert_eq!((settings.zstd_level, settings.buffer_threshold), (2, 8192));
        assert_eq!(settings.dictionary.unwrap(), b"local");

        let local = OptimizerConfig::for_stream(None, Some(&client));
        assert_eq!(
            (local.zstd_window_log_uplink, local.zstd_window_log_downlink),
            (16, 20)
        );
        assert_eq!(local.zstd_level, 4);
        assert_eq!(local.dictionary.unwrap(), b"local");

        let mut missing = client;
        missing.zstd_window_log = None;
        missing.zstd_dictionary = None;
        let inherited = OptimizerConfig::for_stream(Some(&service), Some(&missing));
        assert_eq!(inherited, OptimizerConfig::for_stream(Some(&service), None));
        assert_eq!(inherited.zstd_window_log_downlink, 18);
        assert_eq!(
            OptimizerConfig::for_stream(None, None),
            OptimizerConfig {
                enabled: true,
                ..Default::default()
            }
        );
    }
}
