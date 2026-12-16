mod common;

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use axum::http::{Method, StatusCode};
use axum::Router;
use serde_json::{json, Value};
use wiremock::matchers::{header, method, path, query_param, query_param_is_missing};
use wiremock::{Mock, MockServer, ResponseTemplate};

use openwave_backend::build_router;
use openwave_backend::config::AppConfig;
use openwave_backend::contracts::{
    CacheClearResult, CacheService, CacheStats, CachedUrl, LyricsService, Progress, YtMusicService,
};
use openwave_backend::lyrics::{LyricsConfig, LyricsManager};
use openwave_backend::security::{ApiResult, AppError};
use openwave_backend::state::AppState;

const LRCLIB_SEARCH_FIXTURE: &str = r#"[
  {
    "trackName": "Test Song",
    "artistName": "Test Artist",
    "duration": 200,
    "syncedLyrics": "[00:01] Hello",
    "plainLyrics": ""
  }
]"#;

const GENIUS_PAGE_FIXTURE: &str = r##"<!DOCTYPE html>
<html><body>
<div data-lyrics-container="true" class="Lyrics__Container">
Primera línea con &amp; y &apos;comillas&apos;<br>Segunda línea &quot;citada&quot; con texto suficiente<br>Tercera línea &lt;ok&gt; para superar los ochenta caracteres sin problema
</div>
</body></html>"##;

#[derive(Default)]
struct MockCache {
    store: Mutex<HashMap<String, Value>>,
    fail_reads: AtomicBool,
    fail_writes: AtomicBool,
}

impl MockCache {
    fn preload(&self, key: &str, value: Value) {
        self.store.lock().unwrap().insert(key.to_string(), value);
    }

    fn stored(&self, key: &str) -> Option<Value> {
        self.store.lock().unwrap().get(key).cloned()
    }

    fn fallar(&self) {
        self.fail_reads.store(true, Ordering::SeqCst);
        self.fail_writes.store(true, Ordering::SeqCst);
    }
}

#[async_trait]
impl CacheService for MockCache {
    async fn api_get(&self, key: &str, _ttl: Option<Duration>) -> ApiResult<Option<Value>> {
        if self.fail_reads.load(Ordering::SeqCst) {
            return Err(AppError::internal("caché caída"));
        }
        Ok(self.stored(key))
    }

    async fn api_set(&self, key: &str, value: Value, _ttl: Option<Duration>) -> ApiResult<()> {
        if self.fail_writes.load(Ordering::SeqCst) {
            return Err(AppError::internal("caché caída"));
        }
        self.preload(key, value);
        Ok(())
    }

    async fn api_delete(&self, key: &str) -> ApiResult<()> {
        self.store.lock().unwrap().remove(key);
        Ok(())
    }

    async fn get_cached_url(&self, _key: &str) -> ApiResult<Option<CachedUrl>> {
        Err(AppError::unimplemented("mock cache.get_cached_url"))
    }

    async fn cache_url(
        &self,
        _key: &str,
        _url: &str,
        _headers: BTreeMap<String, String>,
    ) -> ApiResult<()> {
        Err(AppError::unimplemented("mock cache.cache_url"))
    }

    async fn invalidate_cached_url(&self, _key: &str) -> ApiResult<()> {
        Err(AppError::unimplemented("mock cache.invalidate_cached_url"))
    }

    async fn download_progress(&self, _key: &str) -> ApiResult<Option<Progress>> {
        Err(AppError::unimplemented("mock cache.download_progress"))
    }

    async fn set_download_progress(&self, _key: &str, _progress: Progress) -> ApiResult<()> {
        Err(AppError::unimplemented("mock cache.set_download_progress"))
    }

    async fn video_progress(&self, _video_id: &str) -> ApiResult<Option<Progress>> {
        Err(AppError::unimplemented("mock cache.video_progress"))
    }

    async fn set_video_progress(&self, _video_id: &str, _progress: Progress) -> ApiResult<()> {
        Err(AppError::unimplemented("mock cache.set_video_progress"))
    }

    async fn clear_video_progress(&self, _video_id: Option<&str>) -> ApiResult<()> {
        Err(AppError::unimplemented("mock cache.clear_video_progress"))
    }

    async fn stats(&self) -> ApiResult<CacheStats> {
        Err(AppError::unimplemented("mock cache.stats"))
    }

    async fn clear_all(&self) -> ApiResult<CacheClearResult> {
        Err(AppError::unimplemented("mock cache.clear_all"))
    }
}

