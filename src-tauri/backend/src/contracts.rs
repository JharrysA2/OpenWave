//! Contratos compartidos entre rutas y módulos de la Ola B.
//!
//! Los módulos concretos (`db.rs`, `cache.rs`, `ytmusic/...`, etc.) implementan
//! estos traits. Las rutas solo dependen de los traits a través de `AppState`
//! para que cada módulo pueda sustituirse sin tocar archivos compartidos.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::time::Duration;

use async_trait::async_trait;
use bytes::Bytes;
use futures::Stream;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::security::ApiResult;

/// Flujo de bytes para respuestas de audio/vídeo en streaming.
pub type ByteStream = Pin<Box<dyn Stream<Item = Result<Bytes, std::io::Error>> + Send + 'static>>;

/// Miniatura con dimensiones (array `thumbnails[]` del frontend).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Thumbnail {
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub width: u32,
    #[serde(default)]
    pub height: u32,
}

/// Canción normalizada con el contrato JSON que consume el frontend.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Song {
    #[serde(default)]
    pub video_id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub artist: String,
    #[serde(default)]
    pub album: String,
    #[serde(default)]
    pub album_browse_id: String,
    #[serde(default)]
    pub artist_browse_id: String,
    #[serde(default)]
    pub thumbnail: String,
    #[serde(default)]
    pub thumbnails: Vec<Thumbnail>,
    #[serde(default)]
    pub duration: u64,
    #[serde(default)]
    pub downloaded: bool,
    #[serde(default)]
    pub cover_local: String,
}

/// Entrada de historial tal como la envía/guarda el frontend.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryEntry {
    #[serde(default)]
    pub video_id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub artist: String,
    #[serde(default)]
    pub thumbnail: String,
    #[serde(default)]
    pub thumbnails: Vec<Thumbnail>,
    #[serde(default)]
    pub duration: u64,
    #[serde(default)]
    pub album_browse_id: String,
    #[serde(default)]
    pub artist_browse_id: String,
    #[serde(default)]
    pub album_title: String,
    #[serde(default)]
    pub album_type: String,
}

/// Fila de historial devuelta por la BD (incluye contador y última fecha).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryItem {
    #[serde(flatten)]
    pub entry: HistoryEntry,
    #[serde(default)]
    pub play_count: i64,
    #[serde(default)]
    pub last_played_at: String,
}

/// Reproducción reciente agregada para calcular la «Canción Ancla».
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RecentPlay {
    pub video_id: String,
    pub title: String,
    pub artist: String,
    pub thumbnail: String,
    #[serde(default)]
    pub thumbnails: Vec<Thumbnail>,
    #[serde(default)]
    pub duration: u64,
    pub plays: i64,
    pub last_played_at: String,
}

/// Resumen de playlist (listado con nº de canciones y primera portada).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PlaylistSummary {
    pub id: i64,
    pub name: String,
    #[serde(default)]
    pub color: Option<String>,
    #[serde(default)]
    pub cover: Option<String>,
    #[serde(default)]
    pub created_at: Option<String>,
    #[serde(default)]
    pub song_count: i64,
    #[serde(default)]
    pub first_cover: Option<String>,
}

/// Respuesta al crear una playlist.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PlaylistCreated {
    pub id: i64,
    pub name: String,
    #[serde(default)]
    pub color: Option<String>,
    #[serde(default)]
    pub cover: Option<String>,
    #[serde(default)]
    pub song_count: i64,
}

/// Canción dentro de una playlist (shape de la API).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistSong {
    #[serde(default)]
    pub video_id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub artist: String,
    #[serde(default)]
    pub thumbnail: String,
    #[serde(default)]
    pub thumbnails: Vec<Thumbnail>,
    #[serde(default)]
    pub duration: u64,
}

/// Metadatos persistidos de una descarga (tabla `downloads`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadRecord {
    #[serde(default)]
    pub video_id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub artist: String,
    #[serde(default)]
    pub thumbnail: String,
    #[serde(default)]
    pub thumbnails: Vec<Thumbnail>,
    #[serde(default)]
    pub duration: u64,
    #[serde(default)]
    pub file_path: String,
    #[serde(default)]
    pub downloaded_at: String,
    #[serde(default)]
    pub album_title: String,
    #[serde(default)]
    pub album_type: String,
    #[serde(default)]
    pub album_browse_id: String,
    #[serde(default)]
    pub artist_browse_id: String,
}

