#![allow(dead_code)]

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use serde_json::{json, Value};

use openwave_backend::contracts::{
    CacheClearResult, CacheService, CacheStats, CachedUrl, CachedVideo, CookiesService,
    DatabaseService, DesfaseService, DownloadRecord, HistoryEntry, HistoryItem, PlaylistCreated,
    PlaylistSong, PlaylistSummary, Progress, RecentPlay, VideoBackgroundService, VideoClearResult,
    VideoClipResolver, YtMusicService,
};
use openwave_backend::desfase::desfase_por_envolventes;
use openwave_backend::security::{ApiResult, AppError};
use openwave_backend::video_background::{
    AudioAttempt, CancelToken, DownloadAttempt, MediaProgressEvent, ProgressCallback,
    VideoMediaBackend,
};

fn no_impl<T>(op: &str) -> ApiResult<T> {
    Err(AppError::unimplemented(op))
}

// ---------------------------------------------------------------------------
// Base de datos falsa (solo videoclip/desfase + metadata de canciones)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Default)]
pub struct ClipRow {
    pub oficial_id: Option<String>,
    pub desajuste: Option<i64>,
    pub desfase: Option<f64>,
    pub edad: Duration,
}

pub struct MockDb {
    pub clips: Mutex<HashMap<String, ClipRow>>,
    pub metadata: Mutex<HashMap<String, (String, String)>>,
    pub delete_calls: Mutex<Vec<String>>,
    pub delete_all_calls: Mutex<usize>,
}

impl MockDb {
    pub fn new() -> Self {
        Self {
            clips: Mutex::new(HashMap::new()),
            metadata: Mutex::new(HashMap::new()),
            delete_calls: Mutex::new(Vec::new()),
            delete_all_calls: Mutex::new(0),
        }
    }

    pub fn seed_clip(
        &self,
        video_id: &str,
        oficial: Option<&str>,
        desajuste: Option<i64>,
        desfase: Option<f64>,
    ) {
        self.clips.lock().unwrap().insert(
            video_id.to_string(),
            ClipRow {
                oficial_id: oficial.map(str::to_string),
                desajuste,
                desfase,
                edad: Duration::ZERO,
            },
        );
    }

    pub fn age_clip(&self, video_id: &str, edad: Duration) {
        if let Some(row) = self.clips.lock().unwrap().get_mut(video_id) {
            row.edad = edad;
        }
    }

    pub fn get_row(&self, video_id: &str) -> Option<ClipRow> {
        self.clips.lock().unwrap().get(video_id).cloned()
    }
}

