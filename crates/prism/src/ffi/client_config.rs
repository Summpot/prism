//! The desktop records retain their UniFFI names and integer widths.

use super::{
    ClientConfigPatch, ClientConfigState, ClientOptimizerConfig, ClientProfile, StartClientRequest,
};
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

impl ClientConfigState {
    pub(super) fn from_native(value: native::ClientConfigState) -> Self {
        Self {
            profile_name: value.profile_name,
            server_addr: value.server_addr,
            transport: value.transport,
            auth_token: value.auth_token,
            listen_addr: value.listen_addr,
            fake_lan_broadcast: value.fake_lan_broadcast,
            auto_connect_panel: value.auto_connect_panel,
            auto_connect: value.auto_connect,
            management_url: value.management_url,
            token_id: value.token_id,
            token_type: value.token_type,
            user_id: value.user_id,
            username: value.username,
            expires_at: value.expires_at,
            auto_check_update: value.auto_check_update,
            update_channel: value.update_channel,
            autostart: value.autostart,
            silent_autostart: value.silent_autostart,
            optimizer_enabled: value.optimizer_enabled,
            optimizer_zstd_level: value.optimizer_zstd_level,
            optimizer_adaptive_flush: value.optimizer_adaptive_flush,
            optimizer_flush_interval_ms: value.optimizer_flush_interval_ms,
            optimizer_buffer_threshold: value.optimizer_buffer_threshold as u64,
        }
    }
}

impl ClientConfigPatch {
    pub(super) fn into_native(self) -> native::ClientConfigPatch {
        native::ClientConfigPatch {
            profile_name: self.profile_name,
            server_addr: self.server_addr,
            transport: self.transport,
            auth_token: self.auth_token,
            listen_addr: self.listen_addr,
            fake_lan_broadcast: self.fake_lan_broadcast,
            auto_connect_panel: self.auto_connect_panel,
            auto_connect: self.auto_connect,
            management_url: self.management_url,
            token_id: self.token_id,
            token_type: self.token_type,
            user_id: self.user_id,
            username: self.username,
            expires_at: self.expires_at,
            auto_check_update: self.auto_check_update,
            update_channel: self.update_channel,
            autostart: self.autostart,
            silent_autostart: self.silent_autostart,
            optimizer_enabled: self.optimizer_enabled,
            optimizer_zstd_level: self.optimizer_zstd_level,
            optimizer_adaptive_flush: self.optimizer_adaptive_flush,
            optimizer_flush_interval_ms: self.optimizer_flush_interval_ms,
            optimizer_buffer_threshold: self.optimizer_buffer_threshold.map(|v| v as usize),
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