fn default_quality() -> String {
    "192".to_string()
}

/// Solicitud de descarga individual (body de `POST /download/{video_id}`).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DownloadRequest {
    #[serde(alias = "video_id")]
    pub video_id: String,
    pub title: String,
    pub artist: String,
    pub thumbnail: String,
    pub thumbnails: Vec<Thumbnail>,
    pub duration: u64,
    #[serde(alias = "album_title")]
    pub album_title: String,
    #[serde(alias = "album_type")]
    pub album_type: String,
    #[serde(alias = "album_browse_id")]
    pub album_browse_id: String,
    #[serde(alias = "artist_browse_id")]
    pub artist_browse_id: String,
    #[serde(default = "default_quality")]
    pub quality: String,
    pub year: String,
}

impl Default for DownloadRequest {
    fn default() -> Self {
        Self {
            video_id: String::new(),
            title: String::new(),
            artist: String::new(),
            thumbnail: String::new(),
            thumbnails: Vec::new(),
            duration: 0,
            album_title: String::new(),
            album_type: String::new(),
            album_browse_id: String::new(),
            artist_browse_id: String::new(),
            quality: default_quality(),
            year: String::new(),
        }
    }
}

/// Body de `/queue/feedback`.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct FeedbackRequest {
    #[serde(alias = "video_id")]
    pub video_id: String,
    pub action: String,
    pub artist: String,
    pub title: String,
}

/// Progreso de descarga o de preparación de vídeo (también serializado en SSE).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Progress {
    pub status: String,
    #[serde(default)]
    pub progress: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub desfase: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub done: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub errors: Option<u64>,
}

impl Progress {
    pub fn status(status: impl Into<String>) -> Self {
        Self {
            status: status.into(),
            ..Self::default()
        }
    }
}

/// Estadísticas de caché (`GET /cache/stats`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CacheStats {
    pub stream: usize,
    pub api: usize,
    pub disk: usize,
    pub bytes: u64,
}

/// Resultado de vaciar cachés (`POST /cache/clear`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CacheClearResult {
    pub ok: bool,
    pub stream: usize,
    pub api: usize,
    pub disk: usize,
}

/// URL de audio cacheada con sus cabeceras de petición.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CachedUrl {
    pub url: String,
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
}

/// URL de streaming resuelta por yt-dlp / YouTube.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResolvedStream {
    pub url: String,
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    #[serde(default)]
    pub duration: u64,
}

/// Respuesta de rango reenviada del upstream (audio de YouTube).
pub struct UpstreamRange {
    pub status: u16,
    pub headers: BTreeMap<String, String>,
    pub body: ByteStream,
}

/// Vídeo de fondo cacheado en disco (`GET /videos`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CachedVideo {
    pub video_id: String,
    pub size: u64,
    pub date: i64,
    #[serde(default)]
    pub quality: Option<i32>,
}

/// Resultado de vaciar la caché de vídeos (`DELETE /videos`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VideoClearResult {
    pub n: usize,
    pub bytes: u64,
}

/// Resolución de videoclip oficial guardada/consultada en BD.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VideoClipResolution {
    pub consulted: bool,
    pub official_id: Option<String>,
}

/// Clave de caché de URL de streaming: estándar conserva el video_id simple;
/// otras calidades usan `video_id@calidad`.
pub fn stream_cache_key(video_id: &str, quality: &str) -> String {
    if quality == "standard" {
        video_id.to_string()
    } else {
        format!("{video_id}@{quality}")
    }
}

/// Almacenamiento/DB (historial, playlists, feedback, descargas, videoclip y
/// desfase). Implementación esperada: SQLite con WAL.
#[async_trait]
pub trait DatabaseService: Send + Sync {
    async fn init(&self) -> ApiResult<()>;

    // Historial y recomendaciones
    async fn log_history(&self, entry: HistoryEntry) -> ApiResult<()>;
    async fn get_history(&self, limit: usize) -> ApiResult<Vec<HistoryItem>>;
    async fn get_recent_history(&self, limit: usize) -> ApiResult<Vec<HistoryItem>>;
    async fn get_top_history(&self, limit: usize) -> ApiResult<Vec<HistoryItem>>;
    async fn get_top_artists(&self, limit: usize) -> ApiResult<Vec<String>>;
    async fn delete_history(&self, video_ids: &[String]) -> ApiResult<()>;
    async fn clear_history(&self) -> ApiResult<()>;
    async fn import_history(&self, entries: &[Value]) -> ApiResult<usize>;
    async fn get_recent_plays(&self, hours: i64, limit: usize) -> ApiResult<Vec<RecentPlay>>;
    async fn get_long_term_video_ids(&self) -> ApiResult<Vec<String>>;
    /// Mapa `video_id -> (title, artist)` recorriendo history, downloads y
    /// playlist_songs (para mostrar títulos en `/videos`).
    async fn get_song_metadata_map(&self) -> ApiResult<HashMap<String, (String, String)>>;

