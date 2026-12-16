//! Rutas de streaming de audio.

use axum::body::Body;
use axum::extract::{Path, RawQuery, State};
use axum::http::{header, HeaderMap, HeaderName, HeaderValue, StatusCode};
use axum::response::Response;
use axum::routing::get;
use axum::{Json, Router};
use serde_json::{json, Value};

use crate::range::range_file_response;
use crate::routes::{ok_json, query_param};
use crate::security::{ApiResult, AppError};
use crate::state::AppState;
use crate::streaming::sanitize_quality;
use crate::utils::{cover_local_url, require_valid_video_id};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/stream-url/{video_id}", get(stream_url))
        .route("/stream/quality/{video_id}", get(stream_quality_low))
        .route("/stream/exists/{video_id}", get(stream_exists))
        .route("/stream/play/{video_id}", get(stream_play))
        .route("/stream/{video_id}", get(stream_file))
        .route("/stream/prefetch/{video_id}", get(prefetch_stream))
}

async fn stream_url(
    State(state): State<AppState>,
    Path(video_id): Path<String>,
    RawQuery(raw): RawQuery,
) -> ApiResult<Json<Value>> {
    require_valid_video_id(&video_id)?;
    let quality = query_param(raw.as_deref(), "quality").unwrap_or_else(|| "standard".into());
    let quality = sanitize_quality(&quality);
    if quality == "low" {
        state.streaming().warm_low_quality(&video_id).await?;
        let base = state.config.api_base();
        return ok_json(json!({
            "url": format!("{}/stream/quality/{video_id}", base.trim_end_matches('/')),
            "headers": {},
            "duration": 0,
        }));
    }
    let resolved = state.streaming().get_audio_url(&video_id, quality).await?;
    ok_json(resolved)
}

async fn stream_quality_low(
    State(state): State<AppState>,
    Path(video_id): Path<String>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    require_valid_video_id(&video_id)?;
    let path = state
        .streaming()
        .ensure_low_quality(&video_id)
        .await
        .map_err(|e| {
            AppError::bad_gateway(format!("Audio en baja calidad no disponible: {}", e.detail))
        })?;
    let range = headers.get(header::RANGE).and_then(|v| v.to_str().ok());
    range_file_response(&path, "audio/mp4", range).await
}

async fn stream_exists(
    State(state): State<AppState>,
    Path(video_id): Path<String>,
) -> ApiResult<Json<Value>> {
    require_valid_video_id(&video_id)?;
    let exists = state.downloads().is_downloaded(&video_id).await?;
    let cover = if exists {
        cover_local_url(&video_id, &state.config)
    } else {
        String::new()
    };
    Ok(Json(json!({ "exists": exists, "coverLocal": cover })))
}

async fn stream_play(
    State(state): State<AppState>,
    Path(video_id): Path<String>,
    RawQuery(raw): RawQuery,
    headers: HeaderMap,
) -> ApiResult<Response> {
    require_valid_video_id(&video_id)?;
    let quality = query_param(raw.as_deref(), "quality").unwrap_or_else(|| "standard".into());
    let quality = sanitize_quality(&quality).to_string();
    let range_header = headers.get(header::RANGE).and_then(|v| v.to_str().ok());

    if quality == "low" {
        match state.streaming().ensure_low_quality(&video_id).await {
            Ok(path) if path.exists() => {
                return range_file_response(&path, "audio/mp4", range_header).await;
            }
            Ok(_) => {}
            Err(err) => {
                tracing::warn!(
                    "proxy audio {}: baja no disponible ({})",
                    video_id,
                    err.detail
                );
            }
        }
    }

    match state
        .streaming()
        .upstream_range_stream(&video_id, &quality, range_header)
        .await
    {
        Ok(upstream) => {
            let status = StatusCode::from_u16(upstream.status).unwrap_or(StatusCode::OK);
            // Solo se reenvía un MIME de audio (audio/mp4, audio/webm…); las
            // URLs antiguas en caché podían apuntar al formato 18 (video/mp4)
            // y el elemento <audio> espera un tipo de audio.
            let content_type = upstream
                .headers
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case("content-type"))
                .map(|(_, v)| v.clone())
                .filter(|v| v.to_ascii_lowercase().starts_with("audio/"))
                .unwrap_or_else(|| "audio/mp4".to_string());
            let mut builder = Response::builder()
                .status(status)
                .header(header::CONTENT_TYPE, content_type)
                .header(header::CACHE_CONTROL, "no-cache")
                .header("X-Content-Type-Options", "nosniff");
            for (k, v) in &upstream.headers {
                if k.eq_ignore_ascii_case("content-type") {
                    continue;
                }
                if let (Ok(name), Ok(value)) = (
                    HeaderName::from_bytes(k.as_bytes()),
                    HeaderValue::from_str(v),
                ) {
                    builder = builder.header(name, value);
                }
            }
            builder
                .body(Body::from_stream(upstream.body))
                .map_err(|e| AppError::internal(format!("respuesta de stream inválida: {e}")))
        }
        Err(err) => {
            tracing::warn!(
                "proxy audio {} upstream falló ({}); yt-dlp",
                video_id,
                err.detail
            );
            let stream = state
                .streaming()
                .stream_audio_generator(&video_id, &quality)
                .await
                .map_err(|e| {
                    AppError::bad_gateway(format!("Error al proxear audio: {}", e.detail))
                })?;
            Response::builder()
                .status(StatusCode::OK)
                .header(header::CONTENT_TYPE, "audio/mp4")
                .header(header::CACHE_CONTROL, "no-cache")
                .header("X-Content-Type-Options", "nosniff")
                .header(header::ACCEPT_RANGES, "none")
                .body(Body::from_stream(stream))
                .map_err(|e| AppError::internal(format!("respuesta de stream inválida: {e}")))
        }
    }
}

async fn stream_file(
    State(state): State<AppState>,
    Path(video_id): Path<String>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    require_valid_video_id(&video_id)?;
    let path = state.downloads().mp3_path(&video_id).await?;
    let range = headers.get(header::RANGE).and_then(|v| v.to_str().ok());
    range_file_response(&path, "audio/mpeg", range).await
}

async fn prefetch_stream(
    State(state): State<AppState>,
    Path(video_id): Path<String>,
    RawQuery(raw): RawQuery,
) -> ApiResult<Json<Value>> {
    require_valid_video_id(&video_id)?;
    let quality = query_param(raw.as_deref(), "quality").unwrap_or_else(|| "standard".into());
    let quality = sanitize_quality(&quality);
    if quality == "low" {
        state.streaming().warm_low_quality(&video_id).await?;
    } else {
        state.streaming().prefetch(&video_id, quality).await?;
    }
    Ok(Json(json!({ "ok": true })))
}
