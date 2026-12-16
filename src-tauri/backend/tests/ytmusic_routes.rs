//! Tests de contrato de las rutas de búsqueda/home/catálogo/cola con mocks
//! en memoria (sin red): caché/TTL, dedupe, degradación y rotación/rerank.

mod common;

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use axum::Router;
use openwave_backend::config::AppConfig;
use openwave_backend::contracts::{
    CacheClearResult, CacheService, CacheStats, CachedUrl, DatabaseService, DownloadRecord,
    HistoryEntry, HistoryItem, PlaylistCreated, PlaylistSong, PlaylistSummary, Progress,
    RecentPlay, Thumbnail, YtMusicService,
};
use openwave_backend::security::{ApiResult, AppError};
use openwave_backend::state::AppState;
use serde_json::{json, Value};

#[derive(Default)]
struct MockCache {
    store: Mutex<HashMap<String, (Value, Option<Duration>)>>,
    gets: Mutex<Vec<(String, Option<Duration>)>>,
    sets: Mutex<Vec<(String, Option<Duration>)>>,
}

impl MockCache {
    fn seed(&self, key: &str, value: Value) {
        self.store
            .lock()
            .unwrap()
            .insert(key.to_string(), (value, None));
    }
    fn get(&self, key: &str) -> Option<Value> {
        self.store.lock().unwrap().get(key).map(|(v, _)| v.clone())
    }
    fn set_ttl(&self, key: &str) -> Option<Option<Duration>> {
        self.store.lock().unwrap().get(key).map(|(_, ttl)| *ttl)
    }
    fn set_count(&self, key: &str) -> usize {
        self.sets
            .lock()
            .unwrap()
            .iter()
            .filter(|(k, _)| k == key)
            .count()
    }
}

#[async_trait]
impl CacheService for MockCache {
    async fn api_get(&self, key: &str, ttl: Option<Duration>) -> ApiResult<Option<Value>> {
        self.gets.lock().unwrap().push((key.to_string(), ttl));
        Ok(self.get(key))
    }
    async fn api_set(&self, key: &str, value: Value, ttl: Option<Duration>) -> ApiResult<()> {
        self.sets.lock().unwrap().push((key.to_string(), ttl));
        self.store
            .lock()
            .unwrap()
            .insert(key.to_string(), (value, ttl));
        Ok(())
    }
    async fn api_delete(&self, key: &str) -> ApiResult<()> {
        self.store.lock().unwrap().remove(key);
        Ok(())
    }
    async fn get_cached_url(&self, _key: &str) -> ApiResult<Option<CachedUrl>> {
        Err(AppError::unimplemented("cache.get_cached_url"))
    }
    async fn cache_url(
        &self,
        _key: &str,
        _url: &str,
        _headers: BTreeMap<String, String>,
    ) -> ApiResult<()> {
        Err(AppError::unimplemented("cache.cache_url"))
    }
    async fn invalidate_cached_url(&self, _key: &str) -> ApiResult<()> {
        Err(AppError::unimplemented("cache.invalidate_cached_url"))
    }
    async fn download_progress(&self, _key: &str) -> ApiResult<Option<Progress>> {
        Err(AppError::unimplemented("cache.download_progress"))
    }
    async fn set_download_progress(&self, _key: &str, _progress: Progress) -> ApiResult<()> {
        Err(AppError::unimplemented("cache.set_download_progress"))
    }
    async fn video_progress(&self, _video_id: &str) -> ApiResult<Option<Progress>> {
        Err(AppError::unimplemented("cache.video_progress"))
    }
    async fn set_video_progress(&self, _video_id: &str, _progress: Progress) -> ApiResult<()> {
        Err(AppError::unimplemented("cache.set_video_progress"))
    }
    async fn clear_video_progress(&self, _video_id: Option<&str>) -> ApiResult<()> {
        Err(AppError::unimplemented("cache.clear_video_progress"))
    }
    async fn stats(&self) -> ApiResult<CacheStats> {
        Err(AppError::unimplemented("cache.stats"))
    }
    async fn clear_all(&self) -> ApiResult<CacheClearResult> {
        Err(AppError::unimplemented("cache.clear_all"))
    }
}

type YtResult<T> = ApiResult<T>;

struct MockYtMusic {
    calls: Mutex<Vec<String>>,
    search_result: Mutex<Option<YtResult<Value>>>,
    search_delay_ms: AtomicU64,
    search_videos_result: Mutex<Option<YtResult<Value>>>,
    search_raw_queue: Mutex<VecDeque<YtResult<Vec<Value>>>>,
    chart_songs_queue: Mutex<VecDeque<YtResult<Vec<Value>>>>,
    album_result: Mutex<Option<YtResult<Value>>>,
    song_result: Mutex<Option<YtResult<Value>>>,
    song_album_result: Mutex<Option<YtResult<Value>>>,
    song_details_result: Mutex<Option<YtResult<Value>>>,
    artist_result: Mutex<Option<YtResult<Value>>>,
    artist_albums_result: Mutex<Option<YtResult<Value>>>,
    artist_songs_result: Mutex<Option<YtResult<Value>>>,
    related_result: Mutex<Option<YtResult<Value>>>,
    watch_queue: Mutex<VecDeque<YtResult<Value>>>,
    playlist_result: Mutex<Option<YtResult<Value>>>,
    lyrics_result: Mutex<Option<YtResult<Value>>>,
    queue_result: Mutex<Option<YtResult<Value>>>,
    rate_calls: Mutex<Vec<String>>,
}

