mod video_mocks;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use video_mocks::*;

use openwave_backend::config::AppConfig;
use openwave_backend::contracts::{DatabaseService, Progress, VideoBackgroundService};
use openwave_backend::security::AppError;
use openwave_backend::state::AppState;
use openwave_backend::video_background::{
    calidad_guardada, cap_alto, escaleras, ruta_salida, ruta_video, CancelToken, DownloadAttempt,
    MediaProgressEvent, ProcessMediaBackend, ProgressCallback, VideoBackgroundManager,
    VideoMediaBackend, ALTO_DEFECTO, BOT_MARKERS, IPV4_FORZADA,
};

#[allow(dead_code)]
struct Ctx {
    dir: tempfile::TempDir,
    config: AppConfig,
    state: AppState,
    db: Arc<MockDb>,
    cache: Arc<MockCache>,
    cookies: Arc<MockCookies>,
    videoclip: Arc<MockVideoclip>,
    desfase: Arc<MockDesfase>,
    media: Arc<MockMedia>,
    manager: Arc<VideoBackgroundManager>,
}

impl Ctx {
    fn new() -> Self {
        Self::build(
            MockMedia::new(),
            MockCookies::new(),
            MockVideoclip::identity(),
            MockDesfase::new(Some(0.0)),
            MockDb::new(),
            None,
        )
    }

    fn build(
        media: MockMedia,
        cookies: MockCookies,
        videoclip: MockVideoclip,
        desfase: MockDesfase,
        db: MockDb,
        ajustar: Option<fn(&mut AppConfig)>,
    ) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let mut config = AppConfig::for_test_dir(dir.path().to_path_buf(), 8765);
        if let Some(ajustar) = ajustar {
            ajustar(&mut config);
        }
        let db = Arc::new(db);
        let cache = Arc::new(MockCache::new());
        let cookies = Arc::new(cookies);
        let videoclip = Arc::new(videoclip);
        let desfase = Arc::new(desfase);
        let state = AppState::builder(config.clone())
            .with_database(db.clone() as Arc<dyn openwave_backend::contracts::DatabaseService>)
            .with_cache(cache.clone() as Arc<dyn openwave_backend::contracts::CacheService>)
            .with_cookies(cookies.clone() as Arc<dyn openwave_backend::contracts::CookiesService>)
            .with_videoclip(
                videoclip.clone() as Arc<dyn openwave_backend::contracts::VideoClipResolver>
            )
            .with_desfase(desfase.clone() as Arc<dyn openwave_backend::contracts::DesfaseService>)
            .build()
            .unwrap();
        let media = Arc::new(media);
        let manager = Arc::new(VideoBackgroundManager::with_media(
            Arc::clone(&state.registry),
            media.clone() as Arc<dyn VideoMediaBackend>,
        ));
        Self {
            dir,
            config,
            state,
            db,
            cache,
            cookies,
            videoclip,
            desfase,
            media,
            manager,
        }
    }

    fn output(&self, id: &str) -> Option<PathBuf> {
        ruta_salida(&self.config, id)
    }

    fn temporales(&self, id: &str) -> Vec<String> {
        let prefijo = format!("{id}.try");
        std::fs::read_dir(&self.config.video_dir)
            .map(|rd| {
                rd.flatten()
                    .filter_map(|e| e.file_name().into_string().ok())
                    .filter(|n| n.starts_with(&prefijo))
                    .collect()
            })
            .unwrap_or_default()
    }
}

fn set_mtime(path: &Path, tiempo: SystemTime) {
    let f = std::fs::OpenOptions::new().write(true).open(path).unwrap();
    f.set_modified(tiempo).unwrap();
}

fn envejecer(path: &Path) {
    set_mtime(path, SystemTime::now() - Duration::from_secs(3 * 3600));
}

fn progreso(ctx: &Ctx, id: &str) -> Progress {
    ctx.cache.get_video_now(id).expect("progreso")
}

#[tokio::test]
async fn paths_e_idempotencia() {
    let ctx = Ctx::new();
    assert_eq!(
        ruta_video(&ctx.config, "abcdefghijk"),
        ctx.config.video_dir.join("abcdefghijk.mp4")
    );
    assert_eq!(ruta_salida(&ctx.config, "abcdefghijk"), None);
    assert!(!ctx.manager.is_prepared("abcdefghijk").await.unwrap());

    let p = ctx.config.video_dir.join("zzzzzzzzzz.mp4");
    std::fs::write(&p, b"x").unwrap();
    assert_eq!(
        ctx.manager.output_path("zzzzzzzzzz").await.unwrap(),
        Some(p.clone())
    );
    assert!(ctx.manager.is_prepared("zzzzzzzzzz").await.unwrap());
    std::fs::remove_file(p).unwrap();

    let w = ctx.config.video_dir.join("yyyyyyyyyyy.webm");
    std::fs::write(&w, b"x").unwrap();
    assert_eq!(
        ctx.manager.output_path("yyyyyyyyyyy").await.unwrap(),
        Some(w.clone())
    );
    std::fs::remove_file(w).unwrap();
}