#[async_trait]
impl DatabaseService for MockDb {
    async fn init(&self) -> ApiResult<()> {
        no_impl("init")
    }
    async fn log_history(&self, _entry: HistoryEntry) -> ApiResult<()> {
        no_impl("log_history")
    }
    async fn get_history(&self, _limit: usize) -> ApiResult<Vec<HistoryItem>> {
        no_impl("get_history")
    }
    async fn get_recent_history(&self, _limit: usize) -> ApiResult<Vec<HistoryItem>> {
        no_impl("get_recent_history")
    }
    async fn get_top_history(&self, _limit: usize) -> ApiResult<Vec<HistoryItem>> {
        no_impl("get_top_history")
    }
    async fn get_top_artists(&self, _limit: usize) -> ApiResult<Vec<String>> {
        no_impl("get_top_artists")
    }
    async fn delete_history(&self, _video_ids: &[String]) -> ApiResult<()> {
        no_impl("delete_history")
    }
    async fn clear_history(&self) -> ApiResult<()> {
        no_impl("clear_history")
    }
    async fn import_history(&self, _entries: &[Value]) -> ApiResult<usize> {
        no_impl("import_history")
    }
    async fn get_recent_plays(&self, _hours: i64, _limit: usize) -> ApiResult<Vec<RecentPlay>> {
        no_impl("get_recent_plays")
    }
    async fn get_long_term_video_ids(&self) -> ApiResult<Vec<String>> {
        no_impl("get_long_term_video_ids")
    }
    async fn get_song_metadata_map(&self) -> ApiResult<HashMap<String, (String, String)>> {
        Ok(self.metadata.lock().unwrap().clone())
    }
    async fn record_feedback(
        &self,
        _video_id: &str,
        _action: &str,
        _artist: &str,
        _title: &str,
    ) -> ApiResult<()> {
        no_impl("record_feedback")
    }
    async fn get_artist_feedback_scores(
        &self,
        _artist_names: &[String],
    ) -> ApiResult<HashMap<String, f64>> {
        no_impl("get_artist_feedback_scores")
    }
    async fn list_playlists(&self) -> ApiResult<Vec<PlaylistSummary>> {
        no_impl("list_playlists")
    }
    async fn create_playlist(
        &self,
        _name: &str,
        _color: Option<&str>,
        _cover: Option<&str>,
    ) -> ApiResult<PlaylistCreated> {
        no_impl("create_playlist")
    }
    async fn update_playlist(
        &self,
        _id: i64,
        _name: Option<&str>,
        _color: Option<&str>,
        _cover: Option<&str>,
    ) -> ApiResult<()> {
        no_impl("update_playlist")
    }
    async fn delete_playlist(&self, _id: i64) -> ApiResult<()> {
        no_impl("delete_playlist")
    }
    async fn get_playlist_songs(&self, _id: i64) -> ApiResult<Vec<PlaylistSong>> {
        no_impl("get_playlist_songs")
    }
    async fn add_playlist_songs(
        &self,
        _id: i64,
        _video_ids: &[String],
        _songs_meta: &[Value],
    ) -> ApiResult<()> {
        no_impl("add_playlist_songs")
    }
    async fn remove_playlist_song(&self, _id: i64, _video_id: &str) -> ApiResult<()> {
        no_impl("remove_playlist_song")
    }
    async fn reorder_playlist(&self, _id: i64, _video_ids: &[String]) -> ApiResult<()> {
        no_impl("reorder_playlist")
    }
    async fn import_playlists(&self, _playlists: &[Value]) -> ApiResult<usize> {
        no_impl("import_playlists")
    }
    async fn upsert_download(&self, _record: DownloadRecord) -> ApiResult<()> {
        no_impl("upsert_download")
    }
    async fn list_downloads(&self) -> ApiResult<Vec<DownloadRecord>> {
        no_impl("list_downloads")
    }
    async fn get_download(&self, _video_id: &str) -> ApiResult<Option<DownloadRecord>> {
        no_impl("get_download")
    }
    async fn delete_download(&self, _video_id: &str) -> ApiResult<()> {
        no_impl("delete_download")
    }
    async fn delete_downloads(&self, _video_ids: &[String]) -> ApiResult<()> {
        no_impl("delete_downloads")
    }
    async fn clear_downloads(&self) -> ApiResult<()> {
        no_impl("clear_downloads")
    }
    async fn get_videoclip_oficial(
        &self,
        video_id: &str,
        vigencia: Option<Duration>,
    ) -> ApiResult<(bool, Option<String>)> {
        let guard = self.clips.lock().unwrap();
        let Some(row) = guard.get(video_id) else {
            return Ok((false, None));
        };
        if row.oficial_id.is_none() {
            if let Some(vigencia) = vigencia {
                if row.edad > vigencia {
                    return Ok((false, None));
                }
            }
        }
        Ok((true, row.oficial_id.clone()))
    }
    async fn set_videoclip_oficial(
        &self,
        video_id: &str,
        official_id: Option<&str>,
        desajuste: Option<i64>,
        desfase: Option<f64>,
    ) -> ApiResult<()> {
        let mut guard = self.clips.lock().unwrap();
        let row = guard.entry(video_id.to_string()).or_default();
        row.oficial_id = official_id.map(str::to_string);
        if desajuste.is_some() {
            row.desajuste = desajuste;
        }
        if desfase.is_some() {
            row.desfase = desfase;
        }
        row.edad = Duration::ZERO;
        Ok(())
    }
    async fn get_desfase_videoclip(&self, video_id: &str) -> ApiResult<(Option<i64>, Option<f64>)> {
        let guard = self.clips.lock().unwrap();
        match guard.get(video_id) {
            Some(row) => Ok((row.desajuste, row.desfase)),
            None => Ok((None, None)),
        }
    }
    async fn set_desfase_videoclip(&self, video_id: &str, desfase: Option<f64>) -> ApiResult<()> {
        if let Some(row) = self.clips.lock().unwrap().get_mut(video_id) {
            row.desfase = desfase;
        }
        Ok(())
    }
    async fn delete_videoclip_oficial(&self, video_id: &str) -> ApiResult<()> {
        self.clips.lock().unwrap().remove(video_id);
        self.delete_calls.lock().unwrap().push(video_id.to_string());
        Ok(())
    }
    async fn delete_all_videoclip_oficial(&self) -> ApiResult<()> {
        self.clips.lock().unwrap().clear();
        *self.delete_all_calls.lock().unwrap() += 1;
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Caché falsa (progreso de vídeo y API básica)
// ---------------------------------------------------------------------------

pub struct MockCache {
    pub video: Mutex<HashMap<String, Progress>>,
    pub api: Mutex<HashMap<String, Value>>,
    pub cleared: Mutex<Vec<Option<String>>>,
}

impl MockCache {
    pub fn new() -> Self {
        Self {
            video: Mutex::new(HashMap::new()),
            api: Mutex::new(HashMap::new()),
            cleared: Mutex::new(Vec::new()),
        }
    }

    pub fn set_video_now(&self, video_id: &str, progress: Progress) {
        self.video
            .lock()
            .unwrap()
            .insert(video_id.to_string(), progress);
    }

    pub fn get_video_now(&self, video_id: &str) -> Option<Progress> {
        self.video.lock().unwrap().get(video_id).cloned()
    }
}

#[async_trait]
impl CacheService for MockCache {
    async fn api_get(&self, key: &str, _ttl: Option<Duration>) -> ApiResult<Option<Value>> {
        Ok(self.api.lock().unwrap().get(key).cloned())
    }
    async fn api_set(&self, key: &str, value: Value, _ttl: Option<Duration>) -> ApiResult<()> {
        self.api.lock().unwrap().insert(key.to_string(), value);
        Ok(())
    }
    async fn api_delete(&self, key: &str) -> ApiResult<()> {
        self.api.lock().unwrap().remove(key);
        Ok(())
    }
    async fn get_cached_url(&self, _key: &str) -> ApiResult<Option<CachedUrl>> {
        no_impl("get_cached_url")
    }
    async fn cache_url(
        &self,
        _key: &str,
        _url: &str,
        _headers: BTreeMap<String, String>,
    ) -> ApiResult<()> {
        no_impl("cache_url")
    }
    async fn invalidate_cached_url(&self, _key: &str) -> ApiResult<()> {
        no_impl("invalidate_cached_url")
    }
    async fn download_progress(&self, key: &str) -> ApiResult<Option<Progress>> {
        Ok(self.video.lock().unwrap().get(key).cloned())
    }
    async fn set_download_progress(&self, key: &str, progress: Progress) -> ApiResult<()> {
        self.video.lock().unwrap().insert(key.to_string(), progress);
        Ok(())
    }
    async fn video_progress(&self, video_id: &str) -> ApiResult<Option<Progress>> {
        Ok(self.video.lock().unwrap().get(video_id).cloned())
    }
    async fn set_video_progress(&self, video_id: &str, progress: Progress) -> ApiResult<()> {
        self.video
            .lock()
            .unwrap()
            .insert(video_id.to_string(), progress);
        Ok(())
    }
    async fn clear_video_progress(&self, video_id: Option<&str>) -> ApiResult<()> {
        self.cleared
            .lock()
            .unwrap()
            .push(video_id.map(str::to_string));
        let mut map = self.video.lock().unwrap();
        match video_id {
            Some(id) => {
                map.remove(id);
            }
            None => map.clear(),
        }
        Ok(())
    }
    async fn stats(&self) -> ApiResult<CacheStats> {
        no_impl("stats")
    }
    async fn clear_all(&self) -> ApiResult<CacheClearResult> {
        no_impl("clear_all")
    }
}

// ---------------------------------------------------------------------------
// Cookies falsas
// ---------------------------------------------------------------------------

pub struct MockCookies {
    pub cookie_file: Mutex<Option<PathBuf>>,
    pub variants: Mutex<Vec<Value>>,
}

impl MockCookies {
    pub fn new() -> Self {
        Self {
            cookie_file: Mutex::new(None),
            variants: Mutex::new(Vec::new()),
        }
    }
    pub fn with_cookie_file(self, path: PathBuf) -> Self {
        *self.cookie_file.lock().unwrap() = Some(path);
        self
    }
    pub fn with_browsers(self, browsers: &[&str]) -> Self {
        *self.variants.lock().unwrap() = browsers
            .iter()
            .map(|b| json!({ "cookiesfrombrowser": [b] }))
            .collect();
        self
    }
}

#[async_trait]
impl CookiesService for MockCookies {
    async fn status(&self) -> ApiResult<Value> {
        no_impl("cookies.status")
    }
    async fn save(&self, _content: String) -> ApiResult<Value> {
        no_impl("cookies.save")
    }
    async fn check_saved(&self) -> ApiResult<Value> {
        no_impl("cookies.check_saved")
    }
    async fn delete(&self) -> ApiResult<Value> {
        no_impl("cookies.delete")
    }
    async fn cookie_file(&self) -> ApiResult<Option<PathBuf>> {
        Ok(self.cookie_file.lock().unwrap().clone())
    }
    async fn auth_variants(&self) -> ApiResult<Vec<Value>> {
        Ok(self.variants.lock().unwrap().clone())
    }
}

// ---------------------------------------------------------------------------
// YTMusic falsa
// ---------------------------------------------------------------------------

pub struct MockYtMusic {
    pub watch: Mutex<Option<Value>>,
    pub song: Mutex<Option<Value>>,
    pub fail_all: AtomicBool,
    pub searches: Mutex<Option<Vec<Vec<Value>>>>,
    pub search_error: Mutex<Option<String>>,
    pub queries: Mutex<Vec<String>>,
    pub filters: Mutex<Vec<String>>,
    pub search_calls: AtomicUsize,
    pub search_videos_result: Mutex<Option<Value>>,
}

impl MockYtMusic {
    pub fn new() -> Self {
        Self {
            watch: Mutex::new(None),
            song: Mutex::new(None),
            fail_all: AtomicBool::new(false),
            searches: Mutex::new(None),
            search_error: Mutex::new(None),
            queries: Mutex::new(Vec::new()),
            filters: Mutex::new(Vec::new()),
            search_calls: AtomicUsize::new(0),
            search_videos_result: Mutex::new(None),
        }
    }
    pub fn with_watch(self, watch: Value) -> Self {
        *self.watch.lock().unwrap() = Some(watch);
        self
    }
    pub fn with_song(self, song: Value) -> Self {
        *self.song.lock().unwrap() = Some(song);
        self
    }
    pub fn with_searches(self, searches: Vec<Vec<Value>>) -> Self {
        *self.searches.lock().unwrap() = Some(searches);
        self
    }
    pub fn with_search_error(self, error: &str) -> Self {
        *self.search_error.lock().unwrap() = Some(error.to_string());
        self
    }
    pub fn with_search_results(self, results: Vec<Value>) -> Self {
        self.with_searches(vec![results])
    }
    pub fn fail_all(self) -> Self {
        self.fail_all.store(true, Ordering::SeqCst);
        self
    }
    pub fn with_search_videos_result(self, value: Value) -> Self {
        *self.search_videos_result.lock().unwrap() = Some(value);
        self
    }
    pub fn queries(&self) -> Vec<String> {
        self.queries.lock().unwrap().clone()
    }
}

#[async_trait]
impl YtMusicService for MockYtMusic {
    async fn search(&self, _query: &str, _limit: usize) -> ApiResult<Value> {
        no_impl("ytmusic.search")
    }
    async fn search_videos(&self, _query: &str, _limit: usize) -> ApiResult<Value> {
        if let Some(value) = self.search_videos_result.lock().unwrap().clone() {
            return Ok(value);
        }
        no_impl("ytmusic.search_videos")
    }
    async fn search_raw(&self, query: &str, filter: &str, _limit: usize) -> ApiResult<Vec<Value>> {
        self.queries.lock().unwrap().push(query.to_string());
        self.filters.lock().unwrap().push(filter.to_string());
        let llamada = self.search_calls.fetch_add(1, Ordering::SeqCst);
        if let Some(err) = self.search_error.lock().unwrap().clone() {
            return Err(AppError::internal(err));
        }
        let guard = self.searches.lock().unwrap();
        if let Some(pasadas) = guard.as_ref() {
            if pasadas.is_empty() {
                return Ok(Vec::new());
            }
            let idx = llamada.min(pasadas.len() - 1);
            return Ok(pasadas[idx].clone());
        }
        Ok(Vec::new())
    }
    async fn get_charts(&self, _country: Option<&str>) -> ApiResult<Value> {
        no_impl("ytmusic.get_charts")
    }
    async fn get_chart_songs(
        &self,
        _country: Option<&str>,
        _limit: usize,
    ) -> ApiResult<Vec<Value>> {
        no_impl("ytmusic.get_chart_songs")
    }
    async fn get_album(&self, _browse_id: &str) -> ApiResult<Value> {
        no_impl("ytmusic.get_album")
    }
    async fn get_song(&self, _video_id: &str) -> ApiResult<Value> {
        if self.fail_all.load(Ordering::SeqCst) {
            return no_impl("ytmusic.get_song");
        }
        if let Some(song) = self.song.lock().unwrap().clone() {
            return Ok(song);
        }
        no_impl("ytmusic.get_song")
    }
    async fn get_song_album(&self, _video_id: &str) -> ApiResult<Value> {
        no_impl("ytmusic.get_song_album")
    }
    async fn get_song_details(&self, _video_id: &str) -> ApiResult<Value> {
        no_impl("ytmusic.get_song_details")
    }
    async fn get_artist(&self, _browse_id: &str) -> ApiResult<Value> {
        no_impl("ytmusic.get_artist")
    }
    async fn get_artist_albums(&self, _browse_id: &str) -> ApiResult<Value> {
        no_impl("ytmusic.get_artist_albums")
    }
    async fn get_artist_songs(&self, _browse_id: &str) -> ApiResult<Value> {
        no_impl("ytmusic.get_artist_songs")
    }
    async fn get_related_artists(&self, _browse_id: &str) -> ApiResult<Value> {
        no_impl("ytmusic.get_related_artists")
    }
    async fn get_watch_playlist(
        &self,
        _video_id: &str,
        _limit: usize,
        _radio: bool,
    ) -> ApiResult<Value> {
        if self.fail_all.load(Ordering::SeqCst) {
            return no_impl("ytmusic.get_watch_playlist");
        }
        if let Some(watch) = self.watch.lock().unwrap().clone() {
            return Ok(watch);
        }
        no_impl("ytmusic.get_watch_playlist")
    }
    async fn get_playlist(&self, _playlist_id: &str, _limit: Option<usize>) -> ApiResult<Value> {
        no_impl("ytmusic.get_playlist")
    }
    async fn get_lyrics_by_id(&self, _lyrics_id: &str) -> ApiResult<Value> {
        no_impl("ytmusic.get_lyrics_by_id")
    }
    async fn get_queue(
        &self,
        _video_id: &str,
        _limit: usize,
        _artist: Option<&str>,
    ) -> ApiResult<Value> {
        no_impl("ytmusic.get_queue")
    }
    async fn rate_song(&self, _video_id: &str, _rating: &str) -> ApiResult<()> {
        no_impl("ytmusic.rate_song")
    }
}

pub fn watch_track(titulo: &str, artista: &str, duracion: Value, tipo: &str) -> Value {
    json!({
        "tracks": [{
            "title": titulo,
            "artists": [{"name": artista}],
            "length": duracion,
            "videoType": tipo,
        }]
    })
}

pub fn video_candidate(
    video_id: &str,
    titulo: &str,
    artista: &str,
    duracion: Value,
    tipo: &str,
) -> Value {
    json!({
        "videoId": video_id,
        "title": titulo,
        "artists": [{"name": artista}],
        "duration": duracion,
        "videoType": tipo,
    })
}

// ---------------------------------------------------------------------------
// Videoclip falso
// ---------------------------------------------------------------------------

pub enum VideoclipMode {
    Fixed(Option<String>),
    Identity,
    Error(String),
}

pub struct MockVideoclip {
    pub mode: Mutex<VideoclipMode>,
    pub calls: Mutex<Vec<(String, bool)>>,
}

impl MockVideoclip {
    pub fn identity() -> Self {
        Self {
            mode: Mutex::new(VideoclipMode::Identity),
            calls: Mutex::new(Vec::new()),
        }
    }
    pub fn fixed(id: Option<&str>) -> Self {
        Self {
            mode: Mutex::new(VideoclipMode::Fixed(id.map(str::to_string))),
            calls: Mutex::new(Vec::new()),
        }
    }
    pub fn failing() -> Self {
        Self {
            mode: Mutex::new(VideoclipMode::Error("fallo videoclip".to_string())),
            calls: Mutex::new(Vec::new()),
        }
    }
    pub fn set_mode(&self, mode: VideoclipMode) {
        *self.mode.lock().unwrap() = mode;
    }
    pub fn call_count(&self) -> usize {
        self.calls.lock().unwrap().len()
    }
}

#[async_trait]
impl VideoClipResolver for MockVideoclip {
    async fn resolve_videoclip(
        &self,
        video_id: &str,
        use_cache: bool,
    ) -> ApiResult<Option<String>> {
        self.calls
            .lock()
            .unwrap()
            .push((video_id.to_string(), use_cache));
        match &*self.mode.lock().unwrap() {
            VideoclipMode::Fixed(valor) => Ok(valor.clone()),
            VideoclipMode::Identity => Ok(Some(video_id.to_string())),
            VideoclipMode::Error(msg) => Err(AppError::internal(msg.clone())),
        }
    }
}

// ---------------------------------------------------------------------------
// Desfase falso
// ---------------------------------------------------------------------------

pub struct MockDesfase {
    pub result: Mutex<Option<Option<f64>>>,
    pub error: Mutex<Option<String>>,
    pub calls: Mutex<Vec<(PathBuf, PathBuf, String)>>,
}

impl MockDesfase {
    pub fn new(result: Option<f64>) -> Self {
        Self {
            result: Mutex::new(Some(result)),
            error: Mutex::new(None),
            calls: Mutex::new(Vec::new()),
        }
    }
    pub fn failing() -> Self {
        Self {
            result: Mutex::new(None),
            error: Mutex::new(Some("ffmpeg reventado".to_string())),
            calls: Mutex::new(Vec::new()),
        }
    }
    pub fn calls(&self) -> Vec<(PathBuf, PathBuf, String)> {
        self.calls.lock().unwrap().clone()
    }
}

#[async_trait]
impl DesfaseService for MockDesfase {
    async fn measure(
        &self,
        video_path: &Path,
        song_path: &Path,
        ffmpeg: &str,
    ) -> ApiResult<Option<f64>> {
        self.calls.lock().unwrap().push((
            video_path.to_path_buf(),
            song_path.to_path_buf(),
            ffmpeg.to_string(),
        ));
        if let Some(err) = self.error.lock().unwrap().clone() {
            return Err(AppError::internal(err));
        }
        Ok((*self.result.lock().unwrap()).flatten())
    }

    fn offset_from_envelopes(&self, video: &[f64], song: &[f64]) -> ApiResult<Option<f64>> {
        Ok(desfase_por_envolventes(video, song))
    }
}

// ---------------------------------------------------------------------------
// Backend de medios falso (escritura de ficheros, sin procesos)
// ---------------------------------------------------------------------------

pub type DownloadVideoFn = Arc<
    dyn Fn(&str, &DownloadAttempt, &Path, &CancelToken, &ProgressCallback) -> ApiResult<()>
        + Send
        + Sync,
>;
pub type DownloadAudioFn =
    Arc<dyn Fn(&str, &AudioAttempt, &Path, &CancelToken) -> ApiResult<()> + Send + Sync>;
pub type ProbeFn = Arc<dyn Fn(&Path) -> Option<(u32, u32)> + Send + Sync>;

pub struct MockMedia {
    pub attempts: Mutex<Vec<DownloadAttempt>>,
    pub urls: Mutex<Vec<String>>,
    pub audio_attempts: Mutex<Vec<AudioAttempt>>,
    pub audio_urls: Mutex<Vec<String>>,
    pub download_video_fn: DownloadVideoFn,
    pub download_audio_fn: DownloadAudioFn,
    pub probe_fn: ProbeFn,
    pub ffmpeg: Option<PathBuf>,
}

fn escribir_plantilla(out_template: &Path, ext: &str, contenido: &[u8]) -> ApiResult<PathBuf> {
    let path = PathBuf::from(out_template.to_string_lossy().replace("%(ext)s", ext));
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| AppError::internal(e.to_string()))?;
    }
    std::fs::write(&path, contenido).map_err(|e| AppError::internal(e.to_string()))?;
    Ok(path)
}

