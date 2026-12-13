//! Profile selection and app settings share a redb snapshot and commit together.

use anyhow::Context;
use redb::{ReadableDatabase, ReadableTable, Table};

use crate::prism::client_config::StartClientRequest;

use super::{
    ClientAppSettings, ClientConfigPatch, ClientConfigResponse, ClientConfigState,
    ClientCumulativeStats, ClientProfile, OptimizerStatsSnapshot, StorageEngine, TABLE_PROFILES,
    TABLE_SETTINGS, TunnelCredential,
};

const ACTIVE_ID: &str = "active_profile_id";
const APP_SETTINGS: &str = "app_settings";
const DEVICE_ID: &str = "device_id";

fn nonblank(value: &str) -> Option<String> {
    let value = value.trim();
    (!value.is_empty()).then(|| value.into())
}

fn string_setting(
    table: &impl ReadableTable<&'static str, &'static str>,
    key: &str,
) -> anyhow::Result<Option<String>> {
    Ok(table.get(key)?.and_then(|value| nonblank(value.value())))
}

fn app_settings(
    table: &impl ReadableTable<&'static str, &'static str>,
) -> anyhow::Result<ClientAppSettings> {
    Ok(table
        .get(APP_SETTINGS)?
        .map(|row| serde_json::from_str(row.value()))
        .transpose()
        .context("invalid client settings")?
        .unwrap_or_default())
}

fn put_settings_only(
    table: &mut Table<'_, &'static str, &'static str>,
    settings: &ClientAppSettings,
) -> anyhow::Result<()> {
    let json = serde_json::to_string(settings)?;
    table.insert(APP_SETTINGS, json.as_str())?;
    Ok(())
}

fn put_settings(
    table: &mut Table<'_, &'static str, &'static str>,
    settings: &ClientAppSettings,
) -> anyhow::Result<()> {
    put_settings_only(table, settings)?;
    if let Some(id) = &settings.active_profile_id {
        table.insert(ACTIVE_ID, id.as_str())?;
    }
    Ok(())
}

// Historical lists skip malformed JSON. Fetching an individual key still
// returns its decoding error, and table access failures always propagate.
fn profile_rows(
    table: &impl ReadableTable<&'static str, &'static [u8]>,
) -> anyhow::Result<impl Iterator<Item = anyhow::Result<ClientProfile>>> {
    Ok(table.iter()?.filter_map(|entry| match entry {
        Ok((_, row)) => serde_json::from_slice(row.value()).ok().map(Ok),
        Err(err) => Some(Err(err.into())),
    }))
}

fn profile_by_key(
    table: &impl ReadableTable<&'static str, &'static [u8]>,
    id: &str,
) -> anyhow::Result<Option<ClientProfile>> {
    Ok(table
        .get(id)?
        .map(|row| serde_json::from_slice(row.value()))
        .transpose()?)
}

fn put_profile(
    table: &mut Table<'_, &'static str, &'static [u8]>,
    profile: &ClientProfile,
) -> anyhow::Result<()> {
    let bytes = serde_json::to_vec(profile)?;
    table.insert(profile.id.as_str(), bytes.as_slice())?;
    Ok(())
}

fn update_profile_identity(
    tx: &redb::WriteTransaction,
    profiles: &impl ReadableTable<&'static str, &'static [u8]>,
    id: &str,
    replacement: Option<&ClientProfile>,
) -> anyhow::Result<()> {
    let mut table = tx.open_table(TABLE_SETTINGS)?;
    let mut settings = app_settings(&table)?;
    if !settings.identities.contains_key(id) {
        return Ok(());
    }
    if let Some(profile) = replacement
        && same_credential(profiles, profile)?
    {
        return Ok(());
    }
    settings.identities.remove(id);
    put_settings_only(&mut table, &settings)
}

fn replace_profiles(
    table: &mut Table<'_, &'static str, &'static [u8]>,
    profiles: &[ClientProfile],
) -> anyhow::Result<()> {
    table.retain(|_, _| false)?;
    for profile in profiles {
        put_profile(table, profile)?;
    }
    Ok(())
}

