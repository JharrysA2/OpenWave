//! Letras locales y remotas (LRCLib, YTMusic y Genius).
//!
//! `LyricsManager` implementa el contrato [`LyricsService`] y se construye con
//! [`LyricsManager::new`] (usado por `AppState`) o [`LyricsManager::with_config`]
//! cuando se quieren inyectar endpoints/tiempos (tests o proxies).
//!
//! Orden de fuentes de `get_lyrics`:
//! 1. `.lrc` local de la canción descargada (offline-first, sin red).
//! 2. LRCLib exacta (`/api/get`).
//! 3. Búsqueda LRCLib (`/api/search`, primero artista+título y luego solo
//!    título).
//! 4. Letras nativas de YTMusic mediante [`crate::contracts::YtMusicService`].
//!
//! La caché (`lyrics:{video_id}`, 1 h) y los fallos de red/JSON se degradan a
//! `{"lyrics": null}` o lista vacía, como en el backend Python.
//!
//! Contrato de salida:
//! - `get_local_lyrics`: `{"lyrics": [líneas]}` o `{"lyrics": null}`.
//! - `search_lyrics`: `{"results": [...], "source": "<fuente pedida>"}`.
//! - `search_lyrics_multi`: igual, con los resultados de la primera fuente que
//!   devuelva algo y `source` de la primera fuente de la lista.
//! - `get_lyrics`: `{"lyrics": [líneas], "source": "local|lrclib|ytmusic"}` o
//!   `{"lyrics": null}`; un acierto de caché devuelve solo `{"lyrics": [...]}`.
//!
//! Integración con YTMusic: se consume [`crate::contracts::YtMusicService`]
//! (`search_raw`, `get_watch_playlist` y `get_lyrics_by_id`). Se espera el
//! objeto tipo ytmusicapi (`tracks[]` con `title`/`artists[]`, `lyrics` como
//! `browseId` `MPLYt…`, y `{"lyrics": "texto"}` en las letras); los parsers
//! toleran también variantes en cadena, objeto o array.

use std::sync::{Arc, OnceLock};
use std::time::Duration;

use async_trait::async_trait;
use regex::Regex;
use serde_json::{json, Value};

use crate::contracts::LyricsService;
use crate::security::ApiResult;
use crate::state::ServiceRegistry;
use crate::utils::{clean_artist_name, is_valid_video_id};

/// Base por defecto de la API de LRCLib.
pub const LRCLIB_DEFAULT_BASE: &str = "https://lrclib.net";
/// Base por defecto de la API de Genius.
pub const GENIUS_DEFAULT_API_BASE: &str = "https://api.genius.com";
/// TTL de las letras en caché (1 hora).
pub const LYRICS_CACHE_TTL: Duration = Duration::from_secs(3600);

const LRCLIB_CLIENT: &str = "OpenWave/1.0";
const OPENWAVE_UA: &str = "OpenWave/1.0";
const GENIUS_PAGE_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36";

/// Configuración de endpoints, token y tiempos de espera de [`LyricsManager`].
#[derive(Clone, Debug)]
pub struct LyricsConfig {
    /// URL base de LRCLib (por defecto `https://lrclib.net`).
    pub lrclib_base: String,
    /// URL base de la API de Genius (por defecto `https://api.genius.com`).
    pub genius_api_base: String,
    /// Token de la API de Genius. `None` desactiva la fuente Genius.
    pub genius_token: Option<String>,
    /// Timeout de búsquedas (`/lyrics/search`, 12 s por defecto).
    pub search_timeout: Duration,
    /// Timeout de la obtención automática LRCLib (10 s por defecto).
    pub fetch_timeout: Duration,
}

impl Default for LyricsConfig {
    fn default() -> Self {
        Self {
            lrclib_base: LRCLIB_DEFAULT_BASE.to_string(),
            genius_api_base: GENIUS_DEFAULT_API_BASE.to_string(),
            genius_token: None,
            search_timeout: Duration::from_secs(12),
            fetch_timeout: Duration::from_secs(10),
        }
    }
}