    // Feedback
    async fn record_feedback(
        &self,
        video_id: &str,
        action: &str,
        artist: &str,
        title: &str,
    ) -> ApiResult<()>;
    async fn get_artist_feedback_scores(
        &self,
        artist_names: &[String],
    ) -> ApiResult<HashMap<String, f64>>;

    // Playlists
    async fn list_playlists(&self) -> ApiResult<Vec<PlaylistSummary>>;
    async fn create_playlist(
        &self,
        name: &str,
        color: Option<&str>,
        cover: Option<&str>,
    ) -> ApiResult<PlaylistCreated>;
    async fn update_playlist(
        &self,
        id: i64,
        name: Option<&str>,
        color: Option<&str>,
        cover: Option<&str>,
    ) -> ApiResult<()>;
    /// Variante trivalente para distinguir campo ausente (`None`) de `null`
    /// explícito (`Some(None)`), como el PUT de Python: `null` limpia el valor.
    /// Por defecto delega en `update_playlist` para no romper mocks antiguos.
    async fn update_playlist_fields(
        &self,
        id: i64,
        name: Option<Option<&str>>,
        color: Option<Option<&str>>,
        cover: Option<Option<&str>>,
    ) -> ApiResult<()> {
        self.update_playlist(id, name.flatten(), color.flatten(), cover.flatten())
            .await
    }
    async fn delete_playlist(&self, id: i64) -> ApiResult<()>;
    async fn get_playlist_songs(&self, id: i64) -> ApiResult<Vec<PlaylistSong>>;
    async fn add_playlist_songs(
        &self,
        id: i64,
        video_ids: &[String],
        songs_meta: &[Value],
    ) -> ApiResult<()>;
    async fn remove_playlist_song(&self, id: i64, video_id: &str) -> ApiResult<()>;
    async fn reorder_playlist(&self, id: i64, video_ids: &[String]) -> ApiResult<()>;
    async fn import_playlists(&self, playlists: &[Value]) -> ApiResult<usize>;

    // Descargas (tabla)
    async fn upsert_download(&self, record: DownloadRecord) -> ApiResult<()>;
    async fn list_downloads(&self) -> ApiResult<Vec<DownloadRecord>>;
    async fn get_download(&self, video_id: &str) -> ApiResult<Option<DownloadRecord>>;
    async fn delete_download(&self, video_id: &str) -> ApiResult<()>;
    async fn delete_downloads(&self, video_ids: &[String]) -> ApiResult<()>;
    async fn clear_downloads(&self) -> ApiResult<()>;

    // Videoclip oficial y desfase
    async fn get_videoclip_oficial(
        &self,
        video_id: &str,
        vigencia: Option<Duration>,
    ) -> ApiResult<(bool, Option<String>)>;
    async fn set_videoclip_oficial(
        &self,
        video_id: &str,
        official_id: Option<&str>,
        desajuste: Option<i64>,
        desfase: Option<f64>,
    ) -> ApiResult<()>;
    async fn get_desfase_videoclip(&self, video_id: &str) -> ApiResult<(Option<i64>, Option<f64>)>;
    async fn set_desfase_videoclip(&self, video_id: &str, desfase: Option<f64>) -> ApiResult<()>;
    async fn delete_videoclip_oficial(&self, video_id: &str) -> ApiResult<()>;
    async fn delete_all_videoclip_oficial(&self) -> ApiResult<()>;
}

/// Cachés en memoria/disco: API, URL de streaming y progreso de descarga/vídeo.
#[async_trait]
pub trait CacheService: Send + Sync {
    async fn api_get(&self, key: &str, ttl: Option<Duration>) -> ApiResult<Option<Value>>;
    async fn api_set(&self, key: &str, value: Value, ttl: Option<Duration>) -> ApiResult<()>;
    async fn api_delete(&self, key: &str) -> ApiResult<()>;

