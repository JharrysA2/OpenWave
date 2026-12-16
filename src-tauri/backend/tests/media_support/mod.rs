#![allow(dead_code)]

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use async_trait::async_trait;
use bytes::Bytes;
use serde_json::{json, Value};

use openwave_backend::contracts::*;
use openwave_backend::security::{ApiResult, AppError};

pub struct MockCache {
    pub urls: Mutex<HashMap<String, CachedUrl>>,
    pub progress: Mutex<HashMap<String, Progress>>,
    pub progress_history: Mutex<Vec<(String, Progress)>>,
    pub url_get_calls: AtomicUsize,
    pub url_cache_calls: AtomicUsize,
    pub url_invalidate_calls: AtomicUsize,
    pub url_broken: AtomicBool,
    pub progress_broken: AtomicBool,
}

impl Default for MockCache {
    fn default() -> Self {
        Self {
            urls: Mutex::new(HashMap::new()),
            progress: Mutex::new(HashMap::new()),
            progress_history: Mutex::new(Vec::new()),
            url_get_calls: AtomicUsize::new(0),
            url_cache_calls: AtomicUsize::new(0),
            url_invalidate_calls: AtomicUsize::new(0),
            url_broken: AtomicBool::new(false),
            progress_broken: AtomicBool::new(false),
        }
    }
}

impl MockCache {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn broken_urls() -> Self {
        let c = Self::new();
        c.url_broken.store(true, Ordering::SeqCst);
        c
    }

    pub fn broken_progress() -> Self {
        let c = Self::new();
        c.progress_broken.store(true, Ordering::SeqCst);
        c
    }
}

#[async_trait]
impl CacheService for MockCache {
    async fn api_get(&self, _key: &str, _ttl: Option<Duration>) -> ApiResult<Option<Value>> {
        Ok(None)
    }
    async fn api_set(&self, _key: &str, _value: Value, _ttl: Option<Duration>) -> ApiResult<()> {
        Ok(())
    }
    async fn api_delete(&self, _key: &str) -> ApiResult<()> {
        Ok(())
    }
    async fn get_cached_url(&self, key: &str) -> ApiResult<Option<CachedUrl>> {
        self.url_get_calls.fetch_add(1, Ordering::SeqCst);
        if self.url_broken.load(Ordering::SeqCst) {
            return Err(AppError::unimplemented("cache.get_cached_url"));
        }
        Ok(self.urls.lock().unwrap().get(key).cloned())
    }
    async fn cache_url(
        &self,
        key: &str,
        url: &str,
        headers: BTreeMap<String, String>,
    ) -> ApiResult<()> {
        self.url_cache_calls.fetch_add(1, Ordering::SeqCst);
        if self.url_broken.load(Ordering::SeqCst) {
            return Err(AppError::unimplemented("cache.cache_url"));
        }
        self.urls.lock().unwrap().insert(
            key.to_string(),
            CachedUrl {
                url: url.to_string(),
                headers,
            },
        );
        Ok(())
    }
    async fn invalidate_cached_url(&self, key: &str) -> ApiResult<()> {
        self.url_invalidate_calls.fetch_add(1, Ordering::SeqCst);
        if self.url_broken.load(Ordering::SeqCst) {
            return Err(AppError::unimplemented("cache.invalidate_cached_url"));
        }
        self.urls.lock().unwrap().remove(key);
        Ok(())
    }
    async fn download_progress(&self, key: &str) -> ApiResult<Option<Progress>> {
        if self.progress_broken.load(Ordering::SeqCst) {
            return Err(AppError::unimplemented("cache.download_progress"));
        }
        Ok(self.progress.lock().unwrap().get(key).cloned())
    }
    async fn set_download_progress(&self, key: &str, progress: Progress) -> ApiResult<()> {
        if self.progress_broken.load(Ordering::SeqCst) {
            return Err(AppError::unimplemented("cache.set_download_progress"));
        }
        self.progress_history
            .lock()
            .unwrap()
            .push((key.to_string(), progress.clone()));
        self.progress
            .lock()
            .unwrap()
            .insert(key.to_string(), progress);
        Ok(())
    }
    async fn video_progress(&self, _video_id: &str) -> ApiResult<Option<Progress>> {
        Ok(None)
    }
    async fn set_video_progress(&self, _video_id: &str, _progress: Progress) -> ApiResult<()> {
        Ok(())
    }
    async fn clear_video_progress(&self, _video_id: Option<&str>) -> ApiResult<()> {
        Ok(())
    }
    async fn stats(&self) -> ApiResult<CacheStats> {
        Ok(CacheStats::default())
    }
    async fn clear_all(&self) -> ApiResult<CacheClearResult> {
        Ok(CacheClearResult {
            ok: true,
            ..CacheClearResult::default()
        })
    }
}

