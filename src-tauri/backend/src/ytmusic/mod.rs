//! Cliente InnerTube anónimo de YouTube Music para OpenWave.
//!
//! # Arquitectura
//!
//! - [`transport`]: HTTP (`post_json`), cabeceras anónimas (`SOCS=CAI`, sin
//!   cookies de usuario), contexto WEB_REMIX con `clientVersion` de la fecha
//!   UTC, `X-Goog-Visitor-Id` cacheado, timeout y reintentos acotados.
//! - [`parse`]: parsers puros sin red/I/O (renderers, continuaciones antigua
//!   y moderna, charts con playlists o canciones inline, letras, player).
//! - [`catalog`]: orquestación de dominio con `limit` como máximo real y topes
//!   de páginas/items.
//! - [`frontend`]: adaptadores al JSON exacto que consume el frontend actual
//!   (paridad con `backend/routes/search.py`, `routes/songs.py` y `utils.py`).
//!
//! # Integración
//!
//! [`YtMusicClient::new`] es el constructor concreto que usa `state.rs`
//! (`YtMusicClient::new(deps)`); implementa [`YtMusicService`]. Para tests o
//! replay, [`YtMusicClient::with_config`] permite cambiar `base_api`/`domain`
//! (p. ej. un `wiremock`) y los topes/timeouts.
//!
//! Las rutas `routes/search.rs` y `routes/songs.rs` son las dueñas de la
//! caché compartida (`CacheService`, claves/TTL equivalentes a Python) y de la
//! rotación/reordenación de la cola; este módulo no conoce `CacheService`.
//!
//! Métodos públicos útiles para F4/F6:
//! - [`YtMusicClient::lyrics_for_video`]: letra plana de una canción vía
//!   `watch_playlist` + `get_lyrics_by_id` (`{"lyrics","source","hasTimestamps"}`).
//! - [`YtMusicClient::search_videoclip_candidates`]: candidatos crudos de
//!   búsqueda de vídeos (`SongItem` serializado con `videoType`, `views`,
//!   `durationSeconds`, `artists[]`) para que la capa de aplicación puntúe.
//! - [`YtMusicService::get_watch_playlist`]: `{"tracks":[SongItem...],
//!   "playlistId","lyrics","related"}`; las pistas conservan `artists`, `album`,
//!   `year`, `videoType`, `durationSeconds` y `duration`.

pub mod catalog;
pub mod frontend;
pub mod models;
pub mod parse;
pub mod transport;

use std::sync::Arc;

use async_trait::async_trait;
use serde_json::{json, Map, Value};

use crate::contracts::YtMusicService;
use crate::security::ApiResult;
use crate::state::ServiceRegistry;
use crate::utils::{clean_artist_name, enrich_local_flags, fmt_num};

use self::frontend::{
    frontend_album, frontend_artist, frontend_artist_album, frontend_artist_songs,
    frontend_related, frontend_search_results, frontend_search_video, frontend_song,
    frontend_song_album, frontend_trending_song, sort_album_summaries_newest,
};
use self::models::{ArtistInfo, SongItem};
use self::parse::pick_chart_playlist;
use self::transport::{InnerTubeClient, YtError};

pub use self::models::{
    Album, AlbumRef, AlbumSummary, ArtistRef, ArtistSection, Charts, Lyrics, RelatedArtist,
    SongItem as SongItemModel, SongPlayerMeta, Thumbnail, WatchPlaylist,
};
pub use self::transport::{YtError as YtMusicError, YtMusicConfig};

/// Cliente YouTube Music (InnerTube anónimo + adaptadores al contrato).
pub struct YtMusicClient {
    #[allow(dead_code)]
    pub(crate) deps: Arc<ServiceRegistry>,
    inner: Arc<InnerTubeClient>,
}

impl YtMusicClient {
    /// Constructor de producción usado por `state.rs` (`ServiceRegistry`).
    pub fn new(deps: Arc<ServiceRegistry>) -> Self {
        let config = YtMusicConfig::default();
        Self::with_config(deps, config)
    }

    /// Constructor con configuración explícita (tests con `wiremock` o topes
    /// personalizados). No llama a getters del registro.
    pub fn with_config(deps: Arc<ServiceRegistry>, config: YtMusicConfig) -> Self {
        let transport = Arc::new(InnerTubeClient::new(deps.http.clone(), config));
        Self {
            deps,
            inner: transport,
        }
    }

