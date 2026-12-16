//! Pruebas de concurrencia: descargas simultáneas, dedupe de precarga,
//! streaming concurrente y escrituras SQLite en paralelo.

mod common;
mod media_support;

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use axum::http::{Method, StatusCode};
use common::TestApp;
use media_support::*;
use openwave_backend::build_router;
use openwave_backend::config::AppConfig;
use openwave_backend::contracts::{DownloadRequest, HistoryEntry, Progress};
use openwave_backend::downloads::DownloadsManager;
use openwave_backend::state::AppState;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn test_config() -> (tempfile::TempDir, AppConfig) {
    let dir = tempfile::tempdir().unwrap();
    let config = AppConfig::for_test_dir(dir.path().to_path_buf(), 8765);
    (dir, config)
}

fn downloads_state(config: AppConfig, cache: Arc<MockCache>, db: Arc<MockDatabase>) -> AppState {
    AppState::builder(config)
        .with_cache(cache)
        .with_database(db)
        .with_cookies(Arc::new(MockCookies::none()))
        .with_lyrics(Arc::new(MockLyrics::failing()))
        .build()
        .unwrap()
}

fn download_script(log: &Path, delay: &str) -> String {
    format!(
        r#"url=""
for a in "$@"; do url="$a"; done
vid="${{url##*v=}}"
out=""
prev=""
for a in "$@"; do
  if [ "$prev" = "-o" ]; then out="$a"; fi
  prev="$a"
done
printf 'start %s %s\n' "$vid" "$(date +%s%N)" >> {log}
sleep {delay}
outdir=$(dirname "$out")
mkdir -p "$outdir"
file="$outdir/$vid.webm"
printf 'fuente' > "$file"
printf 'end %s %s\n' "$vid" "$(date +%s%N)" >> {log}
printf 'OWMETA:251|128.5|opus\n'
printf 'OWFILE:%s\n' "$file"
exit 0
"#,
        log = sh_quote(&log.to_string_lossy()),
        delay = delay
    )
}

