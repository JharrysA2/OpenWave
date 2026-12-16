//! Rutas de búsqueda, tendencias y home (paridad con `backend/routes/search.py`).

use std::collections::HashSet;
use std::sync::OnceLock;
use std::time::Duration;

use axum::extract::{RawQuery, State};
use axum::routing::get;
use axum::{Json, Router};
use regex::Regex;
use serde_json::{json, Value};

use crate::contracts::{HistoryItem, RecentPlay};
use crate::routes::{query_param, query_usize};
use crate::security::{ApiResult, AppError};
use crate::state::AppState;
use crate::utils::{
    best_thumb_raw, enrich_local_flags, fmt_song, json_truthy, shuffle, singleflight,
};

const QUICK_PICKS_TTL: Duration = Duration::from_secs(120);
const FOR_YOU_TTL: Duration = Duration::from_secs(90);
const FOR_YOU_WINDOW_HOURS: i64 = 72;
const FOR_YOU_MIN_PLAYS: i64 = 3;
const FOR_YOU_LIMIT: usize = 25;
const HOME_ALBUMS_TTL: Duration = Duration::from_secs(600);
const SEARCH_VIDEOS_TTL: Duration = Duration::from_secs(300);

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

async fn cache_get(state: &AppState, key: &str, ttl: Duration) -> ApiResult<Option<Value>> {
    let value = state.cache().api_get(key, Some(ttl)).await?;
    Ok(value.filter(json_truthy))
}

async fn cache_set(state: &AppState, key: &str, value: Value, ttl: Duration) -> ApiResult<()> {
    state.cache().api_set(key, value, Some(ttl)).await
}

async fn search(State(state): State<AppState>, RawQuery(raw): RawQuery) -> ApiResult<Json<Value>> {
    let q = query_param(raw.as_deref(), "q")
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
        .ok_or_else(|| AppError::bad_request("Query parameter 'q' is required"))?;
    let limit = query_usize(raw.as_deref(), "limit", 25, 1, Some(100))?;
    let key = format!("search2:{q}");
    let ttl = state.config.api_cache_ttl;
    if let Some(cached) = cache_get(&state, &key, ttl).await? {
        return Ok(Json(cached));
    }
    let value = singleflight(&format!("sf:{key}"), || async {
        if let Some(cached) = cache_get(&state, &key, ttl).await? {
            return Ok::<Value, AppError>(cached);
        }
        match state.ytmusic().search(&q, limit).await {
            Ok(value) => {
                if json_truthy(&value) {
                    cache_set(&state, &key, value.clone(), ttl).await?;
                }
                Ok(value)
            }
            Err(e) => {
                tracing::warn!("search {}: {}", q, e.detail);
                Ok(json!({"results": [], "artists": [], "albums": []}))
            }
        }
    })
    .await?;
    Ok(Json(value))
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
    let key = format!("search_videos:{q}");
    let has_results = |v: &Value| -> bool {
        v.get("results")
            .and_then(Value::as_array)
            .map(|a| !a.is_empty())
            .unwrap_or(false)
    };
    if let Some(cached) = state.cache().api_get(&key, Some(SEARCH_VIDEOS_TTL)).await? {
        if has_results(&cached) {
            return Ok(Json(cached));
        }
    }
    let value = singleflight(&format!("sf:{key}"), || async {
        if let Some(cached) = state.cache().api_get(&key, Some(SEARCH_VIDEOS_TTL)).await? {
            if has_results(&cached) {
                return Ok::<Value, AppError>(cached);
            }
        }
        match state.ytmusic().search_videos(&q, limit).await {
            Ok(value) => {
                if has_results(&value) {
                    cache_set(&state, &key, value.clone(), SEARCH_VIDEOS_TTL).await?;
                }
                Ok(value)
            }
            Err(e) => {
                tracing::warn!("search videos {}: {}", q, e.detail);
                Ok(json!({"results": [], "error": e.detail}))
            }
        }
    })
    .await?;
    Ok(Json(value))
}

