//! Token creation, rotation and verification share one persisted record format.

use super::{
    AuthIdentity, AuthManager, TokenRecord, TokenType, UserRole, constant_time_eq_str,
    generate_token, hash_token, now_unix_ms,
};

fn new_token(user_id: &str, token_type: TokenType, name: &str) -> (String, TokenRecord) {
    let prefix = match token_type {
        TokenType::Admin => "prism_adm_",
        TokenType::Connector => "prism_cn_",
        TokenType::Client => "prism_cl_",
    };
    let (raw, hash) = generate_token(prefix);
    let record = TokenRecord {
        id: format!("tok_{}", &hash[..12]),
        token_hash: hash,
        user_id: user_id.to_string(),
        token_type,
        name: name.to_string(),
        device_id: None,
        service_rules: (token_type == TokenType::Admin).then(|| vec!["*".to_owned()]),
        created_at_unix_ms: now_unix_ms(),
        expires_at_unix_ms: None,
        last_used_unix_ms: 0,
    };
    (raw, record)
}

impl AuthManager {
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
        let (raw, mut record) = new_token(user_id, token_type, name);
        record.expires_at_unix_ms =
            expires_in_days.map(|days| record.created_at_unix_ms + days * 86_400_000);
        record.device_id = device_id
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        // Session creation counts as first use. The legacy admin API starts at zero.
        record.last_used_unix_ms = record.created_at_unix_ms;
        self.store_token(&record).await;
        Ok((raw, record))
    }

    /// Creates a new admin token for a user.
    #[allow(dead_code)]
    pub async fn create_admin_token(
        &self,
        user_id: &str,
        name: &str,
    ) -> anyhow::Result<(String, TokenRecord)> {
        let (raw, record) = new_token(user_id, TokenType::Admin, name);
        self.store_token(&record).await;
        Ok((raw, record))
    }

    async fn store_token(&self, record: &TokenRecord) {
        let mut guard = self.state.write().await;
        if record.device_id.is_some() {
            guard
                .tokens
                .retain(|_, t| t.user_id != record.user_id || t.device_id != record.device_id);
        }
        guard
            .tokens
            .insert(record.token_hash.clone(), record.clone());
        drop(guard);
        let _ = self.save_state().await;
    }

    /// Revokes a token by its token ID (`tok_...`).
    pub async fn revoke_token(&self, token_id: &str) -> bool {
        let mut guard = self.state.write().await;
        let Some(hash) = guard
            .tokens
            .iter()
            .find_map(|(hash, t)| (t.id == token_id).then(|| hash.clone()))
        else {
            return false;
        };
        guard.tokens.remove(&hash);
        drop(guard);
        let _ = self.save_state().await;
        true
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
}

#[cfg(test)]
mod tests;
