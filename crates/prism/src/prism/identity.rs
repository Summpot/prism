//! Configuration, persisted identities and access rules shared by the runtime and storage.
//! No database, network client or session manager is required to interpret them.

use std::collections::HashMap;

use rand::{RngExt, rng};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

/// Compares two secret strings in constant time by comparing their SHA-256 digests.
pub fn constant_time_eq_str(a: &str, b: &str) -> bool {
    let hash_a = Sha256::digest(a.as_bytes());
    let hash_b = Sha256::digest(b.as_bytes());
    hash_a.ct_eq(&hash_b).into()
}

/// Default lifetime for GitHub-issued desktop session tokens.
pub const DEFAULT_OAUTH_TOKEN_TTL_DAYS: u64 = 90;

/// User role for RBAC.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UserRole {
    Admin,
    Member,
    Disabled,
}

/// Token type distinguishing clients, connectors, and admins.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TokenType {
    Client,
    Admin,
    Connector,
}

/// User profile record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserRecord {
    pub id: String,
    pub username: String,
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default)]
    pub avatar_url: Option<String>,
    pub role: UserRole,
    #[serde(default = "default_rules")]
    pub service_rules: Vec<String>,
    pub created_at_unix_ms: u64,
    pub last_login_unix_ms: u64,
}

pub(super) fn default_rules() -> Vec<String> {
    vec!["*".to_string()]
}

/// Token metadata stored in state (raw token is never persisted).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenRecord {
    pub id: String,
    pub token_hash: String,
    pub user_id: String,
    pub token_type: TokenType,
    pub name: String,
    #[serde(default)]
    pub device_id: Option<String>,
    #[serde(default)]
    pub service_rules: Option<Vec<String>>,
    pub created_at_unix_ms: u64,
    #[serde(default)]
    pub expires_at_unix_ms: Option<u64>,
    #[serde(default)]
    pub last_used_unix_ms: u64,
}

/// Authenticated identity result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthIdentity {
    pub user_id: String,
    pub username: String,
    pub role: UserRole,
    pub service_rules: Vec<String>,
    pub is_admin: bool,
}

impl AuthIdentity {
    pub(crate) fn panel_admin() -> Self {
        Self {
            user_id: "panel_admin".into(),
            username: "Panel Admin".into(),
            role: UserRole::Admin,
            service_rules: vec!["*".into()],
            is_admin: true,
        }
    }

    pub fn can_access_service(&self, service_name: &str) -> bool {
        if self.role == UserRole::Disabled {
            return false;
        }
        if self.is_admin {
            return true;
        }
        self.service_rules
            .iter()
            .any(|pattern| match_service_rule(pattern, service_name))
    }
}

/// Evaluates if a pattern matches a service name.
/// Supports exact match, `*` for everything, or wildcard prefix `prefix-*`.
pub fn match_service_rule(pattern: &str, target: &str) -> bool {
    let pattern = pattern.trim();
    let target = target.trim();
    if pattern == "*" {
        return true;
    }
    if let Some(prefix) = pattern.strip_suffix('*') {
        return target.starts_with(prefix);
    }
    pattern.eq_ignore_ascii_case(target)
}

/// Computes a hex SHA-256 hash of a string.
pub fn hash_token(raw: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(raw.trim().as_bytes());
    hex::encode(hasher.finalize())
}

/// Generates a secure random token with prefix (e.g. `prism_cl_`).
pub fn generate_token(prefix: &str) -> (String, String) {
    let mut bytes = [0u8; 24];
    rng().fill(&mut bytes);
    let hex_part = hex::encode(bytes);
    let raw = format!("{prefix}{hex_part}");
    let hash = hash_token(&raw);
    (raw, hash)
}

// Simple hex encoder without adding extra dependency
pub mod hex {
    pub fn encode(data: impl AsRef<[u8]>) -> String {
        let mut s = String::with_capacity(data.as_ref().len() * 2);
        for &b in data.as_ref() {
            use std::fmt::Write;
            let _ = write!(s, "{:02x}", b);
        }
        s
    }
}

