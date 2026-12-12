//! The desktop records retain their UniFFI names and integer widths.

use super::{ClientOptimizerConfig, ClientProfile, StartClientRequest};
use crate::prism::{client_config as native, config::OptimizerClientConfig};

impl ClientProfile {
    pub(super) fn from_native(value: native::ClientProfile) -> Self {
        Self {
            id: value.id,
            name: value.name,
            server_addr: value.server_addr,
            transport: value.transport,
            auth_token: value.auth_token,
            listen_addr: value.listen_addr,
            fake_lan_broadcast: value.fake_lan_broadcast,
        }
    }

    pub(super) fn into_native(self) -> native::ClientProfile {
        native::ClientProfile {
            id: self.id,
            name: self.name,
            server_addr: self.server_addr,
            transport: self.transport,
            auth_token: self.auth_token,
            listen_addr: self.listen_addr,
            fake_lan_broadcast: self.fake_lan_broadcast,
        }
    }
}

impl ClientOptimizerConfig {
    pub(super) fn into_native(self) -> OptimizerClientConfig {
        OptimizerClientConfig {
            enabled: self.enabled,
            zstd_level: self.zstd_level,
            adaptive_flush: self.adaptive_flush,
            flush_interval_ms: self.flush_interval_ms,
            buffer_threshold: self.buffer_threshold.map(|v| v as usize),
            ..Default::default()
        }
    }
}

impl StartClientRequest {
    pub(super) fn into_native(self) -> native::StartClientRequest {
        native::StartClientRequest {
            server_addr: self.server_addr,
            transport: self.transport,
            auth_token: self.auth_token,
            listen_addr: self.listen_addr,
            middleware: self.middleware,
            fake_lan_broadcast: self.fake_lan_broadcast,
            motd_prefix: self.motd_prefix,
            optimizer: self.optimizer.map(ClientOptimizerConfig::into_native),
            profile_id: self.profile_id,
            profile_name: self.profile_name,
        }
    }
}
