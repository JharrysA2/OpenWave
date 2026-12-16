//! Rutas de vídeo de fondo de la pantalla de letras.
//!
//! Implementa `POST /video/prepare/{video_id}`, el SSE
//! `GET /video/progress/{video_id}`, `GET /video/status/{video_id}`,
//! `GET /video/file/{video_id}`, `GET /videos`, `DELETE /video/{video_id}` y
//! `DELETE /videos` con la misma semántica que el backend Python.

use std::io;
use std::path::Path as FsPath;
use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::extract::{Path, RawQuery, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Json, Router};
use bytes::Bytes;
use futures::stream;
use serde_json::{json, Value};

use crate::contracts::{CacheService, Progress};
use crate::range::range_file_response;
use crate::routes::{query_optional_usize, query_param};
use crate::security::{ApiResult, AppError};
use crate::state::AppState;
use crate::utils::require_valid_video_id;

/// Tope del SSE de progreso: un vídeo grande tarda más que un MP3, pero no
/// puede quedar abierto para siempre (spinner infinito si yt-dlp se cuelga).
const SSE_MAX_SECONDS: f64 = 900.0;
const SSE_POLL_INTERVAL: Duration = Duration::from_millis(500);

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/video/prepare/{video_id}", post(prepare_background_video))
        .route("/video/progress/{video_id}", get(video_progress))
        .route("/video/status/{video_id}", get(video_status))
        .route("/video/file/{video_id}", get(video_file))
        .route("/video/{video_id}", axum::routing::delete(video_delete))
        .route("/videos", get(list_videos).delete(clear_videos))
}

fn parse_oficial(raw: Option<&str>) -> bool {
    query_param(raw, "oficial")
        .and_then(|v| v.parse::<i64>().ok())
        .map(|v| v != 0)
        .unwrap_or(true)
}

fn parse_max_alto(raw: Option<&str>) -> ApiResult<Option<u32>> {
    Ok(query_optional_usize(raw, "max_alto")?.map(|v| u32::try_from(v).unwrap_or(u32::MAX)))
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

    // Abrir/cerrar Letras rápido no debe lanzar otra descarga: si ya hay una
    // preparación en marcha, se responde «already» y la pantalla sigue el SSE.
    let en_curso = match state.cache().video_progress(&video_id).await {
        Ok(progress) => progress,
        Err(err) if err.status == StatusCode::NOT_IMPLEMENTED => {
            // Conserva el contexto de la operación si la caché aún no está
            // implementada en un entorno de pruebas del esqueleto.
            return Err(AppError::new(
                StatusCode::NOT_IMPLEMENTED.as_u16(),
                format!("video_background.quality_sufficient: {}", err.detail),
            ));
        }
        Err(err) => return Err(err),
    };
    if let Some(en_curso) = en_curso {
        if en_curso.status == "downloading" || en_curso.status == "muxing" {
            return Ok(Json(json!({ "ok": true, "already": true })));
        }
    }

    // El progreso se limpia ANTES de lanzar la tarea: si el SSE se conecta
    // justo después no debe leer el estado de un intento anterior.
    state
        .cache()
        .set_video_progress(
            &video_id,
            Progress {
                status: "downloading".to_string(),
                progress: 0.0,
                ..Progress::default()
            },
        )
        .await?;

    let bg_state = state.clone();
    let vid = video_id.clone();
    tokio::spawn(async move {
        let resultado = bg_state
            .video_background()
            .prepare_video(&vid, use_official, max_alto)
            .await;
        if let Err(err) = resultado {
            let _ = bg_state
                .cache()
                .set_video_progress(
                    &vid,
                    Progress {
                        status: "error".to_string(),
                        progress: 0.0,
                        error: Some(err.detail.clone()),
                        ..Progress::default()
                    },
                )
                .await;
        }
    });
    Ok(Json(json!({ "ok": true })))
}

#[derive(Clone)]
struct SseState {
    cache: Arc<dyn CacheService>,
    video_id: String,
    elapsed: f64,
    poll: Duration,
    max_seconds: f64,
    /// 0 = normal, 1 = emitir timeout y cerrar, 2 = fin.
    fase: u8,
}

fn sse_data_frame(valor: &Value) -> Result<Bytes, io::Error> {
    let texto = serde_json::to_string(valor)
        .unwrap_or_else(|_| "{\"status\":\"error\",\"progress\":0,\"error\":\"serialize\"}".into());
    Ok(Bytes::from(format!("data: {texto}\n\n")))
}

