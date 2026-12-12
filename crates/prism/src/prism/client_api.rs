//! Local client operations shared by the HTTP panel and UniFFI.

use std::path::PathBuf;

use super::{
    client_config::{ClientConfigState, ClientProfile, SaveConfigRequest, StartClientRequest},
    config::{self, OptimizerClientConfig, TunnelClientConfig},
    storage::{ClientConfigResponse, ClientCumulativeStats, StorageEngine},
    tunnel::client::ClientController,
};

fn profiles_path() -> PathBuf {
    directories::ProjectDirs::from("com", "summpot", "prism")
        .or_else(|| directories::ProjectDirs::from("com", "prism", "prism"))
        .map(|project| {
            let dir = project.config_dir();
            let _ = std::fs::create_dir_all(dir);
            dir.join("profiles.json")
        })
        .unwrap_or_else(|| "profiles.json".into())
}

pub(crate) async fn start(
    client: &ClientController,
    storage: Option<&StorageEngine>,
    payload: StartClientRequest,
) -> Result<(), String> {
    let change = client.change().await;
    if let Some(storage) = storage {
        let _ = storage.persist_started_client(&payload);
    }

    let cfg = connection_config(storage, payload)?;
    change.start(cfg).await.map_err(|err| err.to_string())
}

fn connection_config(
    storage: Option<&StorageEngine>,
    payload: StartClientRequest,
) -> Result<TunnelClientConfig, String> {
    let normalized_mw = match payload
        .middleware
        .as_deref()
        .filter(|s| !s.trim().is_empty())
    {
        Some(m) => Some(config::normalize_middleware_ref(m).map_err(|e| e.to_string())?),
        None => None,
    };

    let optimizer = if let Some(opt) = payload.optimizer {
        Some(opt)
    } else if let Some(storage) = storage {
        let active = storage.load_active_config().unwrap_or_default();
        Some(OptimizerClientConfig {
            enabled: active.optimizer_enabled,
            zstd_level: Some(active.optimizer_zstd_level),
            adaptive_flush: Some(active.optimizer_adaptive_flush),
            flush_interval_ms: Some(active.optimizer_flush_interval_ms),
            buffer_threshold: Some(active.optimizer_buffer_threshold),
            ..Default::default()
        })
    } else {
        None
    };

    Ok(TunnelClientConfig {
        server_addr: payload.server_addr,
        transport: payload.transport,
        auth_token: payload.auth_token,
        listen_addr: payload.listen_addr,
        middleware: normalized_mw,
        fake_lan_broadcast: payload.fake_lan_broadcast,
        motd_prefix: payload.motd_prefix,
        optimizer,
        websocket: None,
        doh_servers: Vec::new(),
    })
}

pub(crate) async fn stop(client: &ClientController, storage: Option<&StorageEngine>) {
    let change = client.change().await;
    if let Some(storage) = storage {
        let snap = client.status().await;
        let _ = storage.record_session_stats(&snap.stats);
    }
    change.stop().await;
}

pub(crate) fn get_profiles(storage: Option<&StorageEngine>) -> Vec<ClientProfile> {
    if let Some(profiles) = storage.and_then(|store| store.load_profiles().ok()) {
        return profiles;
    }
    std::fs::read_to_string(profiles_path())
        .ok()
        .and_then(|data| serde_json::from_str(&data).ok())
        .unwrap_or_default()
}

pub(crate) fn save_profiles(
    storage: Option<&StorageEngine>,
    profiles: &[ClientProfile],
) -> Result<(), String> {
    if let Some(storage) = storage {
        return storage.save_profiles(profiles).map_err(|e| e.to_string());
    }
    let path = profiles_path();
    let data = serde_json::to_string_pretty(profiles).map_err(|e| e.to_string())?;
    std::fs::write(path, data).map_err(|e| e.to_string())
}