#[derive(Default)]
struct MockYtMusic {
    search_hits: Mutex<Vec<Value>>,
    watch: Mutex<HashMap<String, Value>>,
    watch_error: AtomicBool,
    lyrics: Mutex<HashMap<String, Value>>,
    lyrics_error: AtomicBool,
    search_error: AtomicBool,
    search_raw_calls: Mutex<Vec<(String, String, usize)>>,
    watch_calls: Mutex<Vec<(String, usize, bool)>>,
    lyrics_calls: Mutex<Vec<String>>,
}

impl MockYtMusic {
    fn set_search_hits(&self, hits: Vec<Value>) {
        *self.search_hits.lock().unwrap() = hits;
    }

    fn set_watch(&self, video_id: &str, value: Value) {
        self.watch
            .lock()
            .unwrap()
            .insert(video_id.to_string(), value);
    }

    fn set_lyrics(&self, lyrics_id: &str, value: Value) {
        self.lyrics
            .lock()
            .unwrap()
            .insert(lyrics_id.to_string(), value);
    }

    fn fail_watch(&self) {
        self.watch_error.store(true, Ordering::SeqCst);
    }

    fn fail_search(&self) {
        self.search_error.store(true, Ordering::SeqCst);
    }

    fn search_calls(&self) -> Vec<(String, String, usize)> {
        self.search_raw_calls.lock().unwrap().clone()
    }

    fn watch_calls(&self) -> Vec<(String, usize, bool)> {
        self.watch_calls.lock().unwrap().clone()
    }

    fn lyrics_calls(&self) -> Vec<String> {
        self.lyrics_calls.lock().unwrap().clone()
    }
}

#[async_trait]
impl YtMusicService for MockYtMusic {
    async fn search(&self, _query: &str, _limit: usize) -> ApiResult<Value> {
        Err(AppError::unimplemented("mock ytmusic.search"))
    }

    async fn search_videos(&self, _query: &str, _limit: usize) -> ApiResult<Value> {
        Err(AppError::unimplemented("mock ytmusic.search_videos"))
    }

    async fn search_raw(&self, query: &str, filter: &str, limit: usize) -> ApiResult<Vec<Value>> {
        self.search_raw_calls
            .lock()
            .unwrap()
            .push((query.to_string(), filter.to_string(), limit));
        if self.search_error.load(Ordering::SeqCst) {
            return Err(AppError::internal("búsqueda ytmusic caída"));
        }
        let mut hits = self.search_hits.lock().unwrap().clone();
        hits.truncate(limit);
        Ok(hits)
    }

    async fn get_charts(&self, _country: Option<&str>) -> ApiResult<Value> {
        Err(AppError::unimplemented("mock ytmusic.get_charts"))
    }

    async fn get_chart_songs(
        &self,
        _country: Option<&str>,
        _limit: usize,
    ) -> ApiResult<Vec<Value>> {
        Err(AppError::unimplemented("mock ytmusic.get_chart_songs"))
    }

    async fn get_album(&self, _browse_id: &str) -> ApiResult<Value> {
        Err(AppError::unimplemented("mock ytmusic.get_album"))
    }

    async fn get_song(&self, _video_id: &str) -> ApiResult<Value> {
        Err(AppError::unimplemented("mock ytmusic.get_song"))
    }

    async fn get_song_album(&self, _video_id: &str) -> ApiResult<Value> {
        Err(AppError::unimplemented("mock ytmusic.get_song_album"))
    }

    async fn get_song_details(&self, _video_id: &str) -> ApiResult<Value> {
        Err(AppError::unimplemented("mock ytmusic.get_song_details"))
    }

    async fn get_artist(&self, _browse_id: &str) -> ApiResult<Value> {
        Err(AppError::unimplemented("mock ytmusic.get_artist"))
    }

    async fn get_artist_albums(&self, _browse_id: &str) -> ApiResult<Value> {
        Err(AppError::unimplemented("mock ytmusic.get_artist_albums"))
    }

    async fn get_artist_songs(&self, _browse_id: &str) -> ApiResult<Value> {
        Err(AppError::unimplemented("mock ytmusic.get_artist_songs"))
    }

    async fn get_related_artists(&self, _browse_id: &str) -> ApiResult<Value> {
        Err(AppError::unimplemented("mock ytmusic.get_related_artists"))
    }

