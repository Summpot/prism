//! The current profile ID is the only selection. Drafts are separate from
//! committed profiles, so canceling an edit never changes a running tunnel.
use std::{fs, path::Path, sync::Arc};

use prism_native::prism::{
    config::{OptimizerClientConfig, TunnelClientConfig},
    middleware_settings,
    storage::{
        ClientAppSettings, ClientCumulativeStats, ClientIdentity, ClientProfile, StorageEngine,
    },
    tunnel::optimizer,
};

use crate::links::{self, Invalid};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateChannel {
    Release,
    Dev,
}

impl UpdateChannel {
    pub const ALL: [Self; 2] = [Self::Release, Self::Dev];

    pub fn id(self) -> &'static str {
        match self {
            Self::Release => "release",
            Self::Dev => "dev",
        }
    }

    /// Historical settings matched channel IDs case-insensitively, without trimming.
    pub fn from_stored(value: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|channel| value.eq_ignore_ascii_case(channel.id()))
            .unwrap_or(Self::Release)
    }
}

#[derive(Clone, Default)]
pub struct Profiles {
    pub items: Vec<ClientProfile>,
    pub settings: ClientAppSettings,
}

pub struct LocalData {
    pub storage: Option<Arc<StorageEngine>>,
    pub profiles: Profiles,
    pub totals: ClientCumulativeStats,
}

impl LocalData {
    pub fn open(root: &Path, legacy: Option<&Path>) -> Self {
        let dict = root.join("optimizer-dicts");
        optimizer::set_dictionary_dir(dict.clone());
        let load = || -> anyhow::Result<Self> {
            fs::create_dir_all(&dict)?;
            let (db, profiles) = Profiles::open_store(&root.join("prism.redb"), legacy)?;
            let totals = db.load_cumulative_stats()?;
            middleware_settings::restore(&db)?;
            Ok(Self {
                storage: Some(Arc::new(db)),
                profiles,
                totals,
            })
        };
        load().unwrap_or_else(|error| {
            tracing::warn!(%error,"Could not load desktop storage");
            let mut profiles = Profiles::default();
            profiles.settings.device_id = format!("prism_dev_{:032x}", rand::random::<u128>());
            Self {
                storage: None,
                profiles,
                totals: ClientCumulativeStats::default(),
            }
        })
    }
}

impl Profiles {
    /// Older clients without a writable database used a plain profiles.json.
    /// Only consider it on database creation. An empty existing collection can
    /// mean the user deliberately deleted their last profile.
    fn open_store(path: &Path, legacy: Option<&Path>) -> anyhow::Result<(StorageEngine, Self)> {
        let is_new = !path.try_exists()?;
        let db = StorageEngine::open(path)?;
        let mut profiles = Self::load(&db)?;
        if is_new && let Some(file) = legacy.filter(|p| p.is_file()) {
            match fs::read(file)
                .ok()
                .and_then(|v| serde_json::from_slice::<Vec<ClientProfile>>(&v).ok())
            {
                Some(items) if !items.is_empty() => {
                    for mut profile in items {
                        if profile.id.is_empty() || profiles.find(&profile.id).is_some() {
                            profile.id = links::new_profile().id;
                        }
                        Self::canonicalize(&mut profile);
                        profiles.items.push(profile);
                    }
                    profiles.settings.active_profile_id =
                        profiles.items.first().map(|p| p.id.clone());
                    profiles.sort_and_select();
                    db.save_client_state(&profiles.items, &profiles.settings)?;
                }
                None => tracing::warn!(
                    "could not read legacy profiles.json, retained for manual import"
                ),
                _ => (),
            }
        }
        Ok((db, profiles))
    }

    fn canonicalize(p: &mut ClientProfile) {
        p.transport = links::transport(&p.transport).into();
        if p.auth_token.starts_with("***") {
            p.auth_token.clear();
        }
        if p.name == p.server_addr && p.name.contains("://") {
            p.name.clear();
        }
        if p.listen_addr.trim().is_empty() {
            p.listen_addr = links::LISTEN.into();
        }
        if let Ok(canonical) = links::validate(p.clone()) {
            *p = canonical;
        }
        if p.name.trim().is_empty() {
            p.name = p.server_addr.clone();
        }
    }