pub struct MockCookies {
    pub file: Mutex<Option<PathBuf>>,
    pub variants: Mutex<Vec<Value>>,
}

impl MockCookies {
    pub fn none() -> Self {
        Self {
            file: Mutex::new(None),
            variants: Mutex::new(Vec::new()),
        }
    }

    pub fn with_file(path: PathBuf) -> Self {
        let variants = vec![json!({"cookiefile": path.to_string_lossy()})];
        Self {
            file: Mutex::new(Some(path)),
            variants: Mutex::new(variants),
        }
    }
}

#[async_trait]
impl CookiesService for MockCookies {
    async fn status(&self) -> ApiResult<Value> {
        Ok(json!({"configurado": self.file.lock().unwrap().is_some()}))
    }
    async fn save(&self, _content: String) -> ApiResult<Value> {
        Ok(json!({"ok": true}))
    }
    async fn check_saved(&self) -> ApiResult<Value> {
        Ok(json!({"ok": false, "error": "mock"}))
    }
    async fn delete(&self) -> ApiResult<Value> {
        Ok(json!({"ok": true}))
    }
    async fn cookie_file(&self) -> ApiResult<Option<PathBuf>> {
        Ok(self.file.lock().unwrap().clone())
    }
    async fn auth_variants(&self) -> ApiResult<Vec<Value>> {
        Ok(self.variants.lock().unwrap().clone())
    }
}

pub struct MockLyrics {
    pub response: Mutex<Result<Value, AppError>>,
    pub calls: Mutex<Vec<(String, String, String)>>,
}

impl MockLyrics {
    pub fn ok_lrc(lines: Vec<&str>) -> Self {
        Self {
            response: Mutex::new(Ok(json!({"lyrics": lines}))),
            calls: Mutex::new(Vec::new()),
        }
    }

    pub fn failing() -> Self {
        Self {
            response: Mutex::new(Err(AppError::unimplemented("lyrics.get_lyrics"))),
            calls: Mutex::new(Vec::new()),
        }
    }
}

#[async_trait]
impl LyricsService for MockLyrics {
    async fn get_local_lyrics(&self, _video_id: &str) -> ApiResult<Value> {
        Ok(Value::Null)
    }
    async fn search_lyrics(&self, _title: &str, _artist: &str, _source: &str) -> ApiResult<Value> {
        Ok(Value::Null)
    }
    async fn search_lyrics_multi(
        &self,
        _title: &str,
        _artist: &str,
        _sources: &str,
    ) -> ApiResult<Value> {
        Ok(Value::Null)
    }
    async fn get_lyrics(&self, video_id: &str, title: &str, artist: &str) -> ApiResult<Value> {
        self.calls.lock().unwrap().push((
            video_id.to_string(),
            title.to_string(),
            artist.to_string(),
        ));
        self.response.lock().unwrap().clone()
    }
}

pub struct MockDatabase {
    pub records: Mutex<Vec<DownloadRecord>>,
    pub upsert_calls: AtomicUsize,
    pub delete_calls: Mutex<Vec<String>>,
    pub clear_calls: AtomicUsize,
}

impl Default for MockDatabase {
    fn default() -> Self {
        Self {
            records: Mutex::new(Vec::new()),
            upsert_calls: AtomicUsize::new(0),
            delete_calls: Mutex::new(Vec::new()),
            clear_calls: AtomicUsize::new(0),
        }
    }
}

impl MockDatabase {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_record(record: DownloadRecord) -> Self {
        let db = Self::new();
        db.records.lock().unwrap().push(record);
        db
    }
}

