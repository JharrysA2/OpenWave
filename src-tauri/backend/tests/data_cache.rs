//! Tests de cachés (cache.rs): API, URLs en memoria/disco, url_cache.json,
//! poda, debounce y progreso de descarga/vídeo.

mod common;

use std::collections::BTreeMap;
use std::time::Duration;

use common::TestApp;
use openwave_backend::config::AppConfig;
use openwave_backend::contracts::Progress;
use openwave_backend::state::AppState;
use serde_json::{json, Value};

async fn esperar_hasta<F: Fn() -> bool>(cond: F) {
    for _ in 0..80 {
        if cond() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("condición no alcanzada a tiempo");
}

#[tokio::test]
async fn api_cache_set_get_expira_y_borra() {
    let app = TestApp::new();
    let cache = app.state.cache();
    assert!(cache.api_get("nonexistent", None).await.unwrap().is_none());

    cache
        .api_set("key1", json!({"data": 42}), None)
        .await
        .unwrap();
    assert_eq!(
        cache.api_get("key1", None).await.unwrap(),
        Some(json!({"data": 42}))
    );

    cache
        .api_set("key2", json!("value"), Some(Duration::from_secs(0)))
        .await
        .unwrap();
    assert!(cache
        .api_get("key2", Some(Duration::from_secs(0)))
        .await
        .unwrap()
        .is_none());

    cache.api_set("a", json!(1), None).await.unwrap();
    cache.api_set("b", json!(2), None).await.unwrap();
    assert_eq!(cache.api_get("a", None).await.unwrap(), Some(json!(1)));
    assert_eq!(cache.api_get("b", None).await.unwrap(), Some(json!(2)));

    cache.api_set("null_key", Value::Null, None).await.unwrap();
    assert!(cache.api_get("null_key", None).await.unwrap().is_none());

    cache.api_delete("a").await.unwrap();
    assert!(cache.api_get("a", None).await.unwrap().is_none());
    let stats = cache.stats().await.unwrap();
    assert_eq!(stats.api, 4); // key1, key2, b y null_key
}

#[tokio::test]
async fn url_cache_memoria_disco_invalida_y_formato_json() {
    let app = TestApp::new();
    let cache = app.state.cache();
    assert!(cache.get_cached_url("vid1").await.unwrap().is_none());

    let mut headers = BTreeMap::new();
    headers.insert("User-Agent".to_string(), "test".to_string());
    cache
        .cache_url("vid1", "https://stream.example.com/audio", headers.clone())
        .await
        .unwrap();
    let cached = cache.get_cached_url("vid1").await.unwrap().unwrap();
    assert_eq!(cached.url, "https://stream.example.com/audio");
    assert_eq!(cached.headers, headers);

    let path = app.config.url_cache_file.clone();
    esperar_hasta(|| path.exists()).await;
    let texto = std::fs::read_to_string(&path).unwrap();
    assert!(
        texto.starts_with(
            r#"{"vid1": ["https://stream.example.com/audio", {"User-Agent": "test"}, "#
        ),
        "formato inesperado: {texto}"
    );
    assert!(texto.ends_with("]}"));
    let parsed: Value = serde_json::from_str(&texto).unwrap();
    let entrada = parsed["vid1"].as_array().unwrap();
    assert_eq!(entrada[0], "https://stream.example.com/audio");
    assert_eq!(entrada[1]["User-Agent"], "test");
    assert!(entrada[2].as_f64().unwrap() > 1_600_000_000.0);

    cache.invalidate_cached_url("vid1").await.unwrap();
    assert!(cache.get_cached_url("vid1").await.unwrap().is_none());
    let stats = cache.stats().await.unwrap();
    assert_eq!(stats.stream, 0);
    assert_eq!(stats.disk, 0);
    esperar_hasta(|| {
        std::fs::read_to_string(&path)
            .map(|t| t == "{}")
            .unwrap_or(false)
    })
    .await;
}

#[tokio::test]
async fn url_cache_carga_disco_filtra_caducadas_y_tolera_corrupto() {
    let dir = tempfile::tempdir().unwrap();
    let config = AppConfig::for_test_dir(dir.path().to_path_buf(), 8765);
    let ahora = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs_f64();
    std::fs::write(
        &config.url_cache_file,
        format!(
            "{{\"fresh\": [\"https://fresh\", {{\"X\": \"1\"}}, {ahora}], \
             \"old\": [\"https://old\", {{}}, {}]}}",
            ahora - 100_000.0
        ),
    )
    .unwrap();
    let state = AppState::for_tests(config.clone());
    let cache = state.cache();
    let fresh = cache.get_cached_url("fresh").await.unwrap().unwrap();
    assert_eq!(fresh.url, "https://fresh");
    assert_eq!(fresh.headers.get("X").map(String::as_str), Some("1"));
    assert!(cache.get_cached_url("old").await.unwrap().is_none());
    let stats = cache.stats().await.unwrap();
    assert_eq!(stats.disk, 1);
    assert_eq!(stats.stream, 0);

    let dir2 = tempfile::tempdir().unwrap();
    let config2 = AppConfig::for_test_dir(dir2.path().to_path_buf(), 8765);
    std::fs::write(&config2.url_cache_file, "no es json").unwrap();
    let state2 = AppState::for_tests(config2);
    assert!(state2
        .cache()
        .get_cached_url("fresh")
        .await
        .unwrap()
        .is_none());
    assert_eq!(state2.cache().stats().await.unwrap().disk, 0);
}

#[tokio::test]
async fn url_cache_escrituras_consecutivas_y_clear_all() {
    let app = TestApp::new();
    let cache = app.state.cache();
    cache
        .cache_url("a", "url_a", BTreeMap::new())
        .await
        .unwrap();
    cache
        .cache_url("b", "url_b", BTreeMap::new())
        .await
        .unwrap();
    let path = app.config.url_cache_file.clone();
    esperar_hasta(|| {
        std::fs::read_to_string(&path)
            .ok()
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
            .map(|v| v.get("a").is_some() && v.get("b").is_some())
            .unwrap_or(false)
    })
    .await;
    let stats = cache.stats().await.unwrap();
    assert_eq!(stats.stream, 2);
    assert_eq!(stats.disk, 2);
    assert!(stats.bytes > 0);

    let clear = cache.clear_all().await.unwrap();
    assert!(clear.ok);
    assert_eq!(clear.stream, 0);
    assert_eq!(clear.api, 0);
    assert_eq!(clear.disk, 0);
    let stats = cache.stats().await.unwrap();
    assert_eq!(stats.stream, 0);
    assert_eq!(stats.api, 0);
    assert_eq!(stats.disk, 0);
    assert_eq!(stats.bytes, 2);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "{}");
    assert!(cache.get_cached_url("a").await.unwrap().is_none());
}