impl Default for MockYtMusic {
    fn default() -> Self {
        Self {
            calls: Mutex::new(Vec::new()),
            search_result: Mutex::new(None),
            search_delay_ms: AtomicU64::new(0),
            search_videos_result: Mutex::new(None),
            search_raw_queue: Mutex::new(VecDeque::new()),
            chart_songs_queue: Mutex::new(VecDeque::new()),
            album_result: Mutex::new(None),
            song_result: Mutex::new(None),
            song_album_result: Mutex::new(None),
            song_details_result: Mutex::new(None),
            artist_result: Mutex::new(None),
            artist_albums_result: Mutex::new(None),
            artist_songs_result: Mutex::new(None),
            related_result: Mutex::new(None),
            watch_queue: Mutex::new(VecDeque::new()),
            playlist_result: Mutex::new(None),
            lyrics_result: Mutex::new(None),
            queue_result: Mutex::new(None),
            rate_calls: Mutex::new(Vec::new()),
        }
    }
}

impl MockYtMusic {
    fn log(&self, entry: String) {
        self.calls.lock().unwrap().push(entry);
    }
    fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }
    fn count(&self, prefix: &str) -> usize {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .filter(|c| c.starts_with(prefix))
            .count()
    }
}

fn take_or<T: Clone>(slot: &Mutex<Option<YtResult<T>>>, default: T) -> YtResult<T> {
    let mut guard = slot.lock().unwrap();
    match guard.take() {
        Some(res) => res,
        None => Ok(default),
    }
}

fn pop_or<T: Clone>(queue: &Mutex<VecDeque<YtResult<T>>>, default: T) -> YtResult<T> {
    let mut guard = queue.lock().unwrap();
    match guard.pop_front() {
        Some(res) => res,
        None => Ok(default),
    }
}

#[async_trait]
impl YtMusicService for MockYtMusic {
    async fn search(&self, query: &str, limit: usize) -> ApiResult<Value> {
        self.log(format!("search:{query}:{limit}"));
        let delay = self.search_delay_ms.load(Ordering::SeqCst);
        if delay > 0 {
            tokio::time::sleep(Duration::from_millis(delay)).await;
        }
        take_or(
            &self.search_result,
            json!({"results": [], "artists": [], "albums": []}),
        )
    }
    async fn search_videos(&self, query: &str, limit: usize) -> ApiResult<Value> {
        self.log(format!("search_videos:{query}:{limit}"));
        take_or(&self.search_videos_result, json!({"results": []}))
    }
    async fn search_raw(&self, query: &str, filter: &str, limit: usize) -> ApiResult<Vec<Value>> {
        self.log(format!("search_raw:{query}:{filter}:{limit}"));
        pop_or(&self.search_raw_queue, Vec::new())
    }
    async fn get_charts(&self, country: Option<&str>) -> ApiResult<Value> {
        self.log(format!("get_charts:{country:?}"));
        Ok(json!({}))
    }
    async fn get_chart_songs(&self, country: Option<&str>, limit: usize) -> ApiResult<Vec<Value>> {
        self.log(format!("get_chart_songs:{country:?}:{limit}"));
        pop_or(&self.chart_songs_queue, Vec::new())
    }
    async fn get_album(&self, browse_id: &str) -> ApiResult<Value> {
        self.log(format!("get_album:{browse_id}"));
        take_or(
            &self.album_result,
            json!({"tracks": [], "title": "", "artist": ""}),
        )
    }
    async fn get_song(&self, video_id: &str) -> ApiResult<Value> {
        self.log(format!("get_song:{video_id}"));
        take_or(&self.song_result, json!({}))
    }
    async fn get_song_album(&self, video_id: &str) -> ApiResult<Value> {
        self.log(format!("get_song_album:{video_id}"));
        take_or(&self.song_album_result, json!({"error": "no_album"}))
    }
    async fn get_song_details(&self, video_id: &str) -> ApiResult<Value> {
        self.log(format!("get_song_details:{video_id}"));
        take_or(&self.song_details_result, json!({"videoId": video_id}))
    }
    async fn get_artist(&self, browse_id: &str) -> ApiResult<Value> {
        self.log(format!("get_artist:{browse_id}"));
        take_or(&self.artist_result, json!({}))
    }
    async fn get_artist_albums(&self, browse_id: &str) -> ApiResult<Value> {
        self.log(format!("get_artist_albums:{browse_id}"));
        take_or(
            &self.artist_albums_result,
            json!({"albums": [], "singles": []}),
        )
    }
    async fn get_artist_songs(&self, browse_id: &str) -> ApiResult<Value> {
        self.log(format!("get_artist_songs:{browse_id}"));
        take_or(&self.artist_songs_result, json!({"name": "", "songs": []}))
    }
    async fn get_related_artists(&self, browse_id: &str) -> ApiResult<Value> {
        self.log(format!("get_related_artists:{browse_id}"));
        take_or(&self.related_result, json!({"results": []}))
    }
    async fn get_watch_playlist(
        &self,
        video_id: &str,
        limit: usize,
        radio: bool,
    ) -> ApiResult<Value> {
        self.log(format!("get_watch_playlist:{video_id}:{limit}:{radio}"));
        pop_or(&self.watch_queue, json!({"tracks": []}))
    }
    async fn get_playlist(&self, playlist_id: &str, limit: Option<usize>) -> ApiResult<Value> {
        self.log(format!("get_playlist:{playlist_id}:{limit:?}"));
        take_or(&self.playlist_result, json!({"tracks": []}))
    }
    async fn get_lyrics_by_id(&self, lyrics_id: &str) -> ApiResult<Value> {
        self.log(format!("get_lyrics_by_id:{lyrics_id}"));
        take_or(&self.lyrics_result, json!({"lyrics": ""}))
    }
    async fn get_queue(
        &self,
        video_id: &str,
        limit: usize,
        artist: Option<&str>,
    ) -> ApiResult<Value> {
        self.log(format!("get_queue:{video_id}:{limit}:{artist:?}"));
        take_or(&self.queue_result, json!({"tracks": []}))
    }
    async fn rate_song(&self, video_id: &str, rating: &str) -> ApiResult<()> {
        self.log(format!("rate_song:{video_id}:{rating}"));
        self.rate_calls
            .lock()
            .unwrap()
            .push(format!("{video_id}:{rating}"));
        Ok(())
    }
}