#[tokio::test]
async fn descarga_muxa_y_marca_done() {
    let ctx = Ctx::new();
    ctx.manager
        .prepare_video("abc123", true, None)
        .await
        .unwrap();
    let p = progreso(&ctx, "abc123");
    assert_eq!(p.status, "done");
    assert_eq!(p.progress, 100.0);
    assert_eq!(p.desfase, Some(0.0));
    assert!(ctx.output("abc123").is_some());
    assert_eq!(
        ctx.media.urls(),
        vec!["https://www.youtube.com/watch?v=abc123"]
    );
    let attempts = ctx.media.attempts();
    assert_eq!(attempts.len(), 1);
    assert_eq!(attempts[0].player_client.as_deref(), Some("web_embedded"));
    assert!(ctx.temporales("abc123").is_empty());
}

#[tokio::test]
async fn idempotente_si_ya_preparado() {
    let ctx = Ctx::new();
    let p = ctx.config.video_dir.join("prep_id.mp4");
    std::fs::write(&p, b"x").unwrap();
    ctx.manager
        .prepare_video("prep_id", true, None)
        .await
        .unwrap();
    assert_eq!(progreso(&ctx, "prep_id").status, "done");
    assert!(p.exists());
    assert!(
        ctx.media.attempts().is_empty(),
        "no debe descargarse otra vez"
    );
}

#[tokio::test]
async fn error_queda_registrado() {
    let media = MockMedia::new().with_download_video(|_, _, _, _, _| {
        Err(AppError::internal("formato limitado sin PO token"))
    });
    let ctx = Ctx::build(
        media,
        MockCookies::new(),
        MockVideoclip::identity(),
        MockDesfase::new(Some(0.0)),
        MockDb::new(),
        None,
    );
    ctx.manager
        .prepare_video("fail_id", true, None)
        .await
        .unwrap();
    let p = progreso(&ctx, "fail_id");
    assert_eq!(p.status, "error");
    assert!(p
        .error
        .as_deref()
        .unwrap_or("")
        .contains("formato limitado"));
    assert!(ctx.output("fail_id").is_none());
}

#[tokio::test]
async fn cookies_txt_es_el_primer_intento_y_navegadores_al_final() {
    let cookies = MockCookies::new().with_cookie_file(PathBuf::from("/tmp/ck.txt"));
    let ctx = Ctx::build(
        MockMedia::new(),
        cookies,
        MockVideoclip::identity(),
        MockDesfase::new(Some(0.0)),
        MockDb::new(),
        None,
    );
    ctx.manager
        .prepare_video("ckfile", true, None)
        .await
        .unwrap();
    let attempts = ctx.media.attempts();
    assert_eq!(attempts[0].cookie_file, Some(PathBuf::from("/tmp/ck.txt")));
    assert_eq!(attempts[0].player_client, None);

    let cookies = MockCookies::new().with_browsers(&["chrome", "firefox"]);
    let media = MockMedia::new().with_download_video(|_, attempt, out, _, progress| {
        if attempt.browser.is_none() {
            return Err(AppError::internal("403 sin cookies"));
        }
        let path = PathBuf::from(out.to_string_lossy().replace("%(ext)s", "mp4"));
        std::fs::write(path, b"ok").unwrap();
        progress(MediaProgressEvent::Finished);
        Ok(())
    });
    let ctx = Ctx::build(
        media,
        cookies,
        MockVideoclip::identity(),
        MockDesfase::new(Some(0.0)),
        MockDb::new(),
        None,
    );
    ctx.manager
        .prepare_video("cknav", true, None)
        .await
        .unwrap();
    assert_eq!(progreso(&ctx, "cknav").status, "done");
    let attempts = ctx.media.attempts();
    assert_eq!(attempts.len(), 5);
    assert_eq!(attempts[0].browser, None);
    assert_eq!(attempts[4].browser.as_deref(), Some("chrome"));
}

#[tokio::test]
async fn conserva_el_clip_si_falla_la_redescarga() {
    let media = MockMedia::new()
        .with_download_video(|_, _, _, _, _| Err(AppError::internal("403 Forbidden")));
    let ctx = Ctx::build(
        media,
        MockCookies::new().with_cookie_file(PathBuf::from("ck.txt")),
        MockVideoclip::identity(),
        MockDesfase::new(Some(0.0)),
        MockDb::new(),
        None,
    );
    let p = ctx.config.video_dir.join("keep_id.mp4");
    std::fs::write(&p, b"x").unwrap();
    std::fs::write(
        ctx.config.video_dir.join("keep_id.calidad"),
        "medida=640x360",
    )
    .unwrap();
    envejecer(&p);
    ctx.manager
        .prepare_video("keep_id", true, None)
        .await
        .unwrap();
    assert!(p.exists());
    assert_eq!(progreso(&ctx, "keep_id").status, "done");
}