impl MockMedia {
    pub fn new() -> Self {
        Self {
            attempts: Mutex::new(Vec::new()),
            urls: Mutex::new(Vec::new()),
            audio_attempts: Mutex::new(Vec::new()),
            audio_urls: Mutex::new(Vec::new()),
            download_video_fn: Arc::new(|_source, _attempt, out, _cancel, progress| {
                escribir_plantilla(out, "mp4", b"fake-video")?;
                progress(MediaProgressEvent::Downloading(50.0));
                progress(MediaProgressEvent::Finished);
                Ok(())
            }),
            download_audio_fn: Arc::new(|_video, _attempt, out, _cancel| {
                escribir_plantilla(out, "m4a", b"fake-audio")?;
                Ok(())
            }),
            probe_fn: Arc::new(|_path| None),
            ffmpeg: None,
        }
    }

    pub fn with_probe<F>(mut self, f: F) -> Self
    where
        F: Fn(&Path) -> Option<(u32, u32)> + Send + Sync + 'static,
    {
        self.probe_fn = Arc::new(f);
        self
    }

    pub fn with_download_video<F>(mut self, f: F) -> Self
    where
        F: Fn(&str, &DownloadAttempt, &Path, &CancelToken, &ProgressCallback) -> ApiResult<()>
            + Send
            + Sync
            + 'static,
    {
        self.download_video_fn = Arc::new(f);
        self
    }

