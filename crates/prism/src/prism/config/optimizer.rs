//! Optimizer settings shared by the file loader and the runtime.
//!
//! The public JSON records require an explicit enabled flag and accept additional
//! fields. The private file records reject unknown keys and default enabled to false.
//! A file supplies a global window even when omitted. A constructed default supplies
//! explicit per-direction windows. Keep the two entry points distinct.

use serde::{Deserialize, Serialize};

pub(crate) mod defaults {
    pub(crate) const FLUSH_MS: u64 = 20;
    pub(crate) const FLUSH_UPLINK_MS: u64 = 8;
    pub(crate) const MIN_FLUSH_MS: u64 = 8;
    pub(crate) const MAX_FLUSH_MS: u64 = 50;
    pub(crate) const ADAPTIVE_FLUSH: bool = true;
    pub(crate) const BUFFER_BYTES: usize = 64 * 1024;
    pub(crate) const BUFFER_UPLINK_BYTES: usize = 16 * 1024;
    pub(crate) const LEVEL: i32 = 3;
    pub(crate) const WINDOW_LOG: u32 = 23;
    pub(crate) const WINDOW_LOG_UPLINK: u32 = 18;
}
use defaults::*;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OptimizerClientConfig {
    pub enabled: bool,
    pub zstd_window_log: Option<u32>,
    pub zstd_window_log_uplink: Option<u32>,
    pub zstd_window_log_downlink: Option<u32>,
    pub zstd_dictionary: Option<String>,
    pub zstd_level: Option<i32>,
    pub flush_interval_ms: Option<u64>,
    pub adaptive_flush: Option<bool>,
    pub buffer_threshold: Option<usize>,
}

impl Default for OptimizerClientConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            zstd_window_log: Some(WINDOW_LOG),
            zstd_window_log_uplink: Some(WINDOW_LOG_UPLINK),
            zstd_window_log_downlink: Some(WINDOW_LOG),
            zstd_dictionary: None,
            zstd_level: Some(LEVEL),
            flush_interval_ms: Some(FLUSH_MS),
            adaptive_flush: Some(ADAPTIVE_FLUSH),
            buffer_threshold: Some(BUFFER_BYTES),
        }
    }
}

#[allow(dead_code)]
impl OptimizerClientConfig {
    pub fn zstd_window_log(&self) -> u32 {
        self.zstd_window_log.unwrap_or(WINDOW_LOG)
    }

    pub fn zstd_window_log_uplink(&self) -> u32 {
        self.zstd_window_log_uplink
            .or(self.zstd_window_log)
            .unwrap_or(WINDOW_LOG_UPLINK)
    }