impl LyricsConfig {
    /// Configuración con los valores por defecto y `GENIUS_TOKEN` leído del
    /// entorno (si existe y no está vacío).
    pub fn from_env() -> Self {
        let mut cfg = Self::default();
        cfg.genius_token = std::env::var("GENIUS_TOKEN")
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty());
        cfg
    }
}

/// Servicio de letras locales y remotas.
pub struct LyricsManager {
    pub(crate) deps: Arc<ServiceRegistry>,
    config: LyricsConfig,
}

impl LyricsManager {
    /// Constructor usado por `AppState`: lee `GENIUS_TOKEN` del entorno y usa
    /// los endpoints públicos de LRCLib/Genius.
    pub fn new(deps: Arc<ServiceRegistry>) -> Self {
        Self::with_config(deps, LyricsConfig::from_env())
    }

    /// Constructor con configuración explícita (endpoints/tiempos/token).
    pub fn with_config(deps: Arc<ServiceRegistry>, config: LyricsConfig) -> Self {
        Self { deps, config }
    }

    fn lrclib_url(&self, path: &str) -> String {
        format!(
            "{}/{}",
            self.config.lrclib_base.trim_end_matches('/'),
            path.trim_start_matches('/')
        )
    }

    fn genius_search_url(&self) -> String {
        format!(
            "{}/search",
            self.config.genius_api_base.trim_end_matches('/')
        )
    }

    async fn cache_get(&self, key: &str) -> Option<Value> {
        match self.deps.cache().api_get(key, Some(LYRICS_CACHE_TTL)).await {
            Ok(value) => value.filter(|v| !v.is_null()),
            Err(err) => {
                tracing::warn!("letras: error leyendo caché {key}: {err}");
                None
            }
        }
    }

    async fn cache_set_lines(&self, key: &str, lines: &[String]) {
        let value = Value::Array(lines.iter().cloned().map(Value::String).collect::<Vec<_>>());
        if let Err(err) = self
            .deps
            .cache()
            .api_set(key, value, Some(LYRICS_CACHE_TTL))
            .await
        {
            tracing::warn!("letras: error guardando caché {key}: {err}");
        }
    }

    /// Leer las líneas no vacías del `.lrc` local. `None` si no existe, el
    /// `video_id` es inválido o falla la lectura.
    async fn read_local_lrc(&self, video_id: &str) -> Option<Vec<String>> {
        if !is_valid_video_id(video_id) {
            return None;
        }
        let path = self.deps.config.lyrics_dir.join(format!("{video_id}.lrc"));
        match tokio::fs::read_to_string(&path).await {
            Ok(contents) => Some(
                contents
                    .lines()
                    .filter(|line| !line.trim().is_empty())
                    .map(str::to_string)
                    .collect(),
            ),
            Err(err) => {
                if err.kind() != std::io::ErrorKind::NotFound {
                    tracing::warn!("local lyrics {video_id}: {err}");
                }
                None
            }
        }
    }

    async fn local_lyrics_value(&self, video_id: &str) -> Value {
        match self.read_local_lrc(video_id).await {
            Some(lines) => json!({ "lyrics": lines }),
            None => json!({ "lyrics": Value::Null }),
        }
    }

    async fn fetch_watch_playlist(&self, video_id: &str) -> Option<Value> {
        match self
            .deps
            .ytmusic()
            .get_watch_playlist(video_id, 1, false)
            .await
        {
            Ok(value) => Some(value),
            Err(err) => {
                tracing::warn!("lyrics meta {video_id}: {err}");
                None
            }
        }
    }

    async fn fetch_yt_lyrics_by_id(&self, lyrics_id: &str) -> Option<Vec<String>> {
        match self.deps.ytmusic().get_lyrics_by_id(lyrics_id).await {
            Ok(value) => {
                let text = lyrics_text_from_value(&value)?;
                let lines = text
                    .trim()
                    .split('\n')
                    .map(str::trim)
                    .filter(|line| !line.is_empty())
                    .map(str::to_string)
                    .collect::<Vec<_>>();
                (!lines.is_empty()).then_some(lines)
            }
            Err(err) => {
                tracing::warn!("lyrics yt: {err}");
                None
            }
        }
    }

