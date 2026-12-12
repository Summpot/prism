//! Desktop update entry points. Checking never saves a channel. Installation
//! keeps the existing best-effort write before making the manifest request.

use super::{PrismFfiError, UpdateCheckResponse};
use crate::prism::{
    client_config::{ClientAppSettings, ClientConfigPatch},
    storage::StorageEngine,
    updater,
};

fn resolve_channel(requested: Option<String>, storage: Option<&StorageEngine>) -> String {
    requested.unwrap_or_else(|| {
        storage
            .and_then(|store| store.load_active_config().ok())
            .map(|config| config.update_channel)
            .unwrap_or_else(|| ClientAppSettings::default().update_channel)
    })
}

fn installation_channel(requested: Option<String>, storage: Option<&StorageEngine>) -> String {
    let channel = resolve_channel(requested, storage);
    if let Some(store) = storage {
        let patch = ClientConfigPatch {
            update_channel: Some(channel.clone()),
            ..Default::default()
        };
        let _ = store.apply_config_patch(None, &patch);
    }
    channel
}

fn http_client() -> Result<reqwest::Client, PrismFfiError> {
    reqwest::Client::builder()
        .user_agent(updater::USER_AGENT)
        .timeout(std::time::Duration::from_secs(120))
        .build()
        .map_err(|e| PrismFfiError::ExecutionFailed {
            message: e.to_string(),
        })
}

pub(super) async fn check(
    channel: Option<String>,
    storage: Option<&StorageEngine>,
) -> Result<UpdateCheckResponse, PrismFfiError> {
    let channel = resolve_channel(channel, storage);
    let client = http_client()?;
    let (response, _) = updater::check_update(&client, &channel, env!("CARGO_PKG_VERSION")).await?;
    Ok(UpdateCheckResponse {
        available: response.available,
        current_version: response.current_version,
        version: response.version,
        date: response.date,
        body: response.body,
        channel: response.channel,
    })
}

pub(super) async fn install(
    channel: Option<String>,
    storage: Option<&StorageEngine>,
) -> Result<(), PrismFfiError> {
    let channel = installation_channel(channel, storage);
    let client = http_client()?;
    let (_, update) = updater::check_update(&client, &channel, env!("CARGO_PKG_VERSION")).await?;
    let Some((manifest, platform)) = update else {
        return Err(PrismFfiError::ExecutionFailed {
            message: "no update available for this platform".into(),
        });
    };
    updater::download_and_install_update(
        &client,
        updater::DEFAULT_PUBKEY,
        &platform,
        &manifest.version,
    )
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn check_prefers_the_explicit_value_without_writing_or_normalizing() {
        assert_eq!(resolve_channel(None, None), "release");
        assert_eq!(installation_channel(Some("dev".into()), None), "dev");

        let dir = tempfile::tempdir().unwrap();
        let store = StorageEngine::open(&dir.path().join("check.redb")).unwrap();
        store
            .save_app_settings(&ClientAppSettings {
                update_channel: "dev".into(),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(resolve_channel(None, Some(&store)), "dev");
        for requested in ["", "  ", "DEV", "release", "unknown"] {
            assert_eq!(
                resolve_channel(Some(requested.into()), Some(&store)),
                requested
            );
        }
        assert_eq!(store.load_app_settings().unwrap().update_channel, "dev");
        assert!(store.load_profiles().unwrap().is_empty());
    }

    #[test]
    fn installation_reuses_the_normal_patch_rules_before_network_io() {
        let dir = tempfile::tempdir().unwrap();
        let store = StorageEngine::open(&dir.path().join("install.redb")).unwrap();
        assert_eq!(installation_channel(None, Some(&store)), "release");
        assert_eq!(store.load_profiles().unwrap().len(), 1);
        for channel in ["dev", "unknown", "DEV"] {
            assert_eq!(
                installation_channel(Some(channel.into()), Some(&store)),
                channel
            );
            assert_eq!(resolve_channel(None, Some(&store)), channel);
        }
        assert_eq!(installation_channel(Some(String::new()), Some(&store)), "");
        assert_eq!(resolve_channel(None, Some(&store)), "DEV");
    }
}