async fn trending(
    State(state): State<AppState>,
    RawQuery(raw): RawQuery,
) -> ApiResult<Json<Value>> {
    let country = query_param(raw.as_deref(), "country").unwrap_or_else(|| "US".to_string());
    let ttl = state.config.trending_ttl;
    if let Some(cached) = cache_get(&state, "trending", ttl).await? {
        return Ok(Json(json!({"results": cached})));
    }
    let value = singleflight("sf:trending", || async {
        if let Some(cached) = cache_get(&state, "trending", ttl).await? {
            return Ok::<Value, AppError>(json!({"results": cached}));
        }
        let songs = match state.ytmusic().get_chart_songs(Some(&country), 25).await {
            Ok(songs) => songs,
            Err(e) => {
                tracing::warn!("trending {}: {}", country, e.detail);
                match state.ytmusic().get_chart_songs(None, 25).await {
                    Ok(songs) => songs,
                    Err(e2) => {
                        tracing::warn!("trending fallback: {}", e2.detail);
                        Vec::new()
                    }
                }
            }
        };
        if !songs.is_empty() {
            cache_set(&state, "trending", Value::Array(songs.clone()), ttl).await?;
        }
        Ok(json!({"results": songs}))
    })
    .await?;
    Ok(Json(value))
}

fn normalize_title(title: &str) -> String {
    static TITLE_RE: OnceLock<Regex> = OnceLock::new();
    let re = TITLE_RE.get_or_init(|| {
        Regex::new(r"(?i)\s*(\(feat\..*?\)|\(with.*?\)|\[.*?\])\s*").expect("regex válida")
    });
    re.replace_all(title, "").trim().to_lowercase()
}

async fn home_quick_picks(State(state): State<AppState>) -> ApiResult<Json<Value>> {
    let key = "home:quick-picks";
    if let Some(cached) = cache_get(&state, key, QUICK_PICKS_TTL).await? {
        return Ok(Json(json!({"results": cached})));
    }
    let value = singleflight(&format!("sf:{key}"), || async {
        if let Some(cached) = cache_get(&state, key, QUICK_PICKS_TTL).await? {
            return Ok::<Value, AppError>(json!({"results": cached}));
        }
        let rows = match state.db().get_recent_history(60).await {
            Ok(rows) => rows,
            Err(e) => {
                tracing::warn!("quick-picks: {}", e.detail);
                Vec::new()
            }
        };
        let mut seen = HashSet::new();
        let mut songs = Vec::new();
        for r in rows {
            let norm = normalize_title(&r.entry.title);
            if !seen.insert(norm) {
                continue;
            }
            songs.push(json!({
                "videoId": r.entry.video_id,
                "title": r.entry.title,
                "artist": r.entry.artist,
                "thumbnail": r.entry.thumbnail,
                "duration": r.entry.duration,
                "playCount": r.play_count,
            }));
            if songs.len() >= 20 {
                break;
            }
        }
        enrich_local_flags(&mut songs, &state.config);
        if !songs.is_empty() {
            cache_set(&state, key, Value::Array(songs.clone()), QUICK_PICKS_TTL).await?;
        }
        Ok(json!({"results": songs}))
    })
    .await?;
    Ok(Json(value))
}

fn song_from_recent_play(r: &RecentPlay) -> Value {
    json!({
        "videoId": r.video_id,
        "title": r.title,
        "artist": r.artist,
        "thumbnail": r.thumbnail,
        "thumbnails": serde_json::to_value(&r.thumbnails).unwrap_or_else(|_| json!([])),
        "duration": r.duration,
        "downloaded": false,
        "coverLocal": "",
    })
}

fn song_from_history_item(item: &HistoryItem) -> Value {
    let e = &item.entry;
    json!({
        "videoId": e.video_id,
        "title": e.title,
        "artist": e.artist,
        "thumbnail": e.thumbnail,
        "thumbnails": serde_json::to_value(&e.thumbnails).unwrap_or_else(|_| json!([])),
        "duration": e.duration,
        "downloaded": false,
        "coverLocal": "",
    })
}

async fn pick_anchor(state: &AppState) -> Option<Value> {
    match state.db().get_recent_plays(FOR_YOU_WINDOW_HOURS, 10).await {
        Ok(recent) if !recent.is_empty() => {
            let top = recent
                .iter()
                .find(|r| r.plays >= FOR_YOU_MIN_PLAYS)
                .unwrap_or(&recent[0]);
            return Some(song_from_recent_play(top));
        }
        Ok(_) => {}
        Err(e) => tracing::warn!("for-you recent plays: {}", e.detail),
    }
    match state.db().get_top_history(1).await {
        Ok(rows) => rows.first().map(song_from_history_item),
        Err(e) => {
            tracing::warn!("for-you top history: {}", e.detail);
            None
        }
    }
}