    fn load(db: &StorageEngine) -> anyhow::Result<Self> {
        let (mut items, mut settings) = db.load_client_state()?;
        settings.device_id = db.load_or_create_device_id()?;
        for p in &mut items {
            Self::canonicalize(p);
        }
        settings.identities.retain(|id, _| {
            items
                .iter()
                .any(|p| p.id == *id && !p.auth_token.is_empty())
        });
        settings.update_channel = UpdateChannel::from_stored(&settings.update_channel)
            .id()
            .into();
        let mut profiles = Self { items, settings };
        profiles.sort_and_select();
        Ok(profiles)
    }

    fn sort_and_select(&mut self) {
        self.items
            .sort_by_cached_key(|p| (p.name.to_lowercase(), p.id.clone()));
        if self.active().is_none() {
            self.settings.active_profile_id = self.items.first().map(|p| p.id.clone());
        }
    }

    pub fn find(&self, id: &str) -> Option<&ClientProfile> {
        self.items.iter().find(|p| p.id == id)
    }

    pub fn active(&self) -> Option<&ClientProfile> {
        self.find(self.settings.active_profile_id.as_deref()?)
    }

    pub fn selected(&self, id: &str) -> bool {
        self.settings.active_profile_id.as_deref() == Some(id)
    }

    pub fn select(&mut self, id: &str) -> bool {
        if self.find(id).is_none() || self.selected(id) {
            return false;
        }
        self.settings.active_profile_id = Some(id.into());
        true
    }

    pub fn upsert(&mut self, profile: ClientProfile, activate: bool) -> Result<(), Invalid> {
        let mut profile = links::validate(profile)?;
        if activate {
            self.settings.active_profile_id = Some(profile.id.clone());
        }
        if let Some(old) = self.items.iter_mut().find(|p| p.id == profile.id) {
            // A saved secret must never follow an address edit to a different server.
            if !old.server_addr.eq_ignore_ascii_case(&profile.server_addr)
                && old.auth_token == profile.auth_token
            {
                profile.auth_token.clear();
            }
            if old.auth_token != profile.auth_token
                || !old.server_addr.eq_ignore_ascii_case(&profile.server_addr)
            {
                self.settings.identities.remove(&old.id);
            }
            *old = profile;
        } else {
            self.items.push(profile);
        }
        self.sort_and_select();
        Ok(())
    }

    /// Reusing a shared link should not create a row per click. Never overwrite an
    /// existing token on import, even when the name and endpoint match.
    pub fn import(&mut self, profiles: Vec<ClientProfile>) -> Option<String> {
        let mut first = None;
        for p in profiles {
            let existing = self.items.iter().find(|old| {
                old.server_addr.eq_ignore_ascii_case(&p.server_addr)
                    && old.transport == p.transport
                    && old.name == p.name
                    && old.listen_addr == p.listen_addr
                    && old.fake_lan_broadcast == p.fake_lan_broadcast
                    && (p.auth_token.is_empty() || p.auth_token == old.auth_token)
            });
            let id = if let Some(row) = existing {
                row.id.clone()
            } else {
                let id = p.id.clone();
                self.items.push(p);
                id
            };
            first.get_or_insert(id);
        }
        if self.active().is_none() {
            self.settings.active_profile_id = first.clone();
        }
        self.sort_and_select();
        first
    }

    pub fn remove(&mut self, id: &str) {
        self.items.retain(|p| p.id != id);
        self.settings.identities.remove(id);
        self.sort_and_select();
    }

    pub fn credential(&mut self, token: String, identity: Option<ClientIdentity>) {
        if let Some(p) = self
            .items
            .iter_mut()
            .find(|p| Some(&p.id) == self.settings.active_profile_id.as_ref())
        {
            p.auth_token = token;
            if let Some(identity) = identity {
                self.settings.identities.insert(p.id.clone(), identity);
            } else {
                self.settings.identities.remove(&p.id);
            }
        }
    }

    pub fn config(&self) -> Result<TunnelClientConfig, Invalid> {
        let p = links::validate(self.active().cloned().ok_or(Invalid::Address)?)?;
        Ok(TunnelClientConfig {
            server_addr: p.server_addr,
            transport: p.transport,
            auth_token: p.auth_token,
            listen_addr: p.listen_addr,
            middleware: None,
            fake_lan_broadcast: p.fake_lan_broadcast,
            motd_prefix: "[Prism] ".into(),
            optimizer: Some(self.optimizer()),
            websocket: None,
            doh_servers: vec![],
        })
    }

