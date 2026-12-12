//! Authentication, provider exchange and user management.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::Deserialize;
use tokio::sync::RwLock;

pub use crate::prism::identity::*;
use crate::prism::telemetry::now_unix_ms;
use crate::prism::services::RegisteredService;

/// GitHub user profile returned by API.
#[derive(Debug, Clone, Deserialize)]
pub struct GitHubUser {
    pub id: i64,
    pub login: String,
    pub name: Option<String>,
    pub avatar_url: Option<String>,
}

/// GitHub organization item returned by `/user/orgs`.
#[derive(Debug, Clone, Deserialize)]
pub struct GitHubOrg {
    pub login: String,
}

fn prune_oauth_states(states: &mut HashMap<String, Instant>, now: Instant) {
    states.retain(|_, created| now.duration_since(*created) < Duration::from_secs(600));
}

/// Central authentication and user management plane.
pub struct AuthManager {
    config: AuthConfig,
    storage: Option<Arc<crate::prism::storage::StorageEngine>>,
    state: RwLock<PersistedAuthState>,
    http_client: reqwest::Client,
    oauth_states: RwLock<HashMap<String, Instant>>,
}

impl std::fmt::Debug for AuthManager {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AuthManager").finish_non_exhaustive()
    }
}

impl AuthManager {
    /// Creates a new AuthManager with persistence and optional GitHub integration.
    pub fn new(
        config: AuthConfig,
        storage: Option<Arc<crate::prism::storage::StorageEngine>>,
    ) -> Self {
        let mut state = PersistedAuthState::default();
        if let Some(ref s) = storage {
            if let Ok(Some(loaded)) = s.load_auth_state() {
                state = loaded;
            }
        }

        let http_client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(10))
            .build()
            .unwrap_or_default();