    /// Configuración activa del transporte.
    pub fn config(&self) -> &YtMusicConfig {
        self.inner.config()
    }

    /// Letras YTMusic nativas de una canción (texto plano, `synced: false`).
    pub async fn lyrics_for_video(&self, video_id: &str) -> ApiResult<Option<Value>> {
        let watch = self
            .inner
            .watch_playlist_domain(Some(video_id), None, 1, false, false)
            .await?;
        let Some(lyrics_id) = watch.lyrics.as_deref().filter(|s| !s.is_empty()) else {
            return Ok(None);
        };
        let lyrics = self.inner.lyrics_domain(lyrics_id).await?;
        if lyrics.lyrics.trim().is_empty() {
            Ok(None)
        } else {
            Ok(Some(serde_json::to_value(lyrics).unwrap_or(Value::Null)))
        }
    }

    /// Candidatos crudos para el scoring del videoclip oficial (F6).
    pub async fn search_videoclip_candidates(
        &self,
        title: &str,
        artist: &str,
        limit: usize,
    ) -> ApiResult<Vec<Value>> {
        let primary_artist = artist.split(',').next().unwrap_or(artist).trim();
        let query = format!("{title} {primary_artist}").trim().to_string();
        if query.is_empty() || limit == 0 {
            return Ok(Vec::new());
        }
        let items = self
            .inner
            .search_items(&query, "videos", limit, false)
            .await?;
        Ok(items
            .into_iter()
            .filter_map(|item| serde_json::to_value(item).ok())
            .collect())
    }

    /// Enviar tokens de feedback (requiere sesión válida; en anónimo YouTube
    /// responde 401/200 sin efecto).
    pub async fn feedback_tokens(&self, tokens: &[String]) -> ApiResult<Value> {
        Ok(self
            .inner
            .feedback_request(tokens)
            .await
            .map_err(YtError::from)?)
    }

    fn config_ref(&self) -> &crate::config::AppConfig {
        self.deps.config.as_ref()
    }

    async fn song_details_value(&self, video_id: &str) -> Result<Value, YtError> {
        let player = self.inner.song_player_domain(video_id).await?;
        let mut out = Map::new();
        out.insert("videoId".into(), json!(video_id));
        out.insert("title".into(), json!(player.title));
        out.insert(
            "views".into(),
            json!(fmt_num(&Value::String(
                player.view_count.clone().unwrap_or_default()
            ))),
        );
        out.insert("likes".into(), json!(""));
        out.insert(
            "genre".into(),
            json!(player.genre.clone().unwrap_or_default()),
        );
        out.insert("artist".into(), json!(""));
        out.insert("album".into(), json!(""));
        out.insert("year".into(), json!(""));

        let watch = match self
            .inner
            .watch_playlist_domain(Some(video_id), None, 1, false, false)
            .await
        {
            Ok(w) => w,
            Err(e) => {
                tracing::debug!("ytmusic song_details watch {}: {}", video_id, e);
                models::WatchPlaylist::default()
            }
        };
        if let Some(track) = watch.tracks.first() {
            let artist = track
                .artists
                .iter()
                .map(|a| a.name.clone())
                .filter(|n| clean_artist_name(n))
                .collect::<Vec<_>>()
                .join(", ");
            out.insert("artist".into(), json!(artist));
            if let Some(album) = &track.album {
                out.insert("album".into(), json!(album.name));
            }
            if let Some(year) = &track.year {
                out.insert("year".into(), json!(year));
            }
        }

        let title = out.get("title").and_then(Value::as_str).unwrap_or_default();
        let artist = out
            .get("artist")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let query = format!("{title} {artist}");
        let mut plays = String::new();
        if !query.trim().is_empty() {
            if let Ok(hits) = self.inner.search_items(&query, "songs", 3, false).await {
                for h in hits {
                    if h.video_id.as_deref() == Some(video_id) {
                        if let Some(v) = h.views.clone() {
                            if !v.is_empty() {
                                plays = v;
                            }
                        }
                        break;
                    }
                }
            }
        }
        out.insert("plays".into(), json!(plays));
        out.insert(
            "category".into(),
            json!(player.category.clone().unwrap_or_default()),
        );
        Ok(Value::Object(out))
    }