    async fn lrclib_exact(&self, title: &str, artist: &str) -> Option<Vec<String>> {
        let url = self.lrclib_url("/api/get");
        let response = self
            .deps
            .http
            .get(&url)
            .query(&[
                ("artist_name", artist),
                ("track_name", title),
                ("album_name", ""),
                ("duration", "0"),
            ])
            .header("Lrclib-Client", LRCLIB_CLIENT)
            .header(reqwest::header::USER_AGENT, OPENWAVE_UA)
            .timeout(self.config.fetch_timeout)
            .send()
            .await;
        let response = match response {
            Ok(resp) => resp,
            Err(err) => {
                tracing::warn!("lrclib: {err}");
                return None;
            }
        };
        if response.status().as_u16() != 200 {
            return None;
        }
        let data = match read_json(response).await {
            Ok(value) => value,
            Err(err) => {
                tracing::warn!("lrclib: JSON inválido: {err}");
                return None;
            }
        };
        let text = lrclib_item_text(&data)?;
        let lines = split_lyrics_lines(&text);
        (!lines.is_empty()).then_some(lines)
    }

    async fn lrclib_search_first(&self, title: &str, artist: Option<&str>) -> Option<Vec<String>> {
        let url = self.lrclib_url("/api/search");
        let mut request = self
            .deps
            .http
            .get(&url)
            .header("Lrclib-Client", LRCLIB_CLIENT)
            .header(reqwest::header::USER_AGENT, OPENWAVE_UA)
            .timeout(self.config.fetch_timeout);
        request = match artist {
            Some(artist) => request.query(&[("artist_name", artist), ("track_name", title)]),
            None => request.query(&[("track_name", title)]),
        };
        let response = match request.send().await {
            Ok(resp) => resp,
            Err(err) => {
                tracing::warn!("lrclib: {err}");
                return None;
            }
        };
        if response.status().as_u16() != 200 {
            return None;
        }
        let data = match read_json(response).await {
            Ok(value) => value,
            Err(err) => {
                tracing::warn!("lrclib: JSON inválido: {err}");
                return None;
            }
        };
        let items = data.as_array()?;
        for item in items.iter().take(5) {
            let Some(text) = lrclib_item_text(item) else {
                continue;
            };
            let lines = split_lyrics_lines(&text);
            if !lines.is_empty() {
                return Some(lines);
            }
        }
        None
    }

    async fn lrclib_song_lyrics(&self, title: &str, artist: &str) -> Option<Vec<String>> {
        if let Some(lines) = self.lrclib_exact(title, artist).await {
            return Some(lines);
        }
        if let Some(lines) = self.lrclib_search_first(title, Some(artist)).await {
            return Some(lines);
        }
        self.lrclib_search_first(title, None).await
    }

    async fn lrclib_search_results(&self, title: &str, artist: &str) -> Vec<Value> {
        let url = self.lrclib_url("/api/search");
        let response = self
            .deps
            .http
            .get(&url)
            .query(&[("artist_name", artist), ("track_name", title)])
            .header("Lrclib-Client", LRCLIB_CLIENT)
            .header(reqwest::header::USER_AGENT, OPENWAVE_UA)
            .timeout(self.config.search_timeout)
            .send()
            .await;
        let response = match response {
            Ok(resp) => resp,
            Err(err) => {
                tracing::warn!("lrclib search: {err}");
                return Vec::new();
            }
        };
        if !response.status().is_success() {
            return Vec::new();
        }
        let data = match read_json(response).await {
            Ok(value) => value,
            Err(err) => {
                tracing::warn!("lrclib search: JSON inválido: {err}");
                return Vec::new();
            }
        };
        let Some(items) = data.as_array() else {
            return Vec::new();
        };
        items
            .iter()
            .take(6)
            .filter_map(lrclib_search_result_item)
            .collect()
    }

