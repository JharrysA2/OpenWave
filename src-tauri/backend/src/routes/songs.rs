//! Rutas de canciones, álbumes, artistas y cola (Ola B stub).

use axum::body::Bytes;
use axum::extract::{Path, RawQuery, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{json, Value};

use crate::contracts::FeedbackRequest;
use crate::routes::{query_param, query_usize};
use crate::security::{parse_json_body, ApiResult};
use crate::state::AppState;
use crate::utils::require_valid_video_id;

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

async fn get_song_album(
    State(state): State<AppState>,
    Path(video_id): Path<String>,
) -> ApiResult<Json<Value>> {
    require_valid_video_id(&video_id)?;
    Ok(Json(state.ytmusic().get_song_album(&video_id).await?))
}

async fn get_album(
    State(state): State<AppState>,
    Path(browse_id): Path<String>,
) -> ApiResult<Json<Value>> {
    Ok(Json(state.ytmusic().get_album(&browse_id).await?))
}

async fn get_artist(
    State(state): State<AppState>,
    Path(browse_id): Path<String>,
) -> ApiResult<Json<Value>> {
    Ok(Json(state.ytmusic().get_artist(&browse_id).await?))
}

async fn get_artist_albums(
    State(state): State<AppState>,
    Path(browse_id): Path<String>,
) -> ApiResult<Json<Value>> {
    Ok(Json(state.ytmusic().get_artist_albums(&browse_id).await?))
}

async fn get_artist_songs(
    State(state): State<AppState>,
    Path(browse_id): Path<String>,
) -> ApiResult<Json<Value>> {
    Ok(Json(state.ytmusic().get_artist_songs(&browse_id).await?))
}

async fn song_details(
    State(state): State<AppState>,
    Path(video_id): Path<String>,
) -> ApiResult<Json<Value>> {
    require_valid_video_id(&video_id)?;
    Ok(Json(state.ytmusic().get_song_details(&video_id).await?))
}

async fn get_related_artists(
    State(state): State<AppState>,
    Path(browse_id): Path<String>,
) -> ApiResult<Json<Value>> {
    Ok(Json(state.ytmusic().get_related_artists(&browse_id).await?))
}

async fn record_feedback(State(state): State<AppState>, body: Bytes) -> ApiResult<Json<Value>> {
    let parsed = parse_json_body(&body)?;
    let data: FeedbackRequest = serde_json::from_value(parsed)
        .map_err(|e| crate::security::AppError::bad_request(format!("Feedback inválido: {e}")))?;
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

async fn get_queue(
    State(state): State<AppState>,
    Path(video_id): Path<String>,
    RawQuery(raw): RawQuery,
) -> ApiResult<Json<Value>> {
    require_valid_video_id(&video_id)?;
    let limit = query_usize(raw.as_deref(), "limit", 25, 1, Some(100))?;
    let artist = query_param(raw.as_deref(), "artist");
    Ok(Json(
        state
            .ytmusic()
            .get_queue(&video_id, limit, artist.as_deref())
            .await?,
    ))
}
