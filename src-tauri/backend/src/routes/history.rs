//! Rutas de historial (Ola B stub).

use axum::body::Bytes;
use axum::extract::{RawQuery, State};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::{json, Value};

use crate::contracts::HistoryEntry;
use crate::routes::query_usize;
use crate::security::{parse_json_body, ApiResult};
use crate::state::AppState;
use crate::utils::enrich_local_flags;

pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/history",
            get(get_history)
                .post(log_history)
                .delete(delete_history_entries),
        )
        .route("/history/import", axum::routing::post(import_history))
        .route("/history/all", axum::routing::delete(clear_history))
}

async fn get_history(
    State(state): State<AppState>,
    RawQuery(raw): RawQuery,
) -> ApiResult<Json<Value>> {
    let limit = query_usize(raw.as_deref(), "limit", 100, 1, Some(500))?;
    let items = state.db().get_history(limit).await?;
    let mut values = serde_json::to_value(items)
        .map_err(|e| crate::security::AppError::internal(format!("history: {e}")))?
        .as_array()
        .cloned()
        .unwrap_or_default();
    enrich_local_flags(&mut values, &state.config);
    Ok(Json(Value::Array(values)))
}

async fn log_history(State(state): State<AppState>, body: Bytes) -> ApiResult<Json<Value>> {
    let parsed = parse_json_body(&body)?;
    let entry: HistoryEntry = serde_json::from_value(parsed)
        .map_err(|e| crate::security::AppError::bad_request(format!("Historial inválido: {e}")))?;
    state.db().log_history(entry).await?;
    state.cache().api_delete("home:for-you").await?;
    Ok(Json(json!({ "ok": true })))
}

async fn delete_history_entries(
    State(state): State<AppState>,
    body: Bytes,
) -> ApiResult<Json<Value>> {
    let parsed = parse_json_body(&body)?;
    let ids: Vec<String> = parsed
        .get("videoIds")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    state.db().delete_history(&ids).await?;
    state.cache().api_delete("home:for-you").await?;
    Ok(Json(json!({ "ok": true })))
}

async fn import_history(State(state): State<AppState>, body: Bytes) -> ApiResult<Json<Value>> {
    let parsed = parse_json_body(&body)?;
    let entries = parsed
        .get("entries")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let imported = state.db().import_history(&entries).await?;
    Ok(Json(json!({ "ok": true, "imported": imported })))
}

async fn clear_history(State(state): State<AppState>) -> ApiResult<Json<Value>> {
    state.db().clear_history().await?;
    state.cache().api_delete("home:for-you").await?;
    Ok(Json(json!({ "ok": true })))
}