    async fn get_watch_playlist(
        &self,
        video_id: &str,
        limit: usize,
        radio: bool,
    ) -> ApiResult<Value> {
        self.watch_calls
            .lock()
            .unwrap()
            .push((video_id.to_string(), limit, radio));
        if self.watch_error.load(Ordering::SeqCst) {
            return Err(AppError::internal("watch playlist caído"));
        }
        Ok(self
            .watch
            .lock()
            .unwrap()
            .get(video_id)
            .cloned()
            .unwrap_or_else(|| json!({})))
    }

    async fn get_playlist(&self, _playlist_id: &str, _limit: Option<usize>) -> ApiResult<Value> {
        Err(AppError::unimplemented("mock ytmusic.get_playlist"))
    }

    async fn get_lyrics_by_id(&self, lyrics_id: &str) -> ApiResult<Value> {
        self.lyrics_calls
            .lock()
            .unwrap()
            .push(lyrics_id.to_string());
        if self.lyrics_error.load(Ordering::SeqCst) {
            return Err(AppError::internal("letras ytmusic caídas"));
        }
        Ok(self
            .lyrics
            .lock()
            .unwrap()
            .get(lyrics_id)
            .cloned()
            .unwrap_or_else(|| json!({})))
    }

    async fn get_queue(
        &self,
        _video_id: &str,
        _limit: usize,
        _artist: Option<&str>,
    ) -> ApiResult<Value> {
        Err(AppError::unimplemented("mock ytmusic.get_queue"))
    }

    async fn rate_song(&self, _video_id: &str, _rating: &str) -> ApiResult<()> {
        Err(AppError::unimplemented("mock ytmusic.rate_song"))
    }
}

struct TestEnv {
    _dir: tempfile::TempDir,
    config: AppConfig,
    router: Router,
    cache: Arc<MockCache>,
    ytmusic: Arc<MockYtMusic>,
    manager: Arc<LyricsManager>,
}

fn lyrics_config_for(server: &MockServer) -> LyricsConfig {
    LyricsConfig {
        lrclib_base: server.uri(),
        genius_api_base: server.uri(),
        genius_token: Some("token-de-prueba".to_string()),
        search_timeout: Duration::from_secs(2),
        fetch_timeout: Duration::from_secs(2),
    }
}

fn build_env(lyrics_config: LyricsConfig) -> TestEnv {
    let dir = tempfile::tempdir().unwrap();
    let config = AppConfig::for_test_dir(dir.path().to_path_buf(), 8765);
    let cache = Arc::new(MockCache::default());
    let ytmusic = Arc::new(MockYtMusic::default());
    let base_state = AppState::builder(config.clone())
        .with_cache(cache.clone())
        .with_ytmusic(ytmusic.clone())
        .build()
        .unwrap();
    let manager = Arc::new(LyricsManager::with_config(
        base_state.registry.clone(),
        lyrics_config,
    ));
    let state = AppState::builder(config.clone())
        .with_lyrics(manager.clone())
        .build()
        .unwrap();
    let router = build_router(state);
    TestEnv {
        _dir: dir,
        config,
        router,
        cache,
        ytmusic,
        manager,
    }
}

async fn get_json(router: &Router, uri: &str) -> (StatusCode, Value) {
    let (status, _, body) = common::send(router, Method::GET, uri, &[], None).await;
    (status, common::json_body(&body))
}

#[tokio::test]
async fn local_lyrics_encuentra_archivo_y_devuelve_lineas_no_vacias() {
    let env = build_env(LyricsConfig::default());
    std::fs::write(
        env.config.lyrics_dir.join("known_vid.lrc"),
        "line1\n\n  \nline2\n",
    )
    .unwrap();

    let value = env.manager.get_local_lyrics("known_vid").await.unwrap();
    assert_eq!(value, json!({"lyrics": ["line1", "line2"]}));

    let (status, body) = get_json(&env.router, "/lyrics/local/known_vid").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, json!({"lyrics": ["line1", "line2"]}));
}

#[tokio::test]
async fn local_lyrics_inexistente_devuelve_null() {
    let env = build_env(LyricsConfig::default());
    let value = env.manager.get_local_lyrics("unknown_vid").await.unwrap();
    assert_eq!(value, json!({"lyrics": null}));

    let (status, body) = get_json(&env.router, "/lyrics/local/unknown_vid").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, json!({"lyrics": null}));
}

#[tokio::test]
async fn local_lyrics_id_invalido_no_toca_filesystem() {
    let env = build_env(LyricsConfig::default());
    let value = env.manager.get_local_lyrics("../etc/passwd").await.unwrap();
    assert_eq!(value, json!({"lyrics": null}));

    let (status, body) = get_json(&env.router, "/lyrics/local/mal.id").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["code"], "E-REQ-01");
    assert_eq!(body["detail"], "video_id inválido");
}