#[async_trait]
impl DatabaseService for MockDatabase {
    async fn init(&self) -> ApiResult<()> {
        Ok(())
    }
    async fn log_history(&self, _entry: HistoryEntry) -> ApiResult<()> {
        Ok(())
    }
    async fn get_history(&self, _limit: usize) -> ApiResult<Vec<HistoryItem>> {
        Ok(Vec::new())
    }
    async fn get_recent_history(&self, _limit: usize) -> ApiResult<Vec<HistoryItem>> {
        Ok(Vec::new())
    }
    async fn get_top_history(&self, _limit: usize) -> ApiResult<Vec<HistoryItem>> {
        Ok(Vec::new())
    }
    async fn get_top_artists(&self, _limit: usize) -> ApiResult<Vec<String>> {
        Ok(Vec::new())
    }
    async fn delete_history(&self, _video_ids: &[String]) -> ApiResult<()> {
        Ok(())
    }
    async fn clear_history(&self) -> ApiResult<()> {
        Ok(())
    }
    async fn import_history(&self, _entries: &[Value]) -> ApiResult<usize> {
        Ok(0)
    }
    async fn get_recent_plays(&self, _hours: i64, _limit: usize) -> ApiResult<Vec<RecentPlay>> {
        Ok(Vec::new())
    }
    async fn get_long_term_video_ids(&self) -> ApiResult<Vec<String>> {
        Ok(Vec::new())
    }
    async fn get_song_metadata_map(&self) -> ApiResult<HashMap<String, (String, String)>> {
        Ok(HashMap::new())
    }
    async fn record_feedback(
        &self,
        _video_id: &str,
        _action: &str,
        _artist: &str,
        _title: &str,
    ) -> ApiResult<()> {
        Ok(())
    }
    async fn get_artist_feedback_scores(
        &self,
        _artist_names: &[String],
    ) -> ApiResult<HashMap<String, f64>> {
        Ok(HashMap::new())
    }
    async fn list_playlists(&self) -> ApiResult<Vec<PlaylistSummary>> {
        Ok(Vec::new())
    }
    async fn create_playlist(
        &self,
        _name: &str,
        _color: Option<&str>,
        _cover: Option<&str>,
    ) -> ApiResult<PlaylistCreated> {
        Ok(PlaylistCreated::default())
    }
    async fn update_playlist(
        &self,
        _id: i64,
        _name: Option<&str>,
        _color: Option<&str>,
        _cover: Option<&str>,
    ) -> ApiResult<()> {
        Ok(())
    }
    async fn delete_playlist(&self, _id: i64) -> ApiResult<()> {
        Ok(())
    }
    async fn get_playlist_songs(&self, _id: i64) -> ApiResult<Vec<PlaylistSong>> {
        Ok(Vec::new())
    }
    async fn add_playlist_songs(
        &self,
        _id: i64,
        _video_ids: &[String],
        _songs_meta: &[Value],
    ) -> ApiResult<()> {
        Ok(())
    }
    async fn remove_playlist_song(&self, _id: i64, _video_id: &str) -> ApiResult<()> {
        Ok(())
    }
    async fn reorder_playlist(&self, _id: i64, _video_ids: &[String]) -> ApiResult<()> {
        Ok(())
    }
    async fn import_playlists(&self, _playlists: &[Value]) -> ApiResult<usize> {
        Ok(0)
    }
    async fn upsert_download(&self, record: DownloadRecord) -> ApiResult<()> {
        self.upsert_calls.fetch_add(1, Ordering::SeqCst);
        let mut records = self.records.lock().unwrap();
        if let Some(pos) = records.iter().position(|r| r.video_id == record.video_id) {
            records[pos] = record;
        } else {
            records.push(record);
        }
        Ok(())
    }
    async fn list_downloads(&self) -> ApiResult<Vec<DownloadRecord>> {
        Ok(self.records.lock().unwrap().clone())
    }
    async fn get_download(&self, video_id: &str) -> ApiResult<Option<DownloadRecord>> {
        Ok(self
            .records
            .lock()
            .unwrap()
            .iter()
            .find(|r| r.video_id == video_id)
            .cloned())
    }
    async fn delete_download(&self, video_id: &str) -> ApiResult<()> {
        self.delete_calls.lock().unwrap().push(video_id.to_string());
        self.records
            .lock()
            .unwrap()
            .retain(|r| r.video_id != video_id);
        Ok(())
    }
    async fn delete_downloads(&self, video_ids: &[String]) -> ApiResult<()> {
        self.delete_calls
            .lock()
            .unwrap()
            .extend(video_ids.iter().cloned());
        self.records
            .lock()
            .unwrap()
            .retain(|r| !video_ids.contains(&r.video_id));
        Ok(())
    }
    async fn clear_downloads(&self) -> ApiResult<()> {
        self.clear_calls.fetch_add(1, Ordering::SeqCst);
        self.records.lock().unwrap().clear();
        Ok(())
    }
    async fn get_videoclip_oficial(
        &self,
        _video_id: &str,
        _vigencia: Option<Duration>,
    ) -> ApiResult<(bool, Option<String>)> {
        Ok((false, None))
    }
    async fn set_videoclip_oficial(
        &self,
        _video_id: &str,
        _official_id: Option<&str>,
        _desajuste: Option<i64>,
        _desfase: Option<f64>,
    ) -> ApiResult<()> {
        Ok(())
    }
    async fn get_desfase_videoclip(
        &self,
        _video_id: &str,
    ) -> ApiResult<(Option<i64>, Option<f64>)> {
        Ok((None, None))
    }
    async fn set_desfase_videoclip(&self, _video_id: &str, _desfase: Option<f64>) -> ApiResult<()> {
        Ok(())
    }
    async fn delete_videoclip_oficial(&self, _video_id: &str) -> ApiResult<()> {
        Ok(())
    }
    async fn delete_all_videoclip_oficial(&self) -> ApiResult<()> {
        Ok(())
    }
}

