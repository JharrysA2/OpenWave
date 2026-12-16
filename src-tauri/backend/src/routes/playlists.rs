//! Rutas de playlists (Ola B stub).

use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use serde_json::{json, Value};

use crate::routes::ok_json;
use crate::security::{parse_json_body, ApiResult};
use crate::state::AppState;
use crate::utils::{enrich_local_flags, require_valid_video_id};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/playlists", get(list_playlists).post(create_playlist))
        .route("/playlists/import", post(import_playlists))
        .route(
            "/playlists/{pid}",
            put(update_playlist).delete(delete_playlist),
        )
        .route(
            "/playlists/{pid}/songs",
            get(get_playlist_songs).post(add_to_playlist),
        )
        .route(
            "/playlists/{pid}/songs/{video_id}",
            delete(remove_from_playlist),
        )
        .route("/playlists/{pid}/reorder", post(reorder_playlist))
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

async fn list_playlists(State(state): State<AppState>) -> ApiResult<Json<Value>> {
    ok_json(state.db().list_playlists().await?)
}

async fn create_playlist(State(state): State<AppState>, body: Bytes) -> ApiResult<Json<Value>> {
    let parsed = parse_json_body(&body)?;
    let name = parsed
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("Nueva playlist");
    let color = parsed.get("color").and_then(Value::as_str);
    let cover = parsed.get("cover").and_then(Value::as_str);
    ok_json(state.db().create_playlist(name, color, cover).await?)
}

async fn import_playlists(State(state): State<AppState>, body: Bytes) -> ApiResult<Json<Value>> {
    let parsed = parse_json_body(&body)?;
    let playlists = parsed
        .get("playlists")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let restored = state.db().import_playlists(&playlists).await?;
    Ok(Json(json!({ "ok": true, "restored": restored })))
}

/// Campo opcional trivalente: ausente (`None`), `null` explícito
/// (`Some(None)`) o cadena (`Some(Some(texto))`). Un `null` limpia el valor,
/// igual que el PUT del backend Python.
fn optional_string_field<'a>(body: &'a Value, key: &str) -> Option<Option<&'a str>> {
    match body.get(key) {
        None => None,
        Some(Value::Null) => Some(None),
        Some(Value::String(texto)) => Some(Some(texto.as_str())),
        Some(_) => Some(None),
    }
}

async fn update_playlist(
    State(state): State<AppState>,
    Path(pid): Path<i64>,
    body: Bytes,
) -> ApiResult<Json<Value>> {
    let parsed = parse_json_body(&body)?;
    let name = parsed.get("name").and_then(Value::as_str);
    let color = optional_string_field(&parsed, "color");
    let cover = optional_string_field(&parsed, "cover");
    state
        .db()
        .update_playlist_fields(pid, name.map(Some), color, cover)
        .await?;
    Ok(Json(json!({ "ok": true })))
}

async fn delete_playlist(
    State(state): State<AppState>,
    Path(pid): Path<i64>,
) -> ApiResult<Json<Value>> {
    state.db().delete_playlist(pid).await?;
    Ok(Json(json!({ "ok": true })))
}

async fn get_playlist_songs(
    State(state): State<AppState>,
    Path(pid): Path<i64>,
) -> ApiResult<Json<Value>> {
    let songs = state.db().get_playlist_songs(pid).await?;
    let mut values = serde_json::to_value(songs)
        .map_err(|e| crate::security::AppError::internal(format!("playlist songs: {e}")))?
        .as_array()
        .cloned()
        .unwrap_or_default();
    enrich_local_flags(&mut values, &state.config);
    Ok(Json(Value::Array(values)))
}

async fn add_to_playlist(
    State(state): State<AppState>,
    Path(pid): Path<i64>,
    body: Bytes,
) -> ApiResult<Json<Value>> {
    let parsed = parse_json_body(&body)?;
    let video_ids = string_array(&parsed, "videoIds");
    for vid in &video_ids {
        require_valid_video_id(vid)?;
    }
    let songs = parsed
        .get("songs")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    state
        .db()
        .add_playlist_songs(pid, &video_ids, &songs)
        .await?;
    Ok(Json(json!({ "ok": true })))
}

async fn remove_from_playlist(
    State(state): State<AppState>,
    Path((pid, video_id)): Path<(i64, String)>,
) -> ApiResult<Json<Value>> {
    require_valid_video_id(&video_id)?;
    state.db().remove_playlist_song(pid, &video_id).await?;
    Ok(Json(json!({ "ok": true })))
}

async fn reorder_playlist(
    State(state): State<AppState>,
    Path(pid): Path<i64>,
    body: Bytes,
) -> ApiResult<Json<Value>> {
    let parsed = parse_json_body(&body)?;
    let video_ids = string_array(&parsed, "videoIds");
    state.db().reorder_playlist(pid, &video_ids).await?;
    Ok(Json(json!({ "ok": true })))
}