#[tokio::test]
async fn lrclib_search_devuelve_resultados_estructurados_y_cabecera() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/search"))
        .and(query_param("artist_name", "Test Artist"))
        .and(query_param("track_name", "Test Song"))
        .and(header("Lrclib-Client", "OpenWave/1.0"))
        .respond_with(ResponseTemplate::new(200).set_body_string(LRCLIB_SEARCH_FIXTURE))
        .mount(&server)
        .await;

    let env = build_env(lyrics_config_for(&server));
    let result = env
        .manager
        .search_lyrics("Test Song", "Test Artist", "lrclib")
        .await
        .unwrap();
    assert_eq!(result["source"], "lrclib");
    let results = result["results"].as_array().unwrap();
    assert_eq!(results.len(), 1);
    assert_eq!(results[0]["source"], "LRCLib");
    assert_eq!(results[0]["title"], "Test Song");
    assert_eq!(results[0]["artist"], "Test Artist");
    assert_eq!(results[0]["duration"], 200);
    assert_eq!(results[0]["synced"], true);
    assert_eq!(results[0]["text"], "[00:01] Hello");

    let requests = server.received_requests().await.unwrap();
    assert_eq!(requests.len(), 1);
    assert_eq!(
        requests[0]
            .headers
            .get("lrclib-client")
            .unwrap()
            .to_str()
            .unwrap(),
        "OpenWave/1.0"
    );
}

#[tokio::test]
async fn lrclib_search_vacia_http_error_y_json_invalido_devuelven_vacio() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/search"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
        .mount(&server)
        .await;
    let env = build_env(lyrics_config_for(&server));
    let result = env
        .manager
        .search_lyrics("Unknown", "", "lrclib")
        .await
        .unwrap();
    assert_eq!(result["results"].as_array().unwrap().len(), 0);

    let server_error = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/search"))
        .respond_with(ResponseTemplate::new(500).set_body_string("error"))
        .mount(&server_error)
        .await;
    let env = build_env(lyrics_config_for(&server_error));
    let result = env
        .manager
        .search_lyrics("Test", "", "lrclib")
        .await
        .unwrap();
    assert_eq!(result["results"].as_array().unwrap().len(), 0);

    let invalid_json = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/search"))
        .respond_with(ResponseTemplate::new(200).set_body_string("no-json"))
        .mount(&invalid_json)
        .await;
    let env = build_env(lyrics_config_for(&invalid_json));
    let result = env
        .manager
        .search_lyrics("Test", "", "lrclib")
        .await
        .unwrap();
    assert_eq!(result["results"].as_array().unwrap().len(), 0);
}

#[tokio::test]
async fn ytmusic_search_devuelve_primer_resultado_con_texto() {
    let env = build_env(LyricsConfig::default());
    env.ytmusic.set_search_hits(vec![
        json!({"title": "Sin id"}),
        json!({
            "videoId": "vid1",
            "title": "Found Song",
            "artists": [{"name": "Artist"}]
        }),
    ]);
    env.ytmusic
        .set_watch("vid1", json!({"lyrics": "lyrics_id"}));
    env.ytmusic
        .set_lyrics("lyrics_id", json!({"lyrics": "Line 1\nLine 2\n"}));

    let result = env
        .manager
        .search_lyrics("Test Song", "Test Artist", "ytmusic")
        .await
        .unwrap();
    assert_eq!(result["source"], "ytmusic");
    let results = result["results"].as_array().unwrap();
    assert_eq!(results.len(), 1);
    assert_eq!(results[0]["source"], "YTMusic");
    assert_eq!(results[0]["title"], "Found Song");
    assert_eq!(results[0]["artist"], "Artist");
    assert_eq!(results[0]["synced"], false);
    assert_eq!(results[0]["text"], "Line 1\nLine 2");

    let search_calls = env.ytmusic.search_calls();
    assert_eq!(
        search_calls,
        vec![("Test Artist Test Song".to_string(), "songs".to_string(), 5)]
    );
}

#[tokio::test]
async fn ytmusic_search_sin_lyrics_id_o_con_error_devuelve_vacio() {
    let env = build_env(LyricsConfig::default());
    env.ytmusic
        .set_search_hits(vec![json!({"videoId": "vid1", "title": "X"})]);
    let result = env.manager.search_lyrics("", "", "ytmusic").await.unwrap();
    assert_eq!(result["results"].as_array().unwrap().len(), 0);

    env.ytmusic.fail_search();
    let result = env
        .manager
        .search_lyrics("Test", "", "ytmusic")
        .await
        .unwrap();
    assert_eq!(result["results"].as_array().unwrap().len(), 0);
}

