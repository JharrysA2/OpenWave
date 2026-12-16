//! Rutas de letras: `GET /lyrics/{video_id}`, `GET /lyrics/search` y
//! `GET /lyrics/local/{video_id}`.

use axum::extract::{Path, RawQuery, State};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::Value;

use crate::routes::query_param;
use crate::security::ApiResult;
use crate::state::AppState;
use crate::utils::require_valid_video_id;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/lyrics/local/{video_id}", get(lyrics_local))
        .route("/lyrics/search", get(lyrics_search))
        .route("/lyrics/{video_id}", get(lyrics_get))
}

/// Letras locales (`.lrc`) de una canción descargada.
async fn lyrics_local(
    State(state): State<AppState>,
    Path(video_id): Path<String>,
) -> ApiResult<Json<Value>> {
    require_valid_video_id(&video_id)?;
    Ok(Json(state.lyrics().get_local_lyrics(&video_id).await?))
}

/// Buscar letras; si `sources` viene separado por comas intenta en orden
/// hasta que una fuente devuelva resultados.
async fn lyrics_search(
    State(state): State<AppState>,
    RawQuery(raw): RawQuery,
) -> ApiResult<Json<Value>> {
    let title = query_param(raw.as_deref(), "title").unwrap_or_default();
    let artist = query_param(raw.as_deref(), "artist").unwrap_or_default();
    let source = query_param(raw.as_deref(), "source").unwrap_or_else(|| "lrclib".into());
    let sources = query_param(raw.as_deref(), "sources").unwrap_or_default();
    let result = if !sources.is_empty() {
        state
            .lyrics()
            .search_lyrics_multi(&title, &artist, &sources)
            .await?
    } else {
        state
            .lyrics()
            .search_lyrics(&title, &artist, &source)
            .await?
    };
    Ok(Json(result))
}

/// Auto-fetch de letras con fallback local → LRCLib → YTMusic.
async fn lyrics_get(
    State(state): State<AppState>,
    Path(video_id): Path<String>,
    RawQuery(raw): RawQuery,
) -> ApiResult<Json<Value>> {
    require_valid_video_id(&video_id)?;
    let title = query_param(raw.as_deref(), "title").unwrap_or_default();
    let artist = query_param(raw.as_deref(), "artist").unwrap_or_default();
    Ok(Json(
        state
            .lyrics()
            .get_lyrics(&video_id, &title, &artist)
            .await?,
    ))
}
