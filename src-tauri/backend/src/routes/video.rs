//! Rutas de vídeo de fondo (Ola B stub).

use std::path::Path as FsPath;

use axum::extract::{Path, RawQuery, State};
use axum::http::{header, HeaderMap};
use axum::response::Response;
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use serde_json::{json, Value};

use crate::contracts::Progress;
use crate::range::range_file_response;
use crate::routes::{query_optional_usize, query_param};
use crate::security::{ApiResult, AppError};
use crate::state::AppState;
use crate::utils::require_valid_video_id;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/video/prepare/{video_id}", post(prepare_background_video))
        .route("/video/progress/{video_id}", get(video_progress))
        .route("/video/status/{video_id}", get(video_status))
        .route("/video/file/{video_id}", get(video_file))
        .route("/video/{video_id}", delete(video_delete))
        .route("/videos", get(list_videos).delete(clear_videos))
}

fn parse_oficial(raw: Option<&str>) -> bool {
    query_param(raw, "oficial")
        .and_then(|v| v.parse::<i64>().ok())
        .map(|v| v != 0)
        .unwrap_or(true)
}

fn parse_max_alto(raw: Option<&str>) -> ApiResult<Option<u32>> {
    Ok(query_optional_usize(raw, "max_alto")?.map(|v| v as u32))
}

async fn prepare_background_video(
    State(state): State<AppState>,
    Path(video_id): Path<String>,
    RawQuery(raw): RawQuery,
) -> ApiResult<Json<Value>> {
    require_valid_video_id(&video_id)?;
    let use_official = parse_oficial(raw.as_deref());
    let max_alto = parse_max_alto(raw.as_deref())?;

    if state
        .video_background()
        .quality_sufficient(&video_id, max_alto)
        .await?
    {
        let desfase = state.video_background().saved_desfase(&video_id).await?;
        state
            .cache()
            .set_video_progress(
                &video_id,
                Progress {
                    status: "done".to_string(),
                    progress: 100.0,
                    desfase: Some(desfase),
                    ..Progress::default()
                },
            )
            .await?;
        return Ok(Json(json!({ "ok": true, "already": true })));
    }

    state
        .video_background()
        .prepare_video(&video_id, use_official, max_alto)
        .await?;
    Ok(Json(json!({ "ok": true })))
}

async fn video_progress(
    State(state): State<AppState>,
    Path(video_id): Path<String>,
) -> ApiResult<Json<Value>> {
    require_valid_video_id(&video_id)?;
    let _ = state.cache().video_progress(&video_id).await?;
    Err(AppError::unimplemented("GET /video/progress/{video_id}"))
}

async fn video_status(
    State(state): State<AppState>,
    Path(video_id): Path<String>,
    RawQuery(raw): RawQuery,
) -> ApiResult<Json<Value>> {
    require_valid_video_id(&video_id)?;
    let use_official = parse_oficial(raw.as_deref());
    let max_alto = parse_max_alto(raw.as_deref())?;

    if state
        .video_background()
        .quality_sufficient(&video_id, max_alto)
        .await?
    {
        let desfase = state.video_background().saved_desfase(&video_id).await?;
        return Ok(Json(json!({ "prepared": true, "desfase": desfase })));
    }

    if let Some(progress) = state.cache().video_progress(&video_id).await? {
        if progress.status == "downloading" || progress.status == "muxing" {
            return Ok(Json(json!({
                "prepared": false,
                "sin_videoclip": false,
                "preparing": true,
                "progress": progress.progress as i64,
            })));
        }
    }

    let sin_videoclip = if use_official {
        state.video_background().sin_videoclip(&video_id).await?
    } else {
        false
    };
    Ok(Json(json!({
        "prepared": false,
        "sin_videoclip": sin_videoclip,
    })))
}

fn mime_for(path: &FsPath) -> &'static str {
    match path.extension().and_then(|e| e.to_str()) {
        Some("webm") => "video/webm",
        _ => "video/mp4",
    }
}

async fn video_file(
    State(state): State<AppState>,
    Path(video_id): Path<String>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    require_valid_video_id(&video_id)?;
    let path = state
        .video_background()
        .output_path(&video_id)
        .await?
        .ok_or_else(|| AppError::not_found("Vídeo no preparado"))?;
    let range = headers.get(header::RANGE).and_then(|v| v.to_str().ok());
    range_file_response(&path, mime_for(&path), range).await
}

async fn video_delete(
    State(state): State<AppState>,
    Path(video_id): Path<String>,
) -> ApiResult<Json<Value>> {
    require_valid_video_id(&video_id)?;
    state.video_background().delete_video(&video_id).await?;
    state.cache().clear_video_progress(Some(&video_id)).await?;
    Ok(Json(json!({ "ok": true })))
}

async fn list_videos(State(state): State<AppState>) -> ApiResult<Json<Value>> {
    let videos = state.video_background().list_cached_videos().await?;
    let total: u64 = videos.iter().map(|v| v.size).sum();
    let limit = state.config.video_cache_max_bytes;
    Ok(Json(json!({
        "videos": serde_json::to_value(&videos).unwrap_or(Value::Array(Vec::new())),
        "total": total,
        "limit": limit,
    })))
}

async fn clear_videos(State(state): State<AppState>) -> ApiResult<Json<Value>> {
    let result = state.video_background().delete_all_videos().await?;
    state.cache().clear_video_progress(None).await?;
    Ok(Json(json!({
        "ok": true,
        "n": result.n,
        "bytes": result.bytes,
    })))
}