#[tokio::test]
async fn genius_sin_token_devuelve_vacio_sin_red() {
    let server = MockServer::start().await;
    let config = LyricsConfig {
        genius_token: None,
        ..lyrics_config_for(&server)
    };
    let env = build_env(config);
    let result = env
        .manager
        .search_lyrics("Test", "Artist", "genius")
        .await
        .unwrap();
    assert_eq!(result["source"], "genius");
    assert_eq!(result["results"].as_array().unwrap().len(), 0);
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn genius_busca_filtra_hits_y_extrae_letra_de_la_pagina() {
    let server = MockServer::start().await;
    let song_url = format!("{}/song/test-lyrics", server.uri());
    Mock::given(method("GET"))
        .and(path("/search"))
        .and(query_param("q", "Test Artist Test Song"))
        .and(query_param("per_page", "10"))
        .and(header("Authorization", "Bearer token-de-prueba"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "response": {
                "hits": [
                    {
                        "type": "song",
                        "result": {
                            "url": format!("{}/lists/no-valido", server.uri()),
                            "title": "Lista",
                            "primary_artist": {"name": "Nadie"}
                        }
                    },
                    {
                        "type": "song",
                        "result": {
                            "url": song_url,
                            "title": "Test Song",
                            "primary_artist": {"name": "Test Artist"}
                        }
                    }
                ]
            }
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/song/test-lyrics"))
        .and(header(
            "user-agent",
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_string(GENIUS_PAGE_FIXTURE))
        .mount(&server)
        .await;

    let env = build_env(lyrics_config_for(&server));
    let result = env
        .manager
        .search_lyrics("Test Song", "Test Artist", "genius")
        .await
        .unwrap();
    assert_eq!(result["source"], "genius");
    let results = result["results"].as_array().unwrap();
    assert_eq!(results.len(), 1);
    assert_eq!(results[0]["source"], "Genius");
    assert_eq!(results[0]["title"], "Test Song");
    assert_eq!(results[0]["artist"], "Test Artist");
    assert_eq!(results[0]["synced"], false);
    assert_eq!(results[0]["url"], song_url);
    let text = results[0]["text"].as_str().unwrap();
    assert!(text.contains("Primera línea con & y 'comillas'"));
    assert!(text.contains("Segunda línea \"citada\""));
    assert!(text.contains("Tercera línea <ok>"));
    assert!(text.chars().count() > 80);

    // La primera pista de la lista (URL /lists/) no se pide.
    let requests = server.received_requests().await.unwrap();
    assert!(requests
        .iter()
        .all(|req| req.url.path() != "/lists/no-valido"));
}

#[tokio::test]
async fn genius_http_error_y_json_invalido_devuelven_vacio() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/search"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&server)
        .await;
    let env = build_env(lyrics_config_for(&server));
    let result = env
        .manager
        .search_lyrics("Test", "", "genius")
        .await
        .unwrap();
    assert_eq!(result["results"].as_array().unwrap().len(), 0);

    let server_invalid = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/search"))
        .respond_with(ResponseTemplate::new(200).set_body_string("{roto"))
        .mount(&server_invalid)
        .await;
    let env = build_env(lyrics_config_for(&server_invalid));
    let result = env
        .manager
        .search_lyrics("Test", "", "genius")
        .await
        .unwrap();
    assert_eq!(result["results"].as_array().unwrap().len(), 0);
}

#[tokio::test]
async fn musixmatch_devuelve_no_key() {
    let env = build_env(LyricsConfig::default());
    let result = env
        .manager
        .search_lyrics("", "", "musixmatch")
        .await
        .unwrap();
    assert_eq!(result["source"], "musixmatch");
    let results = result["results"].as_array().unwrap();
    assert_eq!(results.len(), 1);
    assert_eq!(results[0]["source"], "Musixmatch");
    assert_eq!(results[0]["text"], "__NO_KEY__");
    assert_eq!(results[0]["message"], "Musixmatch requiere API key");
    assert_eq!(results[0]["synced"], false);
}

#[tokio::test]
async fn cache_hit_devuelve_lineas_sin_red() {
    let server = MockServer::start().await;
    let env = build_env(lyrics_config_for(&server));
    env.cache
        .preload("lyrics:cached_vid", json!(["line1", "line2"]));

    let result = env
        .manager
        .get_lyrics("cached_vid", "T", "A")
        .await
        .unwrap();
    assert_eq!(result, json!({"lyrics": ["line1", "line2"]}));
    assert!(server.received_requests().await.unwrap().is_empty());
    assert!(env.ytmusic.watch_calls().is_empty());
}

#[tokio::test]
async fn local_lrc_manda_sobre_la_red_y_se_cachea() {
    let server = MockServer::start().await;
    let env = build_env(lyrics_config_for(&server));
    std::fs::write(
        env.config.lyrics_dir.join("local_first_vid.lrc"),
        "[00:01] línea uno\n[00:05] línea dos\n",
    )
    .unwrap();

    let result = env
        .manager
        .get_lyrics("local_first_vid", "X", "Y")
        .await
        .unwrap();
    assert_eq!(result["source"], "local");
    assert_eq!(
        result["lyrics"],
        json!(["[00:01] línea uno", "[00:05] línea dos"])
    );
    assert!(server.received_requests().await.unwrap().is_empty());
    assert!(env.ytmusic.watch_calls().is_empty());
    assert_eq!(
        env.cache.stored("lyrics:local_first_vid"),
        Some(json!(["[00:01] línea uno", "[00:05] línea dos"]))
    );

    let cached = env
        .manager
        .get_lyrics("local_first_vid", "X", "Y")
        .await
        .unwrap();
    assert_eq!(
        cached,
        json!({"lyrics": ["[00:01] línea uno", "[00:05] línea dos"]})
    );
}

#[tokio::test]
async fn lrclib_exact_match_devuelve_letras_y_cachea() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/get"))
        .and(query_param("artist_name", "World"))
        .and(query_param("track_name", "Hello"))
        .and(query_param("album_name", ""))
        .and(query_param("duration", "0"))
        .and(header("Lrclib-Client", "OpenWave/1.0"))
        .and(header("User-Agent", "OpenWave/1.0"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "syncedLyrics": "[00:01] Hello world",
            "plainLyrics": ""
        })))
        .mount(&server)
        .await;

    let env = build_env(lyrics_config_for(&server));
    let result = env
        .manager
        .get_lyrics("exact_vid", "Hello", "World")
        .await
        .unwrap();
    assert_eq!(result["lyrics"], json!(["[00:01] Hello world"]));
    assert_eq!(result["source"], "lrclib");
    assert_eq!(
        env.cache.stored("lyrics:exact_vid"),
        Some(json!(["[00:01] Hello world"]))
    );
}