#[tokio::test]
async fn se_queda_con_el_mejor_intento() {
    let media = MockMedia::new().with_probe(|path| {
        let nombre = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if nombre.contains(".try0.") {
            Some((640, 360))
        } else {
            Some((1920, 1080))
        }
    });
    let ctx = Ctx::build(
        media,
        MockCookies::new(),
        MockVideoclip::identity(),
        MockDesfase::new(Some(0.0)),
        MockDb::new(),
        None,
    );
    ctx.manager
        .prepare_video("mejor_id", true, None)
        .await
        .unwrap();
    assert_eq!(calidad_guardada(&ctx.config, "mejor_id"), Some(1080));
    assert!(ctx.temporales("mejor_id").is_empty());
    assert!(ctx.media.attempts().len() >= 2);
}

#[tokio::test]
async fn repite_1080p_si_el_primero_da_403() {
    let llamadas = Arc::new(AtomicUsize::new(0));
    let llamadas_clon = Arc::clone(&llamadas);
    let media = MockMedia::new()
        .with_download_video(move |_, _, out, _, progress| {
            let n = llamadas_clon.fetch_add(1, Ordering::SeqCst);
            if n < 2 {
                return Err(AppError::internal("HTTP Error 403: Forbidden"));
            }
            let contenido: &[u8] = if n <= 3 { b"360" } else { b"1080" };
            let path = PathBuf::from(out.to_string_lossy().replace("%(ext)s", "mp4"));
            std::fs::write(path, contenido).unwrap();
            progress(MediaProgressEvent::Finished);
            Ok(())
        })
        .with_probe(probe_por_contenido());
    let ctx = Ctx::build(
        media,
        MockCookies::new(),
        MockVideoclip::identity(),
        MockDesfase::new(Some(0.0)),
        MockDb::new(),
        None,
    );
    ctx.manager
        .prepare_video("repi_id", true, None)
        .await
        .unwrap();
    assert_eq!(progreso(&ctx, "repi_id").status, "done");
    assert_eq!(calidad_guardada(&ctx.config, "repi_id"), Some(1080));
    assert!(ctx.temporales("repi_id").is_empty());
}

#[tokio::test]
async fn repite_ipv4_cuando_youtube_bloquea_los_bots() {
    let media = MockMedia::new()
        .with_download_video(|_, attempt, out, _, progress| {
            if attempt.source_address.as_deref() != Some(IPV4_FORZADA) {
                return Err(AppError::internal(format!(
                    "[youtube] bot_id: {} You're {}",
                    BOT_MARKERS[0], BOT_MARKERS[1]
                )));
            }
            let path = PathBuf::from(out.to_string_lossy().replace("%(ext)s", "mp4"));
            std::fs::write(path, b"1080").unwrap();
            progress(MediaProgressEvent::Finished);
            Ok(())
        })
        .with_probe(probe_por_contenido());
    let ctx = Ctx::build(
        media,
        MockCookies::new(),
        MockVideoclip::identity(),
        MockDesfase::new(Some(0.0)),
        MockDb::new(),
        None,
    );
    ctx.manager
        .prepare_video("bot_id", true, None)
        .await
        .unwrap();
    assert_eq!(progreso(&ctx, "bot_id").status, "done");
    assert_eq!(calidad_guardada(&ctx.config, "bot_id"), Some(1080));
    let por_ipv4: Vec<_> = ctx
        .media
        .attempts()
        .into_iter()
        .filter(|a| a.source_address.as_deref() == Some(IPV4_FORZADA))
        .collect();
    assert_eq!(por_ipv4.len(), 1);
}

#[tokio::test]
async fn calidad_suficiente_y_sidecars() {
    let media = MockMedia::new().with_probe(|_| Some((1280, 720)));
    let ctx = Ctx::build(
        media,
        MockCookies::new(),
        MockVideoclip::identity(),
        MockDesfase::new(Some(0.0)),
        MockDb::new(),
        None,
    );
    assert!(!ctx
        .manager
        .quality_sufficient("cal_nada", Some(2160))
        .await
        .unwrap());

    let p = ctx.config.video_dir.join("cal_viejo.mp4");
    std::fs::write(&p, b"x").unwrap();
    envejecer(&p);
    assert!(!ctx
        .manager
        .quality_sufficient("cal_viejo", None)
        .await
        .unwrap());
    assert!(ctx
        .manager
        .quality_sufficient("cal_viejo", Some(720))
        .await
        .unwrap());
    assert!(!ctx
        .manager
        .quality_sufficient("cal_viejo", Some(1080))
        .await
        .unwrap());
    assert!(!ctx
        .manager
        .quality_sufficient("cal_viejo", Some(2160))
        .await
        .unwrap());
    assert_eq!(calidad_guardada(&ctx.config, "cal_viejo"), Some(720));

    // Sin medición posible cae al criterio de 1080p y el reloj anti-bucle.
    let media = MockMedia::new();
    let mut cookies = MockCookies::new();
    cookies.cookie_file = Mutex::new(Some(PathBuf::from("ck.txt")));
    let ctx = Ctx::build(
        media,
        cookies,
        MockVideoclip::identity(),
        MockDesfase::new(Some(0.0)),
        MockDb::new(),
        None,
    );
    let p = ctx.config.video_dir.join("cal_nof.mp4");
    std::fs::write(&p, b"x").unwrap();
    envejecer(&p);
    assert!(ctx
        .manager
        .quality_sufficient("cal_nof", None)
        .await
        .unwrap());
    assert!(!ctx
        .manager
        .quality_sufficient("cal_nof", Some(2160))
        .await
        .unwrap());
}