async fn sse_step(state: SseState) -> Option<(Result<Bytes, io::Error>, SseState)> {
    match state.fase {
        2 => None,
        1 => {
            let frame = sse_data_frame(&json!({
                "status": "error",
                "progress": 0,
                "error": "timeout",
            }));
            let mut siguiente = state;
            siguiente.fase = 2;
            Some((frame, siguiente))
        }
        _ => match state.cache.video_progress(&state.video_id).await {
            Err(err) => {
                let frame = sse_data_frame(&json!({
                    "status": "error",
                    "progress": 0,
                    "error": err.detail,
                }));
                let mut siguiente = state;
                siguiente.fase = 2;
                Some((frame, siguiente))
            }
            Ok(None) => {
                let frame = sse_data_frame(&json!({
                    "status": "error",
                    "progress": 0,
                    "error": "not_started",
                }));
                let mut siguiente = state;
                siguiente.fase = 2;
                Some((frame, siguiente))
            }
            Ok(Some(progress)) => {
                let frame = match serde_json::to_value(&progress) {
                    Ok(valor) => sse_data_frame(&valor),
                    Err(err) => sse_data_frame(&json!({
                        "status": "error",
                        "progress": 0,
                        "error": err.to_string(),
                    })),
                };
                let terminal = matches!(progress.status.as_str(), "done" | "error" | "sin_video");
                let mut siguiente = state.clone();
                if terminal {
                    siguiente.fase = 2;
                } else if state.elapsed >= state.max_seconds {
                    siguiente.fase = 1;
                } else {
                    tokio::time::sleep(state.poll).await;
                    siguiente.elapsed = state.elapsed + state.poll.as_secs_f64();
                    siguiente.fase = 0;
                }
                Some((frame, siguiente))
            }
        },
    }
}

fn sse_response(cache: Arc<dyn CacheService>, video_id: String) -> Response {
    let estado = SseState {
        cache,
        video_id,
        elapsed: 0.0,
        poll: SSE_POLL_INTERVAL,
        max_seconds: SSE_MAX_SECONDS,
        fase: 0,
    };
    sse_response_with(estado)
}

fn sse_response_with(estado: SseState) -> Response {
    let stream = stream::unfold(estado, sse_step);
    let body = Body::from_stream(stream);
    let mut response = Response::new(body);
    *response.status_mut() = StatusCode::OK;
    response
        .headers_mut()
        .insert(header::CONTENT_TYPE, "text/event-stream".parse().unwrap());
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, "no-cache".parse().unwrap());
    // GZipMiddleware retenía los frames SSE pequeños; identity lo evita.
    response
        .headers_mut()
        .insert(header::CONTENT_ENCODING, "identity".parse().unwrap());
    response
        .headers_mut()
        .insert("X-Accel-Buffering", "no".parse().unwrap());
    response
}