#[tokio::test]
async fn lrclib_exact_not_found_cae_a_busqueda() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/get"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/search"))
        .and(query_param("artist_name", "Unknown"))
        .and(query_param("track_name", "Unknown"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {"syncedLyrics": "[00:01] Found via search", "plainLyrics": ""}
        ])))
        .mount(&server)
        .await;

    let env = build_env(lyrics_config_for(&server));
    let result = env
        .manager
        .get_lyrics("search_vid", "Unknown", "Unknown")
        .await
        .unwrap();
    assert_eq!(result["lyrics"], json!(["[00:01] Found via search"]));
    assert_eq!(result["source"], "lrclib");
    let requests = server.received_requests().await.unwrap();
    assert!(requests.len() >= 2);
}

#[tokio::test]
async fn lrclib_busqueda_cae_a_solo_titulo_si_artista_no_da_resultados() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/get"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/search"))
        .and(query_param_is_missing("artist_name"))
        .and(query_param("track_name", "Solo Titulo"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {"plainLyrics": "Linea solo titulo"}
        ])))
        .mount(&server)
        .await;

    let env = build_env(lyrics_config_for(&server));
    let result = env
        .manager
        .get_lyrics("solo_titulo_vid", "Solo Titulo", "Artista")
        .await
        .unwrap();
    assert_eq!(result["lyrics"], json!(["Linea solo titulo"]));
    assert_eq!(result["source"], "lrclib");
}

#[tokio::test]
async fn todas_las_fuentes_fallan_devuelve_lyrics_null() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/get"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/search"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&server)
        .await;

    let env = build_env(lyrics_config_for(&server));
    let result = env
        .manager
        .get_lyrics("no_result_vid", "Nope", "")
        .await
        .unwrap();
    assert_eq!(result, json!({"lyrics": null}));
}