    async fn song_album_value(&self, video_id: &str) -> Value {
        let player = match self.inner.song_player_domain(video_id).await {
            Ok(p) => p,
            Err(e) => {
                tracing::warn!("ytmusic get_song failed {}: {}", video_id, e);
                return json!({"error": "get_song_failed"});
            }
        };
        let song_title = player.title;
        let author = player.author;
        let mut browse_id = String::new();
        let mut album_name = String::new();
        for query in [song_title.clone(), format!("{song_title} {author}")] {
            if query.trim().is_empty() {
                continue;
            }
            match self.inner.search_items(&query, "songs", 10, false).await {
                Ok(hits) => {
                    for h in hits {
                        if h.video_id.as_deref() == Some(video_id) {
                            if let Some(album) = h.album {
                                browse_id = album.id.unwrap_or_default();
                                album_name = album.name;
                            }
                            break;
                        }
                    }
                }
                Err(e) => {
                    tracing::warn!("ytmusic song_album search {}: {}", video_id, e);
                }
            }
            if !browse_id.is_empty() {
                break;
            }
        }
        if browse_id.is_empty() {
            return json!({"error": "no_album"});
        }
        match self.inner.album_domain(&browse_id).await {
            Ok(album) => frontend_song_album(&browse_id, &album, &album_name),
            Err(e) => {
                tracing::warn!("ytmusic song_album get_album {}: {}", browse_id, e);
                json!({
                    "browseId": browse_id,
                    "title": album_name,
                    "thumbnail": "",
                    "thumbnails": [],
                })
            }
        }
    }

    async fn artist_albums_value(&self, browse_id: &str) -> ApiResult<Value> {
        let info: ArtistInfo = self.inner.artist_domain(browse_id).await?;
        let mut out_albums = info.albums.results.clone();
        let mut out_singles = info.singles.results.clone();
        for (section, is_album) in [(&info.albums, true), (&info.singles, false)] {
            let Some(params) = section.params.as_deref().filter(|p| !p.is_empty()) else {
                continue;
            };
            let sec_browse = section
                .browse_id
                .as_deref()
                .filter(|b| !b.is_empty())
                .unwrap_or(browse_id);
            let default_type = if is_album { "Album" } else { "Single" };
            match self
                .inner
                .artist_albums_page(sec_browse, params, default_type)
                .await
            {
                Ok(more) => {
                    let target = if is_album {
                        &mut out_albums
                    } else {
                        &mut out_singles
                    };
                    for a in more {
                        if !target.iter().any(|x| x.browse_id == a.browse_id) {
                            target.push(a);
                        }
                    }
                }
                Err(e) => {
                    tracing::warn!(
                        "ytmusic artist {} {} continuation: {}",
                        browse_id,
                        if is_album { "albums" } else { "singles" },
                        e
                    );
                }
            }
        }
        let build = |mut items: Vec<models::AlbumSummary>, default_type: &str| -> Vec<Value> {
            let mut seen = std::collections::HashSet::new();
            items.retain(|a| !a.browse_id.is_empty() && seen.insert(a.browse_id.clone()));
            sort_album_summaries_newest(&mut items);
            items
                .iter()
                .map(|a| frontend_artist_album(a, default_type))
                .collect()
        };
        Ok(json!({
            "albums": build(out_albums, "Album"),
            "singles": build(out_singles, "Single"),
        }))
    }

