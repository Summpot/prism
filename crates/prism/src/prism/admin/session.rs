//! Header parsing, admin authorization and session responses.

use std::sync::Arc;

use axum::{
    Json,
    extract::State,
    http::{HeaderMap, header},
};
use serde::Serialize;

use super::{AdminState, ApiError};
use crate::prism::{
    control::{AuthSessionSnapshot, ControlRpcError},
    identity::{AuthIdentity, constant_time_eq_str},
};

fn bearer_token(headers: &HeaderMap) -> Option<&str> {
    let value = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    value.strip_prefix("Bearer ").map(str::trim)
}

async fn require_admin(
    headers: &HeaderMap,
    st: &AdminState,
    rejection: &'static str,
) -> Result<(), ApiError> {
    let token = bearer_token(headers)
        .ok_or_else(|| ApiError::unauthorized("missing Authorization header"))?;

    // A member token grants a session but never grants panel access on its own.
    if st
        .managed_identity(token)
        .await
        .is_some_and(|id| id.is_admin)
        || st.panel_token_matches(token)
    {
        return Ok(());
    }
    Err(ApiError::unauthorized(rejection))
}

pub(super) async fn require_mutation_auth(
    headers: &HeaderMap,
    st: &AdminState,
) -> Result<(), ApiError> {
    require_admin(headers, st, "invalid bearer token").await
}

pub(super) async fn require_panel_auth(
    headers: &HeaderMap,
    st: &AdminState,
) -> Result<(), ApiError> {
    require_admin(headers, st, "panel authentication required").await
}

impl AdminState {
    fn panel_token_matches(&self, token: &str) -> bool {
        self.auth
            .panel_token
            .as_deref()
            .is_some_and(|expected| constant_time_eq_str(token, expected.trim()))
    }

    async fn managed_identity(&self, token: &str) -> Option<AuthIdentity> {
        self.auth_manager.as_ref()?.verify_token(token).await
    }

    pub(super) async fn authenticate_control(
        &self,
        token: &str,
    ) -> Result<AuthIdentity, ControlRpcError> {
        let token = token.trim();
        if token.is_empty() {
            return Err(ControlRpcError::unauthorized("missing token"));
        }
        if let Some(ident) = self.managed_identity(token).await {
            return Ok(ident);
        }
        if self.panel_token_matches(token) {
            return Ok(AuthIdentity::panel_admin());
        }
        Err(ControlRpcError::unauthorized("invalid bearer token"))
    }

    pub(super) async fn session_snapshot(
        &self,
        identity: Option<&AuthIdentity>,
    ) -> AuthSessionSnapshot {
        let Some(ident) = identity else {
            return AuthSessionSnapshot::unauthenticated();
        };
        let user = match &self.auth_manager {
            Some(manager) => manager.get_user(&ident.user_id).await,
            None => None,
        };
        AuthSessionSnapshot::from_identity(ident, user)
    }

    async fn http_session(&self, headers: &HeaderMap) -> AuthSessionSnapshot {
        let Some(token) = bearer_token(headers) else {
            return AuthSessionSnapshot::unauthenticated();
        };
        if let Some(ident) = self.managed_identity(token).await {
            return self.session_snapshot(Some(&ident)).await;
        }
        if self.panel_token_matches(token) {
            // Only the HTTP fallback gives the static panel token this display name.
            let mut session =
                AuthSessionSnapshot::from_identity(&AuthIdentity::panel_admin(), None);
            session.display_name = Some("System Admin".into());
            return session;
        }
        AuthSessionSnapshot::unauthenticated()
    }
}

#[derive(Debug, Serialize)]
pub struct AuthSessionResponse {
    pub authenticated: bool,
    pub user_id: Option<String>,
    pub username: Option<String>,
    pub display_name: Option<String>,
    pub avatar_url: Option<String>,
    pub role: Option<String>,
    pub service_rules: Vec<String>,
    pub is_admin: bool,
}

pub(super) async fn auth_session(
    headers: HeaderMap,
    State(st): State<Arc<AdminState>>,
) -> Json<AuthSessionResponse> {
    let session = st.http_session(&headers).await;
    Json(AuthSessionResponse {
        authenticated: session.authenticated,
        user_id: session.user_id,
        username: session.username,
        display_name: session.display_name,
        avatar_url: session.avatar_url,
        role: session.role,
        service_rules: session.service_rules,
        is_admin: session.is_admin,
    })
}