pub struct MockYtdlp {
    pub calls: Mutex<Vec<(String, String, bool)>>,
    pub responses: Mutex<Vec<Result<ResolvedStream, AppError>>>,
    pub default_response: Mutex<Option<Result<ResolvedStream, AppError>>>,
    pub delay: Mutex<Option<Duration>>,
    pub info_response: Mutex<Value>,
}

impl MockYtdlp {
    pub fn new() -> Self {
        Self {
            calls: Mutex::new(Vec::new()),
            responses: Mutex::new(Vec::new()),
            default_response: Mutex::new(None),
            delay: Mutex::new(None),
            info_response: Mutex::new(json!({})),
        }
    }

    pub fn constant(url: &str, headers: &[(&str, &str)]) -> Self {
        let mock = Self::new();
        let mut map = BTreeMap::new();
        for (k, v) in headers {
            map.insert(k.to_string(), v.to_string());
        }
        *mock.default_response.lock().unwrap() = Some(Ok(ResolvedStream {
            url: url.to_string(),
            headers: map,
            duration: 0,
        }));
        mock
    }

    pub fn push_response(&self, response: Result<ResolvedStream, AppError>) {
        self.responses.lock().unwrap().push(response);
    }

    pub fn call_count(&self) -> usize {
        self.calls.lock().unwrap().len()
    }
}

#[async_trait]
impl YtdlpService for MockYtdlp {
    async fn resolve_audio_url(
        &self,
        video_id: &str,
        quality: &str,
        force_refresh: bool,
    ) -> ApiResult<ResolvedStream> {
        self.calls
            .lock()
            .unwrap()
            .push((video_id.to_string(), quality.to_string(), force_refresh));
        let delay = *self.delay.lock().unwrap();
        if let Some(delay) = delay {
            tokio::time::sleep(delay).await;
        }
        let mut responses = self.responses.lock().unwrap();
        if !responses.is_empty() {
            return responses.remove(0);
        }
        drop(responses);
        if let Some(default) = self.default_response.lock().unwrap().clone() {
            return default;
        }
        Err(AppError::internal("mock ytdlp sin respuesta"))
    }

    async fn extract_info(&self, _url: &str) -> ApiResult<Value> {
        Ok(self.info_response.lock().unwrap().clone())
    }
}

pub struct MockStreaming {
    pub resolved: Mutex<Option<Result<ResolvedStream, AppError>>>,
    pub upstream: Mutex<Option<Result<(u16, BTreeMap<String, String>, Vec<u8>), AppError>>>,
    pub generator: Mutex<Option<Result<Vec<u8>, AppError>>>,
    pub low_path: Mutex<Option<Result<PathBuf, AppError>>>,
    pub calls: Mutex<Vec<String>>,
}