    async fn ytmusic_search_results(&self, title: &str, artist: &str) -> Vec<Value> {
        let query = format!("{artist} {title}");
        let hits = match self.deps.ytmusic().search_raw(&query, "songs", 5).await {
            Ok(hits) => hits,
            Err(err) => {
                tracing::warn!("ytmusic lyrics: {err}");
                return Vec::new();
            }
        };
        let mut results = Vec::new();
        for hit in hits.iter().take(3) {
            let Some(video_id) = hit
                .get("videoId")
                .and_then(Value::as_str)
                .filter(|v| !v.is_empty())
            else {
                continue;
            };
            let watch = match self
                .deps
                .ytmusic()
                .get_watch_playlist(video_id, 1, false)
                .await
            {
                Ok(value) => value,
                Err(_) => continue,
            };
            let Some(lyrics_id) = lyrics_id_from_watch(&watch) else {
                continue;
            };
            let data = match self.deps.ytmusic().get_lyrics_by_id(&lyrics_id).await {
                Ok(value) => value,
                Err(_) => continue,
            };
            let Some(text) = lyrics_text_from_value(&data) else {
                continue;
            };
            let text = text.trim();
            if text.is_empty() {
                continue;
            }
            results.push(json!({
                "source": "YTMusic",
                "title": hit.get("title").and_then(Value::as_str).unwrap_or(""),
                "artist": artist_from_hit(hit),
                "synced": false,
                "text": text,
            }));
            break;
        }
        results
    }

    async fn genius_search_results(&self, title: &str, artist: &str) -> Vec<Value> {
        let token = match self
            .config
            .genius_token
            .as_deref()
            .map(str::trim)
            .filter(|token| !token.is_empty())
        {
            Some(token) => token,
            None => {
                tracing::warn!("genius search: GENIUS_TOKEN no configurado");
                return Vec::new();
            }
        };

        let url = self.genius_search_url();
        let query = format!("{artist} {title}");
        let response = self
            .deps
            .http
            .get(&url)
            .query(&[("q", query.as_str()), ("per_page", "10")])
            .header(reqwest::header::AUTHORIZATION, format!("Bearer {token}"))
            .header(reqwest::header::USER_AGENT, OPENWAVE_UA)
            .timeout(self.config.search_timeout)
            .send()
            .await;
        let response = match response {
            Ok(resp) => resp,
            Err(err) => {
                tracing::warn!("genius search: {err}");
                return Vec::new();
            }
        };
        if !response.status().is_success() {
            return Vec::new();
        }
        let data = match read_json(response).await {
            Ok(value) => value,
            Err(err) => {
                tracing::warn!("genius search: JSON inválido: {err}");
                return Vec::new();
            }
        };
        let hits = data
            .get("response")
            .and_then(|r| r.get("hits"))
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        if hits.is_empty() {
            return Vec::new();
        }

        let mut song_hits: Vec<Value> = hits
            .iter()
            .filter(|hit| genius_hit_is_valid(hit))
            .cloned()
            .collect();
        if song_hits.is_empty() {
            song_hits = hits
                .iter()
                .filter(|hit| hit.get("type").and_then(Value::as_str) == Some("song"))
                .cloned()
                .collect();
        }

        let mut results = Vec::new();
        for hit in song_hits.iter().take(3) {
            let result = hit.get("result").cloned().unwrap_or(Value::Null);
            let song_url = result
                .get("url")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            if song_url.is_empty() {
                continue;
            }
            let page = self
                .deps
                .http
                .get(&song_url)
                .header(reqwest::header::USER_AGENT, GENIUS_PAGE_UA)
                .timeout(self.config.search_timeout)
                .send()
                .await;
            let page = match page {
                Ok(resp) => resp,
                Err(err) => {
                    tracing::warn!("genius page: {err}");
                    continue;
                }
            };
            if !page.status().is_success() {
                continue;
            }
            let html = match page.text().await {
                Ok(html) => html,
                Err(err) => {
                    tracing::warn!("genius page: {err}");
                    continue;
                }
            };
            let Some(raw) = extract_genius_lyrics(&html) else {
                continue;
            };
            if raw.chars().count() > 80 {
                results.push(json!({
                    "source": "Genius",
                    "title": result.get("title").and_then(Value::as_str).unwrap_or(""),
                    "artist": result
                        .get("primary_artist")
                        .and_then(|a| a.get("name"))
                        .and_then(Value::as_str)
                        .unwrap_or(""),
                    "synced": false,
                    "text": raw,
                    "url": song_url,
                }));
                break;
            }
        }
        results
    }