#[tokio::test]
async fn ytmusic_fallback_cuando_lrclib_falla() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/get"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/search"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&server)
        .await;

    let env = build_env(lyrics_config_for(&server));
    env.ytmusic.set_watch(
        "yt_fallback_vid",
        json!({"lyrics": "yt_lyrics_id", "tracks": []}),
    );
    env.ytmusic
        .set_lyrics("yt_lyrics_id", json!({"lyrics": "YT Line 1\nYT Line 2\n"}));

    let result = env
        .manager
        .get_lyrics("yt_fallback_vid", "Test", "")
        .await
        .unwrap();
    assert_eq!(result["lyrics"], json!(["YT Line 1", "YT Line 2"]));
    assert_eq!(result["source"], "ytmusic");
    assert_eq!(
        env.cache.stored("lyrics:yt_fallback_vid"),
        Some(json!(["YT Line 1", "YT Line 2"]))
    );
}

#[tokio::test]
async fn get_lyrics_con_watch_caido_y_sin_titulo_devuelve_null() {
    let env = build_env(LyricsConfig::default());
    env.ytmusic.fail_watch();

    let result = env
        .manager
        .get_lyrics("watch_caido_vid", "", "")
        .await
        .unwrap();
    assert_eq!(result, json!({"lyrics": null}));
    assert_eq!(env.ytmusic.watch_calls().len(), 1);
}

#[tokio::test]
async fn get_lyrics_obtiene_metadata_de_ytmusic_si_falta_titulo() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/get"))
        .and(query_param("artist_name", "Meta Artist"))
        .and(query_param("track_name", "Meta Song"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "syncedLyrics": "Meta LRCLib",
            "plainLyrics": ""
        })))
        .mount(&server)
        .await;

    let env = build_env(lyrics_config_for(&server));
    env.ytmusic.set_watch(
        "meta_vid",
        json!({
            "tracks": [{
                "title": "Meta Song",
                "artists": [{"name": "Meta Artist"}]
            }],
            "lyrics": "yt_meta_id"
        }),
    );

    let result = env.manager.get_lyrics("meta_vid", "", "").await.unwrap();
    assert_eq!(result["lyrics"], json!(["Meta LRCLib"]));
    assert_eq!(result["source"], "lrclib");
    assert_eq!(env.ytmusic.watch_calls().len(), 1);
    assert!(env.ytmusic.lyrics_calls().is_empty());
}

#[tokio::test]
async fn get_lyrics_reutiliza_lyrics_id_de_la_metadata_sin_repetir_watch() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/get"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/search"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&server)
        .await;

    let env = build_env(lyrics_config_for(&server));
    env.ytmusic.set_watch(
        "meta_yt_vid",
        json!({
            "tracks": [{
                "title": "Tema",
                "artists": [{"name": "Artista"}]
            }],
            "lyrics": "MPLYt_meta"
        }),
    );
    env.ytmusic
        .set_lyrics("MPLYt_meta", json!({"lyrics": "Linea YT"}));

    let result = env.manager.get_lyrics("meta_yt_vid", "", "").await.unwrap();
    assert_eq!(result["lyrics"], json!(["Linea YT"]));
    assert_eq!(result["source"], "ytmusic");
    assert_eq!(env.ytmusic.watch_calls().len(), 1);
    assert_eq!(env.ytmusic.lyrics_calls(), vec!["MPLYt_meta"]);
}

#[tokio::test]
async fn get_lyrics_json_invalido_en_exacta_cae_a_busqueda_y_a_ytmusic() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/get"))
        .respond_with(ResponseTemplate::new(200).set_body_string("json roto"))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/search"))
        .respond_with(ResponseTemplate::new(200).set_body_string("[roto"))
        .mount(&server)
        .await;

    let env = build_env(lyrics_config_for(&server));
    env.ytmusic
        .set_watch("json_vid", json!({"lyrics": "yt_id"}));
    env.ytmusic
        .set_lyrics("yt_id", json!({"lyrics": "Desde YT"}));

    let result = env
        .manager
        .get_lyrics("json_vid", "Titulo", "Artista")
        .await
        .unwrap();
    assert_eq!(result["lyrics"], json!(["Desde YT"]));
    assert_eq!(result["source"], "ytmusic");
}

