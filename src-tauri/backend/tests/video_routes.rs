mod common;
mod video_mocks;

use std::sync::Arc;
use std::time::Duration;

use axum::http::{header, HeaderMap, Method, StatusCode};
use axum::Router;
use bytes::Bytes;
use serde_json::json;
use video_mocks::*;

use openwave_backend::build_router;
use openwave_backend::config::AppConfig;
use openwave_backend::contracts::{CachedVideo, Progress, VideoClearResult};
use openwave_backend::state::AppState;

#[allow(dead_code)]
struct RouteCtx {
    dir: tempfile::TempDir,
    config: AppConfig,
    cache: Arc<MockCache>,
    db: Arc<MockDb>,
    bg: Arc<MockBg>,
    router: Router,
}

impl RouteCtx {
    fn new() -> Self {
        Self::build(MockBg::new(), MockDb::new())
    }

    fn build(bg: MockBg, db: MockDb) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let config = AppConfig::for_test_dir(dir.path().to_path_buf(), 8765);
        let cache = Arc::new(MockCache::new());
        let db = Arc::new(db);
        let bg = Arc::new(bg);
        let state = AppState::builder(config.clone())
            .with_cache(cache.clone() as Arc<dyn openwave_backend::contracts::CacheService>)
            .with_database(db.clone() as Arc<dyn openwave_backend::contracts::DatabaseService>)
            .with_video_background(
                bg.clone() as Arc<dyn openwave_backend::contracts::VideoBackgroundService>
            )
            .build()
            .unwrap();
        let router = build_router(state);
        Self {
            dir,
            config,
            cache,
            db,
            bg,
            router,
        }
    }

    async fn send(
        &self,
        method: Method,
        uri: &str,
        headers: &[(&str, &str)],
        body: Option<&str>,
    ) -> (StatusCode, HeaderMap, Bytes) {
        common::send(&self.router, method, uri, headers, body).await
    }

    async fn get(&self, uri: &str) -> (StatusCode, HeaderMap, Bytes) {
        self.send(Method::GET, uri, &[], None).await
    }

    async fn post(&self, uri: &str) -> (StatusCode, HeaderMap, Bytes) {
        self.send(Method::POST, uri, &[], None).await
    }

    async fn delete(&self, uri: &str) -> (StatusCode, HeaderMap, Bytes) {
        self.send(Method::DELETE, uri, &[], None).await
    }

    async fn esperar_prepare(&self, n: usize) -> Vec<(String, bool, Option<u32>)> {
        for _ in 0..200 {
            if self.bg.prepare_calls().len() >= n {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        self.bg.prepare_calls()
    }
}

fn estado_real() -> (
    tempfile::TempDir,
    AppConfig,
    Arc<MockDb>,
    Arc<MockCache>,
    Router,
) {
    let dir = tempfile::tempdir().unwrap();
    let config = AppConfig::for_test_dir(dir.path().to_path_buf(), 8765);
    let db = Arc::new(MockDb::new());
    let cache = Arc::new(MockCache::new());
    let state = AppState::builder(config.clone())
        .with_database(db.clone() as Arc<dyn openwave_backend::contracts::DatabaseService>)
        .with_cache(cache.clone() as Arc<dyn openwave_backend::contracts::CacheService>)
        .build()
        .unwrap();
    let router = build_router(state);
    (dir, config, db, cache, router)
}

#[tokio::test]
async fn status_no_preparado_sin_videoclip_y_en_curso() {
    let ctx = RouteCtx::new();
    let (status, _, body) = ctx.get("/video/status/abc123").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        common::json_body(&body),
        json!({"prepared": false, "sin_videoclip": false})
    );

    *ctx.bg.sin_videoclip.lock().unwrap() = true;
    let (_, _, body) = ctx.get("/video/status/abc123").await;
    assert_eq!(common::json_body(&body)["sin_videoclip"], true);

    let antes = ctx
        .bg
        .sin_videoclip_calls
        .load(std::sync::atomic::Ordering::SeqCst);
    let (_, _, body) = ctx.get("/video/status/abc123?oficial=0").await;
    assert_eq!(common::json_body(&body)["sin_videoclip"], false);
    assert_eq!(
        ctx.bg
            .sin_videoclip_calls
            .load(std::sync::atomic::Ordering::SeqCst),
        antes,
        "oficial=0 no debe consultar sin_videoclip"
    );

    ctx.cache.set_video_now(
        "en_curso_status",
        Progress {
            status: "muxing".to_string(),
            progress: 75.0,
            ..Progress::default()
        },
    );
    let (_, _, body) = ctx.get("/video/status/en_curso_status").await;
    let data = common::json_body(&body);
    assert_eq!(data["preparing"], true);
    assert_eq!(data["progress"], 75);

    let (status, _, body) = ctx.get("/video/status/bad..id").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(common::json_body(&body)["code"], "E-REQ-01");
}