    pub fn with_download_audio<F>(mut self, f: F) -> Self
    where
        F: Fn(&str, &AudioAttempt, &Path, &CancelToken) -> ApiResult<()> + Send + Sync + 'static,
    {
        self.download_audio_fn = Arc::new(f);
        self
    }

    pub fn with_ffmpeg(mut self, path: &str) -> Self {
        self.ffmpeg = Some(PathBuf::from(path));
        self
    }

    pub fn attempts(&self) -> Vec<DownloadAttempt> {
        self.attempts.lock().unwrap().clone()
    }

    pub fn urls(&self) -> Vec<String> {
        self.urls.lock().unwrap().clone()
    }

    pub fn audio_attempts(&self) -> Vec<AudioAttempt> {
        self.audio_attempts.lock().unwrap().clone()
    }
}

#[async_trait]
impl VideoMediaBackend for MockMedia {
    async fn download_video(
        &self,
        source_id: &str,
        attempt: &DownloadAttempt,
        out_template: &Path,
        cancel: &CancelToken,
        progress: ProgressCallback,
    ) -> ApiResult<()> {
        self.attempts.lock().unwrap().push(attempt.clone());
        self.urls
            .lock()
            .unwrap()
            .push(format!("https://www.youtube.com/watch?v={source_id}"));
        (self.download_video_fn)(source_id, attempt, out_template, cancel, &progress)
    }
    async fn download_audio(
        &self,
        video_id: &str,
        attempt: &AudioAttempt,
        out_template: &Path,
        cancel: &CancelToken,
    ) -> ApiResult<()> {
        self.audio_attempts.lock().unwrap().push(attempt.clone());
        self.audio_urls
            .lock()
            .unwrap()
            .push(format!("https://www.youtube.com/watch?v={video_id}"));
        (self.download_audio_fn)(video_id, attempt, out_template, cancel)
    }
    async fn probe_resolution(
        &self,
        path: &Path,
        _cancel: &CancelToken,
    ) -> ApiResult<Option<(u32, u32)>> {
        Ok((self.probe_fn)(path))
    }
    fn ffmpeg_bin(&self) -> Option<PathBuf> {
        self.ffmpeg.clone()
    }
}