    async fn get_cached_url(&self, key: &str) -> ApiResult<Option<CachedUrl>>;
    async fn cache_url(
        &self,
        key: &str,
        url: &str,
        headers: BTreeMap<String, String>,
    ) -> ApiResult<()>;
    async fn invalidate_cached_url(&self, key: &str) -> ApiResult<()>;

    async fn download_progress(&self, key: &str) -> ApiResult<Option<Progress>>;
    async fn set_download_progress(&self, key: &str, progress: Progress) -> ApiResult<()>;
    async fn video_progress(&self, video_id: &str) -> ApiResult<Option<Progress>>;
    async fn set_video_progress(&self, video_id: &str, progress: Progress) -> ApiResult<()>;
    async fn clear_video_progress(&self, video_id: Option<&str>) -> ApiResult<()>;

    async fn stats(&self) -> ApiResult<CacheStats>;
    async fn clear_all(&self) -> ApiResult<CacheClearResult>;
}

/// Gestión del `cookies.txt` del usuario (cookies de YouTube).
#[async_trait]
pub trait CookiesService: Send + Sync {
    async fn status(&self) -> ApiResult<Value>;
    async fn save(&self, content: String) -> ApiResult<Value>;
    async fn check_saved(&self) -> ApiResult<Value>;
    async fn delete(&self) -> ApiResult<Value>;
    /// Ruta del fichero de cookies si existe (para yt-dlp).
    async fn cookie_file(&self) -> ApiResult<Option<PathBuf>>;
    /// Variantes de opciones de autenticación para yt-dlp (cookies.txt primero,
    /// después navegadores soportados).
    async fn auth_variants(&self) -> ApiResult<Vec<Value>>;
}

/// Identidad del paquete sparse de Windows.
#[async_trait]
pub trait IdentityService: Send + Sync {
    async fn status(&self, force: bool) -> ApiResult<Value>;
    async fn repair(&self) -> ApiResult<Value>;
}

/// YouTube Music: búsqueda, charts, álbumes, artistas, canciones, cola,
/// letras nativas y búsqueda de vídeos.
#[async_trait]
pub trait YtMusicService: Send + Sync {
    /// Búsqueda combinada: `{results, artists, albums}` ya normalizada.
    async fn search(&self, query: &str, limit: usize) -> ApiResult<Value>;
    /// Búsqueda de vídeos de YouTube: `{results}`.
    async fn search_videos(&self, query: &str, limit: usize) -> ApiResult<Value>;
    /// Búsqueda cruda con filtro ytmusicapi (`songs`, `artists`, `albums`...).
    async fn search_raw(&self, query: &str, filter: &str, limit: usize) -> ApiResult<Vec<Value>>;

    async fn get_charts(&self, country: Option<&str>) -> ApiResult<Value>;
    async fn get_chart_songs(&self, country: Option<&str>, limit: usize) -> ApiResult<Vec<Value>>;

    async fn get_album(&self, browse_id: &str) -> ApiResult<Value>;
    async fn get_song(&self, video_id: &str) -> ApiResult<Value>;
    async fn get_song_album(&self, video_id: &str) -> ApiResult<Value>;
    async fn get_song_details(&self, video_id: &str) -> ApiResult<Value>;
    async fn get_artist(&self, browse_id: &str) -> ApiResult<Value>;
    async fn get_artist_albums(&self, browse_id: &str) -> ApiResult<Value>;
    async fn get_artist_songs(&self, browse_id: &str) -> ApiResult<Value>;
    async fn get_related_artists(&self, browse_id: &str) -> ApiResult<Value>;

    async fn get_watch_playlist(
        &self,
        video_id: &str,
        limit: usize,
        radio: bool,
    ) -> ApiResult<Value>;
    async fn get_playlist(&self, playlist_id: &str, limit: Option<usize>) -> ApiResult<Value>;
    async fn get_lyrics_by_id(&self, lyrics_id: &str) -> ApiResult<Value>;
    async fn get_queue(
        &self,
        video_id: &str,
        limit: usize,
        artist: Option<&str>,
    ) -> ApiResult<Value>;
    async fn rate_song(&self, video_id: &str, rating: &str) -> ApiResult<()>;
}