async fn video_progress(
    State(state): State<AppState>,
    Path(video_id): Path<String>,
) -> ApiResult<Response> {
    require_valid_video_id(&video_id)?;
    Ok(sse_response(state.cache(), video_id))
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
        .ok_or_else(|| crate::security::AppError::not_found("Vídeo no preparado"))?;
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
    let canciones = match state.db().get_song_metadata_map().await {
        Ok(mapa) => mapa,
        Err(err) => {
            tracing::warn!("/videos: no se pudo leer la metadata de canciones: {err}");
            Default::default()
        }
    };
    let mut items = Vec::with_capacity(videos.len());
    for video in &videos {
        let mut item = serde_json::to_value(video).unwrap_or(Value::Null);
        if let Some(obj) = item.as_object_mut() {
            let (titulo, artista) = canciones
                .get(&video.video_id)
                .cloned()
                .map(|(t, a)| (Value::String(t), Value::String(a)))
                .unwrap_or((Value::Null, Value::Null));
            obj.insert("title".to_string(), titulo);
            obj.insert("artist".to_string(), artista);
        } else {
            item = json!({
                "videoId": video.video_id,
                "size": video.size,
                "date": video.date,
                "quality": video.quality,
                "title": canciones.get(&video.video_id).map(|(t, _)| t),
                "artist": canciones.get(&video.video_id).map(|(_, a)| a),
            });
        }
        items.push(item);
    }
    Ok(Json(json!({
        "videos": items,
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

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use std::collections::HashMap;
    use std::sync::Mutex;

    struct CacheSseMock {
        progress: Mutex<HashMap<String, Progress>>,
    }

    #[async_trait]
    impl CacheService for CacheSseMock {
        async fn api_get(&self, _key: &str, _ttl: Option<Duration>) -> ApiResult<Option<Value>> {
            Err(crate::security::AppError::unimplemented("no"))
        }
        async fn api_set(
            &self,
            _key: &str,
            _value: Value,
            _ttl: Option<Duration>,
        ) -> ApiResult<()> {
            Err(crate::security::AppError::unimplemented("no"))
        }
        async fn api_delete(&self, _key: &str) -> ApiResult<()> {
            Err(crate::security::AppError::unimplemented("no"))
        }
        async fn get_cached_url(
            &self,
            _key: &str,
        ) -> ApiResult<Option<crate::contracts::CachedUrl>> {
            Err(crate::security::AppError::unimplemented("no"))
        }
        async fn cache_url(
            &self,
            _key: &str,
            _url: &str,
            _headers: std::collections::BTreeMap<String, String>,
        ) -> ApiResult<()> {
            Err(crate::security::AppError::unimplemented("no"))
        }
        async fn invalidate_cached_url(&self, _key: &str) -> ApiResult<()> {
            Err(crate::security::AppError::unimplemented("no"))
        }
        async fn download_progress(&self, _key: &str) -> ApiResult<Option<Progress>> {
            Err(crate::security::AppError::unimplemented("no"))
        }
        async fn set_download_progress(&self, _key: &str, _progress: Progress) -> ApiResult<()> {
            Err(crate::security::AppError::unimplemented("no"))
        }
        async fn video_progress(&self, video_id: &str) -> ApiResult<Option<Progress>> {
            Ok(self.progress.lock().unwrap().get(video_id).cloned())
        }
        async fn set_video_progress(&self, video_id: &str, progress: Progress) -> ApiResult<()> {
            self.progress
                .lock()
                .unwrap()
                .insert(video_id.to_string(), progress);
            Ok(())
        }
        async fn clear_video_progress(&self, video_id: Option<&str>) -> ApiResult<()> {
            let mut map = self.progress.lock().unwrap();
            match video_id {
                Some(id) => {
                    map.remove(id);
                }
                None => map.clear(),
            }
            Ok(())
        }
        async fn stats(&self) -> ApiResult<crate::contracts::CacheStats> {
            Err(crate::security::AppError::unimplemented("no"))
        }
        async fn clear_all(&self) -> ApiResult<crate::contracts::CacheClearResult> {
            Err(crate::security::AppError::unimplemented("no"))
        }
    }

    #[tokio::test]
    async fn sse_emite_done_y_cierra() {
        let cache = Arc::new(CacheSseMock {
            progress: Mutex::new(HashMap::from([(
                "vid".to_string(),
                Progress {
                    status: "done".to_string(),
                    progress: 100.0,
                    ..Progress::default()
                },
            )])),
        });
        let estado = SseState {
            cache,
            video_id: "vid".to_string(),
            elapsed: 0.0,
            poll: Duration::from_millis(1),
            max_seconds: 900.0,
            fase: 0,
        };
        let response = sse_response_with(estado);
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        let texto = String::from_utf8_lossy(&body);
        assert_eq!(texto.matches("data:").count(), 1);
        assert!(texto.contains("\"status\":\"done\""));
    }

    #[tokio::test]
    async fn sse_timeout_emite_error_tras_progreso() {
        let cache = Arc::new(CacheSseMock {
            progress: Mutex::new(HashMap::from([(
                "hang".to_string(),
                Progress {
                    status: "downloading".to_string(),
                    progress: 10.0,
                    ..Progress::default()
                },
            )])),
        });
        let estado = SseState {
            cache,
            video_id: "hang".to_string(),
            elapsed: 0.0,
            poll: Duration::from_millis(1),
            max_seconds: 0.0,
            fase: 0,
        };
        let response = sse_response_with(estado);
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        let texto = String::from_utf8_lossy(&body);
        assert!(texto.contains("\"status\":\"downloading\""));
        assert!(texto.contains("\"error\":\"timeout\""));
    }

    #[tokio::test]
    async fn sse_sin_progreso_cierra_con_not_started() {
        let cache = Arc::new(CacheSseMock {
            progress: Mutex::new(HashMap::new()),
        });
        let estado = SseState {
            cache,
            video_id: "nunca".to_string(),
            elapsed: 0.0,
            poll: Duration::from_millis(1),
            max_seconds: 900.0,
            fase: 0,
        };
        let response = sse_response_with(estado);
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        let texto = String::from_utf8_lossy(&body);
        assert!(texto.contains("\"error\":\"not_started\""));
    }
}