#[tokio::test]
async fn sidecar_es_cache_y_las_promesas_se_corrigen() {
    let llamadas = Arc::new(AtomicUsize::new(0));
    let l = Arc::clone(&llamadas);
    let media = MockMedia::new().with_probe(move |_| {
        l.fetch_add(1, Ordering::SeqCst);
        Some((1280, 720))
    });
    let ctx = Ctx::build(
        media,
        MockCookies::new(),
        MockVideoclip::identity(),
        MockDesfase::new(Some(0.0)),
        MockDb::new(),
        None,
    );
    let p = ctx.config.video_dir.join("cal_cache.mp4");
    std::fs::write(&p, b"x").unwrap();
    std::fs::write(
        ctx.config.video_dir.join("cal_cache.calidad"),
        "medida=2160",
    )
    .unwrap();
    assert!(ctx
        .manager
        .quality_sufficient("cal_cache", Some(2160))
        .await
        .unwrap());
    assert_eq!(llamadas.load(Ordering::SeqCst), 0);

    // Sidecar viejo (tope pedido sin prefijo) se vuelve a medir.
    let p = ctx.config.video_dir.join("cal_viejo_fmt.mp4");
    std::fs::write(&p, b"x").unwrap();
    std::fs::write(ctx.config.video_dir.join("cal_viejo_fmt.calidad"), "1080").unwrap();
    envejecer(&p);
    assert!(!ctx
        .manager
        .quality_sufficient("cal_viejo_fmt", Some(1080))
        .await
        .unwrap());
    assert_eq!(calidad_guardada(&ctx.config, "cal_viejo_fmt"), Some(720));

    // Promesa sin medición evita el bucle de descargas.
    let media = MockMedia::new();
    let ctx = Ctx::build(
        media,
        MockCookies::new(),
        MockVideoclip::identity(),
        MockDesfase::new(Some(0.0)),
        MockDb::new(),
        None,
    );
    let p = ctx.config.video_dir.join("cal_prom.mp4");
    std::fs::write(&p, b"x").unwrap();
    std::fs::write(ctx.config.video_dir.join("cal_prom.calidad"), "pedida=2160").unwrap();
    assert!(ctx
        .manager
        .quality_sufficient("cal_prom", Some(2160))
        .await
        .unwrap());
    assert!(ctx
        .manager
        .quality_sufficient("cal_prom", Some(720))
        .await
        .unwrap());

    // Una promesa de 1080p no tapa a una pantalla 4K si hay cookies.
    let mut cookies = MockCookies::new();
    cookies.cookie_file = Mutex::new(Some(PathBuf::from("ck.txt")));
    let ctx = Ctx::build(
        MockMedia::new(),
        cookies,
        MockVideoclip::identity(),
        MockDesfase::new(Some(0.0)),
        MockDb::new(),
        None,
    );
    let p = ctx.config.video_dir.join("cal_prom_baja.mp4");
    std::fs::write(&p, b"x").unwrap();
    std::fs::write(
        ctx.config.video_dir.join("cal_prom_baja.calidad"),
        "pedida=1080",
    )
    .unwrap();
    envejecer(&p);
    assert!(!ctx
        .manager
        .quality_sufficient("cal_prom_baja", Some(2160))
        .await
        .unwrap());
    assert!(ctx
        .manager
        .quality_sufficient("cal_prom_baja", Some(1080))
        .await
        .unwrap());
}

#[tokio::test]
async fn prepare_anota_resolucion_real_o_promesa() {
    // Si YouTube sirve 720p, se anota 720p y se vuelve a intentar con el reloj.
    let media = MockMedia::new().with_probe(|_| Some((1280, 720)));
    let ctx = Ctx::build(
        media,
        MockCookies::new(),
        MockVideoclip::identity(),
        MockDesfase::new(Some(0.0)),
        MockDb::new(),
        None,
    );
    let p = ctx.config.video_dir.join("up_recorte.mp4");
    std::fs::write(&p, b"viejo").unwrap();
    envejecer(&p);
    ctx.manager
        .prepare_video("up_recorte", true, Some(1080))
        .await
        .unwrap();
    assert_eq!(calidad_guardada(&ctx.config, "up_recorte"), Some(720));
    let out = ctx.output("up_recorte").unwrap();
    envejecer(&out);
    assert!(!ctx
        .manager
        .quality_sufficient("up_recorte", Some(1080))
        .await
        .unwrap());

    // Sin medición anota la promesa pedida=1080.
    let media = MockMedia::new();
    let ctx = Ctx::build(
        media,
        MockCookies::new(),
        MockVideoclip::identity(),
        MockDesfase::new(Some(0.0)),
        MockDb::new(),
        None,
    );
    ctx.manager
        .prepare_video("up_prom", true, Some(1080))
        .await
        .unwrap();
    assert_eq!(progreso(&ctx, "up_prom").status, "done");
    assert_eq!(calidad_guardada(&ctx.config, "up_prom"), None);
    let sidecar = std::fs::read_to_string(ctx.config.video_dir.join("up_prom.calidad")).unwrap();
    assert_eq!(sidecar, "pedida=1080");
    assert!(ctx
        .manager
        .quality_sufficient("up_prom", Some(1080))
        .await
        .unwrap());
}