// Older callers can change a profile without supplying identity metadata.
// A label from a previous login must not follow a replaced credential.
fn same_credential(
    table: &impl ReadableTable<&'static str, &'static [u8]>,
    profile: &ClientProfile,
) -> anyhow::Result<bool> {
    Ok(profile_by_key(table, &profile.id)?.is_some_and(|old| {
        !profile.auth_token.is_empty()
            && old.auth_token == profile.auth_token
            && old.server_addr.eq_ignore_ascii_case(&profile.server_addr)
    }))
}

#[derive(Default)]
struct ClientSelection {
    active_id: Option<String>,
    settings: ClientAppSettings,
}

impl ClientSelection {
    fn read(settings: &impl ReadableTable<&'static str, &'static str>) -> anyhow::Result<Self> {
        Ok(Self {
            // The separate key is authoritative, even for older JSON containing an ID.
            active_id: string_setting(settings, ACTIVE_ID)?,
            settings: app_settings(settings)?,
        })
    }

    // Legacy rows can have a table key that differs from the embedded ID.
    // With no ID, select the first valid row. An unmatched ID gets defaults.
    fn selects(&self, profile: &ClientProfile) -> bool {
        self.active_id.as_ref().is_none_or(|id| id == &profile.id)
    }

    fn active(
        &self,
        table: &impl ReadableTable<&'static str, &'static [u8]>,
    ) -> anyhow::Result<ClientConfigState> {
        let mut selected = None;
        for row in profile_rows(table)? {
            let profile = row?;
            if self.selects(&profile) {
                selected = Some(profile);
                break;
            }
        }
        Ok(ClientConfigState::from_parts(
            selected,
            self.settings.clone(),
        ))
    }
}

impl StorageEngine {
    pub fn load_or_create_device_id(&self) -> anyhow::Result<String> {
        let read = self.db.begin_read()?;
        if let Some(id) = string_setting(&read.open_table(TABLE_SETTINGS)?, DEVICE_ID)? {
            return Ok(id);
        }
        drop(read);

        let tx = self.db.begin_write()?;
        let id = {
            let mut table = tx.open_table(TABLE_SETTINGS)?;
            // Another opener may have won while this caller waited for the writer.
            if let Some(id) = string_setting(&table, DEVICE_ID)? {
                return Ok(id);
            }
            let id = format!("prism_dev_{:032x}", rand::random::<u128>());
            table.insert(DEVICE_ID, id.as_str())?;
            id
        };
        tx.commit()?;
        Ok(id)
    }

    pub fn load_profiles(&self) -> anyhow::Result<Vec<ClientProfile>> {
        let tx = self.db.begin_read()?;
        profile_rows(&tx.open_table(TABLE_PROFILES)?)?.collect()
    }

    pub fn load_profile(&self, id: &str) -> anyhow::Result<Option<ClientProfile>> {
        let tx = self.db.begin_read()?;
        profile_by_key(&tx.open_table(TABLE_PROFILES)?, id)
    }

    /// Load everything a desktop editor may subsequently replace. A partial
    /// snapshot could cause its next save to erase unreadable legacy rows.
    pub fn load_client_state(&self) -> anyhow::Result<(Vec<ClientProfile>, ClientAppSettings)> {
        let tx = self.db.begin_read()?;
        let selection = ClientSelection::read(&tx.open_table(TABLE_SETTINGS)?)?;
        let mut settings = selection.settings;
        settings.active_profile_id = selection.active_id.or(settings.active_profile_id);
        let table = tx.open_table(TABLE_PROFILES)?;
        let mut profiles = Vec::new();
        for entry in table.iter()? {
            let (key, row) = entry?;
            let profile: ClientProfile =
                serde_json::from_slice(row.value()).context("invalid saved profile")?;
            anyhow::ensure!(profile.id == key.value(), "inconsistent profile ID");
            profiles.push(profile);
        }
        Ok((profiles, settings))
    }

