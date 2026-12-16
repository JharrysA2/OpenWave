//! Rutas de cookies de YouTube (Ola B stub).

use axum::body::Bytes;
use axum::extract::State;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::Value;

use crate::security::{parse_json_body, ApiResult};
use crate::state::AppState;

pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/settings/cookies",
            get(estado_cookies)
                .put(guardar_cookies)
                .delete(borrar_cookies),
        )
        .route("/settings/cookies/check", post(comprobar_cookies))
}

async fn estado_cookies(State(state): State<AppState>) -> ApiResult<Json<Value>> {
    Ok(Json(state.cookies().status().await?))
}

async fn guardar_cookies(State(state): State<AppState>, body: Bytes) -> ApiResult<Json<Value>> {
    let parsed = parse_json_body(&body)?;
    let content = parsed
        .get("content")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    Ok(Json(state.cookies().save(content).await?))
}

async fn comprobar_cookies(State(state): State<AppState>) -> ApiResult<Json<Value>> {
    Ok(Json(state.cookies().check_saved().await?))
}

async fn borrar_cookies(State(state): State<AppState>) -> ApiResult<Json<Value>> {
    Ok(Json(state.cookies().delete().await?))
}