#[tokio::test]
async fn prepare_redescarga_cuando_pide_mas_la_pantalla() {
    let media = MockMedia::new().with_probe(|_| Some((3840, 2160)));
    let mut cookies = MockCookies::new();
    cookies.cookie_file = Mutex::new(Some(PathBuf::from("ck.txt")));
    let ctx = Ctx::build(
        media,
        cookies,
        MockVideoclip::identity(),
        MockDesfase::new(Some(0.0)),
        MockDb::new(),
        None,
    );
    let p = ctx.config.video_dir.join("up_vid.mp4");
    std::fs::write(&p, b"viejo").unwrap();
    std::fs::write(ctx.config.video_dir.join("up_vid.calidad"), "medida=1080").unwrap();
    envejecer(&p);
    ctx.manager
        .prepare_video("up_vid", true, Some(2160))
        .await
        .unwrap();
    assert_eq!(progreso(&ctx, "up_vid").status, "done");
    let attempts = ctx.media.attempts();
    assert!(!attempts.is_empty());
    assert!(attempts[0].format.contains("height<=2160"));
    assert_eq!(calidad_guardada(&ctx.config, "up_vid"), Some(2160));
    assert!(ctx
        .manager
        .quality_sufficient("up_vid", Some(2160))
        .await
        .unwrap());
}

#[tokio::test]
async fn reloj_anti_bucle_y_letterbox_y_cookies_nuevas() {
    let media = MockMedia::new().with_probe(|_| Some((1920, 720)));
    let ctx = Ctx::build(
        media,
        MockCookies::new(),
        MockVideoclip::identity(),
        MockDesfase::new(Some(0.0)),
        MockDb::new(),
        None,
    );
    let p = ctx.config.video_dir.join("cal_reint.mp4");
    std::fs::write(&p, b"x").unwrap();
    std::fs::write(
        ctx.config.video_dir.join("cal_reint.calidad"),
        "medida=1280x720",
    )
    .unwrap();
    assert!(ctx
        .manager
        .quality_sufficient("cal_reint", Some(1080))
        .await
        .unwrap());
    envejecer(&p);
    assert!(!ctx
        .manager
        .quality_sufficient("cal_reint", Some(1080))
        .await
        .unwrap());

    let p = ctx.config.video_dir.join("cal_pan.mp4");
    std::fs::write(&p, b"x").unwrap();
    assert!(ctx
        .manager
        .quality_sufficient("cal_pan", Some(1080))
        .await
        .unwrap());
    assert!(ctx
        .manager
        .quality_sufficient("cal_pan", Some(2160))
        .await
        .unwrap());
    assert_eq!(calidad_guardada(&ctx.config, "cal_pan"), Some(720));

    let ctx_dir = tempfile::tempdir().unwrap();
    let ck = ctx_dir.path().join("cookies.txt");
    std::fs::write(&ck, "# Netscape\n").unwrap();
    let ctx = Ctx::build(
        MockMedia::new(),
        MockCookies::new().with_cookie_file(ck.clone()),
        MockVideoclip::identity(),
        MockDesfase::new(Some(0.0)),
        MockDb::new(),
        None,
    );
    let p = ctx.config.video_dir.join("cal_ck.mp4");
    std::fs::write(&p, b"x").unwrap();
    std::fs::write(
        ctx.config.video_dir.join("cal_ck.calidad"),
        "medida=1280x720",
    )
    .unwrap();
    let ahora = SystemTime::now();
    set_mtime(&p, ahora - Duration::from_secs(60));
    set_mtime(&ck, ahora);
    assert!(!ctx
        .manager
        .quality_sufficient("cal_ck", Some(1080))
        .await
        .unwrap());
    set_mtime(&ck, ahora - Duration::from_secs(120));
    assert!(ctx
        .manager
        .quality_sufficient("cal_ck", Some(1080))
        .await
        .unwrap());
}

