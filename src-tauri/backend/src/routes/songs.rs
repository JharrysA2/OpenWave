//! Rutas de canciones, álbumes, artistas y cola (paridad con
//! `backend/routes/songs.py`): caché con TTL por endpoint, dedupe de
//! peticiones concurrentes, degradación a formas vacías y rotación/rerank de
//! la cola en cada petición.

use std::collections::HashSet;
use std::time::Duration;

use axum::body::Bytes;
use axum::extract::{Path, RawQuery, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use rand::Rng;
use serde_json::{json, Value};

use crate::contracts::FeedbackRequest;
use crate::routes::{query_param, query_usize};
use crate::security::{parse_json_body, ApiResult, AppError};
use crate::state::AppState;
use crate::utils::{json_truthy, require_valid_video_id, singleflight};

const TTL_1H: Duration = Duration::from_secs(3600);
const TTL_30M: Duration = Duration::from_secs(1800);
const TTL_10M: Duration = Duration::from_secs(600);

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/song/album/{video_id}", get(get_song_album))
        .route("/album/{browse_id}", get(get_album))
        .route("/artist/{browse_id}", get(get_artist))
        .route("/artist/{browse_id}/albums", get(get_artist_albums))
        .route("/artist/{browse_id}/songs", get(get_artist_songs))
        .route("/song/details/{video_id}", get(song_details))
        .route("/artist/related/{browse_id}", get(get_related_artists))
        .route("/queue/feedback", post(record_feedback))
        .route("/queue/{video_id}", get(get_queue))
}

async fn cache_get(state: &AppState, key: &str, ttl: Duration) -> ApiResult<Option<Value>> {
    let value = state.cache().api_get(key, Some(ttl)).await?;
    Ok(value.filter(json_truthy))
}

async fn cache_set(state: &AppState, key: &str, value: Value, ttl: Duration) -> ApiResult<()> {
    state.cache().api_set(key, value, Some(ttl)).await
}

async fn get_song_album(
    State(state): State<AppState>,
    Path(video_id): Path<String>,
) -> ApiResult<Json<Value>> {
    require_valid_video_id(&video_id)?;
    let key = format!("song_album:{video_id}");
    if let Some(cached) = cache_get(&state, &key, TTL_1H).await? {
        return Ok(Json(cached));
    }
    let value = singleflight(&format!("sf:{key}"), || async {
        if let Some(cached) = cache_get(&state, &key, TTL_1H).await? {
            return Ok::<Value, AppError>(cached);
        }
        match state.ytmusic().get_song_album(&video_id).await {
            Ok(value) => {
                let has_error = value.get("error").is_some();
                if !has_error && json_truthy(&value) {
                    cache_set(&state, &key, value.clone(), TTL_1H).await?;
                }
                Ok(value)
            }
            Err(e) => {
                tracing::warn!("song album {}: {}", video_id, e.detail);
                Ok(json!({"error": "get_song_failed"}))
            }
        }
    })
    .await?;
    Ok(Json(value))
}

async fn get_album(
    State(state): State<AppState>,
    Path(browse_id): Path<String>,
) -> ApiResult<Json<Value>> {
    let key = format!("album:{browse_id}");
    if let Some(cached) = cache_get(&state, &key, TTL_1H).await? {
        return Ok(Json(cached));
    }
    let value = singleflight(&format!("sf:{key}"), || async {
        if let Some(cached) = cache_get(&state, &key, TTL_1H).await? {
            return Ok::<Value, AppError>(cached);
        }
        match state.ytmusic().get_album(&browse_id).await {
            Ok(value) => {
                if json_truthy(&value) {
                    cache_set(&state, &key, value.clone(), TTL_1H).await?;
                }
                Ok(value)
            }
            Err(e) => {
                tracing::warn!("album {}: {}", browse_id, e.detail);
                Ok(json!({"tracks": [], "title": "", "artist": ""}))
            }
        }
    })
    .await?;
    Ok(Json(value))
}

async fn get_artist(
    State(state): State<AppState>,
    Path(browse_id): Path<String>,
) -> ApiResult<Json<Value>> {
    let key = format!("artist:{browse_id}");
    if let Some(cached) = cache_get(&state, &key, TTL_30M).await? {
        return Ok(Json(cached));
    }
    let value = singleflight(&format!("sf:{key}"), || async {
        if let Some(cached) = cache_get(&state, &key, TTL_30M).await? {
            return Ok::<Value, AppError>(cached);
        }
        match state.ytmusic().get_artist(&browse_id).await {
            Ok(value) => {
                if json_truthy(&value) {
                    cache_set(&state, &key, value.clone(), TTL_30M).await?;
                }
                Ok(value)
            }
            Err(e) => {
                tracing::warn!("artist {}: {}", browse_id, e.detail);
                Ok(json!({
                    "browseId": browse_id,
                    "name": "",
                    "subscribers": "",
                    "views": "",
                    "description": "",
                    "thumbnail": "",
                    "thumbnails": [],
                    "songs": [],
                    "albums": [],
                    "singles": [],
                }))
            }
        }
    })
    .await?;
    Ok(Json(value))
}