    pub fn optimizer(&self) -> OptimizerClientConfig {
        let s = &self.settings;
        OptimizerClientConfig {
            enabled: s.optimizer_enabled,
            zstd_level: Some(s.optimizer_zstd_level),
            adaptive_flush: Some(s.optimizer_adaptive_flush),
            flush_interval_ms: Some(s.optimizer_flush_interval_ms),
            buffer_threshold: Some(s.optimizer_buffer_threshold),
            ..Default::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::links::parse_profile;

    #[test]
    fn stored_update_channels_match_legacy_selection_and_send_canonical_ids() {
        assert_eq!(
            UpdateChannel::ALL.map(UpdateChannel::id),
            ["release", "dev"]
        );
        let dir = tempfile::tempdir().unwrap();
        let db = StorageEngine::open(&dir.path().join("test.redb")).unwrap();
        let mut p = Profiles::load(&db).unwrap();
        assert_eq!(p.settings.update_channel, "release");
        for (stored, expected) in [
            ("dev", "dev"),
            ("DEV", "dev"),
            ("Release", "release"),
            ("preview", "release"),
            (" dev ", "release"),
            ("", "release"),
        ] {
            p.settings.update_channel = stored.into();
            db.save_client_state(&p.items, &p.settings).unwrap();
            let loaded = Profiles::load(&db).unwrap();
            assert_eq!(loaded.settings.update_channel, expected, "{stored:?}");
        }
    }

    #[test]
    fn imports_are_idempotent_and_do_not_replace_saved_credentials() {
        let mut p = Profiles::default();
        let first = p.import(links::import("tcp://b?token=x\nquic://a").unwrap());
        assert_eq!(p.settings.active_profile_id, first);
        assert_eq!(p.import(links::import("tcp://b").unwrap()), first);
        assert_eq!(p.items.len(), 2);
        assert_eq!(p.config().unwrap().auth_token, "x");
        p.import(links::import("tcp://b?token=y").unwrap());
        assert_eq!(p.items.len(), 3);
        assert_eq!(p.config().unwrap().auth_token, "x");
    }

    #[test]
    fn edits_do_not_leak_credentials_and_last_deletion_persists() {
        let dir = tempfile::tempdir().unwrap();
        let db = StorageEngine::open(&dir.path().join("test.redb")).unwrap();
        let mut p = Profiles::load(&db).unwrap();
        let id = p.settings.device_id.clone();
        p.upsert(parse_profile("test.local").unwrap(), true)
            .unwrap();
        p.credential(
            "secret".into(),
            Some(ClientIdentity {
                username: "me".into(),
                ..Default::default()
            }),
        );
        db.save_client_state(&p.items, &p.settings).unwrap();
        let mut p = Profiles::load(&db).unwrap();
        assert_eq!(p.settings.device_id, id);
        assert_eq!(p.settings.identities.len(), 1);
        let mut draft = p.active().unwrap().clone();
        draft.server_addr = "other.local".into();
        p.upsert(draft, true).unwrap();
        assert!(p.config().unwrap().auth_token.is_empty());
        assert!(p.settings.identities.is_empty());
        let id = p.active().unwrap().id.clone();
        p.remove(&id);
        db.save_client_state(&p.items, &p.settings).unwrap();
        assert!(Profiles::load(&db).unwrap().items.is_empty());
        assert_eq!(db.load_active_profile_id().unwrap(), None);
    }

    #[test]
    fn legacy_fallback_imports_once_and_preserves_device_id_after_deletion() {
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join("profiles.json");
        let path = dir.path().join("prism.redb");
        let profile = r#"[{"id":"saved","name":"Studio","server_addr":"wss://test.local:443","auth_token":"saved-token","fake_lan_broadcast":false}]"#;
        std::fs::write(&old, profile).unwrap();
        let (db, mut data) = Profiles::open_store(&path, Some(&old)).unwrap();
        let id = data.settings.device_id.clone();
        let cfg = data.config().unwrap();
        assert_eq!(cfg.server_addr, "test.local:443");
        assert_eq!(cfg.auth_token, "saved-token");
        assert_eq!(cfg.transport, "wss");
        assert!(!cfg.fake_lan_broadcast);
        assert!(data.selected("saved"));
        data.remove("saved");
        db.save_client_state(&data.items, &data.settings).unwrap();
        drop(db);
        let (_, again) = Profiles::open_store(&path, Some(&old)).unwrap();
        assert!(again.items.is_empty());
        assert_eq!(again.settings.device_id, id);
        assert_eq!(std::fs::read_to_string(old).unwrap(), profile);
    }
}