#[derive(Default)]
struct MockDb {
    recent_history: Mutex<Vec<HistoryItem>>,
    recent_plays: Mutex<Vec<RecentPlay>>,
    top_history: Mutex<Vec<HistoryItem>>,
    top_artists: Mutex<Vec<String>>,
    long_term_ids: Mutex<Vec<String>>,
    feedback_scores: Mutex<HashMap<String, f64>>,
    recorded_feedback: Mutex<Vec<(String, String, String, String)>>,
    recent_history_fail: Mutex<bool>,
}

fn db_unimpl<T>(op: &str) -> ApiResult<T> {
    Err(AppError::unimplemented(format!("db.{op}")))
}

#[async_trait]
impl DatabaseService for MockDb {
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
        if *self.recent_history_fail.lock().unwrap() {
            return Err(AppError::internal("db rota"));
        }
        Ok(self.recent_history.lock().unwrap().clone())
    }
    async fn get_top_history(&self, _limit: usize) -> ApiResult<Vec<HistoryItem>> {
        Ok(self.top_history.lock().unwrap().clone())
    }
    async fn get_top_artists(&self, _limit: usize) -> ApiResult<Vec<String>> {
        Ok(self.top_artists.lock().unwrap().clone())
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
        Ok(self.recent_plays.lock().unwrap().clone())
    }
    async fn get_long_term_video_ids(&self) -> ApiResult<Vec<String>> {
        Ok(self.long_term_ids.lock().unwrap().clone())
    }
    async fn get_song_metadata_map(&self) -> ApiResult<HashMap<String, (String, String)>> {
        Ok(HashMap::new())
    }
    async fn record_feedback(
        &self,
        video_id: &str,
        action: &str,
        artist: &str,
        title: &str,
    ) -> ApiResult<()> {
        self.recorded_feedback.lock().unwrap().push((
            video_id.to_string(),
            action.to_string(),
            artist.to_string(),
            title.to_string(),
        ));
        Ok(())
    }
    async fn get_artist_feedback_scores(
        &self,
        artist_names: &[String],
    ) -> ApiResult<HashMap<String, f64>> {
        let scores = self.feedback_scores.lock().unwrap();
        let mut out = HashMap::new();
        for n in artist_names {
            if let Some(v) = scores.get(n) {
                out.insert(n.clone(), *v);
            }
        }
        Ok(out)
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
        db_unimpl("create_playlist")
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
    async fn upsert_download(&self, _record: DownloadRecord) -> ApiResult<()> {
        Ok(())
    }
    async fn list_downloads(&self) -> ApiResult<Vec<DownloadRecord>> {
        Ok(Vec::new())
    }
    async fn get_download(&self, _video_id: &str) -> ApiResult<Option<DownloadRecord>> {
        Ok(None)
    }
    async fn delete_download(&self, _video_id: &str) -> ApiResult<()> {
        Ok(())
    }
    async fn delete_downloads(&self, _video_ids: &[String]) -> ApiResult<()> {
        Ok(())
    }
    async fn clear_downloads(&self) -> ApiResult<()> {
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

struct Harness {
    _dir: tempfile::TempDir,
    config: AppConfig,
    cache: Arc<MockCache>,
    yt: Arc<MockYtMusic>,
    db: Arc<MockDb>,
    router: Router,
}

fn harness() -> Harness {
    let dir = tempfile::tempdir().unwrap();
    let config = AppConfig::for_test_dir(dir.path().to_path_buf(), 8765);
    let cache = Arc::new(MockCache::default());
    let yt = Arc::new(MockYtMusic::default());
    let db = Arc::new(MockDb::default());
    let state = AppState::builder(config.clone())
        .with_cache(cache.clone())
        .with_ytmusic(yt.clone())
        .with_database(db.clone())
        .build()
        .unwrap();
    let router = openwave_backend::build_router(state);
    Harness {
        _dir: dir,
        config,
        cache,
        yt,
        db,
        router,
    }
}

async fn get(router: &Router, uri: &str) -> (StatusCode, Value) {
    let (status, _, body) = common::send(router, Method::GET, uri, &[], None).await;
    (status, common::json_body(&body))
}

async fn post_json(router: &Router, uri: &str, body: &str) -> (StatusCode, Value) {
    let (status, _, body) = common::send(
        router,
        Method::POST,
        uri,
        &[("Content-Type", "application/json")],
        Some(body),
    )
    .await;
    (status, common::json_body(&body))
}

fn history_item(video_id: &str, title: &str, artist: &str, plays: i64, last: &str) -> HistoryItem {
    HistoryItem {
        entry: HistoryEntry {
            video_id: video_id.to_string(),
            title: title.to_string(),
            artist: artist.to_string(),
            thumbnail: "https://example.com/t.jpg".to_string(),
            thumbnails: vec![Thumbnail {
                url: "https://example.com/t.jpg".to_string(),
                width: 120,
                height: 120,
            }],
            duration: 200,
            ..Default::default()
        },
        play_count: plays,
        last_played_at: last.to_string(),
    }
}

fn recent_play(video_id: &str, artist: &str, plays: i64) -> RecentPlay {
    RecentPlay {
        video_id: video_id.to_string(),
        title: format!("Anchor {video_id}"),
        artist: artist.to_string(),
        thumbnail: "t.jpg".to_string(),
        thumbnails: Vec::new(),
        duration: 180,
        plays,
        last_played_at: "2026-12-16".to_string(),
    }
}

fn raw_track(video_id: &str, title: &str, artist: &str) -> Value {
    json!({
        "videoId": video_id,
        "title": title,
        "artists": [{"name": artist, "id": "UC1"}],
        "album": {"name": "Album", "id": "MPREb_1"},
        "duration": "3:00",
        "durationSeconds": 180,
        "thumbnails": [{"url": "https://lh3.googleusercontent.com/a=w120-h120", "width": 120, "height": 120}],
    })
}

#[tokio::test]
async fn search_validation_cache_ttl_degrade_and_dedupe() {
    let h = harness();
    for uri in [
        "/search",
        "/search?q=",
        "/search?q=%20%20",
        "/search?q=x&limit=0",
        "/search?q=x&limit=101",
        "/search?q=x&limit=abc",
        "/search/videos",
        "/search/videos?q=",
    ] {
        let (status, _) = get(&h.router, uri).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "GET {uri}");
    }

    let payload = json!({
        "results": [{"videoId": "song1", "title": "Song"}],
        "artists": [],
        "albums": []
    });
    *h.yt.search_result.lock().unwrap() = Some(Ok(payload.clone()));

    // Dedupe: dos peticiones concurrentes con la misma query → una llamada.
    h.yt.search_delay_ms.store(80, Ordering::SeqCst);
    let (r1, r2) = tokio::join!(
        {
            let router = h.router.clone();
            async move { get(&router, "/search?q=hello&limit=5").await }
        },
        {
            let router = h.router.clone();
            async move { get(&router, "/search?q=hello&limit=5").await }
        }
    );
    assert_eq!(r1.0, StatusCode::OK);
    assert_eq!(r2.0, StatusCode::OK);
    assert_eq!(r1.1, payload);
    assert_eq!(r2.1, payload);
    assert_eq!(h.yt.count("search:"), 1);
    assert_eq!(
        h.cache.set_ttl("search2:hello"),
        Some(Some(h.config.api_cache_ttl))
    );
    assert_eq!(h.cache.set_count("search2:hello"), 1);

    // Acierto de caché sin volver a llamar al servicio.
    let (status, data) = get(&h.router, "/search?q=hello&limit=5").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(data, payload);
    assert_eq!(h.yt.count("search:"), 1);

    // Error de YTMusic: degrada a forma vacía y NO cachea.
    let h2 = harness();
    *h2.yt.search_result.lock().unwrap() = Some(Err(AppError::bad_gateway("yt caído")));
    let (status, data) = get(&h2.router, "/search?q=roto").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(data, json!({"results": [], "artists": [], "albums": []}));
    assert!(h2.cache.get("search2:roto").is_none());

    // /search/videos: cache TTL 300 solo con resultados; error incluye `error`.
    let videos_payload = json!({"results": [{"videoId": "v1", "isVideo": true}]});
    *h2.yt.search_videos_result.lock().unwrap() = Some(Ok(videos_payload.clone()));
    let (status, data) = get(&h2.router, "/search/videos?q=vid&limit=3").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(data, videos_payload);
    assert_eq!(
        h2.cache.set_ttl("search_videos:vid"),
        Some(Some(Duration::from_secs(300)))
    );
    let (_, data) = get(&h2.router, "/search/videos?q=vid&limit=3").await;
    assert_eq!(data, videos_payload);
    assert_eq!(h2.yt.count("search_videos:"), 1);

    let h3 = harness();
    *h3.yt.search_videos_result.lock().unwrap() = Some(Err(AppError::bad_gateway("sin red")));
    let (status, data) = get(&h3.router, "/search/videos?q=roto").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(data["results"], json!([]));
    assert!(data["error"].as_str().unwrap_or("").contains("sin red"));
    assert!(h3.cache.get("search_videos:roto").is_none());
}

#[tokio::test]
async fn trending_cache_fallback_and_trending_fixed_countries() {
    let h = harness();
    h.cache.seed("trending", json!([{"videoId": "cached"}]));
    let (status, data) = get(&h.router, "/trending?country=US").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(data["results"][0]["videoId"], "cached");
    assert_eq!(h.yt.count("get_chart_songs:"), 0);

    // Primera consulta falla (país), segunda sin país funciona.
    let h2 = harness();
    h2.yt
        .chart_songs_queue
        .lock()
        .unwrap()
        .push_back(Err(AppError::bad_gateway("country fail")));
    h2.yt
        .chart_songs_queue
        .lock()
        .unwrap()
        .push_back(Ok(vec![json!({"videoId": "fallback", "title": "F"})]));
    let (status, data) = get(&h2.router, "/trending?country=XX").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(data["results"][0]["videoId"], "fallback");
    let calls = h2.yt.calls();
    assert!(calls[0].starts_with("get_chart_songs:Some(\"XX\"):25"));
    assert!(calls[1].starts_with("get_chart_songs:None:25"));
    assert_eq!(
        h2.cache.set_ttl("trending"),
        Some(Some(h2.config.trending_ttl))
    );

    // trending-fixed prueba GT → MX → US → None y para en el primero con datos.
    let h3 = harness();
    {
        let mut q = h3.yt.chart_songs_queue.lock().unwrap();
        q.push_back(Err(AppError::bad_gateway("GT fail")));
        q.push_back(Ok(Vec::new()));
        q.push_back(Ok(vec![json!({"videoId": "us_song", "title": "US"})]));
    }
    let (status, data) = get(&h3.router, "/home/trending-fixed").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(data["results"][0]["videoId"], "us_song");
    let calls = h3.yt.calls();
    assert_eq!(calls.len(), 3);
    assert!(calls[0].starts_with("get_chart_songs:Some(\"GT\"):30"));
    assert!(calls[1].starts_with("get_chart_songs:Some(\"MX\"):30"));
    assert!(calls[2].starts_with("get_chart_songs:Some(\"US\"):30"));
    assert_eq!(h3.cache.get("trending").unwrap()[0]["videoId"], "us_song");

    // Todos los países fallan → 200 con lista vacía.
    let h4 = harness();
    for _ in 0..4 {
        h4.yt
            .chart_songs_queue
            .lock()
            .unwrap()
            .push_back(Err(AppError::bad_gateway("fail")));
    }
    let (status, data) = get(&h4.router, "/home/trending-fixed").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(data["results"], json!([]));
}

#[tokio::test]
async fn home_quick_picks_dedup_cache_and_flags() {
    let h = harness();
    {
        let mut rows = h.db.recent_history.lock().unwrap();
        rows.push(history_item(
            "orig2",
            "Song Title (feat. Someone)",
            "Artist",
            3,
            "2024-01-02",
        ));
        rows.push(history_item(
            "orig1",
            "Song Title",
            "Artist",
            5,
            "2024-01-01",
        ));
        rows.push(history_item("other", "Other", "Artist", 1, "2023-01-01"));
    }
    let (status, data) = get(&h.router, "/home/quick-picks").await;
    assert_eq!(status, StatusCode::OK);
    let results = data["results"].as_array().unwrap();
    assert_eq!(results.len(), 2);
    assert_eq!(results[0]["videoId"], "orig2");
    assert_eq!(results[0]["playCount"], 3);
    assert_eq!(results[0]["downloaded"], false);
    assert_eq!(results[0]["coverLocal"], "");
    assert_eq!(
        h.cache.set_ttl("home:quick-picks"),
        Some(Some(Duration::from_secs(120)))
    );

    // Cache hit sin consultar DB (aunque falle).
    *h.db.recent_history_fail.lock().unwrap() = true;
    h.cache
        .seed("home:quick-picks", json!([{"videoId": "cached_qp"}]));
    let (status, data) = get(&h.router, "/home/quick-picks").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(data["results"][0]["videoId"], "cached_qp");

    // Sin caché y DB rota → degrada a lista vacía.
    let h2 = harness();
    *h2.db.recent_history_fail.lock().unwrap() = true;
    let (status, data) = get(&h2.router, "/home/quick-picks").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(data["results"], json!([]));
}

#[tokio::test]
async fn home_for_you_anchor_familiar_radio_and_fallback() {
    let h = harness();
    {
        let mut plays = h.db.recent_plays.lock().unwrap();
        plays.push(recent_play("anchor", "Alpha", 5));
        plays.push(recent_play("other", "Beta", 1));
        h.db.long_term_ids
            .lock()
            .unwrap()
            .extend(["fam1".to_string(), "fam2".to_string()]);
    }
    {
        let mut watch = h.yt.watch_queue.lock().unwrap();
        watch.push_back(Ok(json!({
            "tracks": [
                raw_track("d1", "Discovery", "New"),
                raw_track("fam1", "Familiar 1", "Known"),
                raw_track("d2", "Discovery 2", "New2"),
                raw_track("fam2", "Familiar 2", "Known"),
            ]
        })));
    }
    let (status, data) = get(&h.router, "/home/for-you").await;
    assert_eq!(status, StatusCode::OK);
    let results = data["results"].as_array().unwrap();
    assert_eq!(results[0]["videoId"], "anchor");
    assert_eq!(results[0]["artist"], "Alpha");
    let ids: Vec<&str> = results
        .iter()
        .map(|v| v["videoId"].as_str().unwrap_or(""))
        .collect();
    // Las conocidas van justo tras el ancla (el orden interno se baraja).
    assert!(ids[1..3].contains(&"fam1") && ids[1..3].contains(&"fam2"));
    assert!(ids.contains(&"d1") && ids.contains(&"d2"));
    let calls = h.yt.calls();
    assert!(calls
        .iter()
        .any(|c| c == "get_watch_playlist:anchor:26:true"));
    assert_eq!(
        h.cache.set_ttl("home:for-you"),
        Some(Some(Duration::from_secs(90)))
    );

    // Con historial vacío usa trending cacheado recortado a 20.
    let h2 = harness();
    let trending: Vec<Value> = (0..25)
        .map(|i| json!({"videoId": format!("t{i}")}))
        .collect();
    h2.cache.seed("trending", Value::Array(trending));
    let (status, data) = get(&h2.router, "/home/for-you").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(data["results"].as_array().unwrap().len(), 20);
    assert_eq!(data["results"][0]["videoId"], "t0");

    // Radio vacía → rellena con historial reciente.
    let h3 = harness();
    h3.db
        .recent_plays
        .lock()
        .unwrap()
        .push(recent_play("anchor3", "Alpha", 4));
    h3.db
        .recent_history
        .lock()
        .unwrap()
        .push(history_item("old3", "Old", "Beta", 1, "2020-01-01"));
    h3.yt
        .watch_queue
        .lock()
        .unwrap()
        .push_back(Ok(json!({"tracks": []})));
    h3.yt
        .watch_queue
        .lock()
        .unwrap()
        .push_back(Ok(json!({"tracks": []})));
    let (status, data) = get(&h3.router, "/home/for-you").await;
    assert_eq!(status, StatusCode::OK);
    let ids: Vec<&str> = data["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["videoId"].as_str().unwrap_or(""))
        .collect();
    assert_eq!(ids[0], "anchor3");
    assert!(ids.contains(&"old3"));
    assert!(h3
        .yt
        .calls()
        .iter()
        .any(|c| c == "get_watch_playlist:anchor3:26:false"));
}

#[tokio::test]
async fn home_albums_uses_primary_artist_dedup_and_cache() {
    let h = harness();
    *h.db.top_artists.lock().unwrap() = vec![
        "Primary Artist, Secondary Artist".to_string(),
        "Other Artist".to_string(),
    ];
    {
        let mut q = h.yt.search_raw_queue.lock().unwrap();
        q.push_back(Ok(vec![
            json!({
                "browseId": "alb1",
                "title": "Found Album",
                "artists": [{"name": "Primary Artist"}],
                "year": "2024",
                "type": "Album",
                "thumbnails": [{"url": "https://example.com/a.jpg", "width": 100, "height": 100}],
            }),
            json!({
                "browseId": "alb1",
                "title": "Duplicate",
                "artists": [],
                "year": "2020",
                "type": "Album",
            }),
            json!({"browseId": "", "title": "No Id"}),
        ]));
    }
    let (status, data) = get(&h.router, "/home/albums").await;
    assert_eq!(status, StatusCode::OK);
    let results = data["results"].as_array().unwrap();
    assert_eq!(results.len(), 1);
    assert_eq!(results[0]["browseId"], "alb1");
    assert_eq!(results[0]["artist"], "Primary Artist");
    assert_eq!(results[0]["year"], "2024");
    assert_eq!(results[0]["thumbnail"], "https://example.com/a.jpg");
    let calls = h.yt.calls();
    assert!(calls
        .iter()
        .any(|c| c == "search_raw:Primary Artist:albums:4"));
    assert_eq!(
        h.cache.set_ttl("home:albums"),
        Some(Some(Duration::from_secs(600)))
    );

    // Cache hit no vuelve a buscar.
    let before = h.yt.count("search_raw:");
    let (status, data) = get(&h.router, "/home/albums").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(data["results"][0]["browseId"], "alb1");
    assert_eq!(h.yt.count("search_raw:"), before);
}

#[tokio::test]
async fn songs_routes_cache_degrade_and_validation() {
    let h = harness();
    // Validación de video_id.
    for uri in [
        "/song/album/bad.id",
        "/song/details/bad%2Fid",
        "/queue/bad.id",
    ] {
        let (status, _) = get(&h.router, uri).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "GET {uri}");
    }

    // /song/album
    let m = harness();
    *m.yt.song_album_result.lock().unwrap() = Some(Ok(json!({"error": "no_album"})));
    let (status, data) = get(&m.router, "/song/album/vid1").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(data["error"], "no_album");
    assert!(m.cache.get("song_album:vid1").is_none());
    *m.yt.song_album_result.lock().unwrap() = Some(Ok(json!({"browseId": "alb1", "title": "A"})));
    let (_, data) = get(&m.router, "/song/album/vid1").await;
    assert_eq!(data["browseId"], "alb1");
    assert_eq!(
        m.cache.set_ttl("song_album:vid1"),
        Some(Some(Duration::from_secs(3600)))
    );
    let (_, data) = get(&m.router, "/song/album/vid1").await;
    assert_eq!(data["browseId"], "alb1");
    assert_eq!(m.yt.count("get_song_album:"), 2);

    // /album
    *m.yt.album_result.lock().unwrap() = Some(Err(AppError::bad_gateway("album fail")));
    let (status, data) = get(&m.router, "/album/MPREb_bad").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(data, json!({"tracks": [], "title": "", "artist": ""}));
    assert!(m.cache.get("album:MPREb_bad").is_none());
    *m.yt.album_result.lock().unwrap() =
        Some(Ok(json!({"title": "Good", "artist": "A", "tracks": []})));
    let (_, data) = get(&m.router, "/album/MPREb_ok").await;
    assert_eq!(data["title"], "Good");
    assert_eq!(
        m.cache.set_ttl("album:MPREb_ok"),
        Some(Some(Duration::from_secs(3600)))
    );

    // /artist
    *m.yt.artist_result.lock().unwrap() = Some(Err(AppError::bad_gateway("artist fail")));
    let (status, data) = get(&m.router, "/artist/UCbad").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(data["name"], "");
    assert_eq!(data["browseId"], "UCbad");
    assert!(m.cache.get("artist:UCbad").is_none());
    *m.yt.artist_result.lock().unwrap() = Some(Ok(json!({"browseId": "UCok", "name": "Ok"})));
    let (_, data) = get(&m.router, "/artist/UCok").await;
    assert_eq!(data["name"], "Ok");
    assert_eq!(
        m.cache.set_ttl("artist:UCok"),
        Some(Some(Duration::from_secs(1800)))
    );

    // /artist/{id}/albums
    *m.yt.artist_albums_result.lock().unwrap() = Some(Err(AppError::bad_gateway("alb")));
    let (status, data) = get(&m.router, "/artist/UCbad/albums").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(data, json!({"albums": [], "singles": []}));
    assert!(m.cache.get("artist_albums:UCbad").is_none());
    *m.yt.artist_albums_result.lock().unwrap() =
        Some(Ok(json!({"albums": [{"browseId": "a"}], "singles": []})));
    let (_, data) = get(&m.router, "/artist/UCok/albums").await;
    assert_eq!(data["albums"].as_array().unwrap().len(), 1);
    assert_eq!(
        m.cache.set_ttl("artist_albums:UCok"),
        Some(Some(Duration::from_secs(3600)))
    );

    // /artist/{id}/songs: los vacíos no se cachean.
    *m.yt.artist_songs_result.lock().unwrap() = Some(Ok(json!({"name": "Empty", "songs": []})));
    let (status, data) = get(&m.router, "/artist/UCempty/songs").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(data["songs"], json!([]));
    assert!(m.cache.get("artist_songs:UCempty").is_none());
    *m.yt.artist_songs_result.lock().unwrap() =
        Some(Ok(json!({"name": "Ok", "songs": [{"videoId": "s1"}]})));
    let (_, data) = get(&m.router, "/artist/UCok/songs").await;
    assert_eq!(data["songs"].as_array().unwrap().len(), 1);
    assert_eq!(
        m.cache.set_ttl("artist_songs:UCok"),
        Some(Some(Duration::from_secs(3600)))
    );

    // /song/details: error no cachea; éxito cachea.
    *m.yt.song_details_result.lock().unwrap() = Some(Err(AppError::bad_gateway("timeout puntual")));
    let (status, data) = get(&m.router, "/song/details/vid1").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(data, json!({"videoId": "vid1"}));
    assert!(m.cache.get("details:vid1").is_none());
    *m.yt.song_details_result.lock().unwrap() = Some(Ok(json!({
        "videoId": "vid1", "title": "Recuperada", "views": "1.0K"
    })));
    let (_, data) = get(&m.router, "/song/details/vid1").await;
    assert_eq!(data["title"], "Recuperada");
    assert_eq!(
        m.cache.set_ttl("details:vid1"),
        Some(Some(Duration::from_secs(3600)))
    );

    // /artist/related: la caché guarda la lista y la respuesta la envuelve.
    *m.yt.related_result.lock().unwrap() =
        Some(Ok(json!({"results": [{"browseId": "UCr", "name": "Rel"}]})));
    let (_, data) = get(&m.router, "/artist/related/UCok").await;
    assert_eq!(data["results"][0]["name"], "Rel");
    assert_eq!(
        m.cache.get("artist_related:UCok"),
        Some(json!([{"browseId": "UCr", "name": "Rel"}]))
    );
    let calls_before = m.yt.count("get_related_artists:");
    let (_, data) = get(&m.router, "/artist/related/UCok").await;
    assert_eq!(data["results"][0]["name"], "Rel");
    assert_eq!(m.yt.count("get_related_artists:"), calls_before);
}

#[tokio::test]
async fn queue_rotation_rerank_cache_and_feedback() {
    // Feedback local + like remoto ignorando fallo.
    let h = harness();
    *h.yt.rate_calls.lock().unwrap() = Vec::new();
    let (status, data) = post_json(
        &h.router,
        "/queue/feedback",
        r#"{"videoId":"v1","action":"like","artist":"A","title":"T"}"#,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(data, json!({"ok": true}));
    assert_eq!(
        h.db.recorded_feedback.lock().unwrap()[0],
        (
            "v1".to_string(),
            "like".to_string(),
            "A".to_string(),
            "T".to_string()
        )
    );
    assert_eq!(
        *h.yt.rate_calls.lock().unwrap(),
        vec!["v1:LIKE".to_string()]
    );
    let (status, data) = post_json(
        &h.router,
        "/queue/feedback",
        r#"{"videoId":"v2","action":"skip"}"#,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(data["ok"], true);
    assert_eq!(h.yt.rate_calls.lock().unwrap().len(), 1);
    let (status, _) = post_json(&h.router, "/queue/feedback", "").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Cola fresca: cachea orden upstream, rota y reordena por artista.
    let q = harness();
    let tracks = vec![
        json!({"videoId": "diff", "title": "D", "artist": "Other Artist", "duration": 180}),
        json!({"videoId": "match", "title": "M", "artist": "My Artist", "duration": 180}),
        json!({"videoId": "diff2", "title": "D2", "artist": "Yet Other", "duration": 180}),
    ];
    *q.yt.queue_result.lock().unwrap() = Some(Ok(json!({"tracks": tracks.clone()})));
    let (status, data) = get(&q.router, "/queue/vid1?artist=My%20Artist&limit=10").await;
    assert_eq!(status, StatusCode::OK);
    let out = data["tracks"].as_array().unwrap();
    assert_eq!(out.len(), 3);
    assert_eq!(out[0]["videoId"], "match");
    assert!(q
        .yt
        .calls()
        .iter()
        .any(|c| c == "get_queue:vid1:10:Some(\"My Artist\")"));
    assert_eq!(
        q.cache.get("queue:vid1").unwrap().as_array().unwrap().len(),
        3
    );
    assert_eq!(
        q.cache.set_ttl("queue:vid1"),
        Some(Some(Duration::from_secs(600)))
    );

    // Acierto de caché sin llamar al servicio.
    let before = q.yt.count("get_queue:");
    let (status, data) = get(&q.router, "/queue/vid1?limit=10").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(data["tracks"].as_array().unwrap().len(), 3);
    assert_eq!(q.yt.count("get_queue:"), before);

    // Rerank por feedback local: Good (0.0) antes que Skippy (1.0).
    let fb = harness();
    fb.cache.seed(
        "queue:cached_vid",
        json!([
            {"videoId": "current", "title": "C", "artist": "Current Artist", "duration": 100},
            {"videoId": "skippy", "title": "S", "artist": "Skippy Artist", "duration": 100},
            {"videoId": "good", "title": "G", "artist": "Good Artist", "duration": 100}
        ]),
    );
    {
        let mut scores = fb.db.feedback_scores.lock().unwrap();
        scores.insert("Good Artist".to_string(), 0.0);
        scores.insert("Skippy Artist".to_string(), 1.0);
    }
    let (status, data) = get(&fb.router, "/queue/cached_vid?artist=Current%20Artist").await;
    assert_eq!(status, StatusCode::OK);
    let ids: Vec<&str> = data["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["videoId"].as_str().unwrap())
        .collect();
    assert_eq!(ids[0], "current");
    let good = ids.iter().position(|v| *v == "good").unwrap();
    let skippy = ids.iter().position(|v| *v == "skippy").unwrap();
    assert!(good < skippy, "ids={ids:?}");
    assert_eq!(fb.yt.count("get_queue:"), 0);

    // Error del servicio degrada a lista vacía sin cachear.
    let err = harness();
    *err.yt.queue_result.lock().unwrap() = Some(Err(AppError::bad_gateway("cola rota")));
    let (status, data) = get(&err.router, "/queue/errid").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(data["tracks"], json!([]));
    assert!(err.cache.get("queue:errid").is_none());

    // Límites de query.
    let (status, _) = get(&err.router, "/queue/errid?limit=0").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = get(&err.router, "/queue/errid?limit=101").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Validate body helper unused import check: asegura Request/Body se usaron.
    let _ = Request::builder()
        .method(Method::GET)
        .uri("/")
        .body(Body::empty())
        .unwrap();
}