    async fn search_lyrics_impl(&self, title: &str, artist: &str, source: &str) -> Value {
        let normalized = source.trim().to_ascii_lowercase();
        let results = match normalized.as_str() {
            "lrclib" => self.lrclib_search_results(title, artist).await,
            "ytmusic" => self.ytmusic_search_results(title, artist).await,
            "genius" => self.genius_search_results(title, artist).await,
            "musixmatch" => vec![json!({
                "source": "Musixmatch",
                "title": "",
                "artist": "",
                "synced": false,
                "text": "__NO_KEY__",
                "message": "Musixmatch requiere API key",
            })],
            _ => Vec::new(),
        };
        json!({ "results": results, "source": source })
    }

    async fn search_lyrics_multi_impl(&self, title: &str, artist: &str, sources: &str) -> Value {
        let source_list: Vec<String> = sources
            .split(',')
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty())
            .collect();
        let mut all_results: Vec<Value> = Vec::new();
        for source in &source_list {
            let data = self.search_lyrics_impl(title, artist, source).await;
            if let Some(results) = data.get("results").and_then(Value::as_array) {
                if !results.is_empty() {
                    all_results.extend(results.iter().cloned());
                    break;
                }
            }
        }
        let source = source_list
            .first()
            .cloned()
            .unwrap_or_else(|| "lrclib".to_string());
        json!({ "results": all_results, "source": source })
    }

    async fn get_lyrics_impl(&self, video_id: &str, title: &str, artist: &str) -> Value {
        let cache_key = format!("lyrics:{video_id}");
        if let Some(cached) = self.cache_get(&cache_key).await {
            return json!({ "lyrics": cached });
        }

        // Local-first: el `.lrc` guardado al descargar manda sobre la red.
        if let Some(lines) = self.read_local_lrc(video_id).await {
            if !lines.is_empty() {
                self.cache_set_lines(&cache_key, &lines).await;
                return json!({ "lyrics": lines, "source": "local" });
            }
        }

        let mut title = title.to_string();
        let mut artist = artist.to_string();
        let mut yt_lyrics_id: Option<String> = None;
        let mut watch_attempted = false;

        if title.is_empty() {
            watch_attempted = true;
            if let Some(playlist) = self.fetch_watch_playlist(video_id).await {
                let meta = parse_watch_playlist(&playlist);
                title = meta.title;
                artist = meta.artist;
                yt_lyrics_id = meta.lyrics_id;
            }
        }

        if !title.is_empty() {
            if let Some(lines) = self.lrclib_song_lyrics(&title, &artist).await {
                self.cache_set_lines(&cache_key, &lines).await;
                return json!({ "lyrics": lines, "source": "lrclib" });
            }
        }

        if yt_lyrics_id.is_none() && !watch_attempted {
            if let Some(playlist) = self.fetch_watch_playlist(video_id).await {
                yt_lyrics_id = lyrics_id_from_watch(&playlist);
            }
        }

        if let Some(lyrics_id) = yt_lyrics_id {
            if let Some(lines) = self.fetch_yt_lyrics_by_id(&lyrics_id).await {
                self.cache_set_lines(&cache_key, &lines).await;
                return json!({ "lyrics": lines, "source": "ytmusic" });
            }
        }

        json!({ "lyrics": Value::Null })
    }
}

#[async_trait]
impl LyricsService for LyricsManager {
    async fn get_local_lyrics(&self, video_id: &str) -> ApiResult<Value> {
        Ok(self.local_lyrics_value(video_id).await)
    }

    async fn search_lyrics(&self, title: &str, artist: &str, source: &str) -> ApiResult<Value> {
        Ok(self.search_lyrics_impl(title, artist, source).await)
    }