impl Default for MockStreaming {
    fn default() -> Self {
        Self {
            resolved: Mutex::new(None),
            upstream: Mutex::new(None),
            generator: Mutex::new(None),
            low_path: Mutex::new(None),
            calls: Mutex::new(Vec::new()),
        }
    }
}

impl MockStreaming {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }
}

fn bytes_stream(data: Vec<u8>) -> ByteStream {
    Box::pin(futures::stream::iter(vec![Ok(Bytes::from(data))]))
}

#[async_trait]
impl StreamingService for MockStreaming {
    async fn get_audio_url(&self, video_id: &str, quality: &str) -> ApiResult<ResolvedStream> {
        self.calls
            .lock()
            .unwrap()
            .push(format!("get_audio_url:{video_id}:{quality}"));
        self.resolved
            .lock()
            .unwrap()
            .clone()
            .unwrap_or_else(|| Err(AppError::internal("mock streaming sin URL")))
    }
    async fn upstream_range_stream(
        &self,
        video_id: &str,
        quality: &str,
        range_header: Option<&str>,
    ) -> ApiResult<UpstreamRange> {
        self.calls.lock().unwrap().push(format!(
            "upstream:{video_id}:{quality}:{}",
            range_header.unwrap_or("")
        ));
        match self.upstream.lock().unwrap().clone() {
            Some(Ok((status, headers, body))) => Ok(UpstreamRange {
                status,
                headers,
                body: bytes_stream(body),
            }),
            Some(Err(err)) => Err(err),
            None => Err(AppError::bad_gateway("mock upstream sin configurar")),
        }
    }
    async fn stream_audio_generator(&self, video_id: &str, quality: &str) -> ApiResult<ByteStream> {
        self.calls
            .lock()
            .unwrap()
            .push(format!("generator:{video_id}:{quality}"));
        match self.generator.lock().unwrap().clone() {
            Some(Ok(body)) => Ok(bytes_stream(body)),
            Some(Err(err)) => Err(err),
            None => Ok(bytes_stream(Vec::new())),
        }
    }
    async fn prefetch(&self, video_id: &str, quality: &str) -> ApiResult<()> {
        self.calls
            .lock()
            .unwrap()
            .push(format!("prefetch:{video_id}:{quality}"));
        Ok(())
    }
    async fn ensure_low_quality(&self, video_id: &str) -> ApiResult<PathBuf> {
        self.calls
            .lock()
            .unwrap()
            .push(format!("ensure_low:{video_id}"));
        match self.low_path.lock().unwrap().clone() {
            Some(Ok(path)) => Ok(path),
            Some(Err(err)) => Err(err),
            None => Err(AppError::bad_gateway("mock low sin configurar")),
        }
    }
    async fn warm_low_quality(&self, video_id: &str) -> ApiResult<()> {
        self.calls
            .lock()
            .unwrap()
            .push(format!("warm_low:{video_id}"));
        Ok(())
    }
    async fn low_quality_path(&self, video_id: &str) -> ApiResult<PathBuf> {
        self.calls
            .lock()
            .unwrap()
            .push(format!("low_path:{video_id}"));
        match self.low_path.lock().unwrap().clone() {
            Some(Ok(path)) => Ok(path),
            Some(Err(err)) => Err(err),
            None => Err(AppError::not_found("mock low sin configurar")),
        }
    }
}

pub struct MockDownloads {
    pub mp3: Mutex<Option<PathBuf>>,
    pub downloaded: Mutex<bool>,
    pub items: Mutex<Vec<Value>>,
    pub deleted: Mutex<Vec<String>>,
    pub deleted_many: Mutex<Vec<String>>,
    pub cleared_all: AtomicBool,
    pub start_calls: Mutex<Vec<DownloadRequest>>,
}

impl Default for MockDownloads {
    fn default() -> Self {
        Self {
            mp3: Mutex::new(None),
            downloaded: Mutex::new(false),
            items: Mutex::new(Vec::new()),
            deleted: Mutex::new(Vec::new()),
            deleted_many: Mutex::new(Vec::new()),
            cleared_all: AtomicBool::new(false),
            start_calls: Mutex::new(Vec::new()),
        }
    }
}

