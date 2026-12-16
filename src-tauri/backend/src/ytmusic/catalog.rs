//! Orquestación de dominio sobre el transporte InnerTube: continuación
//! antigua/moderna, semántica de `limit` como máximo, topes de páginas y
//! llamadas de alto nivel (búsqueda, charts, playlist, álbum, artista, watch,
//! letras, player, like/feedback).

use chrono::Utc;
use serde_json::{json, Value};

use super::models::{
    Album, AlbumSummary, ArtistInfo, Charts, Lyrics, SongItem, SongPlayerMeta, WatchPlaylist,
};
use super::parse::{
    at, extract_modern_continuation, extract_search_rows, find_named_value, parse_album,
    parse_album_item, parse_artist, parse_charts, parse_lyrics, parse_playlist_item,
    parse_search_row, parse_song_player, parse_watch_tabs, parse_watch_track,
};
use super::transport::{
    InnerTubeClient, YtError, FILTER_ALBUMS, FILTER_ARTISTS, FILTER_SONGS, FILTER_VIDEOS,
};

pub(crate) fn search_filter_params(
    filter: &str,
    ignore_spelling: bool,
) -> Result<Option<String>, YtError> {
    let base = match filter {
        "songs" => FILTER_SONGS,
        "videos" => FILTER_VIDEOS,
        "albums" => FILTER_ALBUMS,
        "artists" => FILTER_ARTISTS,
        "" | "all" => {
            return Ok(if ignore_spelling {
                Some("EhGKAQ4IARABGAEgASgAOAFAAUICCAE%3D".to_string())
            } else {
                None
            })
        }
        other => {
            return Err(YtError::Invalid(format!("filtro no soportado: {other}")));
        }
    };
    if ignore_spelling {
        return Err(YtError::Invalid(
            "ignore_spelling no implementado para filtros".to_string(),
        ));
    }
    Ok(Some(base.to_string()))
}

fn filter_matches(item: &SongItem, filter: &str) -> bool {
    match filter {
        "songs" => item.result_type.as_deref() == Some("song"),
        "videos" => item.result_type.as_deref() == Some("video"),
        "albums" => item.result_type.as_deref() == Some("album"),
        "artists" => item.result_type.as_deref() == Some("artist"),
        _ => true,
    }
}

impl InnerTubeClient {
    /// Búsqueda con filtro ytmusicapi; `limit` es máximo real (se trunca).
    pub async fn search_items(
        &self,
        query: &str,
        filter: &str,
        limit: usize,
        ignore_spelling: bool,
    ) -> Result<Vec<SongItem>, YtError> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let params = search_filter_params(filter, ignore_spelling)?;
        let mut body = json!({"query": query});
        if let Some(p) = params {
            body["params"] = json!(p);
        }
        let mut results: Vec<SongItem> = Vec::new();
        let mut response = self.post_json("search", &body, None).await?;
        let mut last_token: Option<String> = None;
        let max_pages = self.config().max_search_pages.max(1);