#[tokio::test]
async fn cache_lru_listado_y_borrado() {
    let ctx = Ctx::build(
        MockMedia::new(),
        MockCookies::new(),
        MockVideoclip::identity(),
        MockDesfase::new(Some(0.0)),
        MockDb::new(),
        Some(|config| config.video_cache_max_bytes = 250),
    );
    let old = ctx.config.video_dir.join("old_vid.mp4");
    let new = ctx.config.video_dir.join("new_vid.mp4");
    std::fs::write(&old, vec![b'o'; 100]).unwrap();
    std::fs::write(&new, vec![b'n'; 200]).unwrap();
    set_mtime(
        &old,
        SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000),
    );
    set_mtime(
        &new,
        SystemTime::UNIX_EPOCH + Duration::from_secs(2_000_000),
    );
    std::fs::write(
        ctx.config.video_dir.join("old_vid.calidad"),
        "medida=1920x1080",
    )
    .unwrap();
    assert_eq!(ctx.manager.cache_size().await.unwrap(), 300);
    assert_eq!(ctx.manager.evict_if_needed().await.unwrap(), 1);
    assert!(!old.exists());
    assert!(new.exists());
    assert!(!ctx.config.video_dir.join("old_vid.calidad").exists());

    // Listado con calidad y título/artista desde la BD.
    ctx.db.metadata.lock().unwrap().insert(
        "list_cache".to_string(),
        ("Canción".to_string(), "Grupo".to_string()),
    );
    let lc = ctx.config.video_dir.join("list_cache.mp4");
    std::fs::write(&lc, b"123").unwrap();
    std::fs::write(
        ctx.config.video_dir.join("list_cache.calidad"),
        "medida=1920x1038",
    )
    .unwrap();
    let videos = ctx.manager.list_cached_videos().await.unwrap();
    let entrada = videos.iter().find(|v| v.video_id == "list_cache").unwrap();
    assert_eq!(entrada.size, 3);
    assert_eq!(entrada.quality, Some(1080));
    let ruta = ctx.db.metadata.lock().unwrap().get("list_cache").cloned();
    assert_eq!(ruta, Some(("Canción".to_string(), "Grupo".to_string())));

    // Borrado individual: final, sidecar e intermedios.
    let inter = ctx.config.video_dir.join("list_cache.f137.mp4");
    std::fs::write(&inter, b"i").unwrap();
    assert!(ctx.manager.delete_video("list_cache").await.unwrap());
    assert!(!lc.exists());
    assert!(!inter.exists());
    assert!(!ctx.config.video_dir.join("list_cache.calidad").exists());
    assert!(ctx
        .db
        .delete_calls
        .lock()
        .unwrap()
        .contains(&"list_cache".to_string()));
    assert!(!ctx.manager.delete_video("nada_por_aqui").await.unwrap());

    // Vaciar caché olvida también los «no tiene».
    ctx.db.seed_clip("sin_clip_cache", None, None, None);
    ctx.db
        .seed_clip("con_clip_cache", Some("otro_id"), None, None);
    let a = ctx.config.video_dir.join("vac_a.mp4");
    let b = ctx.config.video_dir.join("vac_b.webm");
    std::fs::write(&a, b"a").unwrap();
    std::fs::write(&b, b"b").unwrap();
    let res = ctx.manager.delete_all_videos().await.unwrap();
    assert!(res.n >= 2);
    assert!(res.bytes >= 2);
    assert!(ctx.db.clips.lock().unwrap().is_empty());
    assert!(*ctx.db.delete_all_calls.lock().unwrap() >= 1);
}

#[tokio::test]
async fn videoclip_oficial_en_prepare_y_sin_videoclip() {
    let ctx = Ctx::build(
        MockMedia::new(),
        MockCookies::new(),
        MockVideoclip::fixed(Some("clipe_ok")),
        MockDesfase::new(Some(0.0)),
        MockDb::new(),
        None,
    );
    ctx.manager
        .prepare_video("of_song", true, None)
        .await
        .unwrap();
    assert_eq!(
        ctx.media.urls(),
        vec!["https://www.youtube.com/watch?v=clipe_ok"]
    );
    assert_eq!(progreso(&ctx, "of_song").status, "done");
    assert!(ctx.output("of_song").is_some());

    let ctx = Ctx::build(
        MockMedia::new(),
        MockCookies::new(),
        MockVideoclip::fixed(None),
        MockDesfase::new(Some(0.0)),
        MockDb::new(),
        None,
    );
    ctx.manager
        .prepare_video("sv_song", true, None)
        .await
        .unwrap();
    assert_eq!(progreso(&ctx, "sv_song").status, "sin_video");
    assert_eq!(progreso(&ctx, "sv_song").progress, 100.0);
    assert!(ctx.output("sv_song").is_none());
    assert!(ctx.media.attempts().is_empty());

    let ctx = Ctx::build(
        MockMedia::new(),
        MockCookies::new(),
        MockVideoclip::failing(),
        MockDesfase::new(Some(0.0)),
        MockDb::new(),
        None,
    );
    ctx.manager
        .prepare_video("sin_of", false, None)
        .await
        .unwrap();
    assert_eq!(
        ctx.media.urls(),
        vec!["https://www.youtube.com/watch?v=sin_of"]
    );
    assert_eq!(progreso(&ctx, "sin_of").status, "done");
    assert_eq!(ctx.videoclip.call_count(), 0);
}

#[tokio::test]
async fn sin_videoclip_lee_cache_con_vigencia() {
    let ctx = Ctx::new();
    assert!(!ctx.manager.sin_videoclip("cancion_nueva").await.unwrap());
    ctx.db.seed_clip("sin_clip", None, None, None);
    assert!(ctx.manager.sin_videoclip("sin_clip").await.unwrap());
    ctx.db.age_clip("sin_clip", Duration::from_secs(3600 + 60));
    assert!(!ctx.manager.sin_videoclip("sin_clip").await.unwrap());
    ctx.db.seed_clip("con_clip", Some("otro_id"), None, None);
    ctx.db.age_clip("con_clip", Duration::from_secs(24 * 3600));
    assert!(!ctx.manager.sin_videoclip("con_clip").await.unwrap());
}

