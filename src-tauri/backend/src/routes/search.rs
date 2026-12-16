//! Rutas de búsqueda, tendencias y home (Ola B stub).

use std::time::Duration;

use axum::extract::{RawQuery, State};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::{json, Value};

use crate::routes::{query_param, query_usize};
use crate::security::{ApiResult, AppError};
use crate::state::AppState;
use crate::utils::enrich_local_flags;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/search", get(search))
        .route("/search/videos", get(search_videos))
        .route("/trending", get(trending))
        .route("/home/quick-picks", get(home_quick_picks))
        .route("/home/for-you", get(home_for_you))
        .route("/home/albums", get(home_albums))
        .route("/home/trending-fixed", get(home_trending_fixed))
}

async fn search(State(state): State<AppState>, RawQuery(raw): RawQuery) -> ApiResult<Json<Value>> {
    let q = query_param(raw.as_deref(), "q")
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
        .ok_or_else(|| AppError::bad_request("Query parameter 'q' is required"))?;
    let limit = query_usize(raw.as_deref(), "limit", 25, 1, Some(100))?;
    Ok(Json(state.ytmusic().search(&q, limit).await?))
}

async fn search_videos(
    State(state): State<AppState>,
    RawQuery(raw): RawQuery,
) -> ApiResult<Json<Value>> {
    let q = query_param(raw.as_deref(), "q")
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
        .ok_or_else(|| AppError::bad_request("Query parameter 'q' is required"))?;
    let limit = query_usize(raw.as_deref(), "limit", 25, 1, Some(100))?;
    Ok(Json(state.ytmusic().search_videos(&q, limit).await?))
}

async fn trending(
    State(state): State<AppState>,
    RawQuery(raw): RawQuery,
) -> ApiResult<Json<Value>> {
    let country = query_param(raw.as_deref(), "country").unwrap_or_else(|| "US".to_string());
    let songs = state.ytmusic().get_chart_songs(Some(&country), 25).await?;
    Ok(Json(json!({ "results": songs })))
}

async fn home_quick_picks(State(state): State<AppState>) -> ApiResult<Json<Value>> {
    let items = state.db().get_recent_history(60).await?;
    let mut values = serde_json::to_value(items)
        .map_err(|e| AppError::internal(format!("quick-picks: {e}")))?
        .as_array()
        .cloned()
        .unwrap_or_default();
    values.truncate(20);
    enrich_local_flags(&mut values, &state.config);
    Ok(Json(json!({ "results": values })))
}

async fn home_for_you(State(state): State<AppState>) -> ApiResult<Json<Value>> {
    if let Some(cached) = state
        .cache()
        .api_get("home:for-you", Some(Duration::from_secs(90)))
        .await?
    {
        return Ok(Json(json!({ "results": cached })));
    }
    let items = state.db().get_recent_history(25).await?;
    let mut values = serde_json::to_value(items)
        .map_err(|e| AppError::internal(format!("for-you: {e}")))?
        .as_array()
        .cloned()
        .unwrap_or_default();
    enrich_local_flags(&mut values, &state.config);
    if !values.is_empty() {
        state
            .cache()
            .api_set(
                "home:for-you",
                Value::Array(values.clone()),
                Some(Duration::from_secs(90)),
            )
            .await?;
    }
    Ok(Json(json!({ "results": values })))
}

async fn home_albums(State(state): State<AppState>) -> ApiResult<Json<Value>> {
    if let Some(cached) = state
        .cache()
        .api_get("home:albums", Some(Duration::from_secs(600)))
        .await?
    {
        return Ok(Json(json!({ "results": cached })));
    }
    let artists = state.db().get_top_artists(8).await?;
    let mut albums = Vec::new();
    for artist in artists.into_iter().take(6) {
        let primary = artist
            .split(',')
            .next()
            .unwrap_or(&artist)
            .trim()
            .to_string();
        if primary.is_empty() {
            continue;
        }
        if let Ok(mut hits) = state.ytmusic().search_raw(&primary, "albums", 4).await {
            albums.append(&mut hits);
            if albums.len() >= 20 {
                break;
            }
        }
    }
    albums.truncate(20);
    if !albums.is_empty() {
        state
            .cache()
            .api_set(
                "home:albums",
                Value::Array(albums.clone()),
                Some(Duration::from_secs(600)),
            )
            .await?;
    }
    Ok(Json(json!({ "results": albums })))
}

async fn home_trending_fixed(State(state): State<AppState>) -> ApiResult<Json<Value>> {
    let songs = state.ytmusic().get_chart_songs(None, 30).await?;
    if !songs.is_empty() {
        state
            .cache()
            .api_set(
                "trending",
                Value::Array(songs.clone()),
                Some(Duration::from_secs(1800)),
            )
            .await?;
    }
    Ok(Json(json!({ "results": songs })))
}
