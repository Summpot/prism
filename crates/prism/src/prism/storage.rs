mod client;
mod traffic;

use std::{
    collections::HashMap,
    path::Path,
    sync::Arc,
};

use anyhow::Context;
use redb::{Database, ReadableDatabase, ReadableTable, TableDefinition};
use serde::{Deserialize, Serialize};

use crate::prism::client_config::ClientProfile;
pub use crate::prism::client_config::{ClientAppSettings, ClientConfigPatch, ClientConfigState, ClientIdentity};
use crate::prism::identity::{PersistedAuthState, TokenRecord, UserRecord};
use crate::prism::middleware_names::runtime_key;
use crate::prism::telemetry::optimizer::OptimizerStatsSnapshot;

// ============================================================================
// Data Models
// ============================================================================

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct TunnelCredential {
    pub profile_id: String,
    pub server_addr: String,
    pub token_id: String,
    pub token_type: String,
    pub user_id: String,
    pub username: String,
    pub issued_at: u64,
    pub expires_at: Option<u64>,
    pub token: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct ClientCumulativeStats {
    pub raw_bytes: u64,
    pub wire_bytes: u64,
    pub saved_bytes: u64,
    pub saved_ratio: f64,
    pub sessions_count: u64,
    pub last_session_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClientConfigResponse {
    pub active_profile_id: Option<String>,
    pub active_config: ClientConfigState,
    pub profiles: Vec<ClientProfile>,
    pub cumulative_stats: OptimizerStatsSnapshot,
    #[serde(default)]
    pub device_id: String,
}

// ============================================================================
// redb Table Definitions
// ============================================================================

pub const TABLE_PROFILES: TableDefinition<&str, &[u8]> = TableDefinition::new("profiles");
pub const TABLE_SETTINGS: TableDefinition<&str, &str> = TableDefinition::new("settings");
pub const TABLE_CUMULATIVE_STATS: TableDefinition<&str, &[u8]> = TableDefinition::new("cumulative_stats");
pub const TABLE_MIDDLEWARE_CONFIGS: TableDefinition<&str, &[u8]> = TableDefinition::new("middleware_configs");
pub const TABLE_AUTH_USERS: TableDefinition<&str, &[u8]> = TableDefinition::new("auth_users");
pub const TABLE_AUTH_TOKENS: TableDefinition<&str, &[u8]> = TableDefinition::new("auth_tokens");
pub const TABLE_AUTH_META: TableDefinition<&str, &str> = TableDefinition::new("auth_meta");

// ============================================================================
// Storage Engine
// ============================================================================

#[derive(Clone)]
pub struct StorageEngine {
    db: Arc<Database>,
}

impl std::fmt::Debug for StorageEngine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StorageEngine").finish_non_exhaustive()
    }
}

