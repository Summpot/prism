//! HTTP representation of local client state. Only panel responses redact credentials.

use std::sync::Arc;

use axum::{
    Json,
    extract::{Query, State},
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
};
use serde::Deserialize;

use super::{AdminState, ApiError, require_mutation_auth, require_panel_auth};
pub use crate::prism::client_config::{ClientProfile, SaveConfigRequest, StartClientRequest};
use crate::prism::{
    client_api,
    storage::StorageEngine,
    tunnel::client::{ClientController, ClientStatusSnapshot},
};

fn controller(st: &AdminState) -> Result<&ClientController, ApiError> {
    st.client
        .as_deref()
        .ok_or_else(|| ApiError::bad_request(anyhow::anyhow!("client controller not enabled")))
}

fn mask_token(token: &str) -> String {
    let token = token.trim();
    if token.is_empty() {
        String::new()
    } else if token.len() > 4
        && let Some(suffix) = token.get(token.len() - 4..)
    {
        format!("***{suffix}")
    } else {
        // Do not expand the four-byte suffix to include a partial UTF-8 character.
        "****".into()
    }
}

fn redact_profiles(profiles: &mut [ClientProfile]) {
    for profile in profiles {
        profile.auth_token = mask_token(&profile.auth_token);
    }
}

async fn client_status_payload(
    client: Option<&ClientController>,
    storage: Option<&StorageEngine>,
) -> serde_json::Value {
    let (active_profile_id, cumulative_stats) = if let Some(storage) = storage {
        (
            storage.load_active_profile_id().ok().flatten(),
            Some(storage.load_cumulative_stats().unwrap_or_default()),
        )
    } else {
        (None, None)
    };

    let mut val = if let Some(client) = client {
        serde_json::to_value(client.status().await).unwrap_or_default()
    } else {
        serde_json::to_value(ClientStatusSnapshot::default()).unwrap_or_default()
    };

    if let Some(obj) = val.as_object_mut() {
        obj.insert(
            "active_profile_id".into(),
            serde_json::to_value(active_profile_id).unwrap_or(serde_json::Value::Null),
        );
        obj.insert(
            "cumulative_stats".into(),
            serde_json::to_value(cumulative_stats).unwrap_or(serde_json::Value::Null),
        );
    }
    val
}

#[derive(Debug, Deserialize)]
pub struct ClientLogsQuery {
    pub limit: Option<usize>,
}

pub(super) async fn client_status(
    headers: HeaderMap,
    State(st): State<Arc<AdminState>>,
) -> Result<impl IntoResponse, ApiError> {
    require_panel_auth(&headers, &st).await?;
    let val = client_status_payload(st.client.as_deref(), st.storage.as_deref()).await;
    Ok((StatusCode::OK, Json(val)))
}

pub(super) async fn client_start(
    headers: HeaderMap,
    State(st): State<Arc<AdminState>>,
    Json(payload): Json<StartClientRequest>,
) -> Result<impl IntoResponse, ApiError> {
    require_mutation_auth(&headers, &st).await?;
    let client = controller(&st)?;

    match client_api::start(client, st.storage.as_deref(), payload).await {
        Ok(()) => Ok((StatusCode::OK, Json(serde_json::json!({ "ok": true })))),
        Err(err) => Err(ApiError::bad_request(anyhow::anyhow!(err))),
    }
}

pub(super) async fn client_stop(
    headers: HeaderMap,
    State(st): State<Arc<AdminState>>,
) -> Result<impl IntoResponse, ApiError> {
    require_mutation_auth(&headers, &st).await?;
    let client = controller(&st)?;
    client_api::stop(client, st.storage.as_deref()).await;
    Ok((StatusCode::OK, Json(serde_json::json!({ "ok": true }))))
}

pub(super) async fn client_get_profiles(
    headers: HeaderMap,
    State(st): State<Arc<AdminState>>,
) -> Result<impl IntoResponse, ApiError> {
    require_panel_auth(&headers, &st).await?;
    let mut profiles = client_api::get_profiles(st.storage.as_deref());
    redact_profiles(&mut profiles);
    Ok((StatusCode::OK, Json(profiles)))
}

pub(super) async fn client_save_profiles(
    headers: HeaderMap,
    State(st): State<Arc<AdminState>>,
    Json(profiles): Json<Vec<ClientProfile>>,
) -> Result<impl IntoResponse, ApiError> {
    require_mutation_auth(&headers, &st).await?;
    match client_api::save_profiles(st.storage.as_deref(), &profiles) {
        Ok(()) => Ok((StatusCode::OK, Json(serde_json::json!({ "ok": true })))),
        Err(err) => Err(ApiError::bad_request(anyhow::anyhow!(err))),
    }
}

pub(super) async fn client_get_config(
    headers: HeaderMap,
    State(st): State<Arc<AdminState>>,
) -> Result<impl IntoResponse, ApiError> {
    require_panel_auth(&headers, &st).await?;
    let (mut cfg, _) = client_api::config_and_totals(st.storage.as_deref());
    cfg.active_config.auth_token = mask_token(&cfg.active_config.auth_token);
    redact_profiles(&mut cfg.profiles);
    Ok((StatusCode::OK, Json(cfg)))
}

pub(super) async fn client_save_config(
    headers: HeaderMap,
    State(st): State<Arc<AdminState>>,
    Json(payload): Json<SaveConfigRequest>,
) -> Result<impl IntoResponse, ApiError> {
    require_mutation_auth(&headers, &st).await?;
    let _ = client_api::save_config(st.storage.as_deref(), payload);
    Ok((StatusCode::OK, Json(serde_json::json!({ "ok": true }))))
}

pub(super) async fn client_reset_stats(
    headers: HeaderMap,
    State(st): State<Arc<AdminState>>,
) -> Result<impl IntoResponse, ApiError> {
    require_mutation_auth(&headers, &st).await?;
    client_api::reset_stats(st.storage.as_deref());
    Ok((StatusCode::OK, Json(serde_json::json!({ "ok": true }))))
}

pub(super) async fn client_logs(
    headers: HeaderMap,
    State(st): State<Arc<AdminState>>,
    Query(query): Query<ClientLogsQuery>,
) -> Result<impl IntoResponse, ApiError> {
    require_panel_auth(&headers, &st).await?;
    let limit = client_api::log_limit(query.limit);
    let logs = match &st.client {
        Some(client) => client.logs(limit).await,
        None => Vec::new(),
    };
    Ok((StatusCode::OK, Json(logs)))
}

pub(super) async fn client_clear_logs(
    headers: HeaderMap,
    State(st): State<Arc<AdminState>>,
) -> Result<impl IntoResponse, ApiError> {
    require_mutation_auth(&headers, &st).await?;
    controller(&st)?.clear_logs().await;
    Ok((StatusCode::OK, Json(serde_json::json!({ "ok": true }))))
}
