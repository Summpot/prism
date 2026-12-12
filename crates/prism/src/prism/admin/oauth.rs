//! GitHub provider discovery and exchange adapters for HTTP and in-band RPC.

use super::{AdminState, ApiError};
use crate::prism::{
    auth::{AuthManager, generate_random_state},
    control::{ControlPayload, ControlRpcError},
};
use axum::{
    Json,
    extract::{Query, State},
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Debug, Serialize)]
pub struct AuthProvidersResponse {
    pub github_enabled: bool,
    pub github_client_id: Option<String>,
    pub mode: String,
    pub providers: Vec<String>,
}

impl AdminState {
    fn providers(&self) -> AuthProvidersResponse {
        let auth = self.auth_manager.as_deref();
        let github = auth.and_then(AuthManager::github_config);
        let mode = auth.map_or("token", AuthManager::auth_mode);
        AuthProvidersResponse {
            github_enabled: github.is_some(),
            github_client_id: github.map(|g| g.client_id.clone()),
            mode: mode.to_string(),
            providers: if github.is_some() && mode != "token" {
                vec!["github".to_string()]
            } else {
                Vec::new()
            },
        }
    }

    fn oauth_manager(&self) -> anyhow::Result<&AuthManager> {
        self.auth_manager
            .as_deref()
            .ok_or_else(|| anyhow::anyhow!("auth manager not configured"))
    }

    async fn github_login_url(&self, rpc_state: Option<&str>) -> anyhow::Result<String> {
        let am = self.oauth_manager()?;
        let gh = am
            .github_config()
            .ok_or_else(|| anyhow::anyhow!("GitHub OAuth not enabled"))?;
        let state = rpc_state
            .filter(|value| !value.trim().is_empty())
            .map(str::to_owned)
            .unwrap_or_else(generate_random_state);
        let encoded_state: String =
            url::form_urlencoded::byte_serialize(state.as_bytes()).collect();
        am.register_oauth_state(state).await;

        let mut url = format!(
            "https://github.com/login/oauth/authorize?client_id={}&scope=read:user&state={}",
            gh.client_id, encoded_state
        );
        if let Some(ref redirect) = gh.redirect_uri {
            url.push_str(&format!("&redirect_uri={redirect}"));
        }
        Ok(url)
    }

    pub(super) fn rpc_auth_providers(&self) -> ControlPayload {
        let AuthProvidersResponse {
            github_enabled,
            github_client_id,
            mode,
            providers,
        } = self.providers();
        ControlPayload::AuthProviders {
            github_enabled,
            github_client_id,
            mode,
            providers,
        }
    }

    pub(super) async fn rpc_github_login(
        &self,
        state: Option<&str>,
    ) -> Result<ControlPayload, ControlRpcError> {
        self.github_login_url(state)
            .await
            .map(|url| ControlPayload::AuthGithubLogin { url })
            .map_err(|e| ControlRpcError::bad_request(e.to_string()))
    }

    pub(super) async fn rpc_github_exchange(
        &self,
        code: &str,
        device_id: Option<&str>,
    ) -> Result<ControlPayload, ControlRpcError> {
        // v1 RPC has no state field. The HTTP exchange below requires one.
        let am = self
            .oauth_manager()
            .map_err(|e| ControlRpcError::bad_request(e.to_string()))?;
        let result = exchange(am, code, device_id)
            .await
            .map_err(|e| ControlRpcError::bad_request(e.to_string()))?;
        Ok(ControlPayload::AuthGithubExchange {
            token: result.token,
            user: result.user,
            token_id: result.token_id,
            expires_at_unix_ms: result.expires_at_unix_ms,
        })
    }
}

async fn exchange(
    am: &AuthManager,
    code: &str,
    device_id: Option<&str>,
) -> anyhow::Result<GitHubExchangeResponse> {
    let (user, token, record) = am.exchange_code(code, device_id).await?;
    Ok(GitHubExchangeResponse {
        token,
        user,
        token_id: record.id,
        expires_at_unix_ms: record.expires_at_unix_ms,
    })
}

pub(super) async fn auth_providers(
    State(st): State<Arc<AdminState>>,
) -> Json<AuthProvidersResponse> {
    Json(st.providers())
}

#[derive(Debug, Serialize)]
pub struct GitHubLoginResponse {
    pub url: String,
}

#[derive(Debug, Deserialize, Default)]
pub struct GitHubLoginQuery {
    #[serde(default)]
    pub state: Option<String>,
}

pub(super) async fn auth_github_login(
    headers: HeaderMap,
    State(st): State<Arc<AdminState>>,
    Query(_query): Query<GitHubLoginQuery>,
) -> Result<impl IntoResponse, ApiError> {
    // Never accept caller-provided state at the HTTP login boundary.
    let url = st
        .github_login_url(None)
        .await
        .map_err(ApiError::bad_request)?;

    let is_html = headers
        .get(axum::http::header::ACCEPT)
        .and_then(|h| h.to_str().ok())
        .map(|v| v.contains("text/html"))
        .unwrap_or(false);

    if is_html {
        Ok(axum::response::Redirect::temporary(&url).into_response())
    } else {
        Ok((StatusCode::OK, Json(GitHubLoginResponse { url })).into_response())
    }
}

#[derive(Debug, Deserialize)]
pub struct GitHubExchangeRequest {
    pub code: String,
    #[serde(default)]
    pub device_id: Option<String>,
    #[serde(default)]
    pub state: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct GitHubExchangeResponse {
    pub token: String,
    pub user: crate::prism::auth::UserRecord,
    pub token_id: String,
    pub expires_at_unix_ms: Option<u64>,
}

pub(super) async fn auth_github_exchange(
    State(st): State<Arc<AdminState>>,
    Json(payload): Json<GitHubExchangeRequest>,
) -> Result<impl IntoResponse, ApiError> {
    let am = st.oauth_manager().map_err(ApiError::bad_request)?;

    let state_valid = match payload.state.as_deref() {
        Some(s) if !s.trim().is_empty() => am.verify_and_consume_oauth_state(s.trim()).await,
        _ => false,
    };
    if !state_valid {
        return Err(ApiError::bad_request(anyhow::anyhow!(
            "missing, invalid, or expired OAuth state parameter (CSRF protection)"
        )));
    }

    let result = exchange(am, &payload.code, payload.device_id.as_deref())
        .await
        .map_err(ApiError::bad_request)?;
    Ok(Json(result))
}
