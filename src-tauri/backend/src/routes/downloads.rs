//! Rutas de descargas y progreso SSE.

use std::sync::Arc;
use std::time::Duration;

use axum::body::{Body, Bytes};
use axum::extract::{Path, State};
use axum::http::{header, HeaderValue};
use axum::response::Response;
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use serde_json::{json, Value};

use crate::contracts::{CacheService, DownloadRequest, Progress};
use crate::security::{parse_json_body, ApiResult, AppError};
use crate::state::AppState;
use crate::utils::require_valid_video_id;

/// Tope del SSE de progreso (10 min): evita conexiones abiertas para siempre.
pub const SSE_MAX_SECONDS: f64 = 600.0;
/// Intervalo de sondeo del progreso.
pub const SSE_POLL_INTERVAL: Duration = Duration::from_millis(500);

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
        .map(|a| {
            a.iter()
                .filter(|t| {
                    t.get("videoId")
                        .or_else(|| t.get("video_id"))
                        .and_then(Value::as_str)
                        .map(|v| !v.is_empty())
                        .unwrap_or(false)
                })
                .count()
        })
        .unwrap_or(0);
    if tracks == 0 {
        return Err(AppError::bad_request("No hay canciones en el álbum"));
    }
    Ok(Json(state.downloads().start_album_download(parsed).await?))
}

async fn ensure_progress_backend(cache: &Arc<dyn CacheService>, key: &str) -> ApiResult<()> {
    match cache.download_progress(key).await {
        Ok(_) => Ok(()),
        Err(_) => {
            if crate::downloads::fallback_download_progress(key).is_some() {
                Ok(())
            } else {
                Err(AppError::service_unavailable(
                    "Progreso de descarga no disponible",
                ))
            }
        }
    }
}

async fn download_album_progress(
    State(state): State<AppState>,
    Path(browse_id): Path<String>,
) -> ApiResult<Response> {
    let key = crate::downloads::album_progress_key(&browse_id);
    let cache = state.cache();
    ensure_progress_backend(&cache, &key).await?;
    Ok(progress_sse_response(
        cache,
        key,
        true,
        SSE_MAX_SECONDS,
        SSE_POLL_INTERVAL,
    ))
}

async fn download_progress(
    State(state): State<AppState>,
    Path(video_id): Path<String>,
) -> ApiResult<Response> {
    require_valid_video_id(&video_id)?;
    let cache = state.cache();
    ensure_progress_backend(&cache, &video_id).await?;
    Ok(progress_sse_response(
        cache,
        video_id,
        false,
        SSE_MAX_SECONDS,
        SSE_POLL_INTERVAL,
    ))
}

async fn read_progress(cache: &Arc<dyn CacheService>, key: &str, album: bool) -> Progress {
    let mut progress: Option<Progress> = None;
    if let Ok(Some(p)) = cache.download_progress(key).await {
        progress = Some(p);
    }
    if progress.is_none() {
        progress = crate::downloads::fallback_download_progress(key);
    }
    progress.unwrap_or_else(|| {
        if album {
            Progress {
                status: "downloading".into(),
                progress: 0.0,
                done: Some(0),
                total: Some(0),
                ..Progress::default()
            }
        } else {
            Progress {
                status: "downloading".into(),
                progress: 0.0,
                ..Progress::default()
            }
        }
    })
}

fn sse_event(progress: &Progress) -> Bytes {
    let payload = serde_json::to_string(progress)
        .unwrap_or_else(|_| "{\"status\":\"error\",\"error\":\"serialización\"}".to_string());
    Bytes::from(format!("data: {payload}\n\n"))
}

#[derive(Clone)]
struct SseState {
    cache: Arc<dyn CacheService>,
    key: String,
    album: bool,
    elapsed: f64,
    first: bool,
    phase: u8, // 0 = progreso, 1 = timeout pendiente, 2 = fin
}

/// Construir la respuesta SSE de progreso (expuesta para pruebas unitarias).
pub fn progress_sse_response(
    cache: Arc<dyn CacheService>,
    key: String,
    album: bool,
    max_seconds: f64,
    poll_interval: Duration,
) -> Response {
    let poll_secs = poll_interval.as_secs_f64();
    let initial = SseState {
        cache,
        key,
        album,
        elapsed: 0.0,
        first: true,
        phase: 0,
    };
    let stream = futures::stream::unfold(initial, move |mut st| async move {
        if st.phase == 2 {
            return None;
        }
        if st.phase == 1 {
            let timeout = json!({"status": "error", "error": "timeout"});
            let bytes = Bytes::from(format!("data: {timeout}\n\n"));
            st.phase = 2;
            return Some((Ok::<Bytes, std::io::Error>(bytes), st));
        }
        if !st.first {
            tokio::time::sleep(poll_interval).await;
            st.elapsed += poll_secs;
        }
        st.first = false;
        let progress = read_progress(&st.cache, &st.key, st.album).await;
        let bytes = sse_event(&progress);
        let terminal = progress.status == "done" || progress.status == "error";
        st.phase = if terminal {
            2
        } else if st.elapsed >= max_seconds {
            1
        } else {
            0
        };
        Some((Ok(bytes), st))
    });
    let mut response = Response::new(Body::from_stream(stream));
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/event-stream"),
    );
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    headers.insert(
        header::CONTENT_ENCODING,
        HeaderValue::from_static("identity"),
    );
    headers.insert("X-Accel-Buffering", HeaderValue::from_static("no"));
    response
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