impl MockDownloads {
    pub fn new() -> Self {
        Self::default()
    }
}

#[async_trait]
impl DownloadsService for MockDownloads {
    async fn start_download(&self, request: DownloadRequest) -> ApiResult<Value> {
        self.start_calls.lock().unwrap().push(request);
        Ok(json!({"ok": true}))
    }
    async fn start_album_download(&self, request: Value) -> ApiResult<Value> {
        let total = request
            .get("tracks")
            .and_then(Value::as_array)
            .map(|a| a.len())
            .unwrap_or(0);
        Ok(json!({"ok": true, "total": total}))
    }
    async fn list_downloads(&self) -> ApiResult<Vec<Value>> {
        Ok(self.items.lock().unwrap().clone())
    }
    async fn delete_download(&self, video_id: &str) -> ApiResult<()> {
        self.deleted.lock().unwrap().push(video_id.to_string());
        Ok(())
    }
    async fn delete_downloads(&self, video_ids: &[String]) -> ApiResult<()> {
        self.deleted_many
            .lock()
            .unwrap()
            .extend(video_ids.iter().cloned());
        Ok(())
    }
    async fn delete_all_downloads(&self) -> ApiResult<()> {
        self.cleared_all.store(true, Ordering::SeqCst);
        Ok(())
    }
    async fn is_downloaded(&self, _video_id: &str) -> ApiResult<bool> {
        Ok(*self.downloaded.lock().unwrap())
    }
    async fn mp3_path(&self, _video_id: &str) -> ApiResult<PathBuf> {
        self.mp3
            .lock()
            .unwrap()
            .clone()
            .ok_or_else(|| AppError::not_found("Archivo no encontrado"))
    }
}

pub fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

#[cfg(unix)]
pub fn write_script(path: &Path, body: &str) {
    use std::os::unix::fs::PermissionsExt;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    let content = format!("#!/bin/sh\n{body}\n");
    std::fs::write(path, content).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

pub fn write_fake_ytdlp(config: &openwave_backend::config::AppConfig, body: &str) -> PathBuf {
    let name = if cfg!(windows) {
        "yt-dlp.exe"
    } else {
        "yt-dlp"
    };
    let path = config.base_dir.join("yt-dlp").join(name);
    #[cfg(unix)]
    {
        write_script(&path, body);
    }
    #[cfg(not(unix))]
    {
        let _ = body;
    }
    path
}

pub fn write_fake_ffmpeg(config: &openwave_backend::config::AppConfig, body: &str) -> PathBuf {
    let name = if cfg!(windows) {
        "ffmpeg.exe"
    } else {
        "ffmpeg"
    };
    let path = config.base_dir.join("ffmpeg").join(name);
    #[cfg(unix)]
    {
        write_script(&path, body);
    }
    #[cfg(not(unix))]
    {
        let _ = body;
    }
    path
}

pub fn write_fake_qjs(config: &openwave_backend::config::AppConfig) -> PathBuf {
    let name = if cfg!(windows) { "qjs.exe" } else { "qjs" };
    let path = config.base_dir.join("qjs").join(name);
    #[cfg(unix)]
    {
        write_script(&path, "exit 0");
    }
    path
}

use axum::body::Body;
use axum::http::{HeaderMap, Method, Request};
use axum::Router;
use http_body_util::BodyExt;
use tower::ServiceExt;

pub async fn collect_byte_stream(mut stream: ByteStream) -> Vec<u8> {
    use futures::StreamExt;
    let mut out = Vec::new();
    while let Some(chunk) = stream.next().await {
        out.extend_from_slice(&chunk.unwrap());
    }
    out
}

pub async fn send_request(
    router: &Router,
    method: Method,
    uri: &str,
    headers: &[(&str, &str)],
    body: Option<&str>,
) -> (axum::http::StatusCode, HeaderMap, Bytes) {
    let mut builder = Request::builder().method(method).uri(uri);
    for (name, value) in headers {
        builder = builder.header(*name, *value);
    }
    let request = builder
        .body(
            body.map(|b| Body::from(b.to_string()))
                .unwrap_or_else(Body::empty),
        )
        .unwrap();
    let response = router.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (status, headers, bytes)
}
