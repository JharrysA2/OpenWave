mod media_support;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use axum::http::{header, Method, StatusCode};
use bytes::Bytes;
use media_support::*;
use openwave_backend::build_router;
use openwave_backend::config::AppConfig;
use openwave_backend::contracts::{ResolvedStream, StreamingService};
use openwave_backend::security::AppError;
use openwave_backend::state::AppState;
use openwave_backend::streaming::{prune_low_quality_cache, StreamingManager, LOWQ_EXT};
use wiremock::matchers::{header as header_match, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn test_config() -> (tempfile::TempDir, AppConfig) {
    let dir = tempfile::tempdir().unwrap();
    let config = AppConfig::for_test_dir(dir.path().to_path_buf(), 8765);
    (dir, config)
}

fn resolved(url: &str, headers: &[(&str, &str)]) -> ResolvedStream {
    let mut map = BTreeMap::new();
    for (k, v) in headers {
        map.insert(k.to_string(), v.to_string());
    }
    ResolvedStream {
        url: url.to_string(),
        headers: map,
        duration: 0,
    }
}

async fn route_state(
    config: AppConfig,
    streaming: Option<Arc<MockStreaming>>,
    downloads: Option<Arc<MockDownloads>>,
) -> (AppState, axum::Router) {
    let cache = Arc::new(MockCache::new());
    let mut builder = AppState::builder(config)
        .with_cache(cache)
        .with_cookies(Arc::new(MockCookies::none()))
        .with_database(Arc::new(MockDatabase::new()))
        .with_lyrics(Arc::new(MockLyrics::failing()));
    if let Some(streaming) = streaming {
        builder = builder.with_streaming(streaming);
    }
    if let Some(downloads) = downloads {
        builder = builder.with_downloads(downloads);
    }
    let state = builder.build().unwrap();
    let router = build_router(state.clone());
    (state, router)
}

fn concrete_state(config: AppConfig, ytdlp: Arc<MockYtdlp>, cache: Arc<MockCache>) -> AppState {
    AppState::builder(config)
        .with_cache(cache)
        .with_cookies(Arc::new(MockCookies::none()))
        .with_database(Arc::new(MockDatabase::new()))
        .with_lyrics(Arc::new(MockLyrics::failing()))
        .with_ytdlp(ytdlp)
        .build()
        .unwrap()
}

// ---------------------------------------------------------------------------
// Contrato de rutas con servicios mock
// ---------------------------------------------------------------------------

#[tokio::test]
async fn stream_url_pasa_calidad_y_normaliza_desconocida() {
    let (_dir, config) = test_config();
    let streaming = Arc::new(MockStreaming::new());
    *streaming.resolved.lock().unwrap() = Some(Ok(resolved(
        "https://stream.example.com/audio",
        &[("User-Agent", "test")],
    )));
    let (_state, router) = route_state(config, Some(streaming.clone()), None).await;

    let (status, _, body) = send_request(
        &router,
        Method::GET,
        "/stream-url/test_video?quality=high",
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let data: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(data["url"], "https://stream.example.com/audio");
    assert_eq!(data["headers"]["User-Agent"], "test");
    assert_eq!(data["duration"], 0);
    assert!(streaming
        .calls()
        .contains(&"get_audio_url:test_video:high".to_string()));

    let (_status, _, _) = send_request(
        &router,
        Method::GET,
        "/stream-url/test_video?quality=ultra",
        &[],
        None,
    )
    .await;
    assert!(streaming
        .calls()
        .contains(&"get_audio_url:test_video:standard".to_string()));
}

#[tokio::test]
async fn stream_url_low_devuelve_url_local_y_calienta() {
    let (_dir, config) = test_config();
    let streaming = Arc::new(MockStreaming::new());
    let (_state, router) = route_state(config, Some(streaming.clone()), None).await;
    let (status, _, body) = send_request(
        &router,
        Method::GET,
        "/stream-url/test_video?quality=low",
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let data: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert!(data["url"]
        .as_str()
        .unwrap()
        .ends_with("/stream/quality/test_video"));
    assert_eq!(data["duration"], 0);
    assert!(streaming
        .calls()
        .contains(&"warm_low:test_video".to_string()));
    assert!(!streaming
        .calls()
        .iter()
        .any(|c| c.starts_with("get_audio_url:")));
}

#[tokio::test]
async fn stream_url_error_propaga_500_con_code() {
    let (_dir, config) = test_config();
    let streaming = Arc::new(MockStreaming::new());
    *streaming.resolved.lock().unwrap() = Some(Err(AppError::internal("stream falló")));
    let (_state, router) = route_state(config, Some(streaming), None).await;
    let (status, _, body) =
        send_request(&router, Method::GET, "/stream-url/bad_video", &[], None).await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    let data: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert!(data["detail"].as_str().unwrap().contains("stream falló"));
    assert_eq!(data["code"], "E-INT-00");
}

#[tokio::test]
async fn prefetch_standard_y_low() {
    let (_dir, config) = test_config();
    let streaming = Arc::new(MockStreaming::new());
    let (_state, router) = route_state(config, Some(streaming.clone()), None).await;
    let (status, _, body) = send_request(
        &router,
        Method::GET,
        "/stream/prefetch/test123?quality=high",
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&body).unwrap()["ok"],
        true
    );
    assert!(streaming
        .calls()
        .contains(&"prefetch:test123:high".to_string()));

    let (status, _, _) = send_request(
        &router,
        Method::GET,
        "/stream/prefetch/test123?quality=low",
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(streaming.calls().contains(&"warm_low:test123".to_string()));
}

#[tokio::test]
async fn stream_exists_y_cover_local() {
    let (_dir, config) = test_config();
    let downloads = Arc::new(MockDownloads::new());
    *downloads.downloaded.lock().unwrap() = true;
    let cover = config.covers_dir.join("abc123.jpg");
    std::fs::write(&cover, b"img").unwrap();
    let (_state, router) = route_state(config, None, Some(downloads.clone())).await;
    let (status, _, body) =
        send_request(&router, Method::GET, "/stream/exists/abc123", &[], None).await;
    assert_eq!(status, StatusCode::OK);
    let data: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(data["exists"], true);
    assert_eq!(data["coverLocal"], "/music/covers/abc123.jpg");

    *downloads.downloaded.lock().unwrap() = false;
    let (_, _, body) = send_request(&router, Method::GET, "/stream/exists/abc123", &[], None).await;
    let data: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(data["exists"], false);
    assert_eq!(data["coverLocal"], "");
}

#[tokio::test]
async fn stream_file_local_con_range_y_404() {
    let (_dir, config) = test_config();
    let mp3 = config.music_dir.join("rangevid.mp3");
    std::fs::write(&mp3, b"0123456789").unwrap();
    let downloads = Arc::new(MockDownloads::new());
    *downloads.mp3.lock().unwrap() = Some(mp3.clone());
    let (_state, router) = route_state(config, None, Some(downloads)).await;

    let (status, headers, body) = send_request(
        &router,
        Method::GET,
        "/stream/rangevid",
        &[("Range", "bytes=2-5")],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(headers[header::CONTENT_TYPE], "audio/mpeg");
    assert_eq!(headers[header::ACCEPT_RANGES], "bytes");
    assert_eq!(headers[header::CONTENT_LENGTH], "4");
    assert_eq!(headers[header::CONTENT_RANGE], "bytes 2-5/10");
    assert_eq!(body, Bytes::from_static(b"2345"));
    assert!(headers.get(header::CONTENT_ENCODING).is_none());

    let (status, headers, _) = send_request(
        &router,
        Method::GET,
        "/stream/rangevid",
        &[("Range", "bytes=999-")],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::RANGE_NOT_SATISFIABLE);
    assert_eq!(headers[header::CONTENT_RANGE], "bytes */10");

    std::fs::remove_file(&mp3).unwrap();
    let (status, _, body) = send_request(&router, Method::GET, "/stream/rangevid", &[], None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(String::from_utf8_lossy(&body).contains("Archivo no encontrado"));
}

#[tokio::test]
async fn stream_quality_low_sirve_range_y_error_502() {
    let (dir, config) = test_config();
    let low = dir.path().join("low.64k.m4a");
    std::fs::write(&low, b"m4a-bytes-here").unwrap();
    let streaming = Arc::new(MockStreaming::new());
    *streaming.low_path.lock().unwrap() = Some(Ok(low));
    let (_state, router) = route_state(config.clone(), Some(streaming.clone()), None).await;
    let (status, headers, body) = send_request(
        &router,
        Method::GET,
        "/stream/quality/lowvid",
        &[("Range", "bytes=4-7")],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(headers[header::CONTENT_TYPE], "audio/mp4");
    assert_eq!(headers[header::ACCEPT_RANGES], "bytes");
    assert_eq!(headers[header::CONTENT_RANGE], "bytes 4-7/14");
    assert_eq!(body, &b"byte"[..]);

    *streaming.low_path.lock().unwrap() = Some(Err(AppError::internal("yt-dlp falló")));
    let (status, _, body) =
        send_request(&router, Method::GET, "/stream/quality/otro", &[], None).await;
    assert_eq!(status, StatusCode::BAD_GATEWAY);
    let data: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert!(data["detail"].as_str().unwrap().contains("baja calidad"));
}

#[tokio::test]
async fn stream_play_relaya_206_y_cabeceras_exactas() {
    let (_dir, config) = test_config();
    let streaming = Arc::new(MockStreaming::new());
    let mut h = BTreeMap::new();
    h.insert("content-type".to_string(), "audio/webm".to_string());
    h.insert("content-range".to_string(), "bytes 0-99/1000".to_string());
    h.insert("content-length".to_string(), "100".to_string());
    h.insert("accept-ranges".to_string(), "bytes".to_string());
    *streaming.upstream.lock().unwrap() = Some(Ok((206, h, vec![b'x'; 100])));
    let (_state, router) = route_state(config, Some(streaming.clone()), None).await;
    let (status, headers, body) = send_request(
        &router,
        Method::GET,
        "/stream/play/test_video",
        &[("Range", "bytes=0-99"), ("Accept-Encoding", "gzip")],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(headers[header::CONTENT_TYPE], "audio/webm");
    assert_eq!(headers[header::CONTENT_RANGE], "bytes 0-99/1000");
    assert_eq!(headers[header::ACCEPT_RANGES], "bytes");
    assert_eq!(headers[header::CONTENT_LENGTH], "100");
    assert_eq!(headers[header::CACHE_CONTROL], "no-cache");
    assert_eq!(headers["x-content-type-options"], "nosniff");
    assert!(headers.get(header::CONTENT_ENCODING).is_none());
    assert_eq!(body, Bytes::from(vec![b'x'; 100]));
    assert!(streaming
        .calls()
        .contains(&"upstream:test_video:standard:bytes=0-99".to_string()));
}

#[tokio::test]
async fn stream_play_fallback_ytdlp_marca_accept_ranges_none() {
    let (_dir, config) = test_config();
    let streaming = Arc::new(MockStreaming::new());
    *streaming.upstream.lock().unwrap() = Some(Err(AppError::bad_gateway("upstream HTTP 403")));
    *streaming.generator.lock().unwrap() = Some(Ok(b"fallback-body".to_vec()));
    let (_state, router) = route_state(config, Some(streaming.clone()), None).await;
    let (status, headers, body) = send_request(
        &router,
        Method::GET,
        "/stream/play/test_video",
        &[("Range", "bytes=0-9")],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers[header::ACCEPT_RANGES], "none");
    assert_eq!(headers[header::CONTENT_TYPE], "audio/mp4");
    assert_eq!(body, &b"fallback-body"[..]);
    assert!(streaming
        .calls()
        .contains(&"generator:test_video:standard".to_string()));
}

#[tokio::test]
async fn stream_play_low_sirve_local_con_range() {
    let (dir, config) = test_config();
    let low = dir.path().join("low2.64k.m4a");
    std::fs::write(&low, b"0123456789abcdef").unwrap();
    let streaming = Arc::new(MockStreaming::new());
    *streaming.low_path.lock().unwrap() = Some(Ok(low));
    let (_state, router) = route_state(config, Some(streaming.clone()), None).await;
    let (status, headers, body) = send_request(
        &router,
        Method::GET,
        "/stream/play/test_video?quality=low",
        &[("Range", "bytes=8-11")],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(headers[header::CONTENT_RANGE], "bytes 8-11/16");
    assert_eq!(body, &b"89ab"[..]);
    assert!(!streaming.calls().iter().any(|c| c.starts_with("upstream:")));
}

// ---------------------------------------------------------------------------
// StreamingManager concreto: caché, dedupe, range, fallback, baja calidad
// ---------------------------------------------------------------------------

#[tokio::test]
async fn url_cache_y_dedupe_en_vuelo() {
    let (_dir, config) = test_config();
    let ytdlp = Arc::new(MockYtdlp::constant(
        "https://upstream.test/a",
        &[("User-Agent", "UA")],
    ));
    *ytdlp.delay.lock().unwrap() = Some(Duration::from_millis(120));
    let cache = Arc::new(MockCache::new());
    let state = concrete_state(config, Arc::clone(&ytdlp), Arc::clone(&cache));

    let streaming = state.streaming();
    let (r1, r2) = tokio::join!(
        streaming.get_audio_url("viddedupe", "standard"),
        streaming.get_audio_url("viddedupe", "standard"),
    );
    assert_eq!(r1.unwrap().url, "https://upstream.test/a");
    assert_eq!(r2.unwrap().url, "https://upstream.test/a");
    assert_eq!(ytdlp.call_count(), 1);
    assert_eq!(
        cache
            .url_cache_calls
            .load(std::sync::atomic::Ordering::SeqCst),
        1
    );

    // Segunda llamada ya desde caché, sin extraer.
    state
        .streaming()
        .get_audio_url("viddedupe", "standard")
        .await
        .unwrap();
    assert_eq!(ytdlp.call_count(), 1);

    // Calidades distintas usan claves distintas.
    state
        .streaming()
        .get_audio_url("viddedupe", "high")
        .await
        .unwrap();
    assert_eq!(ytdlp.call_count(), 2);
    assert_eq!(ytdlp.calls.lock().unwrap()[1].1.as_str(), "high");
}

#[tokio::test]
async fn prefetch_cachea_y_no_repite() {
    let (_dir, config) = test_config();
    let ytdlp = Arc::new(MockYtdlp::constant("https://upstream.test/p", &[]));
    let cache = Arc::new(MockCache::new());
    let state = concrete_state(config, Arc::clone(&ytdlp), cache);
    state
        .streaming()
        .prefetch("vidpref", "standard")
        .await
        .unwrap();
    assert_eq!(ytdlp.call_count(), 1);
    state
        .streaming()
        .prefetch("vidpref", "standard")
        .await
        .unwrap();
    assert_eq!(ytdlp.call_count(), 1);
}

#[tokio::test]
async fn url_cache_json_compatible_con_cache_roto() {
    let (_dir, config) = test_config();
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/audio"))
        .respond_with(ResponseTemplate::new(206).set_body_bytes(b"abc".to_vec()))
        .mount(&server)
        .await;
    let url = format!("{}/audio", server.uri());
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs_f64();
    let fixture = serde_json::json!({
        "vidlocal": [url, {"User-Agent": "UA"}, ts],
    });
    std::fs::write(&config.url_cache_file, fixture.to_string()).unwrap();

    let ytdlp = Arc::new(MockYtdlp::new());
    let cache = Arc::new(MockCache::broken_urls());
    let state = concrete_state(config.clone(), Arc::clone(&ytdlp), Arc::clone(&cache));
    let out = state
        .streaming()
        .get_audio_url("vidlocal", "standard")
        .await
        .unwrap();
    assert_eq!(out.url, url);
    assert_eq!(
        out.headers.get("User-Agent").map(String::as_str),
        Some("UA")
    );
    assert_eq!(ytdlp.call_count(), 0);

    // Escritura en formato Python para una clave nueva.
    let ytdlp2 = Arc::new(MockYtdlp::constant("https://upstream.test/nuevo", &[]));
    let cache2 = Arc::new(MockCache::broken_urls());
    let state2 = concrete_state(
        AppConfig::for_test_dir(config.data_dir.clone(), 8765),
        Arc::clone(&ytdlp2),
        Arc::clone(&cache2),
    );
    state2
        .streaming()
        .get_audio_url("vidwrite", "high")
        .await
        .unwrap();
    let guardado: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(&config.data_dir.join("url_cache.json")).unwrap(),
    )
    .unwrap();
    let entry = guardado["vidwrite@high"].as_array().unwrap();
    assert_eq!(entry[0], "https://upstream.test/nuevo");
    assert!(entry[1].is_object());
    assert!(entry[2].as_f64().unwrap() > 0.0);

    // Al invalidar (por error upstream) se elimina la entrada del fichero.
    let manager2 = StreamingManager::new(state2.registry.clone());
    manager2.invalidate_url("vidwrite", "high").await.unwrap();
    let guardado: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(&config.data_dir.join("url_cache.json")).unwrap(),
    )
    .unwrap();
    assert!(guardado.get("vidwrite@high").is_none());
}

#[tokio::test]
async fn upstream_range_reenvia_range_y_cabeceras() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/audio"))
        .and(header_match("range", "bytes=0-"))
        .and(header_match("user-agent", "UA"))
        .respond_with(
            ResponseTemplate::new(206)
                .insert_header("content-type", "audio/mp4")
                .insert_header("content-range", "bytes 0-3/10")
                .insert_header("content-length", "4")
                .insert_header("accept-ranges", "bytes")
                .set_body_bytes(b"0123".to_vec()),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/audio"))
        .and(header_match("range", "bytes=4-7"))
        .respond_with(
            ResponseTemplate::new(206)
                .insert_header("content-range", "bytes 4-7/10")
                .insert_header("content-length", "4")
                .insert_header("accept-ranges", "bytes")
                .set_body_bytes(b"4567".to_vec()),
        )
        .mount(&server)
        .await;

    let (_dir, config) = test_config();
    let url = format!("{}/audio", server.uri());
    let ytdlp = Arc::new(MockYtdlp::constant(&url, &[("User-Agent", "UA")]));
    let state = concrete_state(config, ytdlp, Arc::new(MockCache::new()));

    let sin_range = state
        .streaming()
        .upstream_range_stream("vidrange", "standard", None)
        .await
        .unwrap();
    assert_eq!(sin_range.status, 206);
    assert_eq!(
        sin_range.headers.get("content-range").map(String::as_str),
        Some("bytes 0-3/10")
    );
    assert_eq!(
        sin_range.headers.get("content-length").map(String::as_str),
        Some("4")
    );
    assert_eq!(
        sin_range.headers.get("accept-ranges").map(String::as_str),
        Some("bytes")
    );
    assert_eq!(
        sin_range.headers.get("content-type").map(String::as_str),
        Some("audio/mp4")
    );
    let body = collect_byte_stream(sin_range.body).await;
    assert_eq!(body, b"0123");

    let con_range = state
        .streaming()
        .upstream_range_stream("vidrange", "standard", Some("bytes=4-7"))
        .await
        .unwrap();
    assert_eq!(con_range.status, 206);
    assert_eq!(
        con_range.headers.get("content-range").map(String::as_str),
        Some("bytes 4-7/10")
    );
    let body = collect_byte_stream(con_range.body).await;
    assert_eq!(body, b"4567");
}

#[tokio::test]
async fn upstream_200_con_range_pierde_accept_ranges() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/full"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(b"completo".to_vec()))
        .mount(&server)
        .await;

    let (_dir, config) = test_config();
    let url = format!("{}/full", server.uri());
    let ytdlp = Arc::new(MockYtdlp::constant(&url, &[]));
    let state = concrete_state(config, ytdlp, Arc::new(MockCache::new()));

    let r = state
        .streaming()
        .upstream_range_stream("vidfull", "standard", Some("bytes=0-3"))
        .await
        .unwrap();
    assert_eq!(r.status, 200);
    assert!(!r.headers.contains_key("accept-ranges"));

    // Sin Range, el upstream 200 conserva/sintetiza Accept-Ranges: bytes.
    let r2 = state
        .streaming()
        .upstream_range_stream("vidfull2", "standard", None)
        .await
        .unwrap();
    assert_eq!(r2.status, 200);
    assert_eq!(
        r2.headers.get("accept-ranges").map(String::as_str),
        Some("bytes")
    );
}

#[tokio::test]
async fn upstream_403_invalida_reextrae_y_reintenta_una_vez() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/old"))
        .respond_with(ResponseTemplate::new(403))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/new"))
        .respond_with(
            ResponseTemplate::new(206)
                .insert_header("content-range", "bytes 0-9/10")
                .insert_header("content-length", "10")
                .insert_header("accept-ranges", "bytes")
                .set_body_bytes(b"0123456789".to_vec()),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/forbidden"))
        .respond_with(ResponseTemplate::new(403))
        .mount(&server)
        .await;

    let (_dir, config) = test_config();
    let ytdlp = Arc::new(MockYtdlp::new());
    ytdlp.push_response(Ok(resolved(&format!("{}/old", server.uri()), &[])));
    ytdlp.push_response(Ok(resolved(&format!("{}/new", server.uri()), &[])));
    let cache = Arc::new(MockCache::new());
    let state = concrete_state(config, Arc::clone(&ytdlp), Arc::clone(&cache));

    // Calienta la URL vieja en caché.
    let cached = state
        .streaming()
        .get_audio_url("vid403", "standard")
        .await
        .unwrap();
    assert!(cached.url.ends_with("/old"));

    let upstream = state
        .streaming()
        .upstream_range_stream("vid403", "standard", Some("bytes=0-9"))
        .await
        .unwrap();
    assert_eq!(upstream.status, 206);
    assert_eq!(
        upstream.headers.get("content-range").map(String::as_str),
        Some("bytes 0-9/10")
    );
    assert_eq!(ytdlp.call_count(), 2);
    assert!(
        ytdlp.calls.lock().unwrap()[1].2,
        "debe reextraer con force_refresh"
    );
    assert!(
        cache
            .url_invalidate_calls
            .load(std::sync::atomic::Ordering::SeqCst)
            >= 1
    );
    let final_url = cache
        .urls
        .lock()
        .unwrap()
        .get("vid403")
        .unwrap()
        .url
        .clone();
    assert!(final_url.ends_with("/new"));

    // Si las URLs frescas también responden 403, se agotan los refrescos y
    // falla sin entrar en bucle.
    let ytdlp2 = Arc::new(MockYtdlp::new());
    for _ in 0..=openwave_backend::streaming::MAX_URL_REFRESHES {
        ytdlp2.push_response(Ok(resolved(&format!("{}/forbidden", server.uri()), &[])));
    }
    let state2 = concrete_state(
        AppConfig::for_test_dir(config_data_dir(&_dir), 8765),
        Arc::clone(&ytdlp2),
        Arc::new(MockCache::new()),
    );
    let err = match state2
        .streaming()
        .upstream_range_stream("vid403b", "standard", Some("bytes=0-9"))
        .await
    {
        Ok(_) => panic!("debía fallar con 403"),
        Err(err) => err,
    };
    assert_eq!(err.status, StatusCode::BAD_GATEWAY);
    assert_eq!(
        ytdlp2.call_count(),
        1 + openwave_backend::streaming::MAX_URL_REFRESHES
    );
}

fn config_data_dir(dir: &tempfile::TempDir) -> std::path::PathBuf {
    dir.path().to_path_buf()
}

#[cfg(unix)]
#[tokio::test]
async fn baja_calidad_transcodifica_atomico_y_deduplica() {
    let (_dir, config) = test_config();
    write_fake_qjs(&config);
    let yt_calls = config.data_dir.join("yt_calls.txt");
    let yt_args = config.data_dir.join("yt_args.txt");
    let yt_script = format!(
        r#"echo x >> {calls}
printf '%s\n' '===' "$@" >> {args}
sleep 0.1
out=""
prev=""
for a in "$@"; do
  if [ "$prev" = "-o" ]; then out="$a"; fi
  prev="$a"
done
outdir=$(dirname "$out")
mkdir -p "$outdir"
printf 'fuente-webm' > "$outdir/audio.webm"
exit 0
"#,
        calls = sh_quote(&yt_calls.to_string_lossy()),
        args = sh_quote(&yt_args.to_string_lossy())
    );
    write_fake_ytdlp(&config, &yt_script);

    let ff_calls = config.data_dir.join("ff_calls.txt");
    let ff_args = config.data_dir.join("ff_args.txt");
    let ff_script = format!(
        r#"echo x >> {calls}
printf '%s\n' '===' "$@" >> {args}
last=""
for a in "$@"; do last="$a"; done
mkdir -p "$(dirname "$last")"
printf 'transcoded-m4a' > "$last"
exit 0
"#,
        calls = sh_quote(&ff_calls.to_string_lossy()),
        args = sh_quote(&ff_args.to_string_lossy())
    );
    write_fake_ffmpeg(&config, &ff_script);

    let ytdlp = Arc::new(MockYtdlp::new());
    let state = concrete_state(config.clone(), ytdlp, Arc::new(MockCache::new()));
    let manager = StreamingManager::new(state.registry.clone());

    let (a, b) = tokio::join!(
        manager.ensure_low_quality("vidlow"),
        manager.ensure_low_quality("vidlow"),
    );
    let path = a.unwrap();
    assert_eq!(path, b.unwrap());
    assert_eq!(
        path,
        config.stream_cache_dir.join(format!("vidlow{LOWQ_EXT}"))
    );
    assert_eq!(std::fs::read(&path).unwrap(), b"transcoded-m4a");
    assert!(!config
        .stream_cache_dir
        .join(format!("vidlow{LOWQ_EXT}.part"))
        .exists());
    assert_eq!(
        std::fs::read_to_string(&yt_calls).unwrap().lines().count(),
        1
    );
    assert_eq!(
        std::fs::read_to_string(&ff_calls).unwrap().lines().count(),
        1
    );
    // No quedan directorios temporales .vidlow.src-*
    let restos: Vec<String> = std::fs::read_dir(&config.stream_cache_dir)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.contains(".src-"))
        .collect();
    assert!(restos.is_empty(), "temporales sin limpiar: {restos:?}");

    let yt_args_text = std::fs::read_to_string(&yt_args).unwrap();
    assert!(yt_args_text.contains("--ignore-config"));
    assert!(yt_args_text.contains("-f\n140/bestaudio"));
    assert!(!yt_args_text.contains("tv_embedded"));
    assert!(yt_args_text.contains("--js-runtimes"));
    let ff_args_text = std::fs::read_to_string(&ff_args).unwrap();
    let ff_lines: Vec<&str> = ff_args_text.lines().collect();
    for esperado in [
        "-vn",
        "-c:a",
        "aac",
        "-b:a",
        "64k",
        "-ac",
        "2",
        "-movflags",
        "+faststart",
        "-f",
        "mp4",
    ] {
        assert!(
            ff_lines.contains(&esperado),
            "falta {esperado} en ffmpeg: {ff_args_text}"
        );
    }
    assert!(ff_lines.last().unwrap().ends_with(".64k.m4a.part"));

    // Segunda llamada: no reconstruye.
    let path2 = manager.ensure_low_quality("vidlow").await.unwrap();
    assert_eq!(path2, path);
    assert_eq!(
        std::fs::read_to_string(&yt_calls).unwrap().lines().count(),
        1
    );
    assert_eq!(
        std::fs::read_to_string(&ff_calls).unwrap().lines().count(),
        1
    );
}

#[cfg(unix)]
#[tokio::test]
async fn baja_calidad_reintenta_bots_con_ipv4() {
    let (_dir, config) = test_config();
    let args = config.data_dir.join("lowq_bot_args.txt");
    let script = format!(
        r#"printf '%s\n' '===' "$@" >> {args}
has4=0
for a in "$@"; do
  if [ "$a" = "--force-ipv4" ]; then has4=1; fi
done
if [ "$has4" = "0" ]; then
  printf "ERROR: Sign in to confirm you're not a bot\n" >&2
  exit 1
fi
out=""
prev=""
for a in "$@"; do
  if [ "$prev" = "-o" ]; then out="$a"; fi
  prev="$a"
done
outdir=$(dirname "$out")
mkdir -p "$outdir"
printf 'src' > "$outdir/a.webm"
"#,
        args = sh_quote(&args.to_string_lossy())
    );
    write_fake_ytdlp(&config, &script);
    write_fake_ffmpeg(
        &config,
        r#"last=""
for a in "$@"; do last="$a"; done
printf 'ok' > "$last""#,
    );
    let state = concrete_state(
        config.clone(),
        Arc::new(MockYtdlp::new()),
        Arc::new(MockCache::new()),
    );
    let path = state
        .streaming()
        .ensure_low_quality("vidbotlow")
        .await
        .unwrap();
    assert!(path.is_file());
    let texto = std::fs::read_to_string(&args).unwrap();
    let bloques: Vec<&str> = texto
        .split("===")
        .filter(|s| !s.trim().is_empty())
        .collect();
    assert_eq!(bloques.len(), 2);
    assert!(!bloques[0].contains("--force-ipv4"));
    assert!(bloques[1].contains("--force-ipv4"));
}

#[test]
fn poda_lru_baja_calidad() {
    let tmp = tempfile::tempdir().unwrap();
    let mut config = AppConfig::for_test_dir(tmp.path().to_path_buf(), 8765);
    config.stream_cache_max_bytes = 150;
    let viejo = config.stream_cache_dir.join(format!("viejo{LOWQ_EXT}"));
    let nuevo = config.stream_cache_dir.join(format!("nuevo{LOWQ_EXT}"));
    std::fs::write(&viejo, vec![0u8; 100]).unwrap();
    std::fs::write(&nuevo, vec![0u8; 100]).unwrap();
    let hace = SystemTime::now() - Duration::from_secs(60);
    let f = std::fs::File::options().write(true).open(&viejo).unwrap();
    f.set_modified(hace).unwrap();
    drop(f);
    assert_eq!(prune_low_quality_cache(&config), 1);
    assert!(!viejo.exists());
    assert!(nuevo.exists());
}

#[cfg(unix)]
#[tokio::test]
async fn stream_audio_generator_ytdlp_y_bot_retry() {
    let (_dir, config) = test_config();
    let args = config.data_dir.join("stream_args.txt");
    let script = format!(
        r#"printf '%s\n' '===' "$@" >> {args}
stdout_audio=0
prev=""
for a in "$@"; do
  if [ "$prev" = "-o" ] && [ "$a" = "-" ]; then stdout_audio=1; fi
  prev="$a"
done
has4=0
for a in "$@"; do
  if [ "$a" = "--force-ipv4" ]; then has4=1; fi
done
if [ "$stdout_audio" = "1" ] && [ "$has4" = "0" ]; then
  printf "ERROR: Sign in to confirm you're not a bot\n" >&2
  exit 1
fi
printf 'AUDIO-STREAM-BYTES'
"#,
        args = sh_quote(&args.to_string_lossy())
    );
    write_fake_ytdlp(&config, &script);
    let state = concrete_state(
        config.clone(),
        Arc::new(MockYtdlp::new()),
        Arc::new(MockCache::new()),
    );
    let stream = state
        .streaming()
        .stream_audio_generator("vidstream", "standard")
        .await
        .unwrap();
    let bytes = collect_byte_stream(stream).await;
    assert_eq!(bytes, b"AUDIO-STREAM-BYTES");
    let texto = std::fs::read_to_string(&args).unwrap();
    let bloques: Vec<&str> = texto
        .split("===")
        .filter(|s| !s.trim().is_empty())
        .collect();
    assert_eq!(bloques.len(), 2);
    assert!(!bloques[0].contains("--force-ipv4"));
    assert!(bloques[1].contains("--force-ipv4"));
    assert!(bloques[1].contains("--ignore-config"));
    assert!(bloques[1].contains("-o\n-"));
    assert!(texto.contains("youtube:player_client=visionos;playback_wait=0"));
    assert!(!texto.contains("tv_embedded"));
}

#[cfg(unix)]
#[tokio::test]
async fn stream_audio_generator_fallback_http() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/fallback"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(b"HTTP-FALLBACK".to_vec()))
        .mount(&server)
        .await;
    let (_dir, config) = test_config();
    write_fake_ytdlp(&config, "exit 0");
    let ytdlp = Arc::new(MockYtdlp::constant(
        &format!("{}/fallback", server.uri()),
        &[],
    ));
    let state = concrete_state(config, Arc::clone(&ytdlp), Arc::new(MockCache::new()));
    let stream = state
        .streaming()
        .stream_audio_generator("vidhttp", "standard")
        .await
        .unwrap();
    let bytes = collect_byte_stream(stream).await;
    assert_eq!(bytes, b"HTTP-FALLBACK");
    assert!(ytdlp.call_count() >= 1);
}
