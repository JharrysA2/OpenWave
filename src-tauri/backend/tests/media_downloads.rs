mod media_support;

use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::http::{header, Method, StatusCode};
use http_body_util::BodyExt;
use media_support::*;
use openwave_backend::build_router;
use openwave_backend::config::AppConfig;
use openwave_backend::contracts::{DownloadRecord, DownloadRequest, Progress, Thumbnail};
use openwave_backend::downloads::DownloadsManager;
use openwave_backend::routes::downloads::{progress_sse_response, SSE_POLL_INTERVAL};
use openwave_backend::state::AppState;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn test_config() -> (tempfile::TempDir, AppConfig) {
    let dir = tempfile::tempdir().unwrap();
    let config = AppConfig::for_test_dir(dir.path().to_path_buf(), 8765);
    (dir, config)
}

fn downloads_state(
    config: AppConfig,
    cache: Arc<MockCache>,
    db: Arc<MockDatabase>,
    cookies: Arc<MockCookies>,
    lyrics: Arc<MockLyrics>,
) -> AppState {
    AppState::builder(config)
        .with_cache(cache)
        .with_database(db)
        .with_cookies(cookies)
        .with_lyrics(lyrics)
        .build()
        .unwrap()
}

fn ytdlp_download_script(args: &Path, fail_substr: Option<&str>) -> String {
    let fail_block = match fail_substr {
        Some(sub) => {
            format!("case \"$url\" in *{sub}*) printf 'ERROR: vídeo falló\\n' >&2; exit 1;; esac\n")
        }
        None => String::new(),
    };
    format!(
        r#"printf '%s\n' '===' "$@" >> {args}
url=""
for a in "$@"; do url="$a"; done
vid="${{url##*v=}}"
out=""
prev=""
for a in "$@"; do
  if [ "$prev" = "-o" ]; then out="$a"; fi
  prev="$a"
done
{fail_block}outdir=$(dirname "$out")
mkdir -p "$outdir"
file="$outdir/$vid.webm"
printf 'fuente-audio' > "$file"
printf 'OWPROG: 50.0%%|50|100|NA|NA\n'
sleep 0.02
printf 'OWMETA:251|128.5|opus\n'
printf 'OWFILE:%s\n' "$file"
exit 0
"#,
        args = sh_quote(&args.to_string_lossy()),
        fail_block = fail_block
    )
}

fn ffmpeg_script(args: &Path, fail: bool) -> String {
    let tail = if fail {
        r#"printf 'parcial' > "$last"
printf 'ERROR: conversión falló\n' >&2
exit 1"#
    } else {
        r#"printf 'fake-mp3-data' > "$last"
exit 0"#
    };
    format!(
        r#"printf '%s\n' '===' "$@" >> {args}
last=""
for a in "$@"; do last="$a"; done
mkdir -p "$(dirname "$last")"
{tail}
"#,
        args = sh_quote(&args.to_string_lossy()),
        tail = tail
    )
}