    pub fn zstd_window_log_downlink(&self) -> u32 {
        self.zstd_window_log_downlink
            .unwrap_or_else(|| self.zstd_window_log())
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct FileOptimizerClient {
    #[serde(default)]
    enabled: bool,
    zstd_window_log: Option<u32>,
    zstd_window_log_uplink: Option<u32>,
    zstd_window_log_downlink: Option<u32>,
    zstd_dictionary: Option<String>,
    zstd_level: Option<i32>,
    flush_interval_ms: Option<u64>,
    adaptive_flush: Option<bool>,
    buffer_threshold: Option<usize>,
}

impl FileOptimizerClient {
    pub(super) fn settings(&self) -> OptimizerClientConfig {
        OptimizerClientConfig {
            enabled: self.enabled,
            zstd_window_log: Some(self.zstd_window_log.unwrap_or(WINDOW_LOG)),
            zstd_window_log_uplink: self.zstd_window_log_uplink,
            zstd_window_log_downlink: self.zstd_window_log_downlink,
            zstd_dictionary: self.zstd_dictionary.clone(),
            zstd_level: self.zstd_level,
            flush_interval_ms: self.flush_interval_ms,
            adaptive_flush: self.adaptive_flush,
            buffer_threshold: self.buffer_threshold,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OptimizerConfig {
    pub enabled: bool,
    pub flush_interval_ms: Option<u64>,
    pub flush_interval_uplink_ms: Option<u64>,
    pub flush_interval_min_ms: Option<u64>,
    pub flush_interval_max_ms: Option<u64>,
    pub adaptive_flush: Option<bool>,
    pub buffer_threshold: Option<usize>,
    pub buffer_threshold_uplink: Option<usize>,
    pub zstd_window_log: Option<u32>,
    pub zstd_window_log_uplink: Option<u32>,
    pub zstd_window_log_downlink: Option<u32>,
    pub zstd_level: Option<i32>,
    pub zstd_dictionary: Option<String>,
}

impl Default for OptimizerConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            flush_interval_ms: Some(FLUSH_MS),
            flush_interval_uplink_ms: Some(FLUSH_UPLINK_MS),
            flush_interval_min_ms: Some(MIN_FLUSH_MS),
            flush_interval_max_ms: Some(MAX_FLUSH_MS),
            adaptive_flush: Some(ADAPTIVE_FLUSH),
            buffer_threshold: Some(BUFFER_BYTES),
            buffer_threshold_uplink: Some(BUFFER_UPLINK_BYTES),
            zstd_window_log: Some(WINDOW_LOG),
            zstd_window_log_uplink: Some(WINDOW_LOG_UPLINK),
            zstd_window_log_downlink: Some(WINDOW_LOG),
            zstd_level: Some(LEVEL),
            zstd_dictionary: None,
        }
    }
}

#[allow(dead_code)]
impl OptimizerConfig {
    pub fn flush_interval_ms(&self) -> u64 {
        self.flush_interval_ms.unwrap_or(FLUSH_MS)
    }

    pub fn flush_interval_uplink_ms(&self) -> u64 {
        self.flush_interval_uplink_ms.unwrap_or(FLUSH_UPLINK_MS)
    }

    pub fn flush_interval_min_ms(&self) -> u64 {
        self.flush_interval_min_ms.unwrap_or(MIN_FLUSH_MS)
    }

    pub fn flush_interval_max_ms(&self) -> u64 {
        self.flush_interval_max_ms.unwrap_or(MAX_FLUSH_MS)
    }

    pub fn adaptive_flush(&self) -> bool {
        self.adaptive_flush.unwrap_or(ADAPTIVE_FLUSH)
    }

    pub fn buffer_threshold(&self) -> usize {
        self.buffer_threshold.unwrap_or(BUFFER_BYTES)
    }

    pub fn buffer_threshold_uplink(&self) -> usize {
        self.buffer_threshold_uplink.unwrap_or(BUFFER_UPLINK_BYTES)
    }

    pub fn zstd_window_log(&self) -> u32 {
        self.zstd_window_log.unwrap_or(WINDOW_LOG)
    }

    pub fn zstd_window_log_uplink(&self) -> u32 {
        self.zstd_window_log_uplink
            .or(self.zstd_window_log)
            .unwrap_or(WINDOW_LOG_UPLINK)
    }

    pub fn zstd_window_log_downlink(&self) -> u32 {
        self.zstd_window_log_downlink
            .unwrap_or_else(|| self.zstd_window_log())
    }

    pub fn zstd_level(&self) -> i32 {
        self.zstd_level.unwrap_or(LEVEL)
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct FileOptimizer {
    #[serde(default)]
    enabled: bool,
    flush_interval_ms: Option<u64>,
    flush_interval_uplink_ms: Option<u64>,
    flush_interval_min_ms: Option<u64>,
    flush_interval_max_ms: Option<u64>,
    adaptive_flush: Option<bool>,
    buffer_threshold: Option<usize>,
    buffer_threshold_uplink: Option<usize>,
    zstd_window_log: Option<u32>,
    zstd_window_log_uplink: Option<u32>,
    zstd_window_log_downlink: Option<u32>,
    zstd_level: Option<i32>,
    zstd_dictionary: Option<String>,
}

impl FileOptimizer {
    pub(super) fn settings(&self) -> OptimizerConfig {
        OptimizerConfig {
            enabled: self.enabled,
            flush_interval_ms: Some(self.flush_interval_ms.unwrap_or(FLUSH_MS)),
            flush_interval_uplink_ms: self.flush_interval_uplink_ms,
            flush_interval_min_ms: self.flush_interval_min_ms,
            flush_interval_max_ms: self.flush_interval_max_ms,
            adaptive_flush: self.adaptive_flush,
            buffer_threshold: self.buffer_threshold,
            buffer_threshold_uplink: self.buffer_threshold_uplink,
            zstd_window_log: Some(self.zstd_window_log.unwrap_or(WINDOW_LOG)),
            zstd_window_log_uplink: self.zstd_window_log_uplink,
            zstd_window_log_downlink: self.zstd_window_log_downlink,
            zstd_level: Some(self.zstd_level.unwrap_or(LEVEL)),
            zstd_dictionary: self.zstd_dictionary.clone(),
        }
    }
}

#[cfg(test)]
mod tests;