/// Backend falso que usa el contenido del fichero («360»/«1080») como clase.
pub fn probe_por_contenido() -> impl Fn(&Path) -> Option<(u32, u32)> + Send + Sync + 'static {
    |path: &Path| {
        let bytes = std::fs::read(path).ok()?;
        let texto = String::from_utf8_lossy(&bytes);
        let alto: u32 = texto.trim().parse().ok()?;
        Some((alto * 16 / 9, alto))
    }
}

// ---------------------------------------------------------------------------
// Servicio VideoBackground falso para pruebas de rutas
// ---------------------------------------------------------------------------

pub struct MockBg {
    pub sufficient: Mutex<bool>,
    pub desfase: Mutex<f64>,
    pub sin_videoclip: Mutex<bool>,
    pub output: Mutex<Option<PathBuf>>,
    pub videos: Mutex<Vec<CachedVideo>>,
    pub prepare_calls: Mutex<Vec<(String, bool, Option<u32>)>>,
    pub prepare_error: Mutex<Option<String>>,
    pub delete_calls: Mutex<Vec<String>>,
    pub clear_result: Mutex<VideoClearResult>,
    pub quality_checks: Mutex<usize>,
    pub quality_args: Mutex<Vec<(String, Option<u32>)>>,
    pub sin_videoclip_calls: AtomicUsize,
}

