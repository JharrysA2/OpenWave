//! Rutas de caché: `GET /cache/stats` y `POST /cache/clear` (Ola B stub).

use axum::extract::State;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::Value;

use crate::routes::ok_json;
use crate::security::ApiResult;
use crate::state::AppState;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/cache/stats", get(cache_stats))
        .route("/cache/clear", post(cache_clear))
}

async fn cache_stats(State(state): State<AppState>) -> ApiResult<Json<Value>> {
    let stats = state.cache().stats().await?;
    ok_json(stats)
}

async fn cache_clear(State(state): State<AppState>) -> ApiResult<Json<Value>> {
    let result = state.cache().clear_all().await?;
    ok_json(result)
}