#[tokio::test]
async fn prepara_y_mide_desfase_o_conserva_video() {
    // Medición correcta: clip oficial con desajuste 30 s.
    let media = MockMedia::new().with_ffmpeg("ffmpeg-falso");
    let db = MockDb::new();
    db.seed_clip("desf_pend", Some("clip_oficial"), Some(30), None);
    let ctx = Ctx::build(
        media,
        MockCookies::new(),
        MockVideoclip::fixed(Some("clip_oficial")),
        MockDesfase::new(Some(12.5)),
        db,
        None,
    );
    let p = ctx.config.video_dir.join("desf_pend.mp4");
    std::fs::write(&p, b"video").unwrap();
    ctx.manager
        .prepare_video("desf_pend", true, None)
        .await
        .unwrap();
    let estado = progreso(&ctx, "desf_pend");
    assert_eq!(estado.status, "done");
    assert_eq!(estado.desfase, Some(12.5));
    assert_eq!(ctx.desfase.calls().len(), 1);
    let (video_path, cancion_path, ffmpeg) = ctx.desfase.calls().remove(0);
    assert_eq!(video_path, p);
    assert!(cancion_path.to_string_lossy().contains("cancion"));
    assert_eq!(ffmpeg, "ffmpeg-falso");
    assert_eq!(
        ctx.db.get_desfase_videoclip("desf_pend").await.unwrap().1,
        Some(12.5)
    );

    // Desfase no medible: se reproduce a la par y conserva el vídeo.
    let media = MockMedia::new().with_ffmpeg("ffmpeg-falso");
    let db = MockDb::new();
    db.seed_clip("desf_none", Some("clip_oficial"), Some(30), None);
    let ctx = Ctx::build(
        media,
        MockCookies::new(),
        MockVideoclip::fixed(Some("clip_oficial")),
        MockDesfase::new(None),
        db,
        None,
    );
    ctx.manager
        .prepare_video("desf_none", true, None)
        .await
        .unwrap();
    assert_eq!(progreso(&ctx, "desf_none").status, "done");
    assert_eq!(progreso(&ctx, "desf_none").desfase, Some(0.0));
    assert!(ctx.output("desf_none").is_some());
    assert!(!ctx.manager.sin_videoclip("desf_none").await.unwrap());

    // Fallo de medición: error transitorio, conserva fichero y no cachea «sin clip».
    let media = MockMedia::new().with_ffmpeg("ffmpeg-falso");
    let db = MockDb::new();
    db.seed_clip("desf_err", Some("clip_oficial"), Some(30), None);
    let ctx = Ctx::build(
        media,
        MockCookies::new(),
        MockVideoclip::fixed(Some("clip_oficial")),
        MockDesfase::failing(),
        db,
        None,
    );
    ctx.manager
        .prepare_video("desf_err", true, None)
        .await
        .unwrap();
    assert_eq!(progreso(&ctx, "desf_err").status, "error");
    assert!(ctx.output("desf_err").is_some());
    assert!(!ctx.manager.sin_videoclip("desf_err").await.unwrap());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancelacion_limpia_temporales_y_no_reintenta() {
    let media = MockMedia::new().with_download_video(|_, _, out, cancel, _| {
        let path = PathBuf::from(out.to_string_lossy().replace("%(ext)s", "mp4"));
        std::fs::write(path, b"parcial").unwrap();
        while !cancel.is_cancelled() {
            std::thread::sleep(Duration::from_millis(5));
        }
        Err(AppError::internal("cancelado"))
    });
    let ctx = Ctx::build(
        media,
        MockCookies::new(),
        MockVideoclip::identity(),
        MockDesfase::new(Some(0.0)),
        MockDb::new(),
        None,
    );
    let manager = Arc::clone(&ctx.manager);
    let tarea = tokio::spawn(async move { manager.prepare_video("cancel_id", true, None).await });
    for _ in 0..200 {
        if !ctx.media.attempts().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert!(ctx.manager.cancel_video("cancel_id"));
    tarea.await.unwrap().unwrap();
    let estado = progreso(&ctx, "cancel_id");
    assert_eq!(estado.status, "error");
    assert_eq!(estado.error.as_deref(), Some("cancelado"));
    assert!(ctx.output("cancel_id").is_none());
    assert!(ctx.temporales("cancel_id").is_empty());
    assert_eq!(ctx.media.attempts().len(), 1);
    assert!(!ctx.manager.cancel_video("cancel_id"));
}

#[test]
fn escaleras_y_topes_rapidos() {
    assert_eq!(cap_alto(None), ALTO_DEFECTO);
    let esc = escaleras(1080);
    assert!(esc.mp4.format.ends_with("/bv*+ba/b"));
}

#[cfg(unix)]
#[tokio::test]
async fn cancelar_mata_el_arbol_de_procesos() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let config = AppConfig::for_test_dir(dir.path().join("datos"), 8765);
    let script = dir.path().join("falso-yt-dlp.sh");
    let pids = dir.path().join("pids.txt");
    let contenido = format!(
        "#!/bin/sh\nsleep 30 &\necho $! > '{}'\necho $$ >> '{}'\nwait\n",
        pids.display(),
        pids.display()
    );
    std::fs::write(&script, contenido).unwrap();
    let mut permisos = std::fs::metadata(&script).unwrap().permissions();
    permisos.set_mode(0o755);
    std::fs::set_permissions(&script, permisos).unwrap();

    let backend =
        ProcessMediaBackend::with_binaries(Arc::new(config.clone()), Some(script.clone()), None);
    let cancel = CancelToken::new();
    let cancel_clon = cancel.clone();
    let out = config.video_dir.join("proc.try0.%(ext)s");
    let progress: ProgressCallback = Arc::new(|_| {});
    let tarea = tokio::spawn(async move {
        backend
            .download_video(
                "proc",
                &DownloadAttempt::default(),
                &out,
                &cancel_clon,
                progress,
            )
            .await
    });
    for _ in 0..200 {
        if pids.is_file() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(pids.is_file(), "el script debe arrancar");
    let lineas: Vec<u32> = std::fs::read_to_string(&pids)
        .unwrap()
        .lines()
        .filter_map(|l| l.trim().parse().ok())
        .collect();
    assert!(lineas.len() == 2);
    cancel.cancel();
    let resultado = tarea.await.unwrap();
    assert!(resultado.is_err());
    for _ in 0..100 {
        let vivos = lineas.iter().any(|&pid| proceso_vivo(pid));
        if !vivos {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    for &pid in &lineas {
        assert!(!proceso_vivo(pid), "el pid {pid} debe estar muerto");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn preparaciones_concurrentes_de_la_misma_cancion_no_duplican() {
    let descargas = Arc::new(AtomicUsize::new(0));
    let contador = Arc::clone(&descargas);
    let media = MockMedia::new().with_download_video(move |_, _, out, _, progress| {
        contador.fetch_add(1, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(120));
        let path = PathBuf::from(out.to_string_lossy().replace("%(ext)s", "mp4"));
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(&path, b"video").unwrap();
        progress(MediaProgressEvent::Finished);
        Ok(())
    });
    let ctx = Ctx::build(
        media,
        MockCookies::new(),
        MockVideoclip::identity(),
        MockDesfase::new(Some(0.0)),
        MockDb::new(),
        None,
    );
    let m1 = Arc::clone(&ctx.manager);
    let m2 = Arc::clone(&ctx.manager);
    let t1 = tokio::spawn(async move { m1.prepare_video("conc_video1", true, None).await });
    let t2 = tokio::spawn(async move { m2.prepare_video("conc_video1", true, None).await });
    t1.await.unwrap().unwrap();
    t2.await.unwrap().unwrap();

    assert_eq!(descargas.load(Ordering::SeqCst), 1);
    assert_eq!(ctx.media.attempts().len(), 1);
    assert_eq!(progreso(&ctx, "conc_video1").status, "done");
    assert!(ctx.output("conc_video1").is_some());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn preparaciones_concurrentes_de_videos_distintos_no_se_bloquean() {
    let activos = Arc::new(AtomicUsize::new(0));
    let max_activos = Arc::new(AtomicUsize::new(0));
    let activos_c = Arc::clone(&activos);
    let max_c = Arc::clone(&max_activos);
    let media = MockMedia::new().with_download_video(move |_, _, out, _, progress| {
        let ahora = activos_c.fetch_add(1, Ordering::SeqCst) + 1;
        max_c.fetch_max(ahora, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(150));
        let path = PathBuf::from(out.to_string_lossy().replace("%(ext)s", "mp4"));
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(&path, b"video").unwrap();
        progress(MediaProgressEvent::Finished);
        activos_c.fetch_sub(1, Ordering::SeqCst);
        Ok(())
    });
    let ctx = Ctx::build(
        media,
        MockCookies::new(),
        MockVideoclip::identity(),
        MockDesfase::new(Some(0.0)),
        MockDb::new(),
        None,
    );
    let m1 = Arc::clone(&ctx.manager);
    let m2 = Arc::clone(&ctx.manager);
    let t1 = tokio::spawn(async move { m1.prepare_video("conc_a", true, None).await });
    let t2 = tokio::spawn(async move { m2.prepare_video("conc_b", true, None).await });
    t1.await.unwrap().unwrap();
    t2.await.unwrap().unwrap();

    assert_eq!(max_activos.load(Ordering::SeqCst), 2);
    assert_eq!(ctx.media.attempts().len(), 2);
    assert!(ctx.output("conc_a").is_some());
    assert!(ctx.output("conc_b").is_some());
}

#[cfg(unix)]
fn proceso_vivo(pid: u32) -> bool {
    let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) else {
        return false;
    };
    // Después del nombre entre paréntesis, el estado es el primer campo.
    let Some(resto) = stat.rsplit_once(')').map(|(_, r)| r.trim()) else {
        return false;
    };
    !resto.starts_with('Z')
}