    async fn artist_songs_value(&self, browse_id: &str) -> ApiResult<Value> {
        let info = self.inner.artist_domain(browse_id).await?;
        let name = info.name.clone();
        let mut tracks: Vec<SongItem> = Vec::new();
        if let Some(pl_id) = info.songs.browse_id.as_deref().filter(|s| !s.is_empty()) {
            match self.inner.playlist_items(pl_id, None).await {
                Ok(t) => {
                    tracks = t
                        .into_iter()
                        .filter(|s| {
                            s.video_id
                                .as_deref()
                                .map(|v| !v.is_empty())
                                .unwrap_or(false)
                        })
                        .collect()
                }
                Err(e) => {
                    tracing::warn!("ytmusic artist songs playlist {}: {}", browse_id, e);
                }
            }
        }
        if tracks.is_empty() && !name.is_empty() {
            match self.inner.search_items(&name, "songs", 100, false).await {
                Ok(hits) => {
                    tracks = hits
                        .into_iter()
                        .filter(|s| {
                            s.video_id
                                .as_deref()
                                .map(|v| !v.is_empty())
                                .unwrap_or(false)
                        })
                        .collect()
                }
                Err(e) => {
                    tracing::warn!("ytmusic artist songs fallback {}: {}", browse_id, e);
                }
            }
        }
        Ok(frontend_artist_songs(&name, &tracks, self.config_ref()))
    }

    async fn queue_value(&self, video_id: &str, limit: usize) -> Value {
        // 1) Radio de YouTube Music
        match self
            .inner
            .watch_playlist_domain(Some(video_id), None, limit, true, false)
            .await
        {
            Ok(pl) => {
                let tracks: Vec<Value> = pl
                    .tracks
                    .iter()
                    .filter(|t| {
                        t.video_id
                            .as_deref()
                            .map(|v| !v.is_empty())
                            .unwrap_or(false)
                    })
                    .map(|t| frontend_song(t, self.config_ref()))
                    .collect();
                if !tracks.is_empty() {
                    return json!({"tracks": tracks});
                }
            }
            Err(e) => {
                tracing::warn!("ytmusic radio falló para {}: {}", video_id, e);
            }
        }
        // 2) Watch playlist normal (excluye la canción actual)
        match self
            .inner
            .watch_playlist_domain(Some(video_id), None, limit, false, false)
            .await
        {
            Ok(pl) => {
                let tracks: Vec<Value> = pl
                    .tracks
                    .iter()
                    .filter(|t| {
                        t.video_id
                            .as_deref()
                            .map(|v| !v.is_empty() && v != video_id)
                            .unwrap_or(false)
                    })
                    .map(|t| frontend_song(t, self.config_ref()))
                    .collect();
                if !tracks.is_empty() {
                    return json!({"tracks": tracks});
                }
            }
            Err(e) => {
                tracing::warn!("ytmusic watch playlist falló para {}: {}", video_id, e);
            }
        }
        // 3) Último recurso: búsqueda por artista/título
        if let Ok(player) = self.inner.song_player_domain(video_id).await {
            let query = if !player.author.trim().is_empty() {
                player.author.trim().to_string()
            } else {
                player.title.trim().to_string()
            };
            if !query.is_empty() {
                if let Ok(hits) = self.inner.search_items(&query, "songs", limit, false).await {
                    let tracks: Vec<Value> = hits
                        .iter()
                        .filter(|h| {
                            h.video_id
                                .as_deref()
                                .map(|v| !v.is_empty() && v != video_id)
                                .unwrap_or(false)
                        })
                        .map(|h| frontend_song(h, self.config_ref()))
                        .collect();
                    return json!({"tracks": tracks});
                }
            }
        } else {
            tracing::warn!("ytmusic búsqueda de respaldo falló para {}", video_id);
        }
        json!({"tracks": []})
    }
}

#[async_trait]
impl YtMusicService for YtMusicClient {
    async fn search(&self, query: &str, limit: usize) -> ApiResult<Value> {
        let songs = self
            .inner
            .search_items(query, "songs", limit, false)
            .await?;
        let artists = self.inner.search_items(query, "artists", 6, false).await?;
        let albums = self.inner.search_items(query, "albums", 10, false).await?;
        Ok(frontend_search_results(
            &songs,
            &artists,
            &albums,
            self.config_ref(),
        ))
    }

    async fn search_videos(&self, query: &str, limit: usize) -> ApiResult<Value> {
        let items = self
            .inner
            .search_items(query, "videos", limit, false)
            .await?;
        let results: Vec<Value> = items
            .iter()
            .map(|item| frontend_search_video(item, self.config_ref()))
            .collect();
        Ok(json!({"results": results}))
    }

    async fn search_raw(&self, query: &str, filter: &str, limit: usize) -> ApiResult<Vec<Value>> {
        let items = self.inner.search_items(query, filter, limit, false).await?;
        Ok(items
            .into_iter()
            .filter_map(|item| serde_json::to_value(item).ok())
            .collect())
    }