        for _page in 0..max_pages {
            let (rows, token) = extract_search_rows(&response, filter);
            for row in rows {
                if let Some(item) = parse_search_row(&row, filter, None) {
                    if filter_matches(&item, filter) {
                        results.push(item);
                        if results.len() >= limit {
                            results.truncate(limit);
                            return Ok(results);
                        }
                    }
                }
            }
            let Some(token) = token else { break };
            if token.is_empty() || last_token.as_deref() == Some(token.as_str()) {
                break;
            }
            last_token = Some(token.clone());
            let extra = format!("&ctoken={token}&continuation={token}");
            match self.post_json("search", &body, Some(&extra)).await {
                Ok(next) => {
                    let has_cont = next.get("continuationContents").is_some()
                        || next.get("onResponseReceivedActions").is_some()
                        || find_named_value(&next, "musicShelfContinuation").is_some();
                    if !has_cont {
                        break;
                    }
                    response = next;
                }
                Err(_) => break,
            }
        }
        results.truncate(limit);
        Ok(results)
    }

    /// Charts/tendencias (`browse FEmusic_charts`).
    pub async fn charts(&self, country: Option<&str>) -> Result<Charts, YtError> {
        let selected = country.filter(|s| !s.trim().is_empty()).unwrap_or("ZZ");
        let body = json!({
            "browseId": "FEmusic_charts",
            "formData": {"selectedValues": [selected]}
        });
        let response = self.post_json("browse", &body, None).await?;
        Ok(parse_charts(&response, selected))
    }

    /// Playlist (`browse VL…`) con continuación antigua (query) y moderna
    /// (cuerpo `{"continuation": token}` + `onResponseReceivedActions`).
    pub async fn playlist_items(
        &self,
        playlist_id: &str,
        limit: Option<usize>,
    ) -> Result<Vec<SongItem>, YtError> {
        if limit == Some(0) {
            return Ok(Vec::new());
        }
        let browse_id = if playlist_id.starts_with("VL") {
            playlist_id.to_string()
        } else {
            format!("VL{playlist_id}")
        };
        let body = json!({"browseId": browse_id});
        let mut response = self.post_json("browse", &body, None).await?;
        let mut tracks: Vec<SongItem> = Vec::new();
        let max_tracks = self.config().max_playlist_tracks.max(1);
        let target = limit.map(|l| l.min(max_tracks)).unwrap_or(max_tracks);
        let max_pages = self.config().max_playlist_pages.max(1);
        let mut last_token: Option<String> = None;

        for _page in 0..max_pages {
            let mut cont_items: Vec<Value> = Vec::new();
            let mut legacy_token: Option<String> = None;
            let mut modern_token: Option<String> = None;

            if let Some(shelf) = find_named_value(&response, "musicPlaylistShelfRenderer") {
                if let Some(items) = shelf.get("contents").and_then(Value::as_array) {
                    cont_items = items.clone();
                }
                legacy_token = shelf
                    .get("continuations")
                    .and_then(Value::as_array)
                    .and_then(|a| a.first())
                    .and_then(|c| {
                        at(c, "nextContinuationData.continuation")
                            .or_else(|| at(c, "nextRadioContinuationData.continuation"))
                    })
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned);
            } else if let Some(actions) = response
                .get("onResponseReceivedActions")
                .and_then(Value::as_array)
            {
                for action in actions {
                    if let Some(items) =
                        at(action, "appendContinuationItemsAction.continuationItems")
                            .and_then(Value::as_array)
                    {
                        cont_items.extend(items.iter().cloned());
                    }
                }
            } else if let Some(cc) = find_named_value(&response, "musicPlaylistShelfContinuation") {
                if let Some(items) = cc.get("contents").and_then(Value::as_array) {
                    cont_items = items.clone();
                }
                legacy_token = cc
                    .get("continuations")
                    .and_then(Value::as_array)
                    .and_then(|a| a.first())
                    .and_then(|c| {
                        at(c, "nextContinuationData.continuation")
                            .or_else(|| at(c, "nextRadioContinuationData.continuation"))
                    })
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned);
            }
            if cont_items.is_empty() {
                break;
            }
            for entry in &cont_items {
                if entry.get("continuationItemRenderer").is_some() {
                    modern_token = extract_modern_continuation(entry);
                    continue;
                }
                if let Some(row) = entry.get("musicResponsiveListItemRenderer") {
                    if let Some(song) = parse_playlist_item(row, false) {
                        if song.video_id.is_some() {
                            tracks.push(song);
                        }
                    }
                }
            }
            if tracks.len() >= target {
                tracks.truncate(target);
                break;
            }
            let next = if let Some(token) = modern_token.take() {
                if last_token.as_deref() == Some(token.as_str()) {
                    break;
                }
                last_token = Some(token.clone());
                self.post_json("browse", &json!({"continuation": token}), None)
                    .await
            } else if let Some(token) = legacy_token.take() {
                if token.is_empty() || last_token.as_deref() == Some(token.as_str()) {
                    break;
                }
                last_token = Some(token.clone());
                let extra = format!("&ctoken={token}&continuation={token}");
                self.post_json("browse", &body, Some(&extra)).await
            } else {
                break;
            };
            match next {
                Ok(next_response) => response = next_response,
                Err(_) => break,
            }
        }
        if tracks.len() > target {
            tracks.truncate(target);
        }
        Ok(tracks)
    }

    pub async fn album_domain(&self, browse_id: &str) -> Result<Album, YtError> {
        if !browse_id.starts_with("MPRE") {
            return Err(YtError::Invalid(
                "album browseId debe empezar por MPRE".to_string(),
            ));
        }
        let response = self
            .post_json("browse", &json!({"browseId": browse_id}), None)
            .await?;
        Ok(parse_album(&response))
    }

    pub async fn artist_domain(&self, browse_id: &str) -> Result<ArtistInfo, YtError> {
        let channel_id = browse_id.strip_prefix("MPLA").unwrap_or(browse_id);
        let response = self
            .post_json("browse", &json!({"browseId": channel_id}), None)
            .await?;
        Ok(parse_artist(&response))
    }

    /// Página completa de discografía del artista (`browseId MPADU…` + params).
    pub async fn artist_albums_page(
        &self,
        channel_id: &str,
        params: &str,
        default_type: &str,
    ) -> Result<Vec<AlbumSummary>, YtError> {
        let body = json!({"browseId": channel_id, "params": params});
        let mut response = self.post_json("browse", &body, None).await?;
        let mut albums = Vec::new();
        let max_pages = self.config().max_artist_album_pages.max(1);
        let mut last_token: Option<String> = None;

        for _page in 0..max_pages {
            let mut items: Vec<Value> = Vec::new();
            if let Some(grid) = find_named_value(&response, "gridRenderer") {
                if let Some(arr) = grid.get("items").and_then(Value::as_array) {
                    items.extend(arr.iter().cloned());
                }
            } else if let Some(actions) = response
                .get("onResponseReceivedActions")
                .and_then(Value::as_array)
            {
                for action in actions {
                    if let Some(arr) = at(action, "appendContinuationItemsAction.continuationItems")
                        .and_then(Value::as_array)
                    {
                        items.extend(arr.iter().cloned());
                    }
                }
            } else if let Some(grid) = find_named_value(&response, "gridContinuation") {
                if let Some(arr) = grid.get("items").and_then(Value::as_array) {
                    items.extend(arr.iter().cloned());
                }
            }
            if items.is_empty() {
                break;
            }
            let mut modern_token = None;
            for entry in &items {
                if entry.get("continuationItemRenderer").is_some() {
                    modern_token = extract_modern_continuation(entry);
                    continue;
                }
                if let Some(renderer) = entry.get("musicTwoRowItemRenderer") {
                    if let Some(mut a) = parse_album_item(renderer) {
                        if a.type_.as_deref().map(|s| s.is_empty()).unwrap_or(true) {
                            a.type_ = Some(default_type.to_string());
                        }
                        albums.push(a);
                    }
                }
            }
            let legacy_token = find_named_value(&response, "continuations")
                .and_then(Value::as_array)
                .and_then(|a| a.first())
                .and_then(|c| {
                    at(c, "nextContinuationData.continuation")
                        .or_else(|| at(c, "nextRadioContinuationData.continuation"))
                })
                .and_then(Value::as_str)
                .map(ToOwned::to_owned);
            let next = if let Some(token) = modern_token {
                if last_token.as_deref() == Some(token.as_str()) {
                    break;
                }
                last_token = Some(token.clone());
                self.post_json("browse", &json!({"continuation": token}), None)
                    .await
            } else if let Some(token) = legacy_token {
                if token.is_empty() || last_token.as_deref() == Some(token.as_str()) {
                    break;
                }
                last_token = Some(token.clone());
                let extra = format!("&ctoken={token}&continuation={token}");
                self.post_json("browse", &body, Some(&extra)).await
            } else {
                break;
            };
            match next {
                Ok(next_response) => response = next_response,
                Err(_) => break,
            }
        }
        Ok(albums)
    }

    /// Watch playlist / radio (`next`). Recorta a `limit` como máximo.
    #[allow(clippy::too_many_arguments)]
    pub async fn watch_playlist_domain(
        &self,
        video_id: Option<&str>,
        playlist_id: Option<&str>,
        limit: usize,
        radio: bool,
        shuffle: bool,
    ) -> Result<WatchPlaylist, YtError> {
        if video_id.is_none() && playlist_id.is_none() {
            return Err(YtError::Invalid(
                "watch_playlist necesita video_id o playlist_id".to_string(),
            ));
        }
        let mut body = json!({
            "enablePersistentPlaylistPanel": true,
            "isAudioOnly": true,
            "tunerSettingValue": "AUTOMIX_SETTING_NORMAL"
        });
        let mut effective_playlist: Option<String> = None;
        if let Some(vid) = video_id {
            body["videoId"] = json!(vid);
            let pid = playlist_id
                .map(|p| p.strip_prefix("VL").unwrap_or(p).to_string())
                .unwrap_or_else(|| format!("RDAMVM{vid}"));
            effective_playlist = Some(pid.clone());
            if !radio && !shuffle {
                body["watchEndpointMusicSupportedConfigs"] = json!({
                    "watchEndpointMusicConfig": {
                        "hasPersistentPlaylistPanel": true,
                        "musicVideoType": "MUSIC_VIDEO_TYPE_ATV"
                    }
                });
            }
        } else if let Some(pid) = playlist_id {
            let pid = pid.strip_prefix("VL").unwrap_or(pid).to_string();
            effective_playlist = Some(pid);
        }
        if let Some(pid) = &effective_playlist {
            body["playlistId"] = json!(pid);
        }
        if shuffle && effective_playlist.is_some() {
            body["params"] = json!("wAEB8gECKAE%3D");
        }
        if radio {
            body["params"] = json!("wAEB");
        }
        let is_playlist = effective_playlist
            .as_deref()
            .map(|p| p.starts_with("PL") || p.starts_with("OLA"))
            .unwrap_or(false);

        let mut response = self.post_json("next", &body, None).await?;
        let mut tracks: Vec<SongItem> = Vec::new();
        let (mut tab_ids, _) = parse_watch_tabs(&response);
        let lyrics_id = tab_ids.remove("MUSIC_PAGE_TYPE_TRACK_LYRICS");
        let related_id = tab_ids.remove("MUSIC_PAGE_TYPE_TRACK_RELATED");
        let mut playlist_id_out: Option<String> = None;
        let max_pages = self.config().max_watch_pages.max(1);
        let mut last_token: Option<String> = None;

        for _page in 0..max_pages {
            let Some(panel) = find_named_value(&response, "playlistPanelRenderer")
                .or_else(|| find_named_value(&response, "playlistPanelContinuation"))
            else {
                break;
            };
            if playlist_id_out.is_none() {
                playlist_id_out = panel
                    .get("contents")
                    .and_then(Value::as_array)
                    .and_then(|arr| {
                        arr.iter().find_map(|x| {
                            at(
                                x,
                                "playlistPanelVideoRenderer.navigationEndpoint.watchEndpoint.playlistId",
                            )
                            .or_else(|| {
                                at(
                                    x,
                                    "playlistPanelVideoWrapperRenderer.primaryRenderer.playlistPanelVideoRenderer.navigationEndpoint.watchEndpoint.playlistId",
                                )
                            })
                            .and_then(Value::as_str)
                            .map(ToOwned::to_owned)
                        })
                    })
                    .or_else(|| {
                        panel
                            .get("playlistId")
                            .and_then(Value::as_str)
                            .map(ToOwned::to_owned)
                    });
            }
            let contents = panel
                .get("contents")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            for entry in &contents {
                if let Some(renderer) = entry.get("playlistPanelVideoRenderer") {
                    if let Some(track) = parse_watch_track(renderer) {
                        tracks.push(track);
                    }
                } else if let Some(wrapper) = entry.get("playlistPanelVideoWrapperRenderer") {
                    if let Some(renderer) =
                        at(wrapper, "primaryRenderer.playlistPanelVideoRenderer")
                    {
                        if let Some(mut track) = parse_watch_track(renderer) {
                            if let Some(counterpart) = at(
                                wrapper,
                                "counterpart.0.counterpartRenderer.playlistPanelVideoRenderer",
                            ) {
                                if let Some(cp) = parse_watch_track(counterpart) {
                                    track.counterpart = Some(Box::new(cp));
                                }
                            }
                            tracks.push(track);
                        }
                    }
                }
                if tracks.len() >= limit {
                    break;
                }
            }
            if tracks.len() >= limit {
                tracks.truncate(limit);
                break;
            }
            let legacy_token = panel
                .get("continuations")
                .and_then(Value::as_array)
                .and_then(|a| a.first())
                .and_then(|c| {
                    if is_playlist {
                        at(c, "nextContinuationData.continuation")
                    } else {
                        at(c, "nextRadioContinuationData.continuation")
                            .or_else(|| at(c, "nextContinuationData.continuation"))
                    }
                })
                .and_then(Value::as_str)
                .map(ToOwned::to_owned);
            let modern_token = panel
                .get("contents")
                .and_then(Value::as_array)
                .and_then(|arr| arr.last())
                .and_then(extract_modern_continuation);
            let next = if let Some(token) = legacy_token {
                if token.is_empty() || last_token.as_deref() == Some(token.as_str()) {
                    break;
                }
                last_token = Some(token.clone());
                let extra = format!("&ctoken={token}&continuation={token}");
                self.post_json("next", &body, Some(&extra)).await
            } else if let Some(token) = modern_token {
                if token.is_empty() || last_token.as_deref() == Some(token.as_str()) {
                    break;
                }
                last_token = Some(token.clone());
                self.post_json("next", &json!({"continuation": token}), None)
                    .await
            } else {
                break;
            };
            match next {
                Ok(next_response) => response = next_response,
                Err(_) => break,
            }
        }

        Ok(WatchPlaylist {
            tracks,
            playlist_id: playlist_id_out,
            lyrics: lyrics_id,
            related: related_id,
        })
    }

    pub async fn lyrics_domain(&self, browse_id: &str) -> Result<Lyrics, YtError> {
        let response = self
            .post_json("browse", &json!({"browseId": browse_id}), None)
            .await?;
        Ok(parse_lyrics(&response))
    }

    pub async fn song_player_domain(&self, video_id: &str) -> Result<SongPlayerMeta, YtError> {
        let today = Utc::now().timestamp().div_euclid(86_400);
        let signature_timestamp = today - 1;
        let body = json!({
            "playbackContext": {
                "contentPlaybackContext": {"signatureTimestamp": signature_timestamp}
            },
            "video_id": video_id
        });
        let response = self.post_json("player", &body, None).await?;
        Ok(parse_song_player(&response))
    }

    pub async fn rate_song_request(&self, video_id: &str, rating: &str) -> Result<Value, YtError> {
        let endpoint = match rating {
            "LIKE" | "like" => "like/like",
            "DISLIKE" | "dislike" => "like/dislike",
            "INDIFFERENT" | "removelike" | "unlike" => "like/removelike",
            other => {
                return Err(YtError::Invalid(format!(
                    "rating inválido: {other}; usa LIKE/DISLIKE/INDIFFERENT"
                )))
            }
        };
        let body = json!({"target": {"videoId": video_id}});
        self.post_json(endpoint, &body, None).await
    }

    pub async fn feedback_request(&self, tokens: &[String]) -> Result<Value, YtError> {
        let body = json!({"feedbackTokens": tokens});
        self.post_json("feedback", &body, None).await
    }
}
