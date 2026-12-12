//! Authentication, provider exchange and user management.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::Deserialize;
use tokio::sync::RwLock;

pub use crate::prism::identity::*;
use crate::prism::services::RegisteredService;
use crate::prism::telemetry::now_unix_ms;

mod tokens;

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

    pub async fn is_auth_enabled(&self) -> bool {
        // Provider presence activates runtime checks even before the client ID
        // is complete. Startup validation requires a configured provider.
        if self.github_config().is_some() || self.config.has_local_token() {
            return true;
        }
        let st = self.state.read().await;
        !st.tokens.is_empty() || !st.users.is_empty()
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
        let username = gh_user.login;

        if !gh_cfg.allows_login(&username, orgs) {
            anyhow::bail!("User '{username}' is not in allowed users or orgs");
        }
        let is_admin = gh_cfg.grants_admin(&username, orgs);

        let now = now_unix_ms();
        let mut guard = self.state.write().await;
        let existing = guard.users.get(&user_id);

        let role = if is_admin {
            UserRole::Admin
        } else if let Some(e) = existing {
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
                .map(|e| e.service_rules.clone())
                .unwrap_or_else(crate::prism::identity::default_rules),
            created_at_unix_ms: existing.map(|e| e.created_at_unix_ms).unwrap_or(now),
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
mod login_tests;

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

    #[test]
    fn test_service_rule_patterns() {
        assert!(match_service_rule("*", "any-service"));
        assert!(match_service_rule("minecraft-*", "minecraft-1"));
        assert!(match_service_rule("minecraft-*", "minecraft-survival"));
        assert!(!match_service_rule("minecraft-*", "web-server"));
        assert!(match_service_rule("web", "WEB"));
        assert!(!match_service_rule("web", "website"));
    }
}