    async fn search_lyrics_multi(
        &self,
        title: &str,
        artist: &str,
        sources: &str,
    ) -> ApiResult<Value> {
        Ok(self.search_lyrics_multi_impl(title, artist, sources).await)
    }

    async fn get_lyrics(&self, video_id: &str, title: &str, artist: &str) -> ApiResult<Value> {
        Ok(self.get_lyrics_impl(video_id, title, artist).await)
    }
}

async fn read_json(response: reqwest::Response) -> Result<Value, String> {
    let bytes = response
        .bytes()
        .await
        .map_err(|e| format!("lectura fallida: {e}"))?;
    serde_json::from_slice(&bytes).map_err(|e| e.to_string())
}

/// Texto de un item de LRCLib: `syncedLyrics` si no está vacío; si no,
/// `plainLyrics`.
fn lrclib_item_text(item: &Value) -> Option<String> {
    let synced = item
        .get("syncedLyrics")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let plain = item
        .get("plainLyrics")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let text = if !synced.is_empty() { synced } else { plain };
    (!text.is_empty()).then(|| text.to_string())
}

fn lrclib_search_result_item(item: &Value) -> Option<Value> {
    let synced = item
        .get("syncedLyrics")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let plain = item
        .get("plainLyrics")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let text = if !synced.is_empty() {
        synced.clone()
    } else {
        plain
    };
    if text.is_empty() {
        return None;
    }
    Some(json!({
        "source": "LRCLib",
        "title": item.get("trackName").and_then(Value::as_str).unwrap_or(""),
        "artist": item.get("artistName").and_then(Value::as_str).unwrap_or(""),
        "duration": item.get("duration").cloned().unwrap_or(Value::Null),
        "synced": !synced.is_empty(),
        "text": text,
    }))
}

fn split_lyrics_lines(text: &str) -> Vec<String> {
    text.split('\n')
        .filter(|line| !line.trim().is_empty())
        .map(str::to_string)
        .collect()
}

struct WatchMeta {
    title: String,
    artist: String,
    lyrics_id: Option<String>,
}

fn parse_watch_playlist(value: &Value) -> WatchMeta {
    let track = value
        .get("tracks")
        .and_then(Value::as_array)
        .and_then(|tracks| tracks.first())
        .or_else(|| value.get("title").and_then(Value::as_str).map(|_| value));

    let title = track
        .and_then(|t| t.get("title"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let artist = track.map(track_artist).unwrap_or_default();
    let lyrics_id = track
        .and_then(lyrics_id_from_watch)
        .or_else(|| lyrics_id_from_watch(value));
    WatchMeta {
        title,
        artist,
        lyrics_id,
    }
}

fn track_artist(track: &Value) -> String {
    match track.get("artists") {
        Some(Value::Array(items)) => {
            let names: Vec<String> = items
                .iter()
                .filter_map(|artist| match artist {
                    Value::Object(map) => map
                        .get("name")
                        .or_else(|| map.get("title"))
                        .and_then(Value::as_str)
                        .map(str::to_string),
                    Value::String(name) => Some(name.clone()),
                    _ => None,
                })
                .collect();
            names.join(", ")
        }
        Some(Value::String(name)) => name.clone(),
        _ => track
            .get("artist")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
    }
}

fn artist_from_hit(hit: &Value) -> String {
    let artist = match hit.get("artists") {
        Some(Value::Array(items)) => {
            let names: Vec<String> = items
                .iter()
                .filter_map(|artist| match artist {
                    Value::Object(map) => map
                        .get("name")
                        .or_else(|| map.get("title"))
                        .and_then(Value::as_str)
                        .map(str::to_string),
                    Value::String(name) => Some(name.clone()),
                    _ => None,
                })
                .filter(|name| clean_artist_name(name))
                .collect();
            names.join(", ")
        }
        Some(Value::String(name)) if clean_artist_name(name) => name.clone(),
        _ => String::new(),
    };
    if !artist.is_empty() {
        return artist;
    }
    if let Some(name) = hit.get("artist").and_then(Value::as_str) {
        let name = name.trim();
        if !name.is_empty() && clean_artist_name(name) {
            return name.to_string();
        }
    }
    "Desconocido".to_string()
}

fn lyrics_id_from_watch(value: &Value) -> Option<String> {
    for key in ["lyrics", "lyricsId", "lyrics_id"] {
        match value.get(key) {
            Some(Value::String(id)) if !id.trim().is_empty() => {
                return Some(id.trim().to_string());
            }
            Some(Value::Object(map)) if key == "lyrics" => {
                if let Some(id) = ["browseId", "browse_id", "id", "lyricsId"]
                    .iter()
                    .find_map(|field| map.get(*field).and_then(Value::as_str))
                    .map(str::trim)
                    .filter(|id| !id.is_empty())
                {
                    return Some(id.to_string());
                }
            }
            _ => {}
        }
    }
    None
}

fn lines_from_json_array(items: &[Value]) -> Option<String> {
    let lines: Vec<&str> = items.iter().filter_map(Value::as_str).collect();
    (!lines.is_empty()).then(|| lines.join("\n"))
}

fn lyrics_text_from_value(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Array(items) => lines_from_json_array(items),
        Value::Object(map) => match map.get("lyrics").or_else(|| map.get("text")) {
            Some(Value::String(text)) => Some(text.clone()),
            Some(Value::Array(items)) => lines_from_json_array(items),
            _ => None,
        },
        _ => None,
    }
}

fn genius_hit_is_valid(hit: &Value) -> bool {
    if hit.get("type").and_then(Value::as_str) != Some("song") {
        return false;
    }
    let url = hit
        .get("result")
        .and_then(|r| r.get("url"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let url_lower = url.to_ascii_lowercase();
    !["/lists/", "/annotations/", "/videos/", "/articles/"]
        .iter()
        .any(|segment| url.contains(segment))
        && url_lower.contains("lyrics")
}

fn genius_container_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r#"(?s)data-lyrics-container="true"[^>]*>(.*?)</div>"#)
            .expect("regex de contenedores de Genius válida")
    })
}