async fn wait_progress(cache: &MockCache, key: &str, timeout: Duration) -> Progress {
    let inicio = Instant::now();
    loop {
        if let Some(p) = cache.progress.lock().unwrap().get(key).cloned() {
            if matches!(p.status.as_str(), "done" | "error") {
                return p;
            }
        }
        if inicio.elapsed() > timeout {
            panic!(
                "timeout esperando progreso {key}; último: {:?}",
                cache.progress.lock().unwrap().get(key)
            );
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

fn assert_no_part_files(dir: &Path) {
    for entrada in std::fs::read_dir(dir).unwrap().flatten() {
        let nombre = entrada.file_name().to_string_lossy().into_owned();
        assert!(!nombre.ends_with(".part"), "quedó temporal: {nombre}");
    }
}

#[cfg(unix)]
#[tokio::test]
async fn descarga_completa_mp3_tags_portada_letras_y_metadatos() {
    let (_dir, config) = test_config();
    write_fake_qjs(&config);
    let yt_args = config.data_dir.join("yt_args.txt");
    let ff_args = config.data_dir.join("ff_args.txt");
    write_fake_ytdlp(&config, &ytdlp_download_script(&yt_args, None));
    write_fake_ffmpeg(&config, &ffmpeg_script(&ff_args, false));

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/cover.jpg"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(b"JPGDATA".to_vec()))
        .mount(&server)
        .await;
    let cover_url = format!("{}/cover.jpg", server.uri());

    let cache = Arc::new(MockCache::new());
    let db = Arc::new(MockDatabase::new());
    let lyrics = Arc::new(MockLyrics::ok_lrc(vec![
        "[00:01.00] Hola",
        "[00:02.00] Mundo",
    ]));
    let state = downloads_state(
        config.clone(),
        Arc::clone(&cache),
        Arc::clone(&db),
        Arc::new(MockCookies::none()),
        Arc::clone(&lyrics),
    );

    let request = DownloadRequest {
        video_id: "dlsuccess01".to_string(),
        title: "Canción".to_string(),
        artist: "Artista".to_string(),
        thumbnail: cover_url,
        thumbnails: Vec::new(),
        duration: 120,
        album_title: "Álbum".to_string(),
        album_type: "Album".to_string(),
        album_browse_id: "MPREb_album".to_string(),
        artist_browse_id: "UC_artist".to_string(),
        quality: "320".to_string(),
        year: "2021".to_string(),
    };
    let res = state.downloads().start_download(request).await.unwrap();
    assert_eq!(res["ok"], true);
    assert!(res.get("already").is_none());

    let final_p = wait_progress(&cache, "dlsuccess01", Duration::from_secs(5)).await;
    assert_eq!(final_p.status, "done", "progreso: {final_p:?}");
    assert_eq!(final_p.progress, 100.0);

    let mp3 = config.music_dir.join("dlsuccess01.mp3");
    assert!(mp3.is_file());
    assert_eq!(std::fs::read(&mp3).unwrap(), b"fake-mp3-data");
    assert!(!config.music_dir.join("dlsuccess01.webm").exists());
    assert_no_part_files(&config.music_dir);

    let cover = config.covers_dir.join("dlsuccess01.jpg");
    assert_eq!(std::fs::read(&cover).unwrap(), b"JPGDATA");
    let lrc = config.lyrics_dir.join("dlsuccess01.lrc");
    assert_eq!(
        std::fs::read_to_string(&lrc).unwrap(),
        "[00:01.00] Hola\n[00:02.00] Mundo"
    );
    assert_eq!(lyrics.calls.lock().unwrap().len(), 1);

    let meta: serde_json::Value =
        serde_json::from_slice(&std::fs::read(config.music_dir.join("dlsuccess01.json")).unwrap())
            .unwrap();
    assert_eq!(meta["videoId"], "dlsuccess01");
    assert_eq!(meta["title"], "Canción");
    assert_eq!(meta["artist"], "Artista");
    assert_eq!(meta["album"], "Álbum");
    assert_eq!(meta["albumType"], "Album");
    assert_eq!(meta["year"], "2021");
    assert_eq!(meta["quality"], "320");
    assert_eq!(meta["sourceFormat"], "251");
    assert_eq!(meta["sourceAbr"], 128.5);
    assert_eq!(meta["duration"], 120);
    assert_eq!(meta["cover"], cover.to_string_lossy().as_ref());
    assert_eq!(meta["lyrics"], lrc.to_string_lossy().as_ref());

    assert_eq!(db.upsert_calls.load(Ordering::SeqCst), 1);
    let records = db.records.lock().unwrap();
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].video_id, "dlsuccess01");
    assert_eq!(records[0].album_browse_id, "MPREb_album");
    assert_eq!(records[0].artist_browse_id, "UC_artist");
    assert!(records[0].file_path.ends_with("dlsuccess01.mp3"));

    // Argumentos yt-dlp / ffmpeg.
    let yt_text = std::fs::read_to_string(&yt_args).unwrap();
    assert!(yt_text.contains("--ignore-config"));
    assert!(yt_text.contains("--cache-dir"));
    assert!(yt_text.contains("-f\nbestaudio/best"));
    assert!(yt_text.contains("dlsuccess01.%(ext)s"));
    assert!(yt_text.contains("--ffmpeg-location"));
    assert!(!yt_text.contains("-U"));
    assert!(!yt_text.contains("tv_embedded"));
    assert!(!yt_text.contains("--cookies"));

    let ff_text = std::fs::read_to_string(&ff_args).unwrap();
    let ff_lines: Vec<&str> = ff_text.lines().collect();
    for esperado in [
        "-y",
        "-i",
        "-map",
        "0:a:0",
        "1:v:0",
        "-c:v",
        "mjpeg",
        "-id3v2_version",
        "3",
        "attached_pic",
        "-acodec",
        "libmp3lame",
        "-b:a",
        "320k",
        "-metadata",
        "title=Canción",
        "artist=Artista",
        "album=Álbum",
        "date=2021",
        "-f",
        "mp3",
    ] {
        assert!(
            ff_lines.contains(&esperado),
            "falta {esperado} en: {ff_text}"
        );
    }
    assert!(ff_text.contains(&cover.to_string_lossy().to_string()));
    assert!(ff_lines.last().unwrap().ends_with("dlsuccess01.mp3.part"));

    // Historial de estados de progreso.
    let estados: Vec<String> = cache
        .progress_history
        .lock()
        .unwrap()
        .iter()
        .filter(|(k, _)| k == "dlsuccess01")
        .map(|(_, p)| p.status.clone())
        .collect();
    assert!(estados.contains(&"downloading".to_string()));
    assert!(estados.contains(&"converting".to_string()));
    assert!(estados.contains(&"saving".to_string()));
    assert!(estados.contains(&"done".to_string()));
}

#[cfg(unix)]
#[tokio::test]
async fn start_download_idempotente_si_mp3_existe_o_esta_en_curso() {
    let (_dir, config) = test_config();
    let yt_args = config.data_dir.join("no_llamar.txt");
    write_fake_ytdlp(&config, &ytdlp_download_script(&yt_args, None));
    let cache = Arc::new(MockCache::new());
    let db = Arc::new(MockDatabase::new());
    let state = downloads_state(
        config.clone(),
        Arc::clone(&cache),
        Arc::clone(&db),
        Arc::new(MockCookies::none()),
        Arc::new(MockLyrics::failing()),
    );

    std::fs::write(config.music_dir.join("alreadyvid1.mp3"), b"mp3").unwrap();
    let res = state
        .downloads()
        .start_download(DownloadRequest {
            video_id: "alreadyvid1".into(),
            ..DownloadRequest::default()
        })
        .await
        .unwrap();
    assert_eq!(res["ok"], true);
    assert_eq!(res["already"], true);
    assert_eq!(res["downloaded"], true);
    assert!(!yt_args.exists());

    // Progreso activo: no relanza.
    cache.progress.lock().unwrap().insert(
        "activevid1".to_string(),
        Progress {
            status: "converting".into(),
            progress: 50.0,
            ..Progress::default()
        },
    );
    let res = state
        .downloads()
        .start_download(DownloadRequest {
            video_id: "activevid1".into(),
            ..DownloadRequest::default()
        })
        .await
        .unwrap();
    assert_eq!(res["ok"], true);
    assert_eq!(res["already"], true);
    assert!(!yt_args.exists());
}

#[cfg(unix)]
#[tokio::test]
async fn do_download_con_mp3_existente_no_redescarga_pero_registra() {
    let (_dir, config) = test_config();
    let yt_args = config.data_dir.join("no_redescarga.txt");
    write_fake_ytdlp(&config, &ytdlp_download_script(&yt_args, None));
    let cache = Arc::new(MockCache::new());
    let db = Arc::new(MockDatabase::new());
    let state = downloads_state(
        config.clone(),
        Arc::clone(&cache),
        Arc::clone(&db),
        Arc::new(MockCookies::none()),
        Arc::new(MockLyrics::failing()),
    );
    std::fs::write(config.music_dir.join("existente01.mp3"), b"mp3").unwrap();
    let manager = DownloadsManager::new(state.registry.clone());
    manager
        .do_download(DownloadRequest {
            video_id: "existente01".into(),
            title: "Ya está".into(),
            artist: "Art".into(),
            ..DownloadRequest::default()
        })
        .await;
    assert!(!yt_args.exists());
    assert_eq!(
        cache
            .progress
            .lock()
            .unwrap()
            .get("existente01")
            .unwrap()
            .status,
        "done"
    );
    assert_eq!(db.upsert_calls.load(Ordering::SeqCst), 1);
    assert!(config.music_dir.join("existente01.json").is_file());
}

#[cfg(unix)]
#[tokio::test]
async fn fallo_de_portada_no_impide_la_descarga() {
    let (_dir, config) = test_config();
    let ff_args = config.data_dir.join("ff_cover_fail.txt");
    write_fake_ytdlp(
        &config,
        &ytdlp_download_script(&config.data_dir.join("yt_cover_fail.txt"), None),
    );
    write_fake_ffmpeg(&config, &ffmpeg_script(&ff_args, false));

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/missing.jpg"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&server)
        .await;
    let cache = Arc::new(MockCache::new());
    let db = Arc::new(MockDatabase::new());
    let state = downloads_state(
        config.clone(),
        Arc::clone(&cache),
        Arc::clone(&db),
        Arc::new(MockCookies::none()),
        Arc::new(MockLyrics::failing()),
    );
    let manager = DownloadsManager::new(state.registry.clone());
    manager
        .do_download(DownloadRequest {
            video_id: "coverfail01".into(),
            title: "Cover Fail".into(),
            artist: "Art".into(),
            thumbnail: format!("{}/missing.jpg", server.uri()),
            ..DownloadRequest::default()
        })
        .await;
    let p = cache
        .progress
        .lock()
        .unwrap()
        .get("coverfail01")
        .cloned()
        .unwrap();
    assert_eq!(p.status, "done");
    assert!(config.music_dir.join("coverfail01.mp3").is_file());
    assert!(!config.covers_dir.join("coverfail01.jpg").exists());
    assert!(!config.covers_dir.join("coverfail01.jpg.part").exists());
    let ff_text = std::fs::read_to_string(&ff_args).unwrap();
    assert!(ff_text.lines().any(|l| l == "-vn"));
    assert!(!ff_text.contains("-c:v"));
}

#[cfg(unix)]
#[tokio::test]
async fn conversion_fallida_no_publica_parcial_y_reintenta_con_fuente() {
    let (_dir, config) = test_config();
    let yt_args = config.data_dir.join("yt_conv_fail.txt");
    let ff_args = config.data_dir.join("ff_conv_fail.txt");
    write_fake_ytdlp(&config, &ytdlp_download_script(&yt_args, None));
    write_fake_ffmpeg(&config, &ffmpeg_script(&ff_args, true));

    let cache = Arc::new(MockCache::new());
    let db = Arc::new(MockDatabase::new());
    let state = downloads_state(
        config.clone(),
        Arc::clone(&cache),
        Arc::clone(&db),
        Arc::new(MockCookies::none()),
        Arc::new(MockLyrics::failing()),
    );
    let manager = DownloadsManager::new(state.registry.clone());
    let req = DownloadRequest {
        video_id: "failconv01".into(),
        title: "Fail".into(),
        artist: "Art".into(),
        ..DownloadRequest::default()
    };
    manager.do_download(req.clone()).await;
    let p = cache
        .progress
        .lock()
        .unwrap()
        .get("failconv01")
        .cloned()
        .unwrap();
    assert_eq!(p.status, "error", "progreso: {p:?}");
    assert!(p.error.is_some(), "sin error: {p:?}");
    assert!(!config.music_dir.join("failconv01.mp3").exists());
    assert!(!config.music_dir.join("failconv01.mp3.part").exists());
    let source = config.music_dir.join("failconv01.webm");
    assert!(source.is_file(), "la fuente queda para reintentar");
    assert_eq!(db.upsert_calls.load(Ordering::SeqCst), 0);
    let llamadas_yt = std::fs::read_to_string(&yt_args)
        .unwrap()
        .matches("===")
        .count();
    assert_eq!(llamadas_yt, 1);

    // Reintento con ffmpeg arreglado: reutiliza la fuente sin volver a yt-dlp.
    write_fake_ffmpeg(&config, &ffmpeg_script(&ff_args, false));
    manager.do_download(req).await;
    let p = cache
        .progress
        .lock()
        .unwrap()
        .get("failconv01")
        .cloned()
        .unwrap();
    assert_eq!(p.status, "done");
    assert!(config.music_dir.join("failconv01.mp3").is_file());
    assert!(!source.exists());
    assert_eq!(
        std::fs::read_to_string(&yt_args)
            .unwrap()
            .matches("===")
            .count(),
        1
    );
    assert_eq!(db.upsert_calls.load(Ordering::SeqCst), 1);
}

#[cfg(unix)]
#[tokio::test]
async fn delete_cancelacion_limpia_part_y_libera_lock() {
    let (_dir, config) = test_config();
    let args = config.data_dir.join("yt_cancel.txt");
    let script = format!(
        r#"printf '%s\n' '===' "$@" >> {args}
url=""
for a in "$@"; do url="$a"; done
vid="${{url##*v=}}"
out=""
prev=""
for a in "$@"; do
  if [ "$prev" = "-o" ]; then out="$a"; fi
  prev="$a"
done
outdir=$(dirname "$out")
mkdir -p "$outdir"
printf 'parcial' > "$outdir/$vid.webm.part"
sleep 5
"#,
        args = sh_quote(&args.to_string_lossy())
    );
    write_fake_ytdlp(&config, &script);
    write_fake_ffmpeg(
        &config,
        &ffmpeg_script(&config.data_dir.join("ff_cancel.txt"), false),
    );
    let cache = Arc::new(MockCache::new());
    let db = Arc::new(MockDatabase::new());
    let state = downloads_state(
        config.clone(),
        Arc::clone(&cache),
        Arc::clone(&db),
        Arc::new(MockCookies::none()),
        Arc::new(MockLyrics::failing()),
    );
    let res = state
        .downloads()
        .start_download(DownloadRequest {
            video_id: "cancelvid01".into(),
            title: "Cancel".into(),
            artist: "Art".into(),
            ..DownloadRequest::default()
        })
        .await
        .unwrap();
    assert_eq!(res["ok"], true);

    let part = config.music_dir.join("cancelvid01.webm.part");
    let inicio = Instant::now();
    while !part.exists() {
        if inicio.elapsed() > Duration::from_secs(3) {
            panic!("yt-dlp simulado no creó el .part");
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    let inicio = Instant::now();
    state
        .downloads()
        .delete_download("cancelvid01")
        .await
        .unwrap();
    assert!(
        inicio.elapsed() < Duration::from_secs(3),
        "delete esperó al sleep"
    );
    assert!(!part.exists());
    assert!(!config.music_dir.join("cancelvid01.mp3").exists());
    assert!(db
        .delete_calls
        .lock()
        .unwrap()
        .contains(&"cancelvid01".to_string()));
    // El proceso quedó cancelado y marcó error (sin publicar nada).
    let p = cache.progress.lock().unwrap().get("cancelvid01").cloned();
    if let Some(p) = p {
        assert_eq!(p.status, "error");
    }
}

#[cfg(unix)]
#[tokio::test]
async fn descarga_en_album_agregada_y_por_pistas() {
    let (_dir, config) = test_config();
    write_fake_ytdlp(
        &config,
        &ytdlp_download_script(&config.data_dir.join("yt_album.txt"), None),
    );
    write_fake_ffmpeg(
        &config,
        &ffmpeg_script(&config.data_dir.join("ff_album.txt"), false),
    );
    let cache = Arc::new(MockCache::new());
    let db = Arc::new(MockDatabase::new());
    let state = downloads_state(
        config.clone(),
        Arc::clone(&cache),
        Arc::clone(&db),
        Arc::new(MockCookies::none()),
        Arc::new(MockLyrics::failing()),
    );
    let body = serde_json::json!({
        "browseId": "MPREb_alg1",
        "title": "Álbum de Prueba",
        "type": "Album",
        "artist": "Artista Prueba",
        "artistBrowseId": "UC_artist",
        "quality": "192",
        "year": "2020",
        "tracks": [
            {"videoId": "albumvid01", "title": "Track 1", "duration": 100},
            {"videoId": "albumvid02", "title": "Track 2", "duration": 120, "artist": "Otro"}
        ]
    });
    let res = state.downloads().start_album_download(body).await.unwrap();
    assert_eq!(res["ok"], true);
    assert_eq!(res["total"], 2);

    let p = wait_progress(&cache, "album:MPREb_alg1", Duration::from_secs(8)).await;
    assert_eq!(p.status, "done");
    assert_eq!(p.progress, 100.0);
    assert_eq!(p.done, Some(2));
    assert_eq!(p.total, Some(2));
    assert_eq!(p.errors, Some(0));

    for vid in ["albumvid01", "albumvid02"] {
        assert!(config.music_dir.join(format!("{vid}.mp3")).is_file());
    }
    let records = db.records.lock().unwrap();
    assert_eq!(records.len(), 2);
    for r in records.iter() {
        assert_eq!(r.album_title, "Álbum de Prueba");
        assert_eq!(r.album_type, "Album");
        assert_eq!(r.album_browse_id, "MPREb_alg1");
        assert_eq!(r.artist_browse_id, "UC_artist");
    }
    let track2 = records.iter().find(|r| r.video_id == "albumvid02").unwrap();
    assert_eq!(track2.artist, "Otro");

    let estados_album: Vec<Progress> = cache
        .progress_history
        .lock()
        .unwrap()
        .iter()
        .filter(|(k, _)| k == "album:MPREb_alg1")
        .map(|(_, p)| p.clone())
        .collect();
    assert!(estados_album
        .iter()
        .any(|p| p.current.as_deref() == Some("Track 1")));
    assert!(estados_album.iter().any(|p| p.status == "downloading"));
}

#[cfg(unix)]
#[tokio::test]
async fn album_con_una_pista_fallida_marca_errors() {
    let (_dir, config) = test_config();
    write_fake_ytdlp(
        &config,
        &ytdlp_download_script(&config.data_dir.join("yt_album_fail.txt"), Some("badvid")),
    );
    write_fake_ffmpeg(
        &config,
        &ffmpeg_script(&config.data_dir.join("ff_album_fail.txt"), false),
    );
    let cache = Arc::new(MockCache::new());
    let db = Arc::new(MockDatabase::new());
    let state = downloads_state(
        config.clone(),
        Arc::clone(&cache),
        Arc::clone(&db),
        Arc::new(MockCookies::none()),
        Arc::new(MockLyrics::failing()),
    );
    let body = serde_json::json!({
        "browseId": "MPREb_alg2",
        "title": "Álbum con fallo",
        "tracks": [
            {"videoId": "goodvid001", "title": "Buena"},
            {"videoId": "badvid001", "title": "Mala"}
        ]
    });
    state.downloads().start_album_download(body).await.unwrap();
    let p = wait_progress(&cache, "album:MPREb_alg2", Duration::from_secs(8)).await;
    assert_eq!(p.status, "done");
    assert_eq!(p.errors, Some(1));
    assert_eq!(p.done, Some(2));
    assert!(config.music_dir.join("goodvid001.mp3").is_file());
    assert!(!config.music_dir.join("badvid001.mp3").exists());
    let bad_progress = cache
        .progress
        .lock()
        .unwrap()
        .get("badvid001")
        .cloned()
        .unwrap();
    assert_eq!(bad_progress.status, "error");
}

#[cfg(unix)]
#[tokio::test]
async fn delete_descargas_y_listado() {
    let (_dir, config) = test_config();
    write_fake_ytdlp(&config, "exit 0");
    let cache = Arc::new(MockCache::new());
    let db = Arc::new(MockDatabase::new());
    let state = downloads_state(
        config.clone(),
        Arc::clone(&cache),
        Arc::clone(&db),
        Arc::new(MockCookies::none()),
        Arc::new(MockLyrics::failing()),
    );
    for vid in ["delvid0001", "delvid0002", "keepvid001"] {
        std::fs::write(config.music_dir.join(format!("{vid}.mp3")), b"mp3").unwrap();
        std::fs::write(config.music_dir.join(format!("{vid}.json")), b"{}").unwrap();
        std::fs::write(config.music_dir.join(format!("{vid}.webm")), b"src").unwrap();
        std::fs::write(config.music_dir.join(format!("{vid}.mp3.part")), b"part").unwrap();
        std::fs::write(config.covers_dir.join(format!("{vid}.jpg")), b"jpg").unwrap();
        std::fs::write(config.lyrics_dir.join(format!("{vid}.lrc")), b"lrc").unwrap();
    }
    db.records.lock().unwrap().push(DownloadRecord {
        video_id: "keepvid001".into(),
        title: "Keep".into(),
        artist: "Art".into(),
        thumbnail: "thumb.jpg".into(),
        thumbnails: vec![Thumbnail {
            url: "https://x.test/t.jpg".into(),
            width: 100,
            height: 100,
        }],
        duration: 200,
        file_path: config
            .music_dir
            .join("keepvid001.mp3")
            .to_string_lossy()
            .into_owned(),
        downloaded_at: "2026-01-01T00:00:00".into(),
        album_title: "Alb".into(),
        album_type: "Album".into(),
        album_browse_id: "MPREb_k".into(),
        artist_browse_id: "UC_k".into(),
    });
    std::fs::write(config.music_dir.join("keepvid001.mp3"), b"12345").unwrap();

    state
        .downloads()
        .delete_download("delvid0001")
        .await
        .unwrap();
    for ruta in [
        config.music_dir.join("delvid0001.mp3"),
        config.music_dir.join("delvid0001.json"),
        config.music_dir.join("delvid0001.webm"),
        config.music_dir.join("delvid0001.mp3.part"),
        config.covers_dir.join("delvid0001.jpg"),
        config.lyrics_dir.join("delvid0001.lrc"),
    ] {
        assert!(!ruta.exists(), "no borrado: {}", ruta.display());
    }
    assert!(db
        .delete_calls
        .lock()
        .unwrap()
        .contains(&"delvid0001".to_string()));

    state
        .downloads()
        .delete_downloads(&["delvid0002".to_string()])
        .await
        .unwrap();
    assert!(!config.music_dir.join("delvid0002.mp3").exists());
    assert!(config.music_dir.join("keepvid001.mp3").exists());

    let listed = state.downloads().list_downloads().await.unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0]["videoId"], "keepvid001");
    assert_eq!(listed[0]["downloaded"], true);
    assert_eq!(listed[0]["size"], 5);
    assert_eq!(listed[0]["coverLocal"], "/music/covers/keepvid001.jpg");
    assert_eq!(listed[0]["albumBrowseId"], "MPREb_k");
    assert_eq!(listed[0]["artistBrowseId"], "UC_k");

    assert!(state.downloads().is_downloaded("keepvid001").await.unwrap());
    let path = state.downloads().mp3_path("keepvid001").await.unwrap();
    assert_eq!(path, config.music_dir.join("keepvid001.mp3"));
    assert!(state.downloads().mp3_path("../evil").await.is_err());

    state.downloads().delete_all_downloads().await.unwrap();
    assert!(!config.music_dir.join("keepvid001.mp3").exists());
    assert!(!config.music_dir.join("keepvid001.json").exists());
    assert!(!config.covers_dir.join("keepvid001.jpg").exists());
    assert!(!config.lyrics_dir.join("keepvid001.lrc").exists());
    assert_eq!(db.clear_calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn rutas_downloads_contrato_y_sse() {
    let (_dir, config) = test_config();
    let cache = Arc::new(MockCache::new());
    let downloads = Arc::new(MockDownloads::new());
    *downloads.items.lock().unwrap() = vec![serde_json::json!({
        "videoId": "listvid1",
        "title": "Song",
        "downloaded": true
    })];
    let state = AppState::builder(config)
        .with_cache(cache.clone())
        .with_downloads(downloads.clone())
        .build()
        .unwrap();
    let router = build_router(state);

    // POST /download/{id}
    let (status, _, body) = send_request(
        &router,
        Method::POST,
        "/download/vid_dl_1",
        &[("Content-Type", "application/json")],
        Some(r#"{"title":"Mi Canción","artist":"Art","duration":240,"quality":"320"}"#),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&body).unwrap()["ok"],
        true
    );
    let calls = downloads.start_calls.lock().unwrap();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].video_id, "vid_dl_1");
    assert_eq!(calls[0].title, "Mi Canción");
    assert_eq!(calls[0].quality, "320");
    drop(calls);

    // POST /downloads/album
    let (status, _, body) = send_request(
        &router,
        Method::POST,
        "/downloads/album",
        &[("Content-Type", "application/json")],
        Some(r#"{"browseId":"MPREb_x","tracks":[{"videoId":"aaaaaaaaaaa"},{"videoId":"bbbbbbbbbbb"}]}"#),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&body).unwrap()["total"],
        2
    );

    let (status, _, _) = send_request(
        &router,
        Method::POST,
        "/downloads/album",
        &[("Content-Type", "application/json")],
        Some(r#"{"browseId":"MPREb_empty"}"#),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // GET /downloads
    let (status, _, body) = send_request(&router, Method::GET, "/downloads", &[], None).await;
    assert_eq!(status, StatusCode::OK);
    let data: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(data[0]["videoId"], "listvid1");

    // DELETE /downloads/{id}
    let (status, _, _) =
        send_request(&router, Method::DELETE, "/downloads/delvid_1", &[], None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(downloads.deleted.lock().unwrap().as_slice(), &["delvid_1"]);

    // POST /downloads/delete
    let (status, _, _) = send_request(
        &router,
        Method::POST,
        "/downloads/delete",
        &[("Content-Type", "application/json")],
        Some(r#"{"videoIds":["selvid_1","selvid_2"]}"#),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        downloads.deleted_many.lock().unwrap().as_slice(),
        &["selvid_1", "selvid_2"]
    );

    // DELETE /downloads/all
    let (status, _, _) = send_request(&router, Method::DELETE, "/downloads/all", &[], None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(downloads.cleared_all.load(Ordering::SeqCst));

    // SSE progreso done
    cache.progress.lock().unwrap().insert(
        "sse_done_vid".into(),
        Progress {
            status: "done".into(),
            progress: 100.0,
            ..Progress::default()
        },
    );
    let (status, headers, body) = send_request(
        &router,
        Method::GET,
        "/download/progress/sse_done_vid",
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(headers[header::CONTENT_TYPE]
        .to_str()
        .unwrap()
        .starts_with("text/event-stream"));
    assert_eq!(headers[header::CACHE_CONTROL], "no-cache");
    let text = String::from_utf8(body.to_vec()).unwrap();
    assert_eq!(text.matches("data:").count(), 1);
    assert!(text.contains("\"status\":\"done\""));

    // SSE progreso error
    cache.progress.lock().unwrap().insert(
        "sse_err_vid".into(),
        Progress {
            status: "error".into(),
            progress: 50.0,
            error: Some("Failed".into()),
            ..Progress::default()
        },
    );
    let (status, _, body) = send_request(
        &router,
        Method::GET,
        "/download/progress/sse_err_vid",
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let text = String::from_utf8(body.to_vec()).unwrap();
    assert_eq!(text.matches("data:").count(), 1);
    assert!(text.contains("\"status\":\"error\""));
    assert!(text.contains("Failed"));

    // SSE álbum done
    cache.progress.lock().unwrap().insert(
        "album:MPREb_prog".into(),
        Progress {
            status: "done".into(),
            progress: 100.0,
            done: Some(3),
            total: Some(3),
            errors: Some(0),
            ..Progress::default()
        },
    );
    let (status, headers, body) = send_request(
        &router,
        Method::GET,
        "/download/progress/album/MPREb_prog",
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(headers[header::CONTENT_TYPE]
        .to_str()
        .unwrap()
        .starts_with("text/event-stream"));
    let text = String::from_utf8(body.to_vec()).unwrap();
    assert_eq!(text.matches("data:").count(), 1);
    assert!(text.contains("\"status\":\"done\""));
    assert!(text.contains("\"total\":3"));
}

#[cfg(unix)]
#[tokio::test]
async fn descarga_usa_cookies_txt_primero_y_reintenta_itag18() {
    let (_dir, config) = test_config();
    write_fake_qjs(&config);
    let args_log = config.data_dir.join("yt_retry.log");
    let script = format!(
        r#"printf '%s\n' '===' "$@" >> {args}
fmt=""
prev=""
for a in "$@"; do
  if [ "$prev" = "-f" ]; then fmt="$a"; fi
  prev="$a"
done
if [ "$fmt" != "18/best" ]; then
  printf 'ERROR: formato no disponible\n' >&2
  exit 1
fi
url=""
for a in "$@"; do url="$a"; done
vid="${{url##*v=}}"
out=""
prev=""
for a in "$@"; do
  if [ "$prev" = "-o" ]; then out="$a"; fi
  prev="$a"
done
outdir=$(dirname "$out")
mkdir -p "$outdir"
file="$outdir/$vid.webm"
printf 'fuente' > "$file"
printf 'OWMETA:18|96.0|aac\n'
printf 'OWFILE:%s\n' "$file"
exit 0
"#,
        args = sh_quote(&args_log.to_string_lossy())
    );
    write_fake_ytdlp(&config, &script);
    let ff_log = config.data_dir.join("ff_retry.log");
    write_fake_ffmpeg(&config, &ffmpeg_script(&ff_log, false));
    std::fs::write(
        &config.cookies_file,
        "# Netscape HTTP Cookie File\n.youtube.com\tTRUE\t/\tTRUE\t4102444800\tSID\tabc\n",
    )
    .unwrap();

    let cache = Arc::new(MockCache::new());
    let db = Arc::new(MockDatabase::new());
    let state = downloads_state(
        config.clone(),
        Arc::clone(&cache),
        Arc::clone(&db),
        Arc::new(MockCookies::none()),
        Arc::new(MockLyrics::failing()),
    );
    let manager = DownloadsManager::new(state.registry.clone());
    manager
        .do_download(DownloadRequest {
            video_id: "retrycookies1".into(),
            title: "Retry".into(),
            artist: "Art".into(),
            ..DownloadRequest::default()
        })
        .await;

    let p = cache
        .progress
        .lock()
        .unwrap()
        .get("retrycookies1")
        .cloned()
        .unwrap();
    assert_eq!(p.status, "done", "progreso: {p:?}");
    assert!(config.music_dir.join("retrycookies1.mp3").is_file());

    let texto = std::fs::read_to_string(&args_log).unwrap();
    let bloques: Vec<&str> = texto
        .split("===")
        .filter(|b| !b.trim().is_empty())
        .collect();
    assert_eq!(
        bloques.len(),
        3,
        "3 intentos: cookies, sin cookies, itag 18"
    );
    assert!(bloques[0].contains("--cookies"));
    assert!(bloques[0].contains("-f\nbestaudio/best"));
    assert!(!bloques[1].contains("--cookies"));
    assert!(bloques[1].contains("-f\nbestaudio/best"));
    assert!(!bloques[2].contains("--cookies"));
    assert!(bloques[2].contains("-f\n18/best"));
}

#[tokio::test]
async fn sse_timeout_cierra_con_error_explicito() {
    let cache = Arc::new(MockCache::new());
    cache.progress.lock().unwrap().insert(
        "hang_vid".into(),
        Progress {
            status: "downloading".into(),
            progress: 10.0,
            ..Progress::default()
        },
    );
    let resp = progress_sse_response(
        cache as Arc<dyn openwave_backend::contracts::CacheService>,
        "hang_vid".into(),
        false,
        0.0,
        SSE_POLL_INTERVAL,
    );
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let text = String::from_utf8(bytes.to_vec()).unwrap();
    assert!(text.contains("\"status\":\"downloading\""));
    assert!(text.contains("\"error\":\"timeout\""));
    assert_eq!(text.matches("data:").count(), 2);
}