#[tokio::test]
async fn status_preparado_desfase_y_max_alto() {
    let ctx = RouteCtx::new();
    *ctx.bg.sufficient.lock().unwrap() = true;
    *ctx.bg.sin_videoclip.lock().unwrap() = true;
    let (_, _, body) = ctx.get("/video/status/status_vid").await;
    let data = common::json_body(&body);
    assert_eq!(data, json!({"prepared": true, "desfase": 0.0}));
    assert!(data.get("sin_videoclip").is_none());

    *ctx.bg.desfase.lock().unwrap() = 25.8;
    let (_, _, body) = ctx.get("/video/status/status_des?max_alto=2160").await;
    assert_eq!(
        common::json_body(&body),
        json!({"prepared": true, "desfase": 25.8})
    );
    {
        let args = ctx.bg.quality_args.lock().unwrap();
        assert_eq!(
            args.last().unwrap(),
            &("status_des".to_string(), Some(2160))
        );
    }

    // Sin preparar, max_alto llega al servicio.
    *ctx.bg.sufficient.lock().unwrap() = false;
    *ctx.bg.sin_videoclip.lock().unwrap() = false;
    let (_, _, body) = ctx.get("/video/status/status_4k?max_alto=2160").await;
    assert_eq!(
        common::json_body(&body),
        json!({"prepared": false, "sin_videoclip": false})
    );
    let args = ctx.bg.quality_args.lock().unwrap();
    assert_eq!(args.last().unwrap(), &("status_4k".to_string(), Some(2160)));
}