pub fn generate_random_state() -> String {
    let mut bytes = [0u8; 16];
    rand::rng().fill(&mut bytes);
    hex::encode(bytes)
}

/// GitHub OAuth configuration.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitHubOAuthConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub client_id: String,
    #[serde(default)]
    pub client_secret: String,
    #[serde(default)]
    pub redirect_uri: Option<String>,
    #[serde(default)]
    pub admin_users: Vec<String>,
    #[serde(default)]
    pub admin_orgs: Vec<String>,
    #[serde(default)]
    pub allowed_users: Vec<String>,
    #[serde(default)]
    pub allowed_orgs: Vec<String>,
    #[serde(default = "default_member_role")]
    pub default_role: String,
}

fn github_matches(
    username: &str,
    orgs: &[String],
    users: &[String],
    allowed_orgs: &[String],
) -> bool {
    users.iter().any(|u| u.eq_ignore_ascii_case(username))
        || orgs
            .iter()
            .any(|org| allowed_orgs.iter().any(|o| o.eq_ignore_ascii_case(org)))
}

impl GitHubOAuthConfig {
    pub(super) fn allows_login(&self, username: &str, orgs: &[String]) -> bool {
        (self.allowed_users.is_empty() && self.allowed_orgs.is_empty())
            || github_matches(username, orgs, &self.allowed_users, &self.allowed_orgs)
    }

    pub(super) fn grants_admin(&self, username: &str, orgs: &[String]) -> bool {
        github_matches(username, orgs, &self.admin_users, &self.admin_orgs)
    }
}

impl std::fmt::Debug for GitHubOAuthConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GitHubOAuthConfig")
            .field("enabled", &self.enabled)
            .field("client_id", &self.client_id)
            .field(
                "client_secret",
                if self.client_secret.is_empty() {
                    &""
                } else {
                    &"***"
                },
            )
            .field("redirect_uri", &self.redirect_uri)
            .field("admin_users", &self.admin_users)
            .field("admin_orgs", &self.admin_orgs)
            .field("allowed_users", &self.allowed_users)
            .field("allowed_orgs", &self.allowed_orgs)
            .field("default_role", &self.default_role)
            .finish()
    }
}

pub(super) fn default_member_role() -> String {
    "member".to_string()
}

/// Complete auth configuration.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthConfig {
    #[serde(default = "default_auth_mode")]
    pub mode: String, // "token" | "oauth" | "hybrid"
    #[serde(default)]
    pub legacy_token: Option<String>,
    #[serde(default)]
    pub panel_token: Option<String>,
    #[serde(default)]
    pub github: Option<GitHubOAuthConfig>,
}

impl std::fmt::Debug for AuthConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AuthConfig")
            .field("mode", &self.mode)
            .field("legacy_token", &self.legacy_token.as_ref().map(|_| "***"))
            .field("panel_token", &self.panel_token.as_ref().map(|_| "***"))
            .field("github", &self.github)
            .finish()
    }
}

impl AuthConfig {
    pub(super) fn has_local_token(&self) -> bool {
        [&self.legacy_token, &self.panel_token]
            .into_iter()
            .flatten()
            .any(|value| !value.trim().is_empty())
    }

    pub fn is_auth_configured(&self) -> bool {
        self.has_local_token()
            || self
                .github
                .as_ref()
                .is_some_and(|g| g.enabled && !g.client_id.trim().is_empty())
    }
}

fn default_auth_mode() -> String {
    "hybrid".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct PersistedAuthState {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    #[serde(default)]
    pub users: HashMap<String, UserRecord>,
    #[serde(default)]
    pub tokens: HashMap<String, TokenRecord>,
}

fn default_schema_version() -> u32 {
    1
}