pub(crate) fn config_and_totals(
    storage: Option<&StorageEngine>,
) -> (ClientConfigResponse, ClientCumulativeStats) {
    if let Some(storage) = storage {
        return storage.config_and_totals();
    }
    let config = ClientConfigResponse {
        active_profile_id: None,
        active_config: ClientConfigState::default(),
        profiles: Vec::new(),
        cumulative_stats: Default::default(),
        device_id: String::new(),
    };
    (config, ClientCumulativeStats::default())
}

pub(crate) fn save_config(
    storage: Option<&StorageEngine>,
    payload: SaveConfigRequest,
) -> Result<(), String> {
    if let Some(storage) = storage {
        let patch = payload.active_config.unwrap_or_default();
        storage
            .apply_config_patch(payload.active_profile_id.as_deref(), &patch)
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub(crate) fn log_limit(limit: Option<usize>) -> usize {
    limit.unwrap_or(200).clamp(1, 1000)
}

pub(crate) fn reset_stats(storage: Option<&StorageEngine>) {
    if let Some(storage) = storage {
        let _ = storage.reset_cumulative_stats();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn log_query_limits_use_the_same_defaults_and_bounds() {
        assert_eq!(log_limit(None), 200);
        assert_eq!(log_limit(Some(0)), 1);
        assert_eq!(log_limit(Some(500)), 500);
        assert_eq!(log_limit(Some(usize::MAX)), 1000);
    }

    fn request() -> StartClientRequest {
        serde_json::from_str(
            r#"{
            "server_addr":"127.0.0.1:7001",
            "auth_token":"***",
            "middleware":" My-Middleware "
        }"#,
        )
        .unwrap()
    }

    #[test]
    fn dialing_prefers_explicit_optimizer_and_preserves_the_submitted_token() {
        let temp = tempfile::tempdir().unwrap();
        let store = StorageEngine::open(&temp.path().join("client.redb")).unwrap();
        store
            .save_active_config(&ClientConfigState {
                auth_token: "saved".into(),
                optimizer_zstd_level: 9,
                optimizer_buffer_threshold: 4096,
                ..Default::default()
            })
            .unwrap();

        let settings = connection_config(Some(&store), request()).unwrap();
        assert_eq!(settings.auth_token, "***");
        assert_eq!(settings.middleware.as_deref(), Some("my_middleware"));
        let optimizer = settings.optimizer.unwrap();
        assert_eq!(optimizer.zstd_level, Some(9));
        assert_eq!(optimizer.buffer_threshold, Some(4096));

        let mut explicit = request();
        explicit.optimizer = Some(OptimizerClientConfig {
            zstd_level: Some(2),
            ..Default::default()
        });
        let configured = connection_config(Some(&store), explicit).unwrap();
        assert_eq!(configured.optimizer.unwrap().zstd_level, Some(2));

        let offline = connection_config(None, request()).unwrap();
        assert!(offline.optimizer.is_none());
        assert!(config_and_totals(None).0.device_id.is_empty());
    }

    #[tokio::test]
    async fn start_remembers_form_even_when_middleware_validation_fails() {
        let temp = tempfile::tempdir().unwrap();
        let store = StorageEngine::open(&temp.path().join("client.redb")).unwrap();
        let client = ClientController::new(None);
        let mut payload = request();
        payload.middleware = Some("bad/name".into());
        // A queued start must wait its turn before changing the persisted selection.
        use futures_util::FutureExt;
        let earlier_change = client.change().await;
        let queued = start(&client, Some(&store), payload);
        tokio::pin!(queued);
        assert!(queued.as_mut().now_or_never().is_none());
        assert!(store.load_profiles().unwrap().is_empty());
        drop(earlier_change);
        let error = queued.await.unwrap_err();
        assert!(error.contains("path separators"));
        assert_eq!(
            config_and_totals(Some(&store)).0.active_config.server_addr,
            "127.0.0.1:7001"
        );
        assert!(!client.status().await.running);
    }
}