async fn get_artist_albums(
    State(state): State<AppState>,
    Path(browse_id): Path<String>,
) -> ApiResult<Json<Value>> {
    let key = format!("artist_albums:{browse_id}");
    if let Some(cached) = cache_get(&state, &key, TTL_1H).await? {
        return Ok(Json(cached));
    }
    let value = singleflight(&format!("sf:{key}"), || async {
        if let Some(cached) = cache_get(&state, &key, TTL_1H).await? {
            return Ok::<Value, AppError>(cached);
        }
        match state.ytmusic().get_artist_albums(&browse_id).await {
            Ok(value) => {
                if json_truthy(&value) {
                    cache_set(&state, &key, value.clone(), TTL_1H).await?;
                }
                Ok(value)
            }
            Err(e) => {
                tracing::warn!("artist albums {}: {}", browse_id, e.detail);
                Ok(json!({"albums": [], "singles": []}))
            }
        }
    })
    .await?;
    Ok(Json(value))
}

async fn get_artist_songs(
    State(state): State<AppState>,
    Path(browse_id): Path<String>,
) -> ApiResult<Json<Value>> {
    let key = format!("artist_songs:{browse_id}");
    if let Some(cached) = cache_get(&state, &key, TTL_1H).await? {
        return Ok(Json(cached));
    }
    let value = singleflight(&format!("sf:{key}"), || async {
        if let Some(cached) = cache_get(&state, &key, TTL_1H).await? {
            return Ok::<Value, AppError>(cached);
        }
        match state.ytmusic().get_artist_songs(&browse_id).await {
            Ok(value) => {
                let has_songs = value
                    .get("songs")
                    .and_then(Value::as_array)
                    .map(|a| !a.is_empty())
                    .unwrap_or(false);
                if has_songs {
                    cache_set(&state, &key, value.clone(), TTL_1H).await?;
                }
                Ok(value)
            }
            Err(e) => {
                tracing::warn!("artist songs {}: {}", browse_id, e.detail);
                Ok(json!({"name": "", "songs": []}))
            }
        }
    })
    .await?;
    Ok(Json(value))
}

async fn song_details(
    State(state): State<AppState>,
    Path(video_id): Path<String>,
) -> ApiResult<Json<Value>> {
    require_valid_video_id(&video_id)?;
    let key = format!("details:{video_id}");
    if let Some(cached) = cache_get(&state, &key, TTL_1H).await? {
        return Ok(Json(cached));
    }
    let value = singleflight(&format!("sf:{key}"), || async {
        if let Some(cached) = cache_get(&state, &key, TTL_1H).await? {
            return Ok::<Value, AppError>(cached);
        }
        match state.ytmusic().get_song_details(&video_id).await {
            Ok(value) => {
                if json_truthy(&value) {
                    cache_set(&state, &key, value.clone(), TTL_1H).await?;
                }
                Ok(value)
            }
            Err(e) => {
                tracing::warn!("song details {}: {}", video_id, e.detail);
                Ok(json!({"videoId": video_id}))
            }
        }
    })
    .await?;
    Ok(Json(value))
}

async fn get_related_artists(
    State(state): State<AppState>,
    Path(browse_id): Path<String>,
) -> ApiResult<Json<Value>> {
    let key = format!("artist_related:{browse_id}");
    if let Some(cached) = state.cache().api_get(&key, Some(TTL_1H)).await? {
        if json_truthy(&cached) {
            if cached.is_array() {
                return Ok(Json(json!({"results": cached})));
            }
            if cached.get("results").is_some() {
                return Ok(Json(cached));
            }
        }
    }
    let value = singleflight(&format!("sf:{key}"), || async {
        if let Some(cached) = state.cache().api_get(&key, Some(TTL_1H)).await? {
            if json_truthy(&cached) {
                if cached.is_array() {
                    return Ok::<Value, AppError>(json!({"results": cached}));
                }
                if cached.get("results").is_some() {
                    return Ok(cached);
                }
            }
        }
        match state.ytmusic().get_related_artists(&browse_id).await {
            Ok(value) => {
                let results = value
                    .get("results")
                    .cloned()
                    .unwrap_or_else(|| Value::Array(Vec::new()));
                if json_truthy(&results) {
                    cache_set(&state, &key, results.clone(), TTL_1H).await?;
                }
                Ok(json!({"results": results}))
            }
            Err(e) => {
                tracing::warn!("artist related {}: {}", browse_id, e.detail);
                Ok(json!({"results": []}))
            }
        }
    })
    .await?;
    Ok(Json(value))
}