impl StorageEngine {
    /// Opens or creates the redb database at the specified file path.
    pub fn open(path: &Path) -> anyhow::Result<Self> {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700));
            }
        }

        let db = if path.exists() {
            Database::open(path)
                .with_context(|| format!("failed to open redb at {}", path.display()))?
        } else {
            Database::create(path)
                .with_context(|| format!("failed to create redb at {}", path.display()))?
        };

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
        }

        // Initialize all tables on startup
        let write_txn = db.begin_write()?;
        {
            let _ = write_txn.open_table(TABLE_PROFILES)?;
            let _ = write_txn.open_table(TABLE_SETTINGS)?;
            let _ = write_txn.open_table(TABLE_CUMULATIVE_STATS)?;
            let _ = write_txn.open_table(TABLE_MIDDLEWARE_CONFIGS)?;
            let _ = write_txn.open_table(TABLE_AUTH_USERS)?;
            let _ = write_txn.open_table(TABLE_AUTH_TOKENS)?;
            let _ = write_txn.open_table(TABLE_AUTH_META)?;
        }
        write_txn.commit()?;

        Ok(Self { db: Arc::new(db) })
    }

    pub fn db(&self) -> Arc<Database> {
        self.db.clone()
    }

    // ========================================================================
    // Middleware Configs
    // ========================================================================

    pub fn save_middleware_config(
        &self,
        name: &str,
        config: &HashMap<String, serde_json::Value>,
    ) -> anyhow::Result<()> {
        let key = runtime_key(name);
        let bytes = serde_json::to_vec(config)?;
        let write_txn = self.db.begin_write()?;
        {
            let mut table = write_txn.open_table(TABLE_MIDDLEWARE_CONFIGS)?;
            table.insert(key.as_str(), bytes.as_slice())?;
        }
        write_txn.commit()?;
        Ok(())
    }

    pub fn load_middleware_config(
        &self,
        name: &str,
    ) -> anyhow::Result<Option<HashMap<String, serde_json::Value>>> {
        let key = runtime_key(name);
        let read_txn = self.db.begin_read()?;
        let table = read_txn.open_table(TABLE_MIDDLEWARE_CONFIGS)?;
        if let Some(guard) = table.get(key.as_str())? {
            let map = serde_json::from_slice::<HashMap<String, serde_json::Value>>(guard.value())?;
            return Ok(Some(map));
        }
        Ok(None)
    }

    pub fn load_all_middleware_configs(
        &self,
    ) -> anyhow::Result<HashMap<String, HashMap<String, serde_json::Value>>> {
        let read_txn = self.db.begin_read()?;
        let table = read_txn.open_table(TABLE_MIDDLEWARE_CONFIGS)?;
        let mut out = HashMap::new();
        for item in table.iter()? {
            let (k_guard, v_guard) = item?;
            if let Ok(map) = serde_json::from_slice::<HashMap<String, serde_json::Value>>(v_guard.value()) {
                out.insert(k_guard.value().to_string(), map);
            }
        }
        Ok(out)
    }

    pub fn delete_middleware_config(&self, name: &str) -> anyhow::Result<()> {
        let key = runtime_key(name);
        let write_txn = self.db.begin_write()?;
        {
            let mut table = write_txn.open_table(TABLE_MIDDLEWARE_CONFIGS)?;
            table.remove(key.as_str())?;
        }
        write_txn.commit()?;
        Ok(())
    }

    // ========================================================================
    // Server Auth Persistence
    // ========================================================================

    pub fn load_auth_state(&self) -> anyhow::Result<Option<PersistedAuthState>> {
        let read_txn = self.db.begin_read()?;
        let meta_tbl = read_txn.open_table(TABLE_AUTH_META)?;
        let initialized = meta_tbl
            .get("initialized")?
            .map(|v| v.value() == "1")
            .unwrap_or(false);

        if !initialized {
            return Ok(None);
        }

        let mut state = PersistedAuthState::default();
        let users_tbl = read_txn.open_table(TABLE_AUTH_USERS)?;
        for item in users_tbl.iter()? {
            let (k, v) = item?;
            if let Ok(user) = serde_json::from_slice::<UserRecord>(v.value()) {
                state.users.insert(k.value().to_string(), user);
            }
        }

        let tokens_tbl = read_txn.open_table(TABLE_AUTH_TOKENS)?;
        for item in tokens_tbl.iter()? {
            let (k, v) = item?;
            if let Ok(token) = serde_json::from_slice::<TokenRecord>(v.value()) {
                state.tokens.insert(k.value().to_string(), token);
            }
        }

        Ok(Some(state))
    }

    pub fn save_auth_state(&self, state: &PersistedAuthState) -> anyhow::Result<()> {
        let write_txn = self.db.begin_write()?;
        {
            let mut users_tbl = write_txn.open_table(TABLE_AUTH_USERS)?;
            let user_keys: Vec<String> = users_tbl
                .iter()?
                .filter_map(|r| r.ok().map(|(k, _)| k.value().to_string()))
                .collect();
            for k in user_keys {
                users_tbl.remove(k.as_str())?;
            }
            for (id, user) in &state.users {
                let json = serde_json::to_vec(user)?;
                users_tbl.insert(id.as_str(), json.as_slice())?;
            }
        }
        {
            let mut tokens_tbl = write_txn.open_table(TABLE_AUTH_TOKENS)?;
            let token_keys: Vec<String> = tokens_tbl
                .iter()?
                .filter_map(|r| r.ok().map(|(k, _)| k.value().to_string()))
                .collect();
            for k in token_keys {
                tokens_tbl.remove(k.as_str())?;
            }
            for (hash, token) in &state.tokens {
                let json = serde_json::to_vec(token)?;
                tokens_tbl.insert(hash.as_str(), json.as_slice())?;
            }
        }
        {
            let mut meta_tbl = write_txn.open_table(TABLE_AUTH_META)?;
            meta_tbl.insert("initialized", "1")?;
        }
        write_txn.commit()?;
        Ok(())
    }
}

// ============================================================================
// Unit Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_storage_open_and_profiles_roundtrip() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("prism.redb");
        let storage = StorageEngine::open(&path).expect("open redb");

        let initial = storage.load_profiles().unwrap();
        assert!(initial.is_empty());

        let profiles = vec![
            ClientProfile {
                id: "p1".into(),
                name: "Server One".into(),
                server_addr: "1.1.1.1:7000".into(),
                transport: "quic".into(),
                auth_token: "tok1".into(),
                listen_addr: "127.0.0.1:25565".into(),
                fake_lan_broadcast: true,
            },
            ClientProfile {
                id: "p2".into(),
                name: "Server Two".into(),
                server_addr: "2.2.2.2:7000".into(),
                transport: "kcp".into(),
                auth_token: "tok2".into(),
                listen_addr: "127.0.0.1:25566".into(),
                fake_lan_broadcast: false,
            },
        ];

        storage.save_profiles(&profiles).unwrap();
        let loaded = storage.load_profiles().unwrap();
        assert_eq!(loaded.len(), 2);

        let p1 = storage.load_profile("p1").unwrap().unwrap();
        assert_eq!(p1.name, "Server One");
        assert_eq!(p1.auth_token, "tok1");
    }

    #[test]
    fn test_device_id_stable() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("prism.redb");
        let storage = StorageEngine::open(&path).expect("open redb");

        let dev1 = storage.load_or_create_device_id().unwrap();
        let dev2 = storage.load_or_create_device_id().unwrap();
        assert_eq!(dev1, dev2);
        assert!(dev1.starts_with("prism_dev_"));
    }
}