    async fn get_charts(&self, country: Option<&str>) -> ApiResult<Value> {
        let charts = self.inner.charts(country).await?;
        Ok(serde_json::to_value(charts).unwrap_or(Value::Null))
    }

    async fn get_chart_songs(&self, country: Option<&str>, limit: usize) -> ApiResult<Vec<Value>> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let charts = self.inner.charts(country).await?;
        let mut items: Vec<SongItem> = Vec::new();
        if let Some(pl_id) = pick_chart_playlist(&charts) {
            let tracks = self.inner.playlist_items(&pl_id, Some(limit)).await?;
            items = tracks
                .into_iter()
                .filter(|t| {
                    t.video_id
                        .as_deref()
                        .map(|v| !v.is_empty())
                        .unwrap_or(false)
                })
                .collect();
        }
        if items.is_empty() {
            items = charts.legacy_songs;
        }
        let mut out: Vec<Value> = items
            .iter()
            .filter(|t| {
                t.video_id
                    .as_deref()
                    .map(|v| !v.is_empty())
                    .unwrap_or(false)
            })
            .take(limit)
            .map(frontend_trending_song)
            .collect();
        enrich_local_flags(&mut out, self.config_ref());
        Ok(out)
    }

    async fn get_album(&self, browse_id: &str) -> ApiResult<Value> {
        let album = self.inner.album_domain(browse_id).await?;
        Ok(frontend_album(&album, self.config_ref()))
    }

    async fn get_song(&self, video_id: &str) -> ApiResult<Value> {
        let player = self.inner.song_player_domain(video_id).await?;
        Ok(serde_json::to_value(player).unwrap_or(Value::Null))
    }

    async fn get_song_album(&self, video_id: &str) -> ApiResult<Value> {
        Ok(self.song_album_value(video_id).await)
    }

    async fn get_song_details(&self, video_id: &str) -> ApiResult<Value> {
        Ok(self.song_details_value(video_id).await?)
    }

    async fn get_artist(&self, browse_id: &str) -> ApiResult<Value> {
        let info = self.inner.artist_domain(browse_id).await?;
        Ok(frontend_artist(&info, browse_id, self.config_ref()))
    }

    async fn get_artist_albums(&self, browse_id: &str) -> ApiResult<Value> {
        self.artist_albums_value(browse_id).await
    }

    async fn get_artist_songs(&self, browse_id: &str) -> ApiResult<Value> {
        self.artist_songs_value(browse_id).await
    }

    async fn get_related_artists(&self, browse_id: &str) -> ApiResult<Value> {
        let info = self.inner.artist_domain(browse_id).await?;
        Ok(frontend_related(&info))
    }

    async fn get_watch_playlist(
        &self,
        video_id: &str,
        limit: usize,
        radio: bool,
    ) -> ApiResult<Value> {
        let watch = self
            .inner
            .watch_playlist_domain(Some(video_id), None, limit, radio, false)
            .await?;
        Ok(serde_json::to_value(watch).unwrap_or(Value::Null))
    }

    async fn get_playlist(&self, playlist_id: &str, limit: Option<usize>) -> ApiResult<Value> {
        let tracks = self.inner.playlist_items(playlist_id, limit).await?;
        let values: Vec<Value> = tracks
            .into_iter()
            .filter_map(|t| serde_json::to_value(t).ok())
            .collect();
        Ok(json!({"tracks": values}))
    }

    async fn get_lyrics_by_id(&self, lyrics_id: &str) -> ApiResult<Value> {
        let lyrics = self.inner.lyrics_domain(lyrics_id).await?;
        Ok(serde_json::to_value(lyrics).unwrap_or(Value::Null))
    }

    async fn get_queue(
        &self,
        video_id: &str,
        limit: usize,
        _artist: Option<&str>,
    ) -> ApiResult<Value> {
        Ok(self.queue_value(video_id, limit).await)
    }

    async fn rate_song(&self, video_id: &str, rating: &str) -> ApiResult<()> {
        self.inner
            .rate_song_request(video_id, rating)
            .await
            .map_err(YtError::from)?;
        Ok(())
    }
}