        Self {
            config,
            storage,
            state: RwLock::new(state),
            http_client,
            oauth_states: RwLock::new(HashMap::new()),
        }
    }

    /// Registers a newly initiated OAuth state with an expiration TTL (10 minutes).
    pub async fn register_oauth_state(&self, state: String) {
        let mut guard = self.oauth_states.write().await;
        let now = Instant::now();
        prune_oauth_states(&mut guard, now);
        guard.insert(state, now);
    }

    /// Verifies and consumes a pending OAuth state (one-time use for CSRF protection).
    pub async fn verify_and_consume_oauth_state(&self, state: &str) -> bool {
        let mut guard = self.oauth_states.write().await;
        prune_oauth_states(&mut guard, Instant::now());
        guard.remove(state).is_some()
    }

    /// Saves state to persistent storage.
    async fn save_state(&self) -> anyhow::Result<()> {
        let guard = self.state.read().await;
        if let Some(ref storage) = self.storage {
            storage.save_auth_state(&*guard)?;
        }
        Ok(())
    }

    /// Returns the active GitHub OAuth configuration if enabled.
    pub fn github_config(&self) -> Option<&GitHubOAuthConfig> {
        self.config.github.as_ref().filter(|g| g.enabled)
    }

    /// Returns the configured auth mode ("hybrid", "oauth", or "token").
    pub fn auth_mode(&self) -> &str {
        &self.config.mode
    }

    /// Verifies any presented token (Client PAT, Admin Token, or legacy PSK).
    pub async fn verify_token(&self, raw_token: &str) -> Option<AuthIdentity> {
        let raw_token = raw_token.trim();
        if raw_token.is_empty() {
            return None;
        }

        // 1. Check legacy token fallback if configured
        if let Some(ref legacy) = self.config.legacy_token {
            if !legacy.trim().is_empty() && constant_time_eq_str(raw_token, legacy.trim()) {
                return Some(AuthIdentity {
                    user_id: "legacy_admin".to_string(),
                    username: "Legacy Admin".to_string(),
                    role: UserRole::Admin,
                    service_rules: vec!["*".to_string()],
                    is_admin: true,
                });
            }
        }

        // 1b. Check panel token fallback if configured
        if let Some(ref panel) = self.config.panel_token {
            if !panel.trim().is_empty() && constant_time_eq_str(raw_token, panel.trim()) {
                return Some(AuthIdentity::panel_admin());
            }
        }

        // 2. Hash raw token and lookup in tokens map
        let hash = hash_token(raw_token);
        let now = now_unix_ms();

        let mut guard = self.state.write().await;
        let token_record = guard.tokens.get_mut(&hash)?;

        // Check token expiration
        if let Some(exp) = token_record.expires_at_unix_ms {
            if now > exp {
                return None;
            }
        }

        token_record.last_used_unix_ms = now;
        let user_id = token_record.user_id.clone();
        let token_type = token_record.token_type;
        let specific_rules = token_record.service_rules.clone();

        let user = guard.users.get(&user_id)?;
        if user.role == UserRole::Disabled {
            return None;
        }

        let is_admin = user.role == UserRole::Admin || token_type == TokenType::Admin;
        let service_rules = specific_rules.unwrap_or_else(|| user.service_rules.clone());

        Some(AuthIdentity {
            user_id: user.id.clone(),
            username: user.username.clone(),
            role: user.role,
            service_rules,
            is_admin,
        })
    }

    /// Filters a list of registered services according to the user's ACL.
    pub fn filter_services(
        &self,
        identity: &AuthIdentity,
        services: &[RegisteredService],
    ) -> Vec<RegisteredService> {
        if identity.is_admin {
            return services.to_vec();
        }
        services
            .iter()
            .filter(|s| identity.can_access_service(&s.name))
            .cloned()
            .collect()
    }

    /// Checks if identity can access target service.
    pub fn can_access_service(&self, identity: &AuthIdentity, service: &str) -> bool {
        identity.can_access_service(service)
    }

    /// Creates a new client token for a user.
    pub async fn create_client_token(
        &self,
        user_id: &str,
        name: &str,
        expires_in_days: Option<u64>,
    ) -> anyhow::Result<(String, TokenRecord)> {
        self.issue_session_token(user_id, TokenType::Client, name, None, expires_in_days)
            .await
    }

    /// Issues a session token, rotating any previous token for the same user+device.
    pub async fn issue_session_token(
        &self,
        user_id: &str,
        token_type: TokenType,
        name: &str,
        device_id: Option<&str>,
        expires_in_days: Option<u64>,
    ) -> anyhow::Result<(String, TokenRecord)> {
        let prefix = match token_type {
            TokenType::Admin => "prism_adm_",
            TokenType::Connector => "prism_cn_",
            TokenType::Client => "prism_cl_",
        };
        let (raw, hash) = generate_token(prefix);
        let now = now_unix_ms();
        let expires_at_unix_ms = expires_in_days.map(|days| now + days * 86_400_000);
        let device_id = device_id
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string());

        let record = TokenRecord {
            id: format!("tok_{}", &hash[..12]),
            token_hash: hash.clone(),
            user_id: user_id.to_string(),
            token_type,
            name: name.to_string(),
            device_id: device_id.clone(),
            service_rules: if token_type == TokenType::Admin {
                Some(vec!["*".to_string()])
            } else {
                None
            },
            created_at_unix_ms: now,
            expires_at_unix_ms,
            last_used_unix_ms: now,
        };

        {
            let mut guard = self.state.write().await;
            if let Some(ref dev) = device_id {
                guard.tokens.retain(|_, t| {
                    !(t.user_id == user_id && t.device_id.as_deref() == Some(dev.as_str()))
                });
            }
            guard.tokens.insert(hash, record.clone());
        }
        let _ = self.save_state().await;
        Ok((raw, record))
    }

    pub async fn is_auth_enabled(&self) -> bool {
        if self
            .config
            .github
            .as_ref()
            .map(|g| g.enabled)
            .unwrap_or(false)
        {
            return true;
        }
        if self
            .config
            .legacy_token
            .as_ref()
            .map(|t| !t.trim().is_empty())
            .unwrap_or(false)
        {
            return true;
        }
        if self
            .config
            .panel_token
            .as_ref()
            .map(|t| !t.trim().is_empty())
            .unwrap_or(false)
        {
            return true;
        }
        let st = self.state.read().await;
        !st.tokens.is_empty() || !st.users.is_empty()
    }

    /// Creates a new admin token for a user.
    #[allow(dead_code)]
    pub async fn create_admin_token(
        &self,
        user_id: &str,
        name: &str,
    ) -> anyhow::Result<(String, TokenRecord)> {
        let (raw, hash) = generate_token("prism_adm_");
        let now = now_unix_ms();

        let record = TokenRecord {
            id: format!("tok_{}", &hash[..12]),
            token_hash: hash.clone(),
            user_id: user_id.to_string(),
            token_type: TokenType::Admin,
            name: name.to_string(),
            device_id: None,
            service_rules: Some(vec!["*".to_string()]),
            created_at_unix_ms: now,
            expires_at_unix_ms: None,
            last_used_unix_ms: 0,
        };

        {
            let mut guard = self.state.write().await;
            guard.tokens.insert(hash, record.clone());
        }
        let _ = self.save_state().await;
        Ok((raw, record))
    }

    /// Revokes a token by its token ID (`tok_...`).
    pub async fn revoke_token(&self, token_id: &str) -> bool {
        let mut guard = self.state.write().await;
        let mut target_hash = None;
        for (hash, tok) in guard.tokens.iter() {
            if tok.id == token_id {
                target_hash = Some(hash.clone());
                break;
            }
        }
        if let Some(hash) = target_hash {
            guard.tokens.remove(&hash);
            drop(guard);
            let _ = self.save_state().await;
            true
        } else {
            false
        }
    }

    /// Lists tokens, optionally filtered by user ID.
    pub async fn list_tokens(&self, user_id: Option<&str>) -> Vec<TokenRecord> {
        let guard = self.state.read().await;
        guard
            .tokens
            .values()
            .filter(|t| match user_id {
                Some(uid) => t.user_id == uid,
                None => true,
            })
            .cloned()
            .collect()
    }

    /// Lists all users.
    pub async fn list_users(&self) -> Vec<UserRecord> {
        let guard = self.state.read().await;
        guard.users.values().cloned().collect()
    }

    /// Gets a user by user_id.
    pub async fn get_user(&self, user_id: &str) -> Option<UserRecord> {
        let guard = self.state.read().await;
        guard.users.get(user_id).cloned()
    }

    /// Upserts user record.
    pub async fn upsert_user(&self, user: UserRecord) -> anyhow::Result<()> {
        {
            let mut guard = self.state.write().await;
            guard.users.insert(user.id.clone(), user);
        }
        self.save_state().await
    }

    /// Change only access fields. A concurrent login may have refreshed the profile
    /// since the panel loaded it.
    pub(crate) async fn update_user_access(
        &self,
        user_id: &str,
        role: UserRole,
        service_rules: Vec<String>,
    ) -> anyhow::Result<Option<UserRecord>> {
        let updated = {
            let mut guard = self.state.write().await;
            let Some(user) = guard.users.get_mut(user_id) else {
                return Ok(None);
            };
            user.role = role;
            user.service_rules = service_rules;
            user.clone()
        };
        self.save_state().await?;
        Ok(Some(updated))
    }

    /// Exchanges OAuth Code for token and user profile.
    pub async fn exchange_code(
        &self,
        code: &str,
        device_id: Option<&str>,
    ) -> anyhow::Result<(UserRecord, String, TokenRecord)> {
        let Some(gh) = self.github_config() else {
            anyhow::bail!("GitHub OAuth is not configured or enabled");
        };

        #[derive(Deserialize)]
        struct CodeResponse {
            access_token: Option<String>,
            error: Option<String>,
        }

        let mut payload = serde_json::json!({
            "client_id": &gh.client_id,
            "client_secret": &gh.client_secret,
            "code": code
        });
        if let Some(ref r) = gh.redirect_uri {
            payload["redirect_uri"] = serde_json::Value::String(r.clone());
        }

        let res = self
            .http_client
            .post("https://github.com/login/oauth/access_token")
            .header("Accept", "application/json")
            .header("User-Agent", "prism-proxy")
            .json(&payload)
            .send()
            .await?;

        let parsed: CodeResponse = res.json().await?;
        if let Some(err) = parsed.error {
            anyhow::bail!("GitHub code exchange error: {err}");
        }
        let Some(token) = parsed.access_token else {
            anyhow::bail!("Missing access token from GitHub code exchange");
        };

        let (gh_user, orgs) = self.fetch_github_profile(&token).await?;
        self.on_oauth_success(gh_user, &orgs, "GitHub Deep Link Login", device_id)
            .await
    }

    async fn fetch_github_profile(
        &self,
        access_token: &str,
    ) -> anyhow::Result<(GitHubUser, Vec<String>)> {
        let user_res = self
            .http_client
            .get("https://api.github.com/user")
            .header("Authorization", format!("Bearer {access_token}"))
            .header("User-Agent", "prism-proxy")
            .send()
            .await?;

        if !user_res.status().is_success() {
            anyhow::bail!("Failed to fetch GitHub user info");
        }
        let gh_user: GitHubUser = user_res.json().await?;

        // Fetch orgs
        let orgs_res = self
            .http_client
            .get("https://api.github.com/user/orgs")
            .header("Authorization", format!("Bearer {access_token}"))
            .header("User-Agent", "prism-proxy")
            .send()
            .await;

        let orgs: Vec<String> = match orgs_res {
            Ok(r) if r.status().is_success() => r
                .json::<Vec<GitHubOrg>>()
                .await
                .map(|list| list.into_iter().map(|o| o.login).collect())
                .unwrap_or_default(),
            _ => Vec::new(),
        };

        Ok((gh_user, orgs))
    }

    /// Handles successful GitHub authentication, role check, and token generation.
    async fn on_oauth_success(
        &self,
        gh_user: GitHubUser,
        orgs: &[String],
        token_name: &str,
        device_id: Option<&str>,
    ) -> anyhow::Result<(UserRecord, String, TokenRecord)> {
        let gh_cfg = self
            .config
            .github
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("GitHub OAuth configuration missing"))?;

        let user_id = format!("gh_{}", gh_user.id);
        let username = gh_user.login.clone();

        // 1. Check if user is allowed
        let is_allowed = {
            if gh_cfg.allowed_users.is_empty() && gh_cfg.allowed_orgs.is_empty() {
                true
            } else {
                let user_matched = gh_cfg
                    .allowed_users
                    .iter()
                    .any(|u| u.eq_ignore_ascii_case(&username));
                let org_matched = orgs.iter().any(|org| {
                    gh_cfg
                        .allowed_orgs
                        .iter()
                        .any(|ao| ao.eq_ignore_ascii_case(org))
                });
                user_matched || org_matched
            }
        };

        if !is_allowed {
            anyhow::bail!("User '{username}' is not in allowed users or orgs");
        }

        // 2. Check if user is Admin
        let is_admin = {
            let admin_user = gh_cfg
                .admin_users
                .iter()
                .any(|u| u.eq_ignore_ascii_case(&username));
            let admin_org = orgs.iter().any(|org| {
                gh_cfg
                    .admin_orgs
                    .iter()
                    .any(|ao| ao.eq_ignore_ascii_case(org))
            });
            admin_user || admin_org
        };

        let now = now_unix_ms();
        let mut guard = self.state.write().await;
        let existing = guard.users.get(&user_id).cloned();

        let role = if is_admin {
            UserRole::Admin
        } else if let Some(ref e) = existing {
            e.role
        } else if gh_cfg.default_role.eq_ignore_ascii_case("admin") {
            UserRole::Admin
        } else {
            UserRole::Member
        };

        let user_record = UserRecord {
            id: user_id.clone(),
            username,
            display_name: gh_user.name,
            avatar_url: gh_user.avatar_url,
            role,
            service_rules: existing
                .as_ref()
                .map(|e| e.service_rules.clone())
                .unwrap_or_else(crate::prism::identity::default_rules),
            created_at_unix_ms: existing
                .as_ref()
                .map(|e| e.created_at_unix_ms)
                .unwrap_or(now),
            last_login_unix_ms: now,
        };

        guard.users.insert(user_id.clone(), user_record.clone());
        drop(guard);
        let _ = self.save_state().await;

        let token_type = if role == UserRole::Admin {
            TokenType::Admin
        } else {
            TokenType::Client
        };
        let (raw, token_record) = self
            .issue_session_token(
                &user_id,
                token_type,
                token_name,
                device_id,
                Some(DEFAULT_OAUTH_TOKEN_TTL_DAYS),
            )
            .await?;
        Ok((user_record, raw, token_record))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oauth_states_expire_at_ten_minutes() {
        let start = Instant::now();
        let mut pending = HashMap::from([
            ("old".into(), start),
            ("recent".into(), start + Duration::from_secs(1)),
        ]);
        prune_oauth_states(&mut pending, start + Duration::from_secs(600));
        assert!(!pending.contains_key("old"));
        assert!(pending.contains_key("recent"));
    }

    #[tokio::test]
    async fn test_token_generation_and_verification() {
        let auth = AuthManager::new(AuthConfig::default(), None);

        // Add a member user
        let user = UserRecord {
            id: "user_1".into(),
            username: "alice".into(),
            display_name: Some("Alice".into()),
            avatar_url: None,
            role: UserRole::Member,
            service_rules: vec!["minecraft-*".into(), "web".into()],
            created_at_unix_ms: now_unix_ms(),
            last_login_unix_ms: now_unix_ms(),
        };
        auth.upsert_user(user).await.unwrap();

        // Create client token
        let (raw_token, record) = auth
            .create_client_token("user_1", "Alice Laptop", None)
            .await
            .unwrap();
        assert!(raw_token.starts_with("prism_cl_"));
        assert_eq!(record.user_id, "user_1");

        // Verify token
        let ident = auth.verify_token(&raw_token).await.expect("valid token");
        assert_eq!(ident.username, "alice");
        assert_eq!(ident.role, UserRole::Member);
        assert!(!ident.is_admin);

        // Check ACL matching
        assert!(ident.can_access_service("minecraft-survival"));
        assert!(ident.can_access_service("minecraft-bedrock"));
        assert!(ident.can_access_service("web"));
        assert!(!ident.can_access_service("internal-db"));
        assert!(!ident.can_access_service("ssh"));

        // Revoke token
        assert!(auth.revoke_token(&record.id).await);
        assert!(auth.verify_token(&raw_token).await.is_none());
    }

    #[tokio::test]
    async fn test_legacy_token_fallback() {
        let mut cfg = AuthConfig::default();
        cfg.legacy_token = Some("my-legacy-secret".into());
        let auth = AuthManager::new(cfg, None);

        let ident = auth
            .verify_token("my-legacy-secret")
            .await
            .expect("matches legacy token");
        assert!(ident.is_admin);
        assert!(ident.can_access_service("anything"));

        assert!(auth.verify_token("wrong-secret").await.is_none());
    }

    #[test]
    fn test_service_rule_patterns() {
        assert!(match_service_rule("*", "any-service"));
        assert!(match_service_rule("minecraft-*", "minecraft-1"));
        assert!(match_service_rule("minecraft-*", "minecraft-survival"));
        assert!(!match_service_rule("minecraft-*", "web-server"));
        assert!(match_service_rule("web", "WEB"));
        assert!(!match_service_rule("web", "website"));
    }

    #[tokio::test]
    async fn test_device_token_rotation_and_redb_persist() {
        let dir = tempfile::tempdir().unwrap();
        let storage_path = dir.path().join("prism.redb");
        let storage = Arc::new(crate::prism::storage::StorageEngine::open(&storage_path).unwrap());

        let auth = AuthManager::new(AuthConfig::default(), Some(storage.clone()));
        let user = UserRecord {
            id: "user_1".into(),
            username: "alice".into(),
            display_name: None,
            avatar_url: None,
            role: UserRole::Member,
            service_rules: vec!["*".into()],
            created_at_unix_ms: now_unix_ms(),
            last_login_unix_ms: now_unix_ms(),
        };
        auth.upsert_user(user).await.unwrap();

        let (tok1, rec1) = auth
            .issue_session_token(
                "user_1",
                TokenType::Client,
                "Alice PC",
                Some("prism_dev_aaa"),
                Some(90),
            )
            .await
            .unwrap();
        assert!(rec1.expires_at_unix_ms.is_some());
        assert_eq!(rec1.device_id.as_deref(), Some("prism_dev_aaa"));

        let (tok2, rec2) = auth
            .issue_session_token(
                "user_1",
                TokenType::Client,
                "Alice PC",
                Some("prism_dev_aaa"),
                Some(90),
            )
            .await
            .unwrap();
        assert_ne!(tok1, tok2);
        assert!(auth.verify_token(&tok1).await.is_none());
        assert!(auth.verify_token(&tok2).await.is_some());

        let (tok_b, _) = auth
            .issue_session_token(
                "user_1",
                TokenType::Client,
                "Alice Laptop",
                Some("prism_dev_bbb"),
                Some(90),
            )
            .await
            .unwrap();
        assert!(auth.verify_token(&tok2).await.is_some());
        assert!(auth.verify_token(&tok_b).await.is_some());

        drop(auth);
        let reloaded = AuthManager::new(AuthConfig::default(), Some(storage));
        assert!(reloaded.verify_token(&tok2).await.is_some());
        assert!(reloaded.verify_token(&tok_b).await.is_some());
        assert!(reloaded.get_user("user_1").await.is_some());
        assert_eq!(reloaded.list_tokens(Some("user_1")).await.len(), 2);
        assert_eq!(rec2.user_id, "user_1");
    }
}