    /// Commit the complete desktop snapshot, including removal of the last
    /// profile. The legacy settings-only API leaves an absent selection alone.
    pub fn save_client_state(
        &self,
        profiles: &[ClientProfile],
        settings: &ClientAppSettings,
    ) -> anyhow::Result<()> {
        let ids: std::collections::HashSet<_> = profiles.iter().map(|p| &p.id).collect();
        anyhow::ensure!(ids.len() == profiles.len(), "duplicate profile ID");
        if let Some(id) = &settings.active_profile_id {
            anyhow::ensure!(ids.contains(id), "unknown active profile");
        }
        let tx = self.db.begin_write()?;
        replace_profiles(&mut tx.open_table(TABLE_PROFILES)?, profiles)?;
        {
            let mut table = tx.open_table(TABLE_SETTINGS)?;
            if settings.active_profile_id.is_none() {
                table.remove(ACTIVE_ID)?;
            }
            put_settings(&mut table, settings)?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn save_profiles(&self, profiles: &[ClientProfile]) -> anyhow::Result<()> {
        let tx = self.db.begin_write()?;
        {
            let mut table = tx.open_table(TABLE_PROFILES)?;
            let mut settings = tx.open_table(TABLE_SETTINGS)?;
            let mut current = app_settings(&settings)?;
            if !current.identities.is_empty() {
                let mut previous = std::mem::take(&mut current.identities);
                for profile in profiles {
                    if let Some(identity) = previous.remove(&profile.id)
                        && same_credential(&table, profile)?
                    {
                        current.identities.insert(profile.id.clone(), identity);
                    }
                }
                put_settings_only(&mut settings, &current)?;
            }
            replace_profiles(&mut table, profiles)?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn upsert_profile(&self, profile: &ClientProfile) -> anyhow::Result<()> {
        let tx = self.db.begin_write()?;
        {
            let mut table = tx.open_table(TABLE_PROFILES)?;
            update_profile_identity(&tx, &table, &profile.id, Some(profile))?;
            put_profile(&mut table, profile)?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn delete_profile(&self, id: &str) -> anyhow::Result<()> {
        let tx = self.db.begin_write()?;
        {
            let mut table = tx.open_table(TABLE_PROFILES)?;
            update_profile_identity(&tx, &table, id, None)?;
            table.remove(id)?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn load_active_profile_id(&self) -> anyhow::Result<Option<String>> {
        let tx = self.db.begin_read()?;
        string_setting(&tx.open_table(TABLE_SETTINGS)?, ACTIVE_ID)
    }

    pub fn save_active_profile_id(&self, id: &str) -> anyhow::Result<()> {
        let tx = self.db.begin_write()?;
        tx.open_table(TABLE_SETTINGS)?.insert(ACTIVE_ID, id)?;
        tx.commit()?;
        Ok(())
    }

    pub fn load_app_settings(&self) -> anyhow::Result<ClientAppSettings> {
        let tx = self.db.begin_read()?;
        app_settings(&tx.open_table(TABLE_SETTINGS)?)
    }

    pub fn save_app_settings(&self, settings: &ClientAppSettings) -> anyhow::Result<()> {
        let tx = self.db.begin_write()?;
        put_settings(&mut tx.open_table(TABLE_SETTINGS)?, settings)?;
        tx.commit()?;
        Ok(())
    }

    fn client_rows(&self) -> anyhow::Result<(ClientSelection, Vec<ClientProfile>)> {
        let tx = self.db.begin_read()?;
        let selection = ClientSelection::read(&tx.open_table(TABLE_SETTINGS)?)?;
        let profiles =
            profile_rows(&tx.open_table(TABLE_PROFILES)?)?.collect::<anyhow::Result<_>>()?;
        Ok((selection, profiles))
    }

    pub fn load_active_config(&self) -> anyhow::Result<ClientConfigState> {
        let tx = self.db.begin_read()?;
        let selection = ClientSelection::read(&tx.open_table(TABLE_SETTINGS)?)?;
        selection.active(&tx.open_table(TABLE_PROFILES)?)
    }

    fn update_client(
        &self,
        change: impl FnOnce(
            &mut ClientSelection,
            &mut Table<'_, &'static str, &'static [u8]>,
        ) -> anyhow::Result<ClientConfigState>,
    ) -> anyhow::Result<()> {
        let tx = self.db.begin_write()?;
        {
            let mut settings = tx.open_table(TABLE_SETTINGS)?;
            let mut profiles = tx.open_table(TABLE_PROFILES)?;
            let mut selection = ClientSelection::read(&settings)?;
            let config = change(&mut selection, &mut profiles)?;
            let id = selection.active_id.unwrap_or_else(|| "default".into());
            let profile = config.to_profile(id.clone());
            if selection.settings.identities.contains_key(&id)
                && !same_credential(&profiles, &profile)?
            {
                selection.settings.identities.remove(&id);
            }
            put_profile(&mut profiles, &profile)?;
            put_settings(&mut settings, &config.to_settings(id, selection.settings))?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn save_active_config(&self, config: &ClientConfigState) -> anyhow::Result<()> {
        self.update_client(|_, _| Ok(config.clone()))
    }

    pub fn apply_config_patch(
        &self,
        profile_id: Option<&str>,
        patch: &ClientConfigPatch,
    ) -> anyhow::Result<()> {
        self.update_client(|selection, profiles| {
            if let Some(id) = profile_id {
                selection.active_id = nonblank(id);
            }
            let mut config = selection.active(profiles)?;
            config.apply_patch(patch);
            Ok(config)
        })
    }

    pub(in crate::prism) fn persist_started_client(
        &self,
        request: &StartClientRequest,
    ) -> anyhow::Result<()> {
        self.update_client(|selection, profiles| {
            // Start inherits from the previous selection. A patch instead selects first.
            let id = request
                .profile_id
                .as_deref()
                .filter(|id| !id.trim().is_empty())
                .or(selection.active_id.as_deref())
                .map(str::to_owned)
                .unwrap_or_else(|| format!("profile-{}", crate::prism::telemetry::now_unix_ms()));
            let token = profile_by_key(profiles, &id)
                .ok()
                .flatten()
                .map(|p| p.auth_token);
            let config = request.persisted_config(selection.active(profiles)?, token);
            let key = id.trim();
            if id != key {
                // Old starts wrote the submitted key and then saved the normalized selection.
                put_profile(profiles, &config.to_profile(id.clone()))?;
            }
            selection.active_id = Some(key.into());
            Ok(config)
        })
    }

    pub fn get_client_config_snapshot(&self) -> ClientConfigResponse {
        self.config_and_totals().0
    }

    // HTTP exposes a traffic snapshot. UniFFI also needs the session count and timestamp.
    pub(crate) fn config_and_totals(&self) -> (ClientConfigResponse, ClientCumulativeStats) {
        let (selection, profiles) = self.client_rows().unwrap_or_default();
        let selected = profiles.iter().find(|p| selection.selects(p)).cloned();
        let cum = self.load_cumulative_stats().unwrap_or_default();
        let config = ClientConfigResponse {
            active_config: ClientConfigState::from_parts(selected, selection.settings),
            active_profile_id: selection.active_id,
            profiles,
            cumulative_stats: OptimizerStatsSnapshot {
                raw_bytes: cum.raw_bytes,
                wire_bytes: cum.wire_bytes,
                saved_bytes: cum.saved_bytes,
                saved_ratio: cum.saved_ratio,
                ..Default::default()
            },
            device_id: self
                .load_or_create_device_id()
                .unwrap_or_else(|_| "prism_dev_unknown".into()),
        };
        (config, cum)
    }

    pub fn load_credential(&self, profile_id: &str) -> anyhow::Result<Option<TunnelCredential>> {
        Ok(self
            .load_profile(profile_id)
            .ok()
            .flatten()
            .filter(|p| !p.auth_token.is_empty())
            .map(|p| TunnelCredential {
                profile_id: p.id,
                server_addr: p.server_addr,
                token: p.auth_token,
                ..Default::default()
            }))
    }

    // Legacy credentials are a projection of the profile. A missing ID remains a no-op.
    fn update_credential(&self, id: &str, token: &str) -> anyhow::Result<()> {
        let tx = self.db.begin_write()?;
        {
            let mut table = tx.open_table(TABLE_PROFILES)?;
            let profile = profile_by_key(&table, id).ok().flatten();
            let Some(mut profile) = profile else {
                return Ok(());
            };
            profile.auth_token = token.into();
            update_profile_identity(&tx, &table, id, Some(&profile))?;
            put_profile(&mut table, &profile)?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn upsert_credential(&self, cred: &TunnelCredential) -> anyhow::Result<()> {
        self.update_credential(&cred.profile_id, &cred.token)
    }

    pub fn delete_credential(&self, profile_id: &str) -> anyhow::Result<()> {
        self.update_credential(profile_id, "")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn request(id: Option<&str>, token: &str) -> StartClientRequest {
        serde_json::from_value(json!({
            "server_addr": "localhost:7010",
            "profile_id": id,
            "auth_token": token,
            "profile_name": "  "
        }))
        .unwrap()
    }

    #[test]
    fn start_preserves_token_precedence_and_app_settings_across_reopen() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("start.redb");
        {
            let store = StorageEngine::open(&path).unwrap();
            let existing = ClientConfigState {
                profile_name: "Selected".into(),
                auth_token: "selected-value".into(),
                update_channel: "dev".into(),
                ..Default::default()
            };
            store.save_active_config(&existing).unwrap();
            let mut target = existing.to_profile("other".into());
            target.auth_token = "target-value".into();
            store.upsert_profile(&target).unwrap();

            let req = request(Some("other"), "***");
            store.persist_started_client(&req).unwrap();
            assert_eq!(req.auth_token, "***");
            assert_eq!(
                store.load_active_config().unwrap().auth_token,
                "selected-value"
            );
            assert_eq!(
                store.load_profile("default").unwrap().unwrap().auth_token,
                "selected-value"
            );

            store.delete_credential("default").unwrap();
            store.save_active_profile_id("default").unwrap();
            store.upsert_profile(&target).unwrap();
            store
                .persist_started_client(&request(Some("other"), ""))
                .unwrap();
            assert_eq!(
                store.load_active_config().unwrap().auth_token,
                "target-value"
            );

            store
                .persist_started_client(&request(None, "new-value"))
                .unwrap();
        }
        let store = StorageEngine::open(&path).unwrap();
        let snapshot = store.get_client_config_snapshot();
        assert_eq!(snapshot.active_profile_id.as_deref(), Some("other"));
        assert_eq!(snapshot.active_config.profile_name, "Selected");
        assert_eq!(snapshot.active_config.server_addr, "localhost:7010");
        assert_eq!(snapshot.active_config.auth_token, "new-value");
        assert_eq!(snapshot.active_config.update_channel, "dev");
    }

    #[test]
    fn start_retains_generated_ids_and_legacy_untrimmed_rows() {
        let temp = tempfile::tempdir().unwrap();
        let store = StorageEngine::open(&temp.path().join("ids.redb")).unwrap();
        store
            .persist_started_client(&request(Some(" "), ""))
            .unwrap();
        let generated = store.load_active_profile_id().unwrap().unwrap();
        assert!(
            generated
                .strip_prefix("profile-")
                .unwrap()
                .parse::<u64>()
                .is_ok()
        );
        let mut next = request(Some(" user "), "token");
        next.profile_name = Some(" Keep whitespace ".into());
        store.persist_started_client(&next).unwrap();
        assert_eq!(
            store.load_active_profile_id().unwrap().as_deref(),
            Some("user")
        );
        for id in [" user ", "user"] {
            let saved = store.load_profile(id).unwrap().unwrap();
            assert_eq!(saved.name, " Keep whitespace ");
            assert_eq!(saved.auth_token, "token");
        }
    }
}
