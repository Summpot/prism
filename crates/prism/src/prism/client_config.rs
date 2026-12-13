//! Desktop and HTTP client configuration. Keep the persisted profile and app settings
//! separate while preserving the flat config and patch shapes used by both adapters.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

const DEFAULT_PROFILE_NAME: &str = "Default Realm";

fn usable_token(value: &str) -> bool {
    !value.trim().is_empty() && !value.starts_with("***")
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StartClientRequest {
    pub server_addr: String,
    #[serde(default = "default_transport")]
    pub transport: String,
    #[serde(default)]
    pub auth_token: String,
    #[serde(default = "default_listen_addr")]
    pub listen_addr: String,
    #[serde(default)]
    pub middleware: Option<String>,
    #[serde(default = "default_fake_lan_broadcast")]
    pub fake_lan_broadcast: bool,
    #[serde(default = "default_motd_prefix")]
    pub motd_prefix: String,
    #[serde(default)]
    pub optimizer: Option<crate::prism::config::OptimizerClientConfig>,
    #[serde(default)]
    pub profile_id: Option<String>,
    #[serde(default)]
    pub profile_name: Option<String>,
}

impl StartClientRequest {
    // Saving a start request and dialing are deliberately separate. A masked token can
    // inherit a stored value here, but must not silently change the outgoing request.
    pub(super) fn persisted_config(
        &self,
        existing: ClientConfigState,
        target_token: Option<String>,
    ) -> ClientConfigState {
        let profile_name = self
            .profile_name
            .as_ref()
            .filter(|name| !name.trim().is_empty())
            .cloned()
            .or_else(|| (!existing.profile_name.trim().is_empty()).then_some(existing.profile_name))
            .unwrap_or_else(|| DEFAULT_PROFILE_NAME.into());
        let auth_token = if usable_token(&self.auth_token) {
            self.auth_token.clone()
        } else if usable_token(&existing.auth_token) {
            existing.auth_token
        } else {
            target_token
                .filter(|token| usable_token(token))
                .unwrap_or(existing.auth_token)
        };
        ClientConfigState {
            profile_name,
            server_addr: self.server_addr.clone(),
            transport: self.transport.clone(),
            auth_token,
            listen_addr: self.listen_addr.clone(),
            fake_lan_broadcast: self.fake_lan_broadcast,
            ..existing
        }
    }
}

fn default_transport() -> String {
    "quic".to_string()
}

fn default_listen_addr() -> String {
    "127.0.0.1:25565".to_string()
}

fn default_fake_lan_broadcast() -> bool {
    true
}

fn default_motd_prefix() -> String {
    "[Prism] ".to_string()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClientProfile {
    pub id: String,
    pub name: String,
    pub server_addr: String,
    #[serde(default = "default_transport")]
    pub transport: String,
    #[serde(default)]
    pub auth_token: String,
    #[serde(default = "default_listen_addr")]
    pub listen_addr: String,
    #[serde(default = "default_fake_lan_broadcast")]
    pub fake_lan_broadcast: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SaveConfigRequest {
    #[serde(default)]
    pub active_profile_id: Option<String>,
    #[serde(default)]
    pub active_config: Option<ClientConfigPatch>,
}

// The flat config and sparse patch share their field order with the desktop
// records. Each consumer supplies the expiry type before patch wrapping.
// Byte counts are usize locally and u64 at the foreign interface.
macro_rules! form_fields {
    ($record:ident, expires_at: $expiry:ty) => {
        $record! {
            profile_name: String,
            server_addr: String,
            transport: String,
            auth_token: String,
            listen_addr: String,
            fake_lan_broadcast: bool,
            auto_connect_panel: bool,
            auto_connect: bool,
            management_url: String,
            token_id: String,
            token_type: String,
            user_id: String,
            username: String,
            expires_at: $expiry,
            auto_check_update: bool,
            update_channel: String,
            autostart: bool,
            silent_autostart: bool,
            optimizer_enabled: bool,
            optimizer_zstd_level: i32,
            optimizer_adaptive_flush: bool,
            optimizer_flush_interval_ms: u64,
            @bytes optimizer_buffer_threshold
        }
    };
}
pub(crate) use form_fields;

macro_rules! client_state {
    ($($field:ident: $value:ty,)+ @bytes $bytes:ident) => {
        #[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
        #[serde(default)]
        pub struct ClientConfigState {
            $(pub $field: $value,)+
            pub $bytes: usize,
        }
    };
}

self::form_fields!(client_state, expires_at: Option<u64>);

impl Default for ClientConfigState {
    fn default() -> Self {
        Self::from_parts(None, ClientAppSettings::default())
    }
}

impl ClientConfigState {
    pub(super) fn from_parts(
        profile: Option<ClientProfile>,
        mut settings: ClientAppSettings,
    ) -> Self {
        let profile = profile.unwrap_or_else(|| ClientProfile {
            id: String::new(),
            name: DEFAULT_PROFILE_NAME.into(),
            server_addr: "127.0.0.1:7000".into(),
            transport: default_transport(),
            auth_token: String::new(),
            listen_addr: default_listen_addr(),
            fake_lan_broadcast: default_fake_lan_broadcast(),
        });
        let identity = settings
            .identities
            .remove(&profile.id)
            .filter(|_| usable_token(&profile.auth_token))
            .unwrap_or_default();
        Self {
            profile_name: profile.name,
            server_addr: profile.server_addr,
            transport: profile.transport,
            auth_token: profile.auth_token,
            listen_addr: profile.listen_addr,
            fake_lan_broadcast: profile.fake_lan_broadcast,
            auto_connect_panel: settings.auto_connect_panel,
            auto_connect: settings.auto_connect,
            management_url: settings.management_url,
            token_id: identity.token_id,
            token_type: identity.token_type,
            user_id: identity.user_id,
            username: identity.username,
            expires_at: identity.expires_at,
            auto_check_update: settings.auto_check_update,
            update_channel: settings.update_channel,
            autostart: settings.autostart,
            silent_autostart: settings.silent_autostart,
            optimizer_enabled: settings.optimizer_enabled,
            optimizer_zstd_level: settings.optimizer_zstd_level,
            optimizer_adaptive_flush: settings.optimizer_adaptive_flush,
            optimizer_flush_interval_ms: settings.optimizer_flush_interval_ms,
            optimizer_buffer_threshold: settings.optimizer_buffer_threshold,
        }
    }

    pub(super) fn to_profile(&self, id: String) -> ClientProfile {
        ClientProfile {
            id,
            name: self.profile_name.clone(),
            server_addr: self.server_addr.clone(),
            transport: self.transport.clone(),
            auth_token: self.auth_token.clone(),
            listen_addr: self.listen_addr.clone(),
            fake_lan_broadcast: self.fake_lan_broadcast,
        }
    }

    pub(super) fn to_settings(&self, id: String, previous: ClientAppSettings) -> ClientAppSettings {
        ClientAppSettings {
            active_profile_id: Some(id),
            device_id: previous.device_id,
            identities: previous.identities,
            auto_connect: self.auto_connect,
            auto_connect_panel: self.auto_connect_panel,
            management_url: self.management_url.clone(),
            auto_check_update: self.auto_check_update,
            update_channel: self.update_channel.clone(),
            autostart: self.autostart,
            silent_autostart: self.silent_autostart,
            optimizer_enabled: self.optimizer_enabled,
            optimizer_zstd_level: self.optimizer_zstd_level,
            optimizer_adaptive_flush: self.optimizer_adaptive_flush,
            optimizer_flush_interval_ms: self.optimizer_flush_interval_ms,
            optimizer_buffer_threshold: self.optimizer_buffer_threshold,
        }
    }
}

/// Display metadata for a profile credential. The token itself stays in ClientProfile.
#[derive(Debug, Default, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct ClientIdentity {
    pub token_id: String,
    pub token_type: String,
    pub user_id: String,
    pub username: String,
    pub expires_at: Option<u64>,
}

/// Global client settings independent of individual tunnel profiles.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct ClientAppSettings {
    pub active_profile_id: Option<String>,
    pub device_id: String,
    #[serde(skip_serializing_if = "HashMap::is_empty")]
    pub identities: HashMap<String, ClientIdentity>,
    pub auto_connect: bool,
    pub auto_connect_panel: bool,
    pub management_url: String,
    pub auto_check_update: bool,
    pub update_channel: String,
    pub autostart: bool,
    pub silent_autostart: bool,
    pub optimizer_enabled: bool,
    pub optimizer_zstd_level: i32,
    pub optimizer_adaptive_flush: bool,
    pub optimizer_flush_interval_ms: u64,
    pub optimizer_buffer_threshold: usize,
}

impl Default for ClientAppSettings {
    fn default() -> Self {
        Self {
            active_profile_id: None,
            device_id: String::new(),
            identities: HashMap::new(),
            auto_connect: true,
            auto_connect_panel: true,
            management_url: String::new(),
            auto_check_update: true,
            update_channel: "release".into(),
            autostart: false,
            silent_autostart: true,
            optimizer_enabled: true,
            optimizer_zstd_level: 3,
            optimizer_adaptive_flush: true,
            optimizer_flush_interval_ms: 20,
            optimizer_buffer_threshold: 64 * 1024,
        }
    }
}

// Keep the public DTO and its presence check in lockstep without exposing
// comparison traits or treating false, zero or an empty string as absent.
macro_rules! client_patch {
    ($($field:ident: $value:ty,)+ @bytes $bytes:ident) => {
        /// Partial update for `/client/config` and UniFFI `client_save_config`.
        /// Missing fields leave the stored value unchanged.
        #[derive(Debug, Clone, Serialize, Deserialize, Default)]
        #[serde(default)]
        pub struct ClientConfigPatch {
            $(pub $field: Option<$value>,)+
            pub $bytes: Option<usize>,
        }

        impl ClientConfigPatch {
            pub fn is_empty(&self) -> bool {
                matches!(self, Self { $($field: None,)+ $bytes: None })
            }
        }
    };
}

self::form_fields!(client_patch, expires_at: u64);

impl ClientConfigState {
    pub fn apply_patch(&mut self, patch: &ClientConfigPatch) {
        if let Some(v) = patch.profile_name.as_ref().filter(|s| !s.is_empty()) {
            self.profile_name = v.clone();
        }
        if let Some(v) = &patch.server_addr {
            self.server_addr = v.clone();
        }
        if let Some(v) = &patch.transport {
            self.transport = v.clone();
        }
        if let Some(v) = patch.auth_token.as_ref().filter(|s| usable_token(s)) {
            self.auth_token.clone_from(v);
        }
        if let Some(v) = &patch.listen_addr {
            self.listen_addr = v.clone();
        }
        if let Some(v) = patch.fake_lan_broadcast {
            self.fake_lan_broadcast = v;
        }
        if let Some(v) = patch.auto_connect_panel {
            self.auto_connect_panel = v;
        }
        if let Some(v) = patch.auto_connect {
            self.auto_connect = v;
        }
        if let Some(v) = &patch.management_url {
            self.management_url = v.clone();
        }
        if let Some(v) = &patch.token_id {
            self.token_id = v.clone();
        }
        if let Some(v) = &patch.token_type {
            self.token_type = v.clone();
        }
        if let Some(v) = &patch.user_id {
            self.user_id = v.clone();
        }
        if let Some(v) = &patch.username {
            self.username = v.clone();
        }
        if patch.expires_at.is_some() {
            self.expires_at = patch.expires_at;
        }
        if let Some(v) = patch.auto_check_update {
            self.auto_check_update = v;
        }
        if let Some(v) = patch
            .update_channel
            .as_ref()
            .filter(|s| !s.trim().is_empty())
        {
            self.update_channel = v.clone();
        }
        if let Some(v) = patch.autostart {
            self.autostart = v;
        }
        if let Some(v) = patch.silent_autostart {
            self.silent_autostart = v;
        }
        if let Some(v) = patch.optimizer_enabled {
            self.optimizer_enabled = v;
        }
        if let Some(v) = patch.optimizer_zstd_level {
            self.optimizer_zstd_level = v.clamp(1, 22);
        }
        if let Some(v) = patch.optimizer_adaptive_flush {
            self.optimizer_adaptive_flush = v;
        }
        if let Some(v) = patch.optimizer_flush_interval_ms {
            self.optimizer_flush_interval_ms = v.clamp(1, 1000);
        }
        if let Some(v) = patch.optimizer_buffer_threshold {
            self.optimizer_buffer_threshold = v.clamp(1024, 16 * 1024 * 1024);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn persisted_fields_survive_a_flat_config_round_trip() {
        let profile = ClientProfile {
            id: "b".into(),
            name: "B".into(),
            server_addr: "localhost:4400".into(),
            transport: "tcp".into(),
            auth_token: "stored".into(),
            listen_addr: "127.0.0.1:0".into(),
            fake_lan_broadcast: false,
        };
        let settings = ClientAppSettings {
            active_profile_id: Some(profile.id.clone()),
            device_id: "device".into(),
            identities: HashMap::new(),
            auto_connect: false,
            auto_connect_panel: false,
            management_url: "management".into(),
            auto_check_update: false,
            update_channel: "dev".into(),
            autostart: true,
            silent_autostart: false,
            optimizer_enabled: false,
            optimizer_zstd_level: 6,
            optimizer_adaptive_flush: false,
            optimizer_flush_interval_ms: 51,
            optimizer_buffer_threshold: 2048,
        };

        let state = ClientConfigState::from_parts(Some(profile.clone()), settings.clone());
        assert_eq!(state.to_profile(profile.id.clone()), profile);
        assert_eq!(state.to_settings(profile.id, settings.clone()), settings);
    }

    #[test]
    fn every_patch_field_distinguishes_null_from_an_explicit_value() {
        use serde_json::{from_value, json, to_value};

        let empty = ClientConfigPatch::default();
        assert!(empty.is_empty());
        let fields = to_value(&empty).unwrap();
        let fields = fields.as_object().unwrap();
        assert!(!fields.is_empty());
        for (key, value) in fields {
            assert!(value.is_null());
            let patch = [json!(false), json!(0), json!("")]
                .into_iter()
                .find_map(|v| from_value::<ClientConfigPatch>(json!({ (key): v })).ok())
                .unwrap_or_else(|| panic!("add a sample value for {key}"));
            assert!(!patch.is_empty(), "missing presence check for {key}");
        }
    }

    #[test]
    fn patch_omissions_and_explicit_empty_values_are_distinct() {
        let patch: ClientConfigPatch =
            serde_json::from_str(r#"{"auto_connect":false,"management_url":""}"#).unwrap();
        assert!(!patch.is_empty());
        let mut state = ClientConfigState {
            management_url: "old".into(),
            ..Default::default()
        };
        state.apply_patch(&patch);
        assert_eq!(
            state,
            ClientConfigState {
                auto_connect: false,
                ..Default::default()
            }
        );
        assert!(serde_json::from_str::<StartClientRequest>("{}").is_err());
        assert!(serde_json::from_str::<ClientProfile>("{}").is_err());
    }
}