#[tokio::test]
async fn progreso_de_descarga_y_video() {
    let app = TestApp::new();
    let cache = app.state.cache();
    assert!(cache.download_progress("vid").await.unwrap().is_none());
    let progreso = Progress {
        status: "downloading".to_string(),
        progress: 25.5,
        ..Progress::default()
    };
    cache
        .set_download_progress("vid", progreso.clone())
        .await
        .unwrap();
    assert_eq!(
        cache.download_progress("vid").await.unwrap(),
        Some(progreso)
    );

    assert!(cache.video_progress("v1").await.unwrap().is_none());
    cache
        .set_video_progress("v1", Progress::status("muxing"))
        .await
        .unwrap();
    cache
        .set_video_progress("v2", Progress::status("done"))
        .await
        .unwrap();
    assert_eq!(
        cache.video_progress("v1").await.unwrap().unwrap().status,
        "muxing"
    );
    cache.clear_video_progress(Some("v1")).await.unwrap();
    assert!(cache.video_progress("v1").await.unwrap().is_none());
    assert!(cache.video_progress("v2").await.unwrap().is_some());
    cache.clear_video_progress(None).await.unwrap();
    assert!(cache.video_progress("v2").await.unwrap().is_none());

    // El progreso de descarga no se ve afectado por clear_video_progress.
    assert!(cache.download_progress("vid").await.unwrap().is_some());
}
