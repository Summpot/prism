//! Panel-only user and token endpoints. RPC credentials are checked by the channel.

use std::sync::Arc;

use axum::{
    Json,
    extract::{Path as AxumPath, State},
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
};
use serde::{Deserialize, Serialize};

use super::{AdminState, ApiError, require_panel_auth};
use crate::prism::{auth::AuthManager, control::ControlRpcError};

const NO_MANAGER: &str = "auth manager not configured";
pub(super) const USER_NOT_FOUND: &str = "user not found";

async fn panel_accounts<'a>(
    headers: &HeaderMap,
    st: &'a AdminState,
) -> Result<&'a AuthManager, ApiError> {
    require_panel_auth(headers, st).await?;
    st.auth_manager
        .as_deref()
        .ok_or_else(|| ApiError::not_found(NO_MANAGER))
}

impl AdminState {
    pub(super) fn rpc_accounts(&self) -> Result<&AuthManager, ControlRpcError> {
        self.auth_manager
            .as_deref()
            .ok_or_else(|| ControlRpcError::not_found(NO_MANAGER))
    }
}

pub(super) async fn auth_list_tokens(
    headers: HeaderMap,
    State(st): State<Arc<AdminState>>,
) -> Result<impl IntoResponse, ApiError> {
    let am = panel_accounts(&headers, &st).await?;
    let tokens = am.list_tokens(None).await;
    Ok((StatusCode::OK, Json(tokens)))
}

#[derive(Debug, Deserialize)]
pub struct CreateTokenRequest {
    pub user_id: String,
    pub name: String,
    pub expires_in_days: Option<u64>,
}

#[derive(Debug, Serialize)]
pub struct CreateTokenResponse {
    pub raw_token: String,
    pub token: crate::prism::auth::TokenRecord,
}

pub(super) async fn auth_create_token(
    headers: HeaderMap,
    State(st): State<Arc<AdminState>>,
    Json(payload): Json<CreateTokenRequest>,
) -> Result<impl IntoResponse, ApiError> {
    let am = panel_accounts(&headers, &st).await?;
    let (raw_token, token) = am
        .create_client_token(&payload.user_id, &payload.name, payload.expires_in_days)
        .await
        .map_err(ApiError::bad_request)?;
    Ok((
        StatusCode::OK,
        Json(CreateTokenResponse { raw_token, token }),
    ))
}

pub(super) async fn auth_revoke_token(
    headers: HeaderMap,
    State(st): State<Arc<AdminState>>,
    AxumPath(token_id): AxumPath<String>,
) -> Result<impl IntoResponse, ApiError> {
    let am = panel_accounts(&headers, &st).await?;
    let revoked = am.revoke_token(&token_id).await;
    Ok((
        StatusCode::OK,
        Json(serde_json::json!({ "revoked": revoked })),
    ))
}

pub(super) async fn managed_users(
    headers: HeaderMap,
    State(st): State<Arc<AdminState>>,
) -> Result<impl IntoResponse, ApiError> {
    let am = panel_accounts(&headers, &st).await?;
    let users = am.list_users().await;
    Ok((StatusCode::OK, Json(users)))
}

#[derive(Debug, Deserialize)]
pub struct UpdateUserRequest {
    pub role: crate::prism::auth::UserRole,
    #[serde(default)]
    pub service_rules: Vec<String>,
}

pub(super) async fn put_managed_user(
    headers: HeaderMap,
    State(st): State<Arc<AdminState>>,
    AxumPath(user_id): AxumPath<String>,
    Json(payload): Json<UpdateUserRequest>,
) -> Result<impl IntoResponse, ApiError> {
    let am = panel_accounts(&headers, &st).await?;

    let user = am
        .update_user_access(&user_id, payload.role, payload.service_rules)
        .await
        .map_err(ApiError::bad_request)?
        .ok_or_else(|| ApiError::not_found(USER_NOT_FOUND))?;
    Ok((StatusCode::OK, Json(user)))
}