/// Media/yt-dlp de bajo nivel: resolución de URLs y extracción genérica.
#[async_trait]
pub trait YtdlpService: Send + Sync {
    async fn resolve_audio_url(
        &self,
        video_id: &str,
        quality: &str,
        force_refresh: bool,
    ) -> ApiResult<ResolvedStream>;
    async fn extract_info(&self, url: &str) -> ApiResult<Value>;
}

/// Streaming de audio: URL directa, proxy con Range, fallback y baja calidad.
#[async_trait]
pub trait StreamingService: Send + Sync {
    async fn get_audio_url(&self, video_id: &str, quality: &str) -> ApiResult<ResolvedStream>;
    async fn upstream_range_stream(
        &self,
        video_id: &str,
        quality: &str,
        range_header: Option<&str>,
    ) -> ApiResult<UpstreamRange>;
    async fn stream_audio_generator(&self, video_id: &str, quality: &str) -> ApiResult<ByteStream>;
    async fn prefetch(&self, video_id: &str, quality: &str) -> ApiResult<()>;
    async fn ensure_low_quality(&self, video_id: &str) -> ApiResult<PathBuf>;
    async fn warm_low_quality(&self, video_id: &str) -> ApiResult<()>;
    async fn low_quality_path(&self, video_id: &str) -> ApiResult<PathBuf>;
}

/// Descargas de canciones/álbumes a disco y su gestión.
#[async_trait]
pub trait DownloadsService: Send + Sync {
    async fn start_download(&self, request: DownloadRequest) -> ApiResult<Value>;
    async fn start_album_download(&self, request: Value) -> ApiResult<Value>;
    async fn list_downloads(&self) -> ApiResult<Vec<Value>>;
    async fn delete_download(&self, video_id: &str) -> ApiResult<()>;
    async fn delete_downloads(&self, video_ids: &[String]) -> ApiResult<()>;
    async fn delete_all_downloads(&self) -> ApiResult<()>;
    async fn is_downloaded(&self, video_id: &str) -> ApiResult<bool>;
    async fn mp3_path(&self, video_id: &str) -> ApiResult<PathBuf>;
}

/// Letras locales y remotas (LRCLib, YTMusic, Genius).
#[async_trait]
pub trait LyricsService: Send + Sync {
    async fn get_local_lyrics(&self, video_id: &str) -> ApiResult<Value>;
    async fn search_lyrics(&self, title: &str, artist: &str, source: &str) -> ApiResult<Value>;
    async fn search_lyrics_multi(
        &self,
        title: &str,
        artist: &str,
        sources: &str,
    ) -> ApiResult<Value>;
    async fn get_lyrics(&self, video_id: &str, title: &str, artist: &str) -> ApiResult<Value>;
}

/// Resolver del videoclip oficial de una canción.
#[async_trait]
pub trait VideoClipResolver: Send + Sync {
    async fn resolve_videoclip(&self, video_id: &str, use_cache: bool)
        -> ApiResult<Option<String>>;
}

/// Vídeo de fondo de la pantalla de letras: preparación, caché y desfase.
#[async_trait]
pub trait VideoBackgroundService: Send + Sync {
    async fn prepare_video(
        &self,
        video_id: &str,
        use_official: bool,
        max_height: Option<u32>,
    ) -> ApiResult<()>;
    async fn quality_sufficient(&self, video_id: &str, max_height: Option<u32>) -> ApiResult<bool>;
    async fn is_prepared(&self, video_id: &str) -> ApiResult<bool>;
    async fn output_path(&self, video_id: &str) -> ApiResult<Option<PathBuf>>;
    async fn sin_videoclip(&self, video_id: &str) -> ApiResult<bool>;
    async fn saved_desfase(&self, video_id: &str) -> ApiResult<f64>;
    async fn list_cached_videos(&self) -> ApiResult<Vec<CachedVideo>>;
    async fn cache_size(&self) -> ApiResult<u64>;
    async fn evict_if_needed(&self) -> ApiResult<usize>;
    async fn delete_video(&self, video_id: &str) -> ApiResult<bool>;
    async fn delete_all_videos(&self) -> ApiResult<VideoClearResult>;
}

/// Medición de desfase entre videoclip y canción.
#[async_trait]
pub trait DesfaseService: Send + Sync {
    async fn measure(
        &self,
        video_path: &Path,
        song_path: &Path,
        ffmpeg: &str,
    ) -> ApiResult<Option<f64>>;
    fn offset_from_envelopes(&self, video: &[f64], song: &[f64]) -> ApiResult<Option<f64>>;
}
