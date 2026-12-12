//! Profile selection and app settings share a redb snapshot and commit together.

use redb::{ReadableDatabase, ReadableTable, Table};

use super::{
    ClientAppSettings, ClientConfigPatch, ClientConfigResponse, ClientConfigState, ClientProfile,
    OptimizerStatsSnapshot, StorageEngine, TABLE_PROFILES, TABLE_SETTINGS, TunnelCredential,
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
        .and_then(|row| serde_json::from_str(row.value()).ok())
        .unwrap_or_default())
}

fn put_settings(
    table: &mut Table<'_, &'static str, &'static str>,
    settings: &ClientAppSettings,
) -> anyhow::Result<()> {
    let json = serde_json::to_string(settings)?;
    table.insert(APP_SETTINGS, json.as_str())?;
    if let Some(id) = &settings.active_profile_id {
        table.insert(ACTIVE_ID, id.as_str())?;
    }
    Ok(())
}

fn profiles(
    table: &impl ReadableTable<&'static str, &'static [u8]>,
) -> anyhow::Result<Vec<ClientProfile>> {
    let mut result = Vec::new();
    for item in table.iter()? {
        let (_, row) = item?;
        // Historical lists skip malformed rows. Fetching one by ID still returns its error.
        if let Ok(profile) = serde_json::from_slice(row.value()) {
            result.push(profile);
        }
    }
    Ok(result)
}

fn put_profile(
    table: &mut Table<'_, &'static str, &'static [u8]>,
    profile: &ClientProfile,
) -> anyhow::Result<()> {
    let bytes = serde_json::to_vec(profile)?;
    table.insert(profile.id.as_str(), bytes.as_slice())?;
    Ok(())
}

#[derive(Default)]
struct ClientRows {
    active_id: Option<String>,
    settings: ClientAppSettings,
    profiles: Vec<ClientProfile>,
}

impl ClientRows {
    fn read(
        settings: &impl ReadableTable<&'static str, &'static str>,
        profiles_table: &impl ReadableTable<&'static str, &'static [u8]>,
    ) -> anyhow::Result<Self> {
        Ok(Self {
            // The separate key is authoritative, even for older JSON containing an ID.
            active_id: string_setting(settings, ACTIVE_ID)?,
            settings: app_settings(settings)?,
            profiles: profiles(profiles_table)?,
        })
    }

    fn active(&self) -> ClientConfigState {
        let selected = match &self.active_id {
            Some(id) => self.profiles.iter().find(|p| &p.id == id),
            None => self.profiles.first(),
        };
        ClientConfigState::from_parts(selected.cloned(), self.settings.clone())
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
        profiles(&tx.open_table(TABLE_PROFILES)?)
    }

    pub fn load_profile(&self, id: &str) -> anyhow::Result<Option<ClientProfile>> {
        let tx = self.db.begin_read()?;
        let table = tx.open_table(TABLE_PROFILES)?;
        Ok(table
            .get(id)?
            .map(|row| serde_json::from_slice(row.value()))
            .transpose()?)
    }

    pub fn save_profiles(&self, profiles: &[ClientProfile]) -> anyhow::Result<()> {
        let tx = self.db.begin_write()?;
        {
            let mut table = tx.open_table(TABLE_PROFILES)?;
            table.retain(|_, _| false)?;
            for profile in profiles {
                put_profile(&mut table, profile)?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn upsert_profile(&self, profile: &ClientProfile) -> anyhow::Result<()> {
        let tx = self.db.begin_write()?;
        put_profile(&mut tx.open_table(TABLE_PROFILES)?, profile)?;
        tx.commit()?;
        Ok(())
    }

    pub fn delete_profile(&self, id: &str) -> anyhow::Result<()> {
        let tx = self.db.begin_write()?;
        tx.open_table(TABLE_PROFILES)?.remove(id)?;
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

    fn client_rows(&self) -> anyhow::Result<ClientRows> {
        let tx = self.db.begin_read()?;
        ClientRows::read(
            &tx.open_table(TABLE_SETTINGS)?,
            &tx.open_table(TABLE_PROFILES)?,
        )
    }

    pub fn load_active_config(&self) -> anyhow::Result<ClientConfigState> {
        Ok(self.client_rows()?.active())
    }

    fn update_client(
        &self,
        change: impl FnOnce(&mut ClientRows) -> ClientConfigState,
    ) -> anyhow::Result<()> {
        let tx = self.db.begin_write()?;
        {
            let mut settings = tx.open_table(TABLE_SETTINGS)?;
            let mut profiles = tx.open_table(TABLE_PROFILES)?;
            let mut rows = ClientRows::read(&settings, &profiles)?;
            let config = change(&mut rows);
            let id = rows.active_id.unwrap_or_else(|| "default".into());
            put_profile(&mut profiles, &config.to_profile(id.clone()))?;
            put_settings(
                &mut settings,
                &config.to_settings(id, rows.settings.device_id),
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn save_active_config(&self, config: &ClientConfigState) -> anyhow::Result<()> {
        self.update_client(|_| config.clone())
    }

    pub fn apply_config_patch(
        &self,
        profile_id: Option<&str>,
        patch: &ClientConfigPatch,
    ) -> anyhow::Result<()> {
        self.update_client(|rows| {
            if let Some(id) = profile_id {
                rows.active_id = nonblank(id);
            }
            let mut config = rows.active();
            config.apply_patch(patch);
            config
        })
    }

    pub fn get_client_config_snapshot(&self) -> ClientConfigResponse {
        let rows = self.client_rows().unwrap_or_default();
        let cum = self.load_cumulative_stats().unwrap_or_default();
        ClientConfigResponse {
            active_config: rows.active(),
            active_profile_id: rows.active_id,
            profiles: rows.profiles,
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
        }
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
            let profile = table
                .get(id)?
                .and_then(|row| serde_json::from_slice::<ClientProfile>(row.value()).ok());
            let Some(mut profile) = profile else {
                return Ok(());
            };
            profile.auth_token = token.into();
            put_profile(&mut table, &profile)?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn upsert_credential(&self, credential: &TunnelCredential) -> anyhow::Result<()> {
        self.update_credential(&credential.profile_id, &credential.token)
    }

    pub fn delete_credential(&self, profile_id: &str) -> anyhow::Result<()> {
        self.update_credential(profile_id, "")
    }
}