async fn record_feedback(State(state): State<AppState>, body: Bytes) -> ApiResult<Json<Value>> {
    let parsed = parse_json_body(&body)?;
    let data: FeedbackRequest = serde_json::from_value(parsed)
        .map_err(|e| AppError::bad_request(format!("Feedback inválido: {e}")))?;
    state
        .db()
        .record_feedback(&data.video_id, &data.action, &data.artist, &data.title)
        .await?;
    if matches!(data.action.as_str(), "like" | "unlike") {
        let rating = if data.action == "like" {
            "LIKE"
        } else {
            "INDIFFERENT"
        };
        let _ = state.ytmusic().rate_song(&data.video_id, rating).await;
    }
    Ok(Json(json!({ "ok": true })))
}

fn rotate_fresh(tracks: Vec<Value>) -> Vec<Value> {
    if tracks.len() < 2 {
        return tracks;
    }
    let offset = rand::thread_rng().gen_range(0..tracks.len());
    if offset == 0 {
        return tracks;
    }
    let mut rotated = tracks;
    rotated.rotate_left(offset);
    rotated
}

async fn rerank_by_artist(tracks: &mut Vec<Value>, artist_name: Option<&str>, state: &AppState) {
    let Some(name) = artist_name.map(str::trim).filter(|s| !s.is_empty()) else {
        return;
    };
    let current_artists: HashSet<String> = name
        .split(',')
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    if current_artists.is_empty() || tracks.is_empty() {
        return;
    }
    let mut matches = Vec::new();
    let mut others = Vec::new();
    for t in tracks.drain(..) {
        let track_artist = t
            .get("artist")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_lowercase();
        let track_artists: HashSet<String> = track_artist
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        if !track_artists.is_disjoint(&current_artists) {
            matches.push(t);
        } else {
            others.push(t);
        }
    }
    if !others.is_empty() {
        let mut seen = HashSet::new();
        let names: Vec<String> = others
            .iter()
            .filter_map(|t| {
                t.get("artist")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(ToOwned::to_owned)
            })
            .filter(|s| seen.insert(s.clone()))
            .collect();
        if !names.is_empty() {
            if let Ok(scores) = state.db().get_artist_feedback_scores(&names).await {
                others.sort_by(|a, b| {
                    let sa = a
                        .get("artist")
                        .and_then(Value::as_str)
                        .and_then(|s| scores.get(s).copied())
                        .unwrap_or(0.5);
                    let sb = b
                        .get("artist")
                        .and_then(Value::as_str)
                        .and_then(|s| scores.get(s).copied())
                        .unwrap_or(0.5);
                    sa.partial_cmp(&sb).unwrap_or(std::cmp::Ordering::Equal)
                });
            }
        }
    }
    *tracks = matches;
    tracks.extend(others);
}

fn tracks_from_value(value: Value) -> Vec<Value> {
    match value {
        Value::Array(items) => items,
        Value::Object(map) => map
            .get("tracks")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default(),
        _ => Vec::new(),
    }
}

async fn get_queue(
    State(state): State<AppState>,
    Path(video_id): Path<String>,
    RawQuery(raw): RawQuery,
) -> ApiResult<Json<Value>> {
    require_valid_video_id(&video_id)?;
    let limit = query_usize(raw.as_deref(), "limit", 25, 1, Some(100))?;
    let artist = query_param(raw.as_deref(), "artist");
    let key = format!("queue:{video_id}");
    let mut tracks = if let Some(cached) = cache_get(&state, &key, TTL_10M).await? {
        tracks_from_value(cached)
    } else {
        singleflight(&format!("sf:{key}"), || async {
            if let Some(cached) = cache_get(&state, &key, TTL_10M).await? {
                return Ok::<Vec<Value>, AppError>(tracks_from_value(cached));
            }
            let raw = match state
                .ytmusic()
                .get_queue(&video_id, limit, artist.as_deref())
                .await
            {
                Ok(value) => value,
                Err(e) => {
                    tracing::warn!("queue {}: {}", video_id, e.detail);
                    return Ok(Vec::new());
                }
            };
            let tracks = tracks_from_value(raw);
            if !tracks.is_empty() {
                cache_set(&state, &key, Value::Array(tracks.clone()), TTL_10M).await?;
            }
            Ok(tracks)
        })
        .await?
    };
    tracks = rotate_fresh(tracks);
    rerank_by_artist(&mut tracks, artist.as_deref(), &state).await;
    Ok(Json(json!({ "tracks": tracks })))
}