async fn radio_tracks(state: &AppState, video_id: &str, limit: usize) -> Vec<Value> {
    for radio in [true, false] {
        match state
            .ytmusic()
            .get_watch_playlist(video_id, limit, radio)
            .await
        {
            Ok(pl) => {
                if let Some(tracks) = pl.get("tracks").and_then(Value::as_array) {
                    if !tracks.is_empty() {
                        return tracks.clone();
                    }
                }
            }
            Err(e) => tracing::debug!("radio {} ({}): {}", video_id, radio, e.detail),
        }
    }
    Vec::new()
}

async fn build_mix(state: &AppState, anchor: &Value) -> Vec<Value> {
    let anchor_id = anchor
        .get("videoId")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let long_term: HashSet<String> = match state.db().get_long_term_video_ids().await {
        Ok(ids) => ids.into_iter().collect(),
        Err(e) => {
            tracing::warn!("for-you long term ids: {}", e.detail);
            HashSet::new()
        }
    };
    let tracks = radio_tracks(state, &anchor_id, FOR_YOU_LIMIT + 1).await;
    let mut familiar = Vec::new();
    let mut discovery = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    seen.insert(anchor_id.clone());
    for t in &tracks {
        let Some(vid) = t
            .get("videoId")
            .and_then(Value::as_str)
            .filter(|v| !v.is_empty())
        else {
            continue;
        };
        if !seen.insert(vid.to_string()) {
            continue;
        }
        let song = serde_json::to_value(fmt_song(t, &state.config)).unwrap_or(Value::Null);
        if long_term.contains(vid) {
            familiar.push(song);
        } else {
            discovery.push(song);
        }
    }
    shuffle(&mut familiar);
    shuffle(&mut discovery);
    let mut out = vec![anchor.clone()];
    let keep = familiar.len().min(3);
    out.extend(familiar.iter().take(keep).cloned());
    let mut tail: Vec<Value> = familiar.iter().skip(keep).cloned().collect();
    tail.extend(discovery);
    shuffle(&mut tail);
    out.extend(tail);
    out.truncate(FOR_YOU_LIMIT);
    out
}

async fn history_fallback(state: &AppState, anchor: &Value) -> Vec<Value> {
    let mut seen = HashSet::new();
    if let Some(vid) = anchor.get("videoId").and_then(Value::as_str) {
        seen.insert(vid.to_string());
    }
    let mut out = vec![anchor.clone()];
    match state.db().get_recent_history(FOR_YOU_LIMIT).await {
        Ok(rows) => {
            for r in rows {
                let song = song_from_history_item(&r);
                let vid = song
                    .get("videoId")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                if vid.is_empty() || !seen.insert(vid) {
                    continue;
                }
                out.push(song);
            }
        }
        Err(e) => tracing::warn!("for-you history fallback: {}", e.detail),
    }
    out
}

async fn home_for_you(State(state): State<AppState>) -> ApiResult<Json<Value>> {
    let key = "home:for-you";
    if let Some(cached) = cache_get(&state, key, FOR_YOU_TTL).await? {
        return Ok(Json(json!({"results": cached})));
    }
    let value = singleflight(&format!("sf:{key}"), || async {
        if let Some(cached) = cache_get(&state, key, FOR_YOU_TTL).await? {
            return Ok::<Value, AppError>(json!({"results": cached}));
        }
        let anchor = pick_anchor(&state).await;
        let Some(anchor) = anchor else {
            let trending = cache_get(&state, "trending", state.config.trending_ttl).await?;
            if let Some(Value::Array(items)) = trending {
                if !items.is_empty() {
                    let mut results = items;
                    results.truncate(20);
                    return Ok(json!({"results": results}));
                }
            }
            return Ok(json!({"results": []}));
        };
        let mut songs = build_mix(&state, &anchor).await;
        if songs.len() <= 1 {
            songs = history_fallback(&state, &anchor).await;
        }
        enrich_local_flags(&mut songs, &state.config);
        if !songs.is_empty() {
            cache_set(&state, key, Value::Array(songs.clone()), FOR_YOU_TTL).await?;
        }
        Ok(json!({"results": songs}))
    })
    .await?;
    Ok(Json(value))
}