#[tokio::test]
async fn video_file_rangos_mime_y_404() {
    let ctx = RouteCtx::new();
    let (status, _, body) = ctx.get("/video/file/nope_vid").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(common::json_body(&body)["code"], "E-REQ-03");

    let p = ctx.dir.path().join("full_vid.mp4");
    std::fs::write(&p, b"0123456789").unwrap();
    *ctx.bg.output.lock().unwrap() = Some(p.clone());

    let (status, headers, body) = ctx.get("/video/file/full_vid").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(&body[..], b"0123456789");
    assert_eq!(
        headers
            .get(header::ACCEPT_RANGES)
            .unwrap()
            .to_str()
            .unwrap(),
        "bytes"
    );

    let (status, headers, body) = ctx
        .send(
            Method::GET,
            "/video/file/full_vid",
            &[("Accept-Encoding", "gzip"), ("Range", "bytes=0-4")],
            None,
        )
        .await;
    assert_eq!(status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(&body[..], b"01234");
    assert_eq!(headers.get(header::CONTENT_LENGTH).unwrap(), "5");
    assert!(headers.get(header::CONTENT_ENCODING).is_none());

    let (status, headers, body) = ctx
        .send(
            Method::GET,
            "/video/file/full_vid",
            &[("Range", "bytes=0-3")],
            None,
        )
        .await;
    assert_eq!(status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(&body[..], b"0123");
    assert_eq!(
        headers
            .get(header::CONTENT_RANGE)
            .unwrap()
            .to_str()
            .unwrap(),
        "bytes 0-3/10"
    );

    let webm = ctx.dir.path().join("webm_vid.webm");
    std::fs::write(&webm, b"webm-bytes").unwrap();
    *ctx.bg.output.lock().unwrap() = Some(webm);
    let (status, headers, body) = ctx.get("/video/file/webm_vid").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(&body[..], b"webm-bytes");
    assert!(headers
        .get(header::CONTENT_TYPE)
        .unwrap()
        .to_str()
        .unwrap()
        .starts_with("video/webm"));
}

#[tokio::test]
async fn prepare_lanza_already_en_curso_y_argumentos() {
    let ctx = RouteCtx::new();
    let (status, _, body) = ctx.post("/video/prepare/prep_vid").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(common::json_body(&body)["ok"], true);
    let calls = ctx.esperar_prepare(1).await;
    assert_eq!(calls[0], ("prep_vid".to_string(), true, None));

    // Si ya está preparado responde already y marca done para el SSE.
    let ctx = RouteCtx::new();
    *ctx.bg.sufficient.lock().unwrap() = true;
    *ctx.bg.desfase.lock().unwrap() = 1.5;
    let (_, _, body) = ctx.post("/video/prepare/ya_vid").await;
    let data = common::json_body(&body);
    assert_eq!(data["already"], true);
    assert!(ctx.bg.prepare_calls().is_empty());
    let p = ctx.cache.get_video_now("ya_vid").unwrap();
    assert_eq!(p.status, "done");
    assert_eq!(p.progress, 100.0);
    assert_eq!(p.desfase, Some(1.5));

    // En curso no relanza ni pisa el avance.
    let ctx = RouteCtx::new();
    ctx.cache.set_video_now(
        "en_curso_vid",
        Progress {
            status: "downloading".to_string(),
            progress: 10.0,
            ..Progress::default()
        },
    );
    let (_, _, body) = ctx.post("/video/prepare/en_curso_vid").await;
    assert_eq!(common::json_body(&body)["already"], true);
    assert!(ctx.bg.prepare_calls().is_empty());
    assert_eq!(
        ctx.cache.get_video_now("en_curso_vid").unwrap().progress,
        10.0
    );

    // Relanza si la calidad no alcanza y limpia el estado anterior.
    let ctx = RouteCtx::new();
    ctx.cache.set_video_now(
        "stale_vid",
        Progress {
            status: "error".to_string(),
            progress: 40.0,
            error: Some("viejo".to_string()),
            ..Progress::default()
        },
    );
    let (status, _, body) = ctx.post("/video/prepare/stale_vid").await;
    assert_eq!(status, StatusCode::OK);
    assert!(common::json_body(&body).get("already").is_none());
    let p = ctx.cache.get_video_now("stale_vid").unwrap();
    assert_eq!(p.status, "downloading");
    assert_eq!(p.progress, 0.0);
    assert_eq!(p.error, None);

    let ctx = RouteCtx::new();
    let (status, _, _) = ctx.post("/video/prepare/up_vid?max_alto=2160").await;
    assert_eq!(status, StatusCode::OK);
    let calls = ctx.esperar_prepare(1).await;
    assert_eq!(calls[0], ("up_vid".to_string(), true, Some(2160)));

    let ctx = RouteCtx::new();
    let (_, _, _) = ctx.post("/video/prepare/of_vid?oficial=0").await;
    let calls = ctx.esperar_prepare(1).await;
    assert_eq!(calls[0], ("of_vid".to_string(), false, None));

    let ctx = RouteCtx::new();
    let (_, _, _) = ctx.post("/video/prepare/def_vid").await;
    let calls = ctx.esperar_prepare(1).await;
    assert_eq!(calls[0], ("def_vid".to_string(), true, None));

    let (status, _, body) = ctx.post("/video/prepare/bad..id").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(common::json_body(&body)["code"], "E-REQ-01");
}

#[tokio::test]
async fn delete_video_y_clear_videos_en_rutas() {
    let ctx = RouteCtx::new();
    ctx.cache.set_video_now(
        "del_route",
        Progress {
            status: "done".to_string(),
            progress: 100.0,
            ..Progress::default()
        },
    );
    let (status, _, body) = ctx.delete("/video/del_route").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(common::json_body(&body)["ok"], true);
    assert!(ctx
        .bg
        .delete_calls
        .lock()
        .unwrap()
        .contains(&"del_route".to_string()));
    assert!(ctx
        .cache
        .cleared
        .lock()
        .unwrap()
        .contains(&Some("del_route".to_string())));

    *ctx.bg.clear_result.lock().unwrap() = VideoClearResult { n: 3, bytes: 15 };
    let (status, _, body) = ctx.delete("/videos").await;
    assert_eq!(status, StatusCode::OK);
    let data = common::json_body(&body);
    assert_eq!(data, json!({"ok": true, "n": 3, "bytes": 15}));
    assert!(ctx.cache.cleared.lock().unwrap().contains(&None));

    let (status, _, body) = ctx.delete("/video/bad..id").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(common::json_body(&body)["code"], "E-REQ-01");
}

#[tokio::test]
async fn list_videos_json_con_metadata_y_calidad() {
    let ctx = RouteCtx::new();
    *ctx.bg.videos.lock().unwrap() = vec![CachedVideo {
        video_id: "list_cache".to_string(),
        size: 123,
        date: 1_700_000_000,
        quality: Some(1080),
    }];
    ctx.db.metadata.lock().unwrap().insert(
        "list_cache".to_string(),
        ("Canción de prueba".to_string(), "Grupo X".to_string()),
    );
    let (status, _, body) = ctx.get("/videos").await;
    assert_eq!(status, StatusCode::OK);
    let data = common::json_body(&body);
    let entrada = &data["videos"][0];
    assert_eq!(entrada["videoId"], "list_cache");
    assert_eq!(entrada["size"], 123);
    assert_eq!(entrada["quality"], 1080);
    assert_eq!(entrada["date"], 1_700_000_000);
    assert_eq!(entrada["title"], "Canción de prueba");
    assert_eq!(entrada["artist"], "Grupo X");
    assert_eq!(data["total"], 123);
    assert!(data["limit"].as_u64().unwrap() > 0);
}

#[tokio::test]
async fn sse_emite_estados_y_no_se_comprime() {
    let ctx = RouteCtx::new();
    ctx.cache.set_video_now(
        "prog_vid",
        Progress {
            status: "done".to_string(),
            progress: 100.0,
            ..Progress::default()
        },
    );
    let (status, headers, body) = ctx.get("/video/progress/prog_vid").await;
    assert_eq!(status, StatusCode::OK);
    assert!(headers
        .get(header::CONTENT_TYPE)
        .unwrap()
        .to_str()
        .unwrap()
        .starts_with("text/event-stream"));
    let texto = String::from_utf8_lossy(&body);
    assert_eq!(texto.matches("data:").count(), 1);
    assert!(texto.contains("done"));

    ctx.cache.set_video_now(
        "err_vid",
        Progress {
            status: "error".to_string(),
            progress: 0.0,
            error: Some("sin ffmpeg".to_string()),
            ..Progress::default()
        },
    );
    let (_, _, body) = ctx.get("/video/progress/err_vid").await;
    let texto = String::from_utf8_lossy(&body);
    assert!(texto.contains("sin ffmpeg"));
    assert_eq!(texto.matches("data:").count(), 1);

    ctx.cache.set_video_now(
        "sv_vid",
        Progress {
            status: "sin_video".to_string(),
            progress: 100.0,
            ..Progress::default()
        },
    );
    let (_, _, body) = ctx.get("/video/progress/sv_vid").await;
    let texto = String::from_utf8_lossy(&body);
    assert!(texto.contains("sin_video"));
    assert_eq!(texto.matches("data:").count(), 1);

    let (_, _, body) = ctx.get("/video/progress/nunca_vid").await;
    let texto = String::from_utf8_lossy(&body);
    assert_eq!(texto.matches("data:").count(), 1);
    assert!(texto.contains("not_started"));

    ctx.cache.set_video_now(
        "gz_vid",
        Progress {
            status: "done".to_string(),
            progress: 100.0,
            ..Progress::default()
        },
    );
    let (_, headers, body) = ctx
        .send(
            Method::GET,
            "/video/progress/gz_vid",
            &[("Accept-Encoding", "gzip")],
            None,
        )
        .await;
    assert_eq!(
        headers
            .get(header::CONTENT_ENCODING)
            .unwrap()
            .to_str()
            .unwrap(),
        "identity"
    );
    assert!(String::from_utf8_lossy(&body).contains("done"));

    let (status, _, body) = ctx.get("/video/progress/bad..id").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(common::json_body(&body)["code"], "E-REQ-01");
}

#[tokio::test]
async fn rutas_con_gestor_real_listado_fichero_y_borrado() {
    let (_dir, config, db, cache, router) = estado_real();
    let vid = "list_cache";
    let p = config.video_dir.join(format!("{vid}.mp4"));
    std::fs::write(&p, vec![b'x'; 123]).unwrap();
    std::fs::write(
        config.video_dir.join(format!("{vid}.calidad")),
        "medida=1920x1080",
    )
    .unwrap();
    db.metadata.lock().unwrap().insert(
        vid.to_string(),
        ("Canción de prueba".to_string(), "Grupo X".to_string()),
    );
    db.seed_clip(vid, Some("clip"), Some(0), Some(25.8));

    let (status, _, body) = common::send(&router, Method::GET, "/videos", &[], None).await;
    assert_eq!(status, StatusCode::OK);
    let data = common::json_body(&body);
    let entrada = data["videos"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["videoId"] == vid)
        .unwrap();
    assert_eq!(entrada["size"], 123);
    assert_eq!(entrada["quality"], 1080);
    assert_eq!(entrada["title"], "Canción de prueba");
    assert_eq!(entrada["artist"], "Grupo X");
    assert!(data["total"].as_u64().unwrap() >= 123);
    assert!(data["limit"].as_u64().unwrap() > 0);

    // Estado preparado con desfase guardado.
    let (status, _, body) = common::send(
        &router,
        Method::GET,
        &format!("/video/status/{vid}?max_alto=1080"),
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        common::json_body(&body),
        json!({"prepared": true, "desfase": 25.8})
    );

    // Fichero con Range.
    let (status, _, body) = common::send(
        &router,
        Method::GET,
        &format!("/video/file/{vid}"),
        &[("Range", "bytes=0-2")],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(&body[..], b"xxx");

    // Borrado individual.
    let (status, _, body) =
        common::send(&router, Method::DELETE, &format!("/video/{vid}"), &[], None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(common::json_body(&body)["ok"], true);
    assert!(!p.exists());
    assert!(!config.video_dir.join(format!("{vid}.calidad")).exists());
    assert!(cache
        .cleared
        .lock()
        .unwrap()
        .contains(&Some(vid.to_string())));
    assert!(db.delete_calls.lock().unwrap().contains(&vid.to_string()));

    // Vaciar caché.
    let a = config.video_dir.join("vac_a.mp4");
    let b = config.video_dir.join("vac_b.webm");
    std::fs::write(&a, b"a".repeat(10)).unwrap();
    std::fs::write(&b, b"b".repeat(5)).unwrap();
    std::fs::write(config.video_dir.join("vac_a.calidad"), "medida=720").unwrap();
    db.seed_clip("sin_clip_cache", None, None, None);
    let (status, _, body) = common::send(&router, Method::DELETE, "/videos", &[], None).await;
    assert_eq!(status, StatusCode::OK);
    let data = common::json_body(&body);
    assert_eq!(data["ok"], true);
    assert!(data["n"].as_u64().unwrap() >= 3);
    assert!(data["bytes"].as_u64().unwrap() >= 15);
    assert!(!a.exists());
    assert!(!b.exists());
    assert!(!config.video_dir.join("vac_a.calidad").exists());
    assert!(db.clips.lock().unwrap().is_empty());
}