fn ffmpeg_script(log: &Path) -> String {
    format!(
        r#"echo CALL >> {log}
printf '%s\n' "$@" >> {log}
last=""
for a in "$@"; do last="$a"; done
mkdir -p "$(dirname "$last")"
printf 'fake-mp3' > "$last"
exit 0
"#,
        log = sh_quote(&log.to_string_lossy())
    )
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn descargas_simultaneas_del_mismo_video_se_serializan_sin_duplicar() {
    let (_dir, config) = test_config();
    write_fake_qjs(&config);
    let yt_log = config.data_dir.join("yt.log");
    let ff_log = config.data_dir.join("ff.log");
    write_fake_ytdlp(&config, &download_script(&yt_log, "0.15"));
    write_fake_ffmpeg(&config, &ffmpeg_script(&ff_log));

    let cache = Arc::new(MockCache::new());
    let db = Arc::new(MockDatabase::new());
    let state = downloads_state(config.clone(), Arc::clone(&cache), Arc::clone(&db));
    let manager = DownloadsManager::new(state.registry.clone());

    let request = DownloadRequest {
        video_id: "misma_descarga".into(),
        title: "Misma".into(),
        artist: "Art".into(),
        ..DownloadRequest::default()
    };
    let (r1, r2) = tokio::join!(
        manager.do_download(request.clone()),
        manager.do_download(request)
    );
    // do_download no devuelve Result: el resultado se observa en progreso/fichero.
    let _ = (r1, r2);

    assert_eq!(
        std::fs::read_to_string(&yt_log).unwrap().lines().count(),
        2,
        "un solo yt-dlp (dos líneas start/end), no dos descargas"
    );
    assert_eq!(
        std::fs::read_to_string(&ff_log)
            .unwrap()
            .matches("CALL")
            .count(),
        1,
        "una sola conversión ffmpeg"
    );
    assert!(config.music_dir.join("misma_descarga.mp3").is_file());
    let final_p = cache
        .progress
        .lock()
        .unwrap()
        .get("misma_descarga")
        .cloned()
        .unwrap();
    assert_eq!(final_p.status, "done");
    assert_eq!(db.records.lock().unwrap().len(), 1);
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn descargas_de_videos_distintos_se_ejecutan_en_paralelo() {
    let (_dir, config) = test_config();
    write_fake_qjs(&config);
    let yt_log = config.data_dir.join("yt_parallel.log");
    let script = format!(
        r#"url=""
for a in "$@"; do url="$a"; done
vid="${{url##*v=}}"
out=""
prev=""
for a in "$@"; do
  if [ "$prev" = "-o" ]; then out="$a"; fi
  prev="$a"
done
printf 'start %s %s\n' "$vid" "$(date +%s%N)" >> {log}
sleep 0.25
outdir=$(dirname "$out")
mkdir -p "$outdir"
file="$outdir/$vid.webm"
printf 'fuente' > "$file"
printf 'end %s %s\n' "$vid" "$(date +%s%N)" >> {log}
printf 'OWMETA:251|128.5|opus\n'
printf 'OWFILE:%s\n' "$file"
exit 0
"#,
        log = sh_quote(&yt_log.to_string_lossy())
    );
    write_fake_ytdlp(&config, &script);
    write_fake_ffmpeg(
        &config,
        &ffmpeg_script(&config.data_dir.join("ff_parallel.log")),
    );

    let cache = Arc::new(MockCache::new());
    let db = Arc::new(MockDatabase::new());
    let state = downloads_state(config.clone(), cache, db);
    let manager = DownloadsManager::new(state.registry.clone());
    let req_a = DownloadRequest {
        video_id: "paralelo_aaa".into(),
        ..DownloadRequest::default()
    };
    let req_b = DownloadRequest {
        video_id: "paralelo_bbb".into(),
        ..DownloadRequest::default()
    };
    tokio::join!(manager.do_download(req_a), manager.do_download(req_b));

    let mut intervalos: HashMap<String, (u64, u64)> = HashMap::new();
    for linea in std::fs::read_to_string(&yt_log).unwrap().lines() {
        let campos: Vec<&str> = linea.split_whitespace().collect();
        if campos.len() != 3 {
            continue;
        }
        let vid = campos[1].to_string();
        let ts: u64 = campos[2].parse().unwrap();
        let entry = intervalos.entry(vid).or_insert((u64::MAX, 0));
        match campos[0] {
            "start" => entry.0 = ts,
            "end" => entry.1 = ts,
            _ => {}
        }
    }
    assert_eq!(intervalos.len(), 2);
    let a = intervalos["paralelo_aaa"];
    let b = intervalos["paralelo_bbb"];
    assert!(
        a.0 < b.1 && b.0 < a.1,
        "los intervalos deben solaparse: {a:?} vs {b:?}"
    );
    assert!(config.music_dir.join("paralelo_aaa.mp3").is_file());
    assert!(config.music_dir.join("paralelo_bbb.mp3").is_file());
}

#[tokio::test]
async fn prefetch_concurrente_deduplica_y_se_recupera_de_error() {
    let (_dir, config) = test_config();
    let ytdlp = Arc::new(MockYtdlp::new());
    ytdlp.push_response(Err(openwave_backend::security::AppError::internal(
        "fallo transitorio",
    )));
    ytdlp.push_response(Ok(openwave_backend::contracts::ResolvedStream {
        url: "https://upstream.test/ok".to_string(),
        headers: Default::default(),
        duration: 0,
    }));
    *ytdlp.delay.lock().unwrap() = Some(Duration::from_millis(80));
    let cache = Arc::new(MockCache::new());
    let state = AppState::builder(config)
        .with_cache(cache)
        .with_cookies(Arc::new(MockCookies::none()))
        .with_database(Arc::new(MockDatabase::new()))
        .with_lyrics(Arc::new(MockLyrics::failing()))
        .with_ytdlp(ytdlp.clone())
        .build()
        .unwrap();
    let streaming = state.streaming();

    // Prefetch no debe propagar el error de extracción y tampoco debe dejar
    // un vuelo colgado que impida reintentar.
    streaming
        .prefetch("prefetch_err", "standard")
        .await
        .unwrap();
    assert_eq!(ytdlp.call_count(), 1);

    // Ocho precargas concurrentes del mismo vídeo comparten una extracción.
    let mut tareas = Vec::new();
    for _ in 0..8 {
        let s = state.streaming();
        tareas.push(tokio::spawn(async move {
            s.prefetch("prefetch_multi", "standard").await
        }));
    }
    for tarea in tareas {
        tarea.await.unwrap().unwrap();
    }
    assert_eq!(
        ytdlp.call_count(),
        2,
        "1 fallo inicial + 1 extracción compartida por las 8 precargas"
    );

    // Ya caliente: no vuelve a extraer.
    streaming
        .prefetch("prefetch_multi", "standard")
        .await
        .unwrap();
    assert_eq!(ytdlp.call_count(), 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stream_play_concurrente_comparte_la_extraccion_y_relaya_rangos() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/audio"))
        .respond_with(
            ResponseTemplate::new(206)
                .insert_header("content-range", "bytes 0-3/4")
                .insert_header("content-length", "4")
                .insert_header("accept-ranges", "bytes")
                .set_body_bytes(b"0123".to_vec()),
        )
        .mount(&server)
        .await;

    let (_dir, config) = test_config();
    let ytdlp = Arc::new(MockYtdlp::constant(&format!("{}/audio", server.uri()), &[]));
    *ytdlp.delay.lock().unwrap() = Some(Duration::from_millis(120));
    let state = AppState::builder(config)
        .with_cache(Arc::new(MockCache::new()))
        .with_cookies(Arc::new(MockCookies::none()))
        .with_database(Arc::new(MockDatabase::new()))
        .with_lyrics(Arc::new(MockLyrics::failing()))
        .with_ytdlp(ytdlp.clone())
        .build()
        .unwrap();
    let router = build_router(state);

    let mut tareas = Vec::new();
    for _ in 0..4 {
        let r = router.clone();
        tareas.push(tokio::spawn(async move {
            common::send(
                &r,
                Method::GET,
                "/stream/play/concurrente1",
                &[("Range", "bytes=0-3")],
                None,
            )
            .await
        }));
    }
    for tarea in tareas {
        let (status, headers, body) = tarea.await.unwrap();
        assert_eq!(status, StatusCode::PARTIAL_CONTENT);
        assert_eq!(headers["content-range"], "bytes 0-3/4");
        assert_eq!(body, bytes::Bytes::from_static(b"0123"));
    }
    assert_eq!(ytdlp.call_count(), 1, "una sola extracción para 4 streams");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn escrituras_sqlite_concurrentes_no_bloquean_ni_pierden_filas() {
    let app = TestApp::new();
    let state = app.state.clone();
    let mut tareas = Vec::new();
    for i in 0..8 {
        let st = state.clone();
        tareas.push(tokio::spawn(async move {
            for j in 0..5 {
                let entry = HistoryEntry {
                    video_id: format!("conc_{i}"),
                    title: format!("Tema {i}"),
                    artist: "Artista".to_string(),
                    duration: 100 + j,
                    ..HistoryEntry::default()
                };
                st.db().log_history(entry).await.unwrap();
            }
        }));
    }
    for tarea in tareas {
        tarea.await.unwrap();
    }
    let items = state.db().get_history(100).await.unwrap();
    assert_eq!(items.len(), 8);
    for item in items {
        assert_eq!(item.play_count, 5, "{}", item.entry.video_id);
    }
    let conn = rusqlite::Connection::open(&app.config.db_file).unwrap();
    let eventos: i64 = conn
        .query_row("SELECT COUNT(*) FROM play_events", [], |row| row.get(0))
        .unwrap();
    assert_eq!(eventos, 40);
}

#[tokio::test]
async fn progreso_y_cache_bajo_peticiones_concurrentes() {
    let app = TestApp::new();
    let cache = app.state.cache();
    let mut tareas = Vec::new();
    for i in 0..16 {
        let cache = cache.clone();
        tareas.push(tokio::spawn(async move {
            let key = format!("k{i}");
            cache
                .set_download_progress(
                    &key,
                    Progress {
                        status: "downloading".into(),
                        progress: i as f64,
                        ..Progress::default()
                    },
                )
                .await
                .unwrap();
            let got = cache.download_progress(&key).await.unwrap().unwrap();
            assert_eq!(got.progress, i as f64);
            // API cache con claves distintas no debe interferir.
            cache
                .api_set(&key, serde_json::json!(i), None)
                .await
                .unwrap();
            assert_eq!(
                cache.api_get(&key, None).await.unwrap(),
                Some(serde_json::json!(i))
            );
        }));
    }
    for tarea in tareas {
        tarea.await.unwrap();
    }
}