fn value_to_string(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

async fn home_albums(State(state): State<AppState>) -> ApiResult<Json<Value>> {
    let key = "home:albums";
    if let Some(cached) = cache_get(&state, key, HOME_ALBUMS_TTL).await? {
        return Ok(Json(json!({"results": cached})));
    }
    let value = singleflight(&format!("sf:{key}"), || async {
        if let Some(cached) = cache_get(&state, key, HOME_ALBUMS_TTL).await? {
            return Ok::<Value, AppError>(json!({"results": cached}));
        }
        let artists = match state.db().get_top_artists(8).await {
            Ok(a) => a,
            Err(e) => {
                tracing::warn!("home albums db: {}", e.detail);
                Vec::new()
            }
        };
        let artists: Vec<String> = artists
            .into_iter()
            .filter(|a| !a.trim().is_empty())
            .collect();
        if artists.is_empty() {
            return Ok(json!({"results": []}));
        }
        let mut seen = HashSet::new();
        let mut albums = Vec::new();
        for artist in artists.iter().take(6) {
            if albums.len() >= 20 {
                break;
            }
            let primary = artist
                .split(',')
                .next()
                .unwrap_or(artist)
                .trim()
                .to_string();
            if primary.is_empty() {
                continue;
            }
            match state.ytmusic().search_raw(&primary, "albums", 4).await {
                Ok(results) => {
                    for r in results {
                        let bid = r
                            .get("browseId")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string();
                        let title = r
                            .get("title")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string();
                        if bid.is_empty() || title.is_empty() || !seen.insert(bid.clone()) {
                            continue;
                        }
                        let raw_artists = r.get("artists").or_else(|| r.get("artist"));
                        let art_str = match raw_artists {
                            Some(Value::String(s)) => s.clone(),
                            Some(Value::Array(list)) => list
                                .iter()
                                .filter_map(|a| match a {
                                    Value::String(s) => (!s.is_empty()).then(|| s.clone()),
                                    Value::Object(o) => o
                                        .get("name")
                                        .and_then(Value::as_str)
                                        .filter(|s| !s.is_empty())
                                        .map(ToOwned::to_owned),
                                    _ => None,
                                })
                                .collect::<Vec<_>>()
                                .join(", "),
                            _ => String::new(),
                        };
                        let year = value_to_string(r.get("year"));
                        let alb_type = r
                            .get("type")
                            .and_then(Value::as_str)
                            .unwrap_or("Album")
                            .to_string();
                        let thumb = best_thumb_raw(r.get("thumbnails").unwrap_or(&Value::Null));
                        albums.push(json!({
                            "browseId": bid,
                            "title": title,
                            "artist": if art_str.is_empty() { primary.clone() } else { art_str },
                            "year": year,
                            "type": alb_type,
                            "thumbnail": thumb,
                        }));
                    }
                }
                Err(e) => tracing::warn!("albums artist={}: {}", primary, e.detail),
            }
        }
        albums.truncate(20);
        if !albums.is_empty() {
            cache_set(&state, key, Value::Array(albums.clone()), HOME_ALBUMS_TTL).await?;
        }
        Ok(json!({"results": albums}))
    })
    .await?;
    Ok(Json(value))
}

async fn home_trending_fixed(State(state): State<AppState>) -> ApiResult<Json<Value>> {
    let songs = singleflight("sf:home:trending-fixed", || async {
        for country in [Some("GT"), Some("MX"), Some("US"), None] {
            match state.ytmusic().get_chart_songs(country, 30).await {
                Ok(songs) if !songs.is_empty() => return songs,
                Ok(_) => continue,
                Err(e) => {
                    tracing::warn!("trending-fixed {:?}: {}", country, e.detail);
                    continue;
                }
            }
        }
        Vec::new()
    })
    .await;
    if !songs.is_empty() {
        cache_set(
            &state,
            "trending",
            Value::Array(songs.clone()),
            state.config.trending_ttl,
        )
        .await?;
    }
    Ok(Json(json!({"results": songs})))
}
