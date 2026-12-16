//! Rutas de identidad local (Ola B stub).

use axum::extract::State;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::Value;

use crate::security::ApiResult;
use crate::state::AppState;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/settings/identity", get(estado_identidad))
        .route("/settings/identity/repair", post(reparar_identidad))
}

async fn estado_identidad(State(state): State<AppState>) -> ApiResult<Json<Value>> {
    Ok(Json(state.identity().status(false).await?))
}

async fn reparar_identidad(State(state): State<AppState>) -> ApiResult<Json<Value>> {
    Ok(Json(state.identity().repair().await?))
}
