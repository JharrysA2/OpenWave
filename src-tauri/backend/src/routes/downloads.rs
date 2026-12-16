//! Rutas de descargas (Ola B stub).

use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use serde_json::{json, Value};

use crate::contracts::DownloadRequest;
use crate::security::{parse_json_body, ApiResult, AppError};
use crate::state::AppState;
use crate::utils::require_valid_video_id;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/download/{video_id}", post(start_download))
        .route("/downloads/album", post(download_album))
        .route(
            "/download/progress/album/{browse_id}",
            get(download_album_progress),
        )
        .route("/download/progress/{video_id}", get(download_progress))
        .route("/downloads", get(list_downloads))
        .route("/downloads/all", delete(delete_all_downloads))
        .route("/downloads/{video_id}", delete(delete_download))
        .route("/downloads/delete", post(delete_selected_downloads))
}

fn string_array(body: &Value, key: &str) -> Vec<String> {
    body.get(key)
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

async fn start_download(
    State(state): State<AppState>,
    Path(video_id): Path<String>,
    body: Bytes,
) -> ApiResult<Json<Value>> {
    require_valid_video_id(&video_id)?;
    let parsed = parse_json_body(&body)?;
    let mut request: DownloadRequest = serde_json::from_value(parsed)
        .map_err(|e| AppError::bad_request(format!("Descarga inválida: {e}")))?;
    request.video_id = video_id;
    Ok(Json(state.downloads().start_download(request).await?))
}

async fn download_album(State(state): State<AppState>, body: Bytes) -> ApiResult<Json<Value>> {
    let parsed = parse_json_body(&body)?;
    let tracks = parsed
        .get("tracks")
        .and_then(Value::as_array)
        .map(|a| a.len())
        .unwrap_or(0);
    if tracks == 0 {
        return Err(AppError::bad_request("No hay canciones en el álbum"));
    }
    Ok(Json(state.downloads().start_album_download(parsed).await?))
}

async fn download_album_progress(
    State(state): State<AppState>,
    Path(browse_id): Path<String>,
) -> ApiResult<Json<Value>> {
    let key = format!("album:{browse_id}");
    let _ = state.cache().download_progress(&key).await?;
    Err(AppError::unimplemented(
        "GET /download/progress/album/{browse_id}",
    ))
}

async fn download_progress(
    State(state): State<AppState>,
    Path(video_id): Path<String>,
) -> ApiResult<Json<Value>> {
    require_valid_video_id(&video_id)?;
    let _ = state.cache().download_progress(&video_id).await?;
    Err(AppError::unimplemented("GET /download/progress/{video_id}"))
}

async fn list_downloads(State(state): State<AppState>) -> ApiResult<Json<Value>> {
    let items = state.downloads().list_downloads().await?;
    Ok(Json(Value::Array(items)))
}

async fn delete_all_downloads(State(state): State<AppState>) -> ApiResult<Json<Value>> {
    state.downloads().delete_all_downloads().await?;
    Ok(Json(json!({ "ok": true })))
}

async fn delete_download(
    State(state): State<AppState>,
    Path(video_id): Path<String>,
) -> ApiResult<Json<Value>> {
    require_valid_video_id(&video_id)?;
    state.downloads().delete_download(&video_id).await?;
    Ok(Json(json!({ "ok": true })))
}

async fn delete_selected_downloads(
    State(state): State<AppState>,
    body: Bytes,
) -> ApiResult<Json<Value>> {
    let parsed = parse_json_body(&body)?;
    let video_ids = string_array(&parsed, "videoIds");
    for vid in &video_ids {
        require_valid_video_id(vid)?;
    }
    state.downloads().delete_downloads(&video_ids).await?;
    Ok(Json(json!({ "ok": true })))
}