fn genius_br_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)<br\s*/?>").expect("regex de <br> válida"))
}

fn genius_tags_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?s)<[^>]+>").expect("regex de etiquetas válida"))
}

fn genius_newlines_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\n{3,}").expect("regex de saltos válida"))
}

fn decode_genius_entities(raw: &str) -> String {
    raw.replace("&amp;", "&")
        .replace("&apos;", "'")
        .replace("&#x27;", "'")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
}

fn extract_genius_lyrics(html: &str) -> Option<String> {
    let containers: Vec<&str> = genius_container_re()
        .captures_iter(html)
        .filter_map(|captures| captures.get(1).map(|m| m.as_str()))
        .collect();
    if containers.is_empty() {
        return None;
    }
    let raw = containers.join("\n");
    let raw = genius_br_re().replace_all(&raw, "\n");
    let raw = genius_tags_re().replace_all(&raw, "");
    let raw = decode_genius_entities(&raw);
    let raw = genius_newlines_re().replace_all(&raw, "\n\n");
    Some(raw.trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lrclib_item_prefiere_synced_y_cae_a_plain() {
        let synced = json!({
            "syncedLyrics": "[00:01] Hola\n[00:02] Mundo",
            "plainLyrics": "Hola\nMundo",
        });
        assert_eq!(
            lrclib_item_text(&synced).unwrap(),
            "[00:01] Hola\n[00:02] Mundo"
        );

        let plain = json!({"syncedLyrics": Value::Null, "plainLyrics": " Solo texto "});
        assert_eq!(lrclib_item_text(&plain).unwrap(), "Solo texto");

        let vacio = json!({"syncedLyrics": "  ", "plainLyrics": ""});
        assert!(lrclib_item_text(&vacio).is_none());
    }

    #[test]
    fn lrclib_search_result_omite_items_vacios_y_conserva_duration() {
        let item = json!({
            "trackName": "Test Song",
            "artistName": "Test Artist",
            "duration": 200,
            "syncedLyrics": "[00:01] Hello",
            "plainLyrics": "",
        });
        let value = lrclib_search_result_item(&item).unwrap();
        assert_eq!(value["source"], "LRCLib");
        assert_eq!(value["title"], "Test Song");
        assert_eq!(value["artist"], "Test Artist");
        assert_eq!(value["duration"], 200);
        assert_eq!(value["synced"], true);
        assert_eq!(value["text"], "[00:01] Hello");

        let vacio = json!({"trackName": "X", "syncedLyrics": null, "plainLyrics": ""});
        assert!(lrclib_search_result_item(&vacio).is_none());
    }

    #[test]
    fn split_lyrics_lines_descarta_lineas_en_blanco() {
        let lines = split_lyrics_lines("linea 1\n\n  \nlinea 2\r\n");
        assert_eq!(lines, vec!["linea 1", "linea 2\r"]);
    }

    #[test]
    fn parse_watch_playlist_extrae_metadata_y_lyrics_id() {
        let playlist = json!({
            "tracks": [{
                "title": "Get Lucky",
                "artists": [{"name": "Daft Punk"}, {"name": "Pharrell Williams"}],
                "videoId": "4D7u5KF7SP8"
            }],
            "lyrics": "MPLYt_K8qWMWVqXGi-8"
        });
        let meta = parse_watch_playlist(&playlist);
        assert_eq!(meta.title, "Get Lucky");
        assert_eq!(meta.artist, "Daft Punk, Pharrell Williams");
        assert_eq!(meta.lyrics_id.as_deref(), Some("MPLYt_K8qWMWVqXGi-8"));

        let vacio = parse_watch_playlist(&json!({}));
        assert!(vacio.title.is_empty());
        assert!(vacio.artist.is_empty());
        assert!(vacio.lyrics_id.is_none());
    }

    #[test]
    fn lyrics_text_from_value_acepta_objeto_cadena_y_array() {
        assert_eq!(
            lyrics_text_from_value(&json!({"lyrics": "Linea 1\nLinea 2"})).unwrap(),
            "Linea 1\nLinea 2"
        );
        assert_eq!(lyrics_text_from_value(&json!("texto")).unwrap(), "texto");
        assert_eq!(
            lyrics_text_from_value(&json!({"lyrics": ["Linea 1", "Linea 2"]})).unwrap(),
            "Linea 1\nLinea 2"
        );
        assert!(lyrics_text_from_value(&json!({"lyrics": null})).is_none());
    }

    #[test]
    fn genius_extrae_contenedores_br_entidades_y_colapsa_saltos() {
        let html = r#"
            <div data-lyrics-container="true" class="x">
                Primera línea &amp; otra<br>Segunda &apos;línea&apos;<br/>
                <span>Tercera</span> &quot;cita&quot;
            </div>
            <div data-lyrics-container="true">Otra estrofa &#x27;ok&#x27;</div>
        "#;
        let text = extract_genius_lyrics(html).unwrap();
        assert!(text.contains("Primera línea & otra"));
        assert!(text.contains("Segunda 'línea'"));
        assert!(text.contains("Tercera \"cita\""));
        assert!(text.contains("Otra estrofa 'ok'"));
        assert!(text.contains("\nOtra estrofa"));
    }

    #[test]
    fn genius_colapsa_tres_o_mas_saltos_y_devuelve_none_sin_contenedores() {
        let html = r#"<div data-lyrics-container="true">A<br><br><br><br>B</div>"#;
        let text = extract_genius_lyrics(html).unwrap();
        assert_eq!(text, "A\n\nB");
        assert!(extract_genius_lyrics("<html><body>sin letra</body></html>").is_none());
    }

    #[test]
    fn genius_filtra_hits_validos() {
        let valido = json!({
            "type": "song",
            "result": {"url": "https://genius.com/Artista-cancion-lyrics"}
        });
        assert!(genius_hit_is_valid(&valido));

        let lista = json!({
            "type": "song",
            "result": {"url": "https://genius.com/lists/algo"}
        });
        assert!(!genius_hit_is_valid(&lista));

        let articulo = json!({
            "type": "article",
            "result": {"url": "https://genius.com/Artista-lyrics"}
        });
        assert!(!genius_hit_is_valid(&articulo));
    }
}