impl MockBg {
    pub fn new() -> Self {
        Self {
            sufficient: Mutex::new(false),
            desfase: Mutex::new(0.0),
            sin_videoclip: Mutex::new(false),
            output: Mutex::new(None),
            videos: Mutex::new(Vec::new()),
            prepare_calls: Mutex::new(Vec::new()),
            prepare_error: Mutex::new(None),
            delete_calls: Mutex::new(Vec::new()),
            clear_result: Mutex::new(VideoClearResult { n: 0, bytes: 0 }),
            quality_checks: Mutex::new(0),
            quality_args: Mutex::new(Vec::new()),
            sin_videoclip_calls: AtomicUsize::new(0),
        }
    }
    pub fn prepare_calls(&self) -> Vec<(String, bool, Option<u32>)> {
        self.prepare_calls.lock().unwrap().clone()
    }
}

#[async_trait]
impl VideoBackgroundService for MockBg {
    async fn prepare_video(
        &self,
        video_id: &str,
        use_official: bool,
        max_height: Option<u32>,
    ) -> ApiResult<()> {
        self.prepare_calls
            .lock()
            .unwrap()
            .push((video_id.to_string(), use_official, max_height));
        if let Some(err) = self.prepare_error.lock().unwrap().clone() {
            return Err(AppError::internal(err));
        }
        Ok(())
    }
    async fn quality_sufficient(&self, video_id: &str, max_height: Option<u32>) -> ApiResult<bool> {
        *self.quality_checks.lock().unwrap() += 1;
        self.quality_args
            .lock()
            .unwrap()
            .push((video_id.to_string(), max_height));
        Ok(*self.sufficient.lock().unwrap())
    }
    async fn is_prepared(&self, _video_id: &str) -> ApiResult<bool> {
        Ok(self.output.lock().unwrap().is_some())
    }
    async fn output_path(&self, _video_id: &str) -> ApiResult<Option<PathBuf>> {
        Ok(self.output.lock().unwrap().clone())
    }
    async fn sin_videoclip(&self, _video_id: &str) -> ApiResult<bool> {
        self.sin_videoclip_calls.fetch_add(1, Ordering::SeqCst);
        Ok(*self.sin_videoclip.lock().unwrap())
    }
    async fn saved_desfase(&self, _video_id: &str) -> ApiResult<f64> {
        Ok(*self.desfase.lock().unwrap())
    }
    async fn list_cached_videos(&self) -> ApiResult<Vec<CachedVideo>> {
        Ok(self.videos.lock().unwrap().clone())
    }
    async fn cache_size(&self) -> ApiResult<u64> {
        Ok(self.videos.lock().unwrap().iter().map(|v| v.size).sum())
    }
    async fn evict_if_needed(&self) -> ApiResult<usize> {
        Ok(0)
    }
    async fn delete_video(&self, video_id: &str) -> ApiResult<bool> {
        self.delete_calls.lock().unwrap().push(video_id.to_string());
        Ok(true)
    }
    async fn delete_all_videos(&self) -> ApiResult<VideoClearResult> {
        Ok(self.clear_result.lock().unwrap().clone())
    }
}