#[tokio::test]
async fn timeouts_se_degradan_sin_error() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/get"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_delay(Duration::from_millis(300))
                .set_body_json(json!({"plainLyrics": "tarde"})),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/search"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_delay(Duration::from_millis(300))
                .set_body_json(json!([])),
        )
        .mount(&server)
        .await;

    let config = LyricsConfig {
        search_timeout: Duration::from_millis(40),
        fetch_timeout: Duration::from_millis(40),
        ..lyrics_config_for(&server)
    };
    let env = build_env(config);
    let result = env
        .manager
        .get_lyrics("timeout_vid", "Titulo", "Artista")
        .await
        .unwrap();
    assert_eq!(result, json!({"lyrics": null}));

    let search = env
        .manager
        .search_lyrics("Titulo", "Artista", "lrclib")
        .await
        .unwrap();
    assert_eq!(search["results"].as_array().unwrap().len(), 0);
}

#[tokio::test]
async fn cache_caida_no_impide_servir_letras_locales_ni_remotas() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/get"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "plainLyrics": "Remota"
        })))
        .mount(&server)
        .await;
    let env = build_env(lyrics_config_for(&server));
    env.cache.fallar();

    let remota = env
        .manager
        .get_lyrics("remota_vid", "Titulo", "Artista")
        .await
        .unwrap();
    assert_eq!(remota["lyrics"], json!(["Remota"]));
    assert_eq!(remota["source"], "lrclib");

    std::fs::write(
        env.config.lyrics_dir.join("local_con_cache_caida.lrc"),
        "Local\n",
    )
    .unwrap();
    let local = env
        .manager
        .get_lyrics("local_con_cache_caida", "", "")
        .await
        .unwrap();
    assert_eq!(local["lyrics"], json!(["Local"]));
    assert_eq!(local["source"], "local");
}

#[tokio::test]
async fn search_multi_cae_a_la_siguiente_fuente_y_conserva_source_inicial() {
    let server = MockServer::start().await;
    let song_url = format!("{}/song/multilyrics", server.uri());
    Mock::given(method("GET"))
        .and(path("/api/search"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/search"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "response": {
                "hits": [{
                    "type": "song",
                    "result": {
                        "url": song_url,
                        "title": "Multi Song",
                        "primary_artist": {"name": "Multi Artist"}
                    }
                }]
            }
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/song/multilyrics"))
        .respond_with(ResponseTemplate::new(200).set_body_string(GENIUS_PAGE_FIXTURE))
        .mount(&server)
        .await;

    let env = build_env(lyrics_config_for(&server));
    let result = env
        .manager
        .search_lyrics_multi("Multi Song", "Multi Artist", "lrclib,genius")
        .await
        .unwrap();
    assert_eq!(result["source"], "lrclib");
    let results = result["results"].as_array().unwrap();
    assert_eq!(results.len(), 1);
    assert_eq!(results[0]["source"], "Genius");
    assert_eq!(results[0]["title"], "Multi Song");
}

#[tokio::test]
async fn search_multi_se_detiene_en_la_primera_fuente_con_resultados() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/search"))
        .respond_with(ResponseTemplate::new(200).set_body_string(LRCLIB_SEARCH_FIXTURE))
        .mount(&server)
        .await;

    let env = build_env(lyrics_config_for(&server));
    let result = env
        .manager
        .search_lyrics_multi("Test Song", "Test Artist", " lrclib , genius ")
        .await
        .unwrap();
    assert_eq!(result["source"], "lrclib");
    let results = result["results"].as_array().unwrap();
    assert_eq!(results.len(), 1);
    assert_eq!(results[0]["source"], "LRCLib");

    let requests = server.received_requests().await.unwrap();
    assert!(!requests.is_empty());
    assert!(requests.iter().all(|req| req.url.path() == "/api/search"));
}

#[tokio::test]
async fn ruta_get_lyrics_usa_fallback_completo_y_parametros() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/get"))
        .and(query_param("track_name", "Hello"))
        .and(query_param("artist_name", "World"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "syncedLyrics": "[00:01] Hello world",
            "plainLyrics": ""
        })))
        .mount(&server)
        .await;

    let env = build_env(lyrics_config_for(&server));
    let (status, body) = get_json(&env.router, "/lyrics/exact_vid?title=Hello&artist=World").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["lyrics"], json!(["[00:01] Hello world"]));
    assert_eq!(body["source"], "lrclib");
}

#[tokio::test]
async fn ruta_search_devuelve_formato_de_fuente() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/search"))
        .respond_with(ResponseTemplate::new(200).set_body_string(LRCLIB_SEARCH_FIXTURE))
        .mount(&server)
        .await;

    let env = build_env(lyrics_config_for(&server));
    let (status, body) = get_json(
        &env.router,
        "/lyrics/search?title=Test+Song&artist=Test+Artist&source=lrclib",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["source"], "lrclib");
    assert_eq!(body["results"].as_array().unwrap().len(), 1);
}
