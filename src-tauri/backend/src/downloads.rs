//! Descargas de canciones/álbumes a disco (MP3) y su gestión.
//!
//! - Lock por `video_id`: dos descargas concurrentes del mismo vídeo se
//!   serializan y la segunda ve el MP3 ya publicado (no-op).
//! - Conversión MP3 explícita con ffmpeg, tags ID3, portada embebida (APIC) y
//!   publicación atómica `.part` → rename.
//! - Progreso compatible con el SSE actual (`downloading` → `converting` →
//!   `saving` → `done`/`error`).
//!
//! Integración:
//! - Construcción canónica vía `DownloadsManager::new(deps)` (la usa
//!   `state.rs`). Implementa `DownloadsService`.
//! - Métodos públicos extra: `do_download(request)` (ejecución completa),
//!   `cancel_download(video_id)`, `cover_candidates(...)`,
//!   `album_progress_key(browse_id)` y `fallback_download_progress(key)`; las
//!   rutas SSE usan este último si `CacheService` falla.
//! - Depende de `DatabaseService::upsert_download`/borrado y
//!   `LyricsService::get_lyrics` (los fallos de letras no abortan la descarga).

use std::collections::HashMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex as StdMutex, OnceLock};
use std::time::Duration;

use async_trait::async_trait;
use serde_json::{json, Value};
use tokio::sync::{mpsc, Mutex as AsyncMutex};

use crate::config::AppConfig;
use crate::contracts::{DownloadRecord, DownloadRequest, DownloadsService, Progress, Thumbnail};
use crate::security::{ApiResult, AppError};
use crate::state::ServiceRegistry;
use crate::utils::{cover_local_url, is_valid_video_id, require_valid_video_id};
use crate::ytdlp::{self, CancelSignal, ProcessError, ProcessOptions, YtdlpProgress};

/// Timeout de la descarga de audio con yt-dlp.
pub const DOWNLOAD_YTDLP_TIMEOUT: Duration = Duration::from_secs(900);
/// Timeout de la conversión a MP3 con ffmpeg.
pub const FFMPEG_TIMEOUT: Duration = Duration::from_secs(300);
/// Tope de tamaño de una portada descargada.
pub const MAX_COVER_BYTES: usize = 10 * 1024 * 1024;

static FALLBACK_PROGRESS: OnceLock<StdMutex<HashMap<String, Progress>>> = OnceLock::new();

fn fallback_map() -> &'static StdMutex<HashMap<String, Progress>> {
    FALLBACK_PROGRESS.get_or_init(|| StdMutex::new(HashMap::new()))
}

/// Progreso almacenado en proceso (respaldo si el CacheService falla).
pub fn fallback_download_progress(key: &str) -> Option<Progress> {
    fallback_map()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(key)
        .cloned()
}

fn set_fallback_progress(key: &str, progress: Progress) {
    fallback_map()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(key.to_string(), progress);
}

fn clear_fallback_progress(key: &str) {
    fallback_map()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(key);
}

fn clear_all_fallback_progress() {
    fallback_map()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clear();
}

async fn store_progress(deps: &ServiceRegistry, key: &str, progress: Progress) {
    set_fallback_progress(key, progress.clone());
    if let Err(err) = deps.cache().set_download_progress(key, progress).await {
        tracing::debug!("progreso {} no guardado en caché: {}", key, err.detail);
    }
}

async fn read_progress(deps: &ServiceRegistry, key: &str) -> Option<Progress> {
    match deps.cache().download_progress(key).await {
        Ok(Some(progress)) => Some(progress),
        _ => fallback_download_progress(key),
    }
}

struct DownloadsState {
    locks: StdMutex<HashMap<String, Arc<AsyncMutex<()>>>>,
    active: StdMutex<HashMap<String, CancelSignal>>,
}

impl DownloadsState {
    fn new() -> Self {
        Self {
            locks: StdMutex::new(HashMap::new()),
            active: StdMutex::new(HashMap::new()),
        }
    }

    fn video_lock(&self, video_id: &str) -> Arc<AsyncMutex<()>> {
        let mut map = self.locks.lock().unwrap_or_else(|e| e.into_inner());
        map.entry(video_id.to_string())
            .or_insert_with(|| Arc::new(AsyncMutex::new(())))
            .clone()
    }

    fn set_active(&self, video_id: &str, signal: CancelSignal) {
        self.active
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(video_id.to_string(), signal);
    }

    fn clear_active(&self, video_id: &str) {
        self.active
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(video_id);
    }

    fn cancel_active(&self, video_id: &str) {
        let signal = self
            .active
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(video_id)
            .cloned();
        if let Some(signal) = signal {
            signal.cancel();
        }
    }

    fn cancel_all_active(&self) {
        let señales: Vec<CancelSignal> = self
            .active
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .cloned()
            .collect();
        for signal in señales {
            signal.cancel();
        }
    }
}

struct ActiveGuard {
    state: Arc<DownloadsState>,
    video_id: String,
}

impl Drop for ActiveGuard {
    fn drop(&mut self) {
        self.state.clear_active(&self.video_id);
    }
}

/// Gestor de descargas.
pub struct DownloadsManager {
    pub(crate) deps: Arc<ServiceRegistry>,
    state: Arc<DownloadsState>,
}

impl DownloadsManager {
    pub fn new(deps: Arc<ServiceRegistry>) -> Self {
        Self {
            deps,
            state: Arc::new(DownloadsState::new()),
        }
    }

    /// Ejecutar una descarga completa (expuesto para tests e integración).
    pub async fn do_download(&self, request: DownloadRequest) {
        do_download_impl(Arc::clone(&self.deps), Arc::clone(&self.state), request).await;
    }

    /// Cancelar una descarga activa del vídeo.
    pub fn cancel_download(&self, video_id: &str) {
        self.state.cancel_active(video_id);
    }
}

/// Candidatas de portada ordenadas de mejor a peor calidad.
pub fn cover_candidates(thumbnail: &str, thumbnails: &[Thumbnail]) -> Vec<String> {
    let mut cands: Vec<String> = Vec::new();
    let mut push = |url: String| {
        if !url.is_empty() && !cands.contains(&url) {
            cands.push(url);
        }
    };

    let best = thumbnails
        .iter()
        .filter(|t| !t.url.is_empty())
        .max_by_key(|t| u64::from(t.width) * u64::from(t.height))
        .map(|t| t.url.as_str())
        .unwrap_or("");

    if best.contains("googleusercontent.com") {
        if let Some(base) = best.split('=').next() {
            push(format!("{base}=w2048-h2048-l90-rj"));
        }
    }
    if best.contains("ytimg.com") {
        if let Some((prefijo, _)) = best.rsplit_once('/') {
            push(format!("{prefijo}/maxresdefault.jpg"));
        }
    }
    push(best.to_string());
    if thumbnail.contains("googleusercontent.com") {
        if let Some(base) = thumbnail.split('=').next() {
            push(format!("{base}=w2048-h2048-l90-rj"));
        }
    }
    push(thumbnail.to_string());
    cands
}

fn spawn_background<F>(fut: F)
where
    F: std::future::Future<Output = ()> + Send + 'static,
{
    match tokio::runtime::Handle::try_current() {
        Ok(handle) => {
            handle.spawn(fut);
        }
        Err(_) => {
            std::thread::spawn(move || {
                if let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    rt.block_on(fut);
                }
            });
        }
    }
}

async fn descargar_cover(client: &reqwest::Client, url: &str, tmp: &Path) -> Result<bool, String> {
    let resp = client
        .get(url)
        .header(reqwest::header::USER_AGENT, "Mozilla/5.0")
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(format!("HTTP {}", resp.status()));
    }
    let data = resp.bytes().await.map_err(|e| e.to_string())?;
    if data.is_empty() || data.len() > MAX_COVER_BYTES {
        return Err("tamaño de portada inválido".to_string());
    }
    if let Some(parent) = tmp.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|e| e.to_string())?;
    }
    tokio::fs::write(tmp, &data)
        .await
        .map_err(|e| e.to_string())?;
    Ok(true)
}

async fn guardar_portada(
    deps: &ServiceRegistry,
    video_id: &str,
    thumbnail: &str,
    thumbnails: &[Thumbnail],
    cover_path: &Path,
    client: &reqwest::Client,
) {
    if cover_path.is_file() {
        return;
    }
    let tmp = cover_path.with_file_name(format!("{video_id}.jpg.part"));
    let mut conseguida = false;
    for cand in cover_candidates(thumbnail, thumbnails) {
        let _ = tokio::fs::remove_file(&tmp).await;
        match descargar_cover(client, &cand, &tmp).await {
            Ok(true) => {
                if let Some(parent) = cover_path.parent() {
                    let _ = tokio::fs::create_dir_all(parent).await;
                }
                match tokio::fs::rename(&tmp, cover_path).await {
                    Ok(()) => {
                        conseguida = true;
                        break;
                    }
                    Err(_) => {
                        let _ = tokio::fs::remove_file(&tmp).await;
                    }
                }
            }
            Ok(false) => {}
            Err(err) => {
                tracing::debug!(
                    "cover candidate failed {} ({}): {}",
                    video_id,
                    cand,
                    ytdlp::sanitize_error(&err, Some(deps.config.as_ref()))
                );
                let _ = tokio::fs::remove_file(&tmp).await;
            }
        }
    }
    if !conseguida {
        tracing::warn!("Cover art failed {}", video_id);
    }
}

fn find_source_audio(music_dir: &Path, video_id: &str) -> Option<PathBuf> {
    for ext in ["mp4", "m4a", "webm", "ogg", "opus"] {
        let p = music_dir.join(format!("{video_id}.{ext}"));
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

fn limpiar_partes_video(music_dir: &Path, video_id: &str) {
    let prefijo = format!("{video_id}.");
    if let Ok(lectura) = std::fs::read_dir(music_dir) {
        for entrada in lectura.flatten() {
            let nombre = entrada.file_name().to_string_lossy().into_owned();
            if nombre.starts_with(&prefijo)
                && (nombre.ends_with(".part") || nombre.ends_with(".ytdl"))
            {
                let _ = std::fs::remove_file(entrada.path());
            }
        }
    }
}

fn parse_meta_from_stdout(stdout: &[u8]) -> (Option<String>, Option<f64>, Option<String>) {
    let texto = String::from_utf8_lossy(stdout);
    let mut elegido: (Option<String>, Option<f64>, Option<String>) = (None, None, None);
    for linea in texto.lines() {
        if let Some(pos) = linea.find("OWMETA:") {
            let resto = &linea[pos + "OWMETA:".len()..];
            let mut campos = resto.split('|');
            let fmt = campos
                .next()
                .map(str::trim)
                .filter(|s| !s.is_empty() && *s != "NA" && *s != "None")
                .map(str::to_string);
            let abr = campos
                .next()
                .and_then(|s| s.trim().parse::<f64>().ok())
                .filter(|v| v.is_finite());
            let acodec = campos
                .next()
                .map(str::trim)
                .filter(|s| !s.is_empty() && *s != "NA" && *s != "None")
                .map(str::to_string);
            elegido = (fmt, abr, acodec);
        }
    }
    elegido
}

fn parse_filepath_from_stdout(stdout: &[u8]) -> Option<PathBuf> {
    let texto = String::from_utf8_lossy(stdout);
    let mut encontrado = None;
    for linea in texto.lines() {
        if let Some(pos) = linea.find("OWFILE:") {
            let ruta = linea[pos + "OWFILE:".len()..].trim();
            if !ruta.is_empty() {
                encontrado = Some(PathBuf::from(ruta));
            }
        }
    }
    encontrado
}

async fn ffmpeg_convertir_mp3(
    ffmpeg: &Path,
    src: &Path,
    cover: &Path,
    tmp: &Path,
    request: &DownloadRequest,
    quality: &str,
    cancel: &CancelSignal,
) -> Result<(), String> {
    let mut args: Vec<OsString> = Vec::new();
    args.push("-y".into());
    args.push("-i".into());
    args.push(src.as_os_str().to_os_string());
    if cover.is_file() {
        args.push("-i".into());
        args.push(cover.as_os_str().to_os_string());
        for a in [
            "-map",
            "0:a:0",
            "-map",
            "1:v:0",
            "-c:v",
            "mjpeg",
            "-id3v2_version",
            "3",
            "-disposition:v:0",
            "attached_pic",
            "-metadata:s:v",
            "title=Album cover",
            "-metadata:s:v",
            "comment=Cover (front)",
        ] {
            args.push(a.into());
        }
    } else {
        args.push("-vn".into());
    }
    args.push("-acodec".into());
    args.push("libmp3lame".into());
    args.push("-b:a".into());
    args.push(format!("{quality}k").into());
    if !request.title.is_empty() {
        args.push("-metadata".into());
        args.push(format!("title={}", request.title).into());
    }
    if !request.artist.is_empty() {
        args.push("-metadata".into());
        args.push(format!("artist={}", request.artist).into());
    }
    if !request.album_title.is_empty() {
        args.push("-metadata".into());
        args.push(format!("album={}", request.album_title).into());
    }
    if !request.year.is_empty() {
        args.push("-metadata".into());
        args.push(format!("date={}", request.year).into());
    }
    args.push("-f".into());
    args.push("mp3".into());
    args.push(tmp.as_os_str().to_os_string());

    let options = ProcessOptions {
        timeout: FFMPEG_TIMEOUT,
        cancel: Some(cancel.clone()),
        max_stdout_bytes: 256 * 1024,
        max_stderr_bytes: 128 * 1024,
        ..ProcessOptions::default()
    };
    match ytdlp::run_process(ffmpeg, &args, &options).await {
        Ok(out) if out.success() => Ok(()),
        Ok(out) => Err(ytdlp::sanitize_error(&out.stderr, None)),
        Err(ProcessError::Cancelled) => Err("Descarga cancelada".to_string()),
        Err(err) => Err(err.to_string()),
    }
}

async fn do_download_impl(
    deps: Arc<ServiceRegistry>,
    state: Arc<DownloadsState>,
    request: DownloadRequest,
) {
    let video_id = request.video_id.clone();
    if !is_valid_video_id(&video_id) {
        let msg = "video_id inválido".to_string();
        store_progress(
            &deps,
            &video_id,
            Progress {
                status: "error".into(),
                progress: 0.0,
                error: Some(msg.clone()),
                ..Progress::default()
            },
        )
        .await;
        tracing::error!("Download Error {}: {}", video_id, msg);
        return;
    }

    let quality = match request.quality.as_str() {
        "128" | "192" | "320" => request.quality.clone(),
        _ => "192".to_string(),
    };
    let config = Arc::clone(&deps.config);
    let mp3_path = match config.mp3_path(&video_id) {
        Some(p) => p,
        None => {
            let msg = "video_id inválido".to_string();
            store_progress(
                &deps,
                &video_id,
                Progress {
                    status: "error".into(),
                    progress: 0.0,
                    error: Some(msg.clone()),
                    ..Progress::default()
                },
            )
            .await;
            tracing::error!("Download Error {}: {}", video_id, msg);
            return;
        }
    };
    let cover_path = config
        .cover_path(&video_id)
        .unwrap_or_else(|| config.covers_dir.join(format!("{video_id}.jpg")));
    let lyrics_path = config.lyrics_dir.join(format!("{video_id}.lrc"));

    let lock = state.video_lock(&video_id);
    let _lock_guard = lock.lock().await;
    let cancel = CancelSignal::new();
    state.set_active(&video_id, cancel.clone());
    let _active_guard = ActiveGuard {
        state: Arc::clone(&state),
        video_id: video_id.clone(),
    };

    let resultado: Result<(), String> = async {
        store_progress(
            &deps,
            &video_id,
            Progress {
                status: "downloading".into(),
                progress: 0.0,
                ..Progress::default()
            },
        )
        .await;

        let paths = ytdlp::resolve_media_paths(&config)
            .map_err(|e| ytdlp::sanitize_error(&e.detail, Some(&config)))?;

        let http_cover = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(10))
            .build()
            .unwrap_or_else(|_| deps.http.clone());
        guardar_portada(
            &deps,
            &video_id,
            &request.thumbnail,
            &request.thumbnails,
            &cover_path,
            &http_cover,
        )
        .await;

        let mut source_format: Option<String> = None;
        let mut source_abr: Option<f64> = None;

        if mp3_path.is_file() {
            tracing::info!("skip yt-dlp {}: MP3 ya descargado", video_id);
            store_progress(
                &deps,
                &video_id,
                Progress {
                    status: "converting".into(),
                    progress: 100.0,
                    ..Progress::default()
                },
            )
            .await;
        } else {
            let mut archivo_impreso: Option<PathBuf> = None;
            let mut src_existente = find_source_audio(&config.music_dir, &video_id);
            if src_existente.is_none() {
                let cookie_source = ytdlp::resolve_cookie_file(&deps).await;
                let mut intentos: Vec<(Option<PathBuf>, &'static str)> = Vec::new();
                if let Some(cookie) = cookie_source.clone() {
                    intentos.push((Some(cookie), "bestaudio/best"));
                }
                intentos.push((None, "bestaudio/best"));
                intentos.push((None, "18/best"));

                let mut descargado = false;
                let mut ultimo_error = String::new();
                'intentos: for (cookie, formato) in intentos {
                    let mut force_ipv4 = false;
                    loop {
                        if cancel.is_cancelled() {
                            return Err("Descarga cancelada".to_string());
                        }
                        let template = config.music_dir.join(format!("{video_id}.%(ext)s"));
                        let url = ytdlp::watch_url(&video_id);
                        let cmd = ytdlp::build_download_command(
                            &config,
                            &paths,
                            formato,
                            &template,
                            cookie.as_deref(),
                            force_ipv4,
                            &url,
                        );
                        let (ptx, mut prx) = mpsc::unbounded_channel::<YtdlpProgress>();
                        let deps_prog = Arc::clone(&deps);
                        let vid_prog = video_id.clone();
                        let progress_task = tokio::spawn(async move {
                            while let Some(p) = prx.recv().await {
                                let pct = p.percent.unwrap_or(0.0).clamp(0.0, 100.0);
                                store_progress(
                                    &deps_prog,
                                    &vid_prog,
                                    Progress {
                                        status: "downloading".into(),
                                        progress: (pct * 10.0).round() / 10.0,
                                        ..Progress::default()
                                    },
                                )
                                .await;
                            }
                        });
                        let options = ProcessOptions {
                            timeout: DOWNLOAD_YTDLP_TIMEOUT,
                            cancel: Some(cancel.clone()),
                            max_stdout_bytes: 4 * 1024 * 1024,
                            max_stderr_bytes: 128 * 1024,
                            progress: Some(ptx),
                        };
                        let resultado =
                            ytdlp::run_process(&cmd.program, &cmd.args, &options).await;
                        // Soltar el emisor de progreso original para que la
                        // tarea lectora termine al cerrarse el canal.
                        drop(options);
                        let _ = progress_task.await;
                        match resultado {
                            Ok(out) if out.success() => {
                                let (fmt, abr, _acodec) =
                                    parse_meta_from_stdout(&out.stdout);
                                source_format = fmt;
                                source_abr = abr;
                                archivo_impreso = parse_filepath_from_stdout(&out.stdout);
                                descargado = true;
                                break 'intentos;
                            }
                            Ok(out) => {
                                let stderr = out.stderr.clone();
                                ultimo_error =
                                    ytdlp::sanitize_error(&stderr, Some(&config));
                                limpiar_partes_video(&config.music_dir, &video_id);
                                if !force_ipv4 && ytdlp::is_bot_check(&stderr) {
                                    tracing::info!(
                                        "descarga {}: bloqueo de bots; reintento con --force-ipv4",
                                        video_id
                                    );
                                    force_ipv4 = true;
                                    continue;
                                }
                                tracing::warn!(
                                    "descarga audio {} falló ({}): siguiente intento",
                                    video_id,
                                    ultimo_error
                                );
                                continue 'intentos;
                            }
                            Err(ProcessError::Cancelled) => {
                                return Err("Descarga cancelada".to_string());
                            }
                            Err(err) => {
                                ultimo_error = err.to_string();
                                limpiar_partes_video(&config.music_dir, &video_id);
                                tracing::warn!(
                                    "descarga audio {} falló ({}): siguiente intento",
                                    video_id,
                                    ultimo_error
                                );
                                continue 'intentos;
                            }
                        }
                    }
                }

                if !descargado {
                    limpiar_partes_video(&config.music_dir, &video_id);
                    return Err(if ultimo_error.is_empty() {
                        "yt-dlp no pudo descargar el audio".to_string()
                    } else {
                        ultimo_error
                    });
                }
                src_existente = archivo_impreso
                    .filter(|p| p.is_file())
                    .or_else(|| find_source_audio(&config.music_dir, &video_id));
            }

            store_progress(
                &deps,
                &video_id,
                Progress {
                    status: "converting".into(),
                    progress: 100.0,
                    ..Progress::default()
                },
            )
            .await;

            let src = src_existente
                .ok_or_else(|| "yt-dlp no produjo ningún archivo de audio".to_string())?;

            let ffmpeg = paths.ffmpeg.clone().ok_or_else(|| {
                "ffmpeg no encontrado; instálalo en el bundle o define OPENWAVE_FFMPEG"
                    .to_string()
            })?;
            let tmp = config.music_dir.join(format!("{video_id}.mp3.part"));
            let _ = tokio::fs::remove_file(&tmp).await;
            let conversion = ffmpeg_convertir_mp3(
                &ffmpeg,
                &src,
                &cover_path,
                &tmp,
                &request,
                &quality,
                &cancel,
            )
            .await;
            if let Err(err) = conversion {
                let _ = tokio::fs::remove_file(&tmp).await;
                return Err(if err.is_empty() {
                    "ffmpeg falló al convertir a MP3".to_string()
                } else {
                    err
                });
            }
            if let Some(parent) = mp3_path.parent() {
                let _ = tokio::fs::create_dir_all(parent).await;
            }
            if tokio::fs::rename(&tmp, &mp3_path).await.is_err() {
                let _ = tokio::fs::remove_file(&tmp).await;
                return Err("No se pudo publicar el MP3 final".to_string());
            }
            let _ = tokio::fs::remove_file(&src).await;
        }

        store_progress(
            &deps,
            &video_id,
            Progress {
                status: "saving".into(),
                progress: 100.0,
                ..Progress::default()
            },
        )
        .await;

        // Letras locales (importación directa del servicio, sin self-request).
        if !lyrics_path.is_file() {
            match deps
                .lyrics()
                .get_lyrics(&video_id, &request.title, &request.artist)
                .await
            {
                Ok(result) => {
                    if let Some(arr) = result.get("lyrics").and_then(Value::as_array) {
                        let lineas: Vec<String> = arr
                            .iter()
                            .filter_map(Value::as_str)
                            .map(str::to_string)
                            .collect();
                        if !lineas.is_empty() {
                            let tmp_lrc =
                                config.lyrics_dir.join(format!("{video_id}.lrc.part"));
                            let contenido = lineas.join("\n");
                            if tokio::fs::write(&tmp_lrc, contenido).await.is_ok() {
                                if tokio::fs::rename(&tmp_lrc, &lyrics_path)
                                    .await
                                    .is_err()
                                {
                                    let _ = tokio::fs::remove_file(&tmp_lrc).await;
                                }
                            }
                        }
                    }
                }
                Err(err) => {
                    tracing::warn!("Lyrics failed {}: {}", video_id, err.detail);
                }
            }
        }

        // Metadata sidecar.
        let meta_path = config.music_dir.join(format!("{video_id}.json"));
        let meta = json!({
            "videoId": video_id,
            "title": request.title,
            "artist": request.artist,
            "album": request.album_title,
            "albumType": request.album_type,
            "year": request.year,
            "quality": quality,
            "sourceFormat": source_format,
            "sourceAbr": source_abr,
            "thumbnail": request.thumbnail,
            "duration": request.duration,
            "cover": if cover_path.is_file() { Value::String(cover_path.to_string_lossy().into_owned()) } else { Value::Null },
            "lyrics": if lyrics_path.is_file() { Value::String(lyrics_path.to_string_lossy().into_owned()) } else { Value::Null },
        });
        if let Ok(bytes) = serde_json::to_vec(&meta) {
            let tmp_meta = config.music_dir.join(format!("{video_id}.json.part"));
            if tokio::fs::write(&tmp_meta, bytes).await.is_ok() {
                if tokio::fs::rename(&tmp_meta, &meta_path).await.is_err() {
                    let _ = tokio::fs::remove_file(&tmp_meta).await;
                }
            }
        }

        let record = DownloadRecord {
            video_id: video_id.clone(),
            title: request.title.clone(),
            artist: request.artist.clone(),
            thumbnail: request.thumbnail.clone(),
            thumbnails: request.thumbnails.clone(),
            duration: request.duration,
            file_path: mp3_path.to_string_lossy().into_owned(),
            downloaded_at: chrono::Local::now()
                .format("%Y-%m-%dT%H:%M:%S")
                .to_string(),
            album_title: request.album_title.clone(),
            album_type: request.album_type.clone(),
            album_browse_id: request.album_browse_id.clone(),
            artist_browse_id: request.artist_browse_id.clone(),
        };
        deps.database()
            .upsert_download(record)
            .await
            .map_err(|e| format!("No se pudo registrar la descarga: {}", e.detail))?;

        store_progress(
            &deps,
            &video_id,
            Progress {
                status: "done".into(),
                progress: 100.0,
                ..Progress::default()
            },
        )
        .await;
        Ok(())
    }
    .await;

    if let Err(err) = resultado {
        let err = ytdlp::sanitize_error(&err, Some(&config));
        tracing::error!("Download Error {}: {}", video_id, err);
        store_progress(
            &deps,
            &video_id,
            Progress {
                status: "error".into(),
                progress: 0.0,
                error: Some(err),
                ..Progress::default()
            },
        )
        .await;
    }
}

fn remove_download_files(config: &AppConfig, video_id: &str, clear_meta: bool) {
    let mut rutas: Vec<PathBuf> = vec![
        config.music_dir.join(format!("{video_id}.mp3")),
        config.music_dir.join(format!("{video_id}.mp3.part")),
        config.covers_dir.join(format!("{video_id}.jpg")),
        config.covers_dir.join(format!("{video_id}.jpg.part")),
        config.lyrics_dir.join(format!("{video_id}.lrc")),
        config.lyrics_dir.join(format!("{video_id}.lrc.part")),
    ];
    for ext in ["mp4", "m4a", "webm", "ogg", "opus"] {
        rutas.push(config.music_dir.join(format!("{video_id}.{ext}")));
        rutas.push(config.music_dir.join(format!("{video_id}.{ext}.part")));
    }
    if clear_meta {
        rutas.push(config.music_dir.join(format!("{video_id}.json")));
        rutas.push(config.music_dir.join(format!("{video_id}.json.part")));
    }
    for ruta in rutas {
        let _ = std::fs::remove_file(ruta);
    }
}

fn parse_track_request(track: &Value, body: &Value, video_id: &str) -> DownloadRequest {
    let mut req: DownloadRequest = serde_json::from_value(track.clone()).unwrap_or_default();
    req.video_id = video_id.to_string();
    let s = |v: &Value, key: &str| v.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    if req.title.is_empty() {
        req.title = s(track, "title");
    }
    if req.artist.is_empty() {
        req.artist = s(track, "artist");
        if req.artist.is_empty() {
            req.artist = s(body, "artist");
        }
    }
    if req.thumbnail.is_empty() {
        req.thumbnail = s(track, "thumbnail");
        if req.thumbnail.is_empty() {
            req.thumbnail = s(body, "thumbnail");
        }
    }
    if req.album_title.is_empty() {
        req.album_title = s(track, "albumTitle");
        if req.album_title.is_empty() {
            req.album_title = s(track, "album_title");
        }
        if req.album_title.is_empty() {
            req.album_title = s(body, "title");
        }
    }
    if req.album_type.is_empty() {
        req.album_type = s(track, "albumType");
        if req.album_type.is_empty() {
            req.album_type = s(track, "album_type");
        }
        if req.album_type.is_empty() {
            req.album_type = s(body, "type");
        }
    }
    if req.album_browse_id.is_empty() {
        req.album_browse_id = s(body, "browseId");
    }
    if req.artist_browse_id.is_empty() {
        req.artist_browse_id = s(body, "artistBrowseId");
    }
    if req.thumbnails.is_empty() {
        if let Some(thumbs) = track.get("thumbnails") {
            req.thumbnails = serde_json::from_value(thumbs.clone()).unwrap_or_default();
        }
        if req.thumbnails.is_empty() {
            if let Some(thumbs) = body.get("thumbnails") {
                req.thumbnails = serde_json::from_value(thumbs.clone()).unwrap_or_default();
            }
        }
    }
    if req.quality.trim().is_empty() {
        req.quality = s(body, "quality");
        if req.quality.trim().is_empty() {
            req.quality = "192".to_string();
        }
    }
    if req.year.is_empty() {
        req.year = s(body, "year");
    }
    req
}

async fn album_download_task(
    deps: Arc<ServiceRegistry>,
    state: Arc<DownloadsState>,
    key: String,
    body: Value,
    tracks: Vec<Value>,
) {
    let total = tracks.len();
    let mut errors: u64 = 0;
    let s = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    for (i, track) in tracks.iter().enumerate() {
        let vid = track
            .get("videoId")
            .or_else(|| track.get("video_id"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        if vid.is_empty() {
            continue;
        }
        let titulo = s(track, "title");
        store_progress(
            &deps,
            &key,
            Progress {
                status: "downloading".into(),
                progress: ((i as f64 / total.max(1) as f64) * 1000.0).round() / 10.0,
                done: Some(i as u64),
                total: Some(total as u64),
                current: Some(titulo),
                ..Progress::default()
            },
        )
        .await;

        let request = parse_track_request(track, &body, &vid);
        do_download_impl(Arc::clone(&deps), Arc::clone(&state), request).await;
        let estado = read_progress(&deps, &vid)
            .await
            .map(|p| p.status)
            .unwrap_or_default();
        if estado == "error" {
            errors += 1;
        }
    }
    let status = if errors as usize == total && total > 0 {
        "error"
    } else {
        "done"
    };
    store_progress(
        &deps,
        &key,
        Progress {
            status: status.into(),
            progress: 100.0,
            done: Some(total as u64),
            total: Some(total as u64),
            errors: Some(errors),
            current: Some(String::new()),
            ..Progress::default()
        },
    )
    .await;
}

#[async_trait]
impl DownloadsService for DownloadsManager {
    async fn start_download(&self, request: DownloadRequest) -> ApiResult<Value> {
        require_valid_video_id(&request.video_id)?;
        let config = self.deps.config.as_ref();
        if let Some(mp3) = config.mp3_path(&request.video_id) {
            if mp3.is_file() {
                return Ok(json!({"ok": true, "already": true, "downloaded": true}));
            }
        }
        if let Some(progress) = read_progress(&self.deps, &request.video_id).await {
            if matches!(
                progress.status.as_str(),
                "downloading" | "converting" | "saving"
            ) {
                return Ok(json!({"ok": true, "already": true}));
            }
        }
        store_progress(
            &self.deps,
            &request.video_id,
            Progress {
                status: "downloading".into(),
                progress: 0.0,
                ..Progress::default()
            },
        )
        .await;
        let deps = Arc::clone(&self.deps);
        let state = Arc::clone(&self.state);
        let req = request.clone();
        spawn_background(async move {
            do_download_impl(deps, state, req).await;
        });
        Ok(json!({"ok": true}))
    }

    async fn start_album_download(&self, request: Value) -> ApiResult<Value> {
        let tracks: Vec<Value> = request
            .get("tracks")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter(|t| {
                        t.get("videoId")
                            .or_else(|| t.get("video_id"))
                            .and_then(Value::as_str)
                            .map(|v| !v.is_empty())
                            .unwrap_or(false)
                    })
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        if tracks.is_empty() {
            return Err(AppError::bad_request("No hay canciones en el álbum"));
        }
        let browse_id = request
            .get("browseId")
            .or_else(|| request.get("browse_id"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let title = request.get("title").and_then(Value::as_str).unwrap_or("");
        let ident = if !browse_id.is_empty() {
            browse_id
        } else {
            title
        };
        let key = format!("album:{ident}");
        if let Some(progress) = read_progress(&self.deps, &key).await {
            if progress.status == "downloading" {
                return Ok(json!({"ok": true, "already": true}));
            }
        }
        let total = tracks.len();
        store_progress(
            &self.deps,
            &key,
            Progress {
                status: "downloading".into(),
                progress: 0.0,
                done: Some(0),
                total: Some(total as u64),
                current: Some(String::new()),
                ..Progress::default()
            },
        )
        .await;
        let deps = Arc::clone(&self.deps);
        let state = Arc::clone(&self.state);
        let body = request.clone();
        let key_task = key.clone();
        spawn_background(async move {
            album_download_task(deps, state, key_task, body, tracks).await;
        });
        Ok(json!({"ok": true, "total": total}))
    }

    async fn list_downloads(&self) -> ApiResult<Vec<Value>> {
        let records = self.deps.database().list_downloads().await?;
        let config = self.deps.config.as_ref();
        let mut salida = Vec::with_capacity(records.len());
        for r in records {
            let mp3 = config.mp3_path(&r.video_id);
            let size = mp3
                .as_ref()
                .and_then(|p| std::fs::metadata(p).ok())
                .map(|m| m.len())
                .unwrap_or(0);
            salida.push(json!({
                "videoId": r.video_id,
                "title": r.title,
                "artist": r.artist,
                "thumbnail": r.thumbnail,
                "thumbnails": r.thumbnails,
                "duration": r.duration,
                "downloaded": true,
                "coverLocal": cover_local_url(&r.video_id, config),
                "size": size,
                "albumTitle": r.album_title,
                "albumType": r.album_type,
                "albumBrowseId": r.album_browse_id,
                "artistBrowseId": r.artist_browse_id,
            }));
        }
        Ok(salida)
    }

    async fn delete_download(&self, video_id: &str) -> ApiResult<()> {
        require_valid_video_id(video_id)?;
        self.state.cancel_active(video_id);
        let lock = self.state.video_lock(video_id);
        let _guard = lock.lock().await;
        remove_download_files(self.deps.config.as_ref(), video_id, true);
        clear_fallback_progress(video_id);
        self.deps.database().delete_download(video_id).await?;
        Ok(())
    }

    async fn delete_downloads(&self, video_ids: &[String]) -> ApiResult<()> {
        for vid in video_ids {
            require_valid_video_id(vid)?;
        }
        if video_ids.is_empty() {
            return Ok(());
        }
        for vid in video_ids {
            self.state.cancel_active(vid);
            let lock = self.state.video_lock(vid);
            let _guard = lock.lock().await;
            remove_download_files(self.deps.config.as_ref(), vid, true);
            clear_fallback_progress(vid);
        }
        self.deps.database().delete_downloads(video_ids).await?;
        Ok(())
    }

    async fn delete_all_downloads(&self) -> ApiResult<()> {
        self.state.cancel_all_active();
        let config = self.deps.config.as_ref();
        let extensiones_musica = ["mp3", "json", "part", "mp4", "m4a", "webm", "ogg", "opus"];
        if let Ok(lectura) = std::fs::read_dir(&config.music_dir) {
            for entrada in lectura.flatten() {
                let path = entrada.path();
                if !path.is_file() {
                    continue;
                }
                let nombre = entrada.file_name().to_string_lossy().to_ascii_lowercase();
                if extensiones_musica
                    .iter()
                    .any(|ext| nombre.ends_with(&format!(".{ext}")))
                {
                    let _ = std::fs::remove_file(path);
                }
            }
        }
        for (dir, extension) in [(&config.covers_dir, ".jpg"), (&config.lyrics_dir, ".lrc")] {
            if let Ok(lectura) = std::fs::read_dir(dir) {
                for entrada in lectura.flatten() {
                    let path = entrada.path();
                    if !path.is_file() {
                        continue;
                    }
                    let nombre = entrada.file_name().to_string_lossy().to_ascii_lowercase();
                    if nombre.ends_with(extension) || nombre.ends_with(&format!("{extension}.part"))
                    {
                        let _ = std::fs::remove_file(path);
                    }
                }
            }
        }
        clear_all_fallback_progress();
        self.deps.database().clear_downloads().await?;
        Ok(())
    }

    async fn is_downloaded(&self, video_id: &str) -> ApiResult<bool> {
        require_valid_video_id(video_id)?;
        Ok(self
            .deps
            .config
            .mp3_path(video_id)
            .map(|p| p.is_file())
            .unwrap_or(false))
    }

    async fn mp3_path(&self, video_id: &str) -> ApiResult<PathBuf> {
        require_valid_video_id(video_id)?;
        Ok(self
            .deps
            .config
            .mp3_path(video_id)
            .unwrap_or_else(|| self.deps.config.music_dir.join(format!("{video_id}.mp3"))))
    }
}

/// Utilidad para el progreso del álbum: clave usada por las rutas.
pub fn album_progress_key(browse_id: &str) -> String {
    format!("album:{browse_id}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cover_candidates_prioriza_maxres_y_w2048() {
        let thumbs = vec![
            Thumbnail {
                url: "https://i.ytimg.com/vi/abc/mqdefault.jpg".into(),
                width: 320,
                height: 180,
            },
            Thumbnail {
                url: "https://i.ytimg.com/vi/abc/hq720.jpg".into(),
                width: 720,
                height: 405,
            },
        ];
        let cands = cover_candidates("https://i.ytimg.com/vi/abc/mqdefault.jpg", &thumbs);
        assert_eq!(cands[0], "https://i.ytimg.com/vi/abc/maxresdefault.jpg");
        assert!(cands.contains(&"https://i.ytimg.com/vi/abc/hq720.jpg".to_string()));
        assert_eq!(
            cands.last().unwrap(),
            "https://i.ytimg.com/vi/abc/mqdefault.jpg"
        );

        let thumbs = vec![Thumbnail {
            url: "https://lh3.googleusercontent.com/xx=w576".into(),
            width: 576,
            height: 576,
        }];
        let cands = cover_candidates("https://lh3.googleusercontent.com/xx=w120", &thumbs);
        assert_eq!(
            cands[0],
            "https://lh3.googleusercontent.com/xx=w2048-h2048-l90-rj"
        );
    }

    #[test]
    fn cover_candidates_sin_thumbnails_usa_thumbnail() {
        assert_eq!(
            cover_candidates("https://x.example/c.jpg", &[]),
            vec!["https://x.example/c.jpg".to_string()]
        );
    }

    #[test]
    fn parse_meta_y_filepath() {
        let stdout = b"basura\nOWMETA:251|128.5|opus\nOWFILE:/tmp/vid.webm\n";
        let (fmt, abr, codec) = parse_meta_from_stdout(stdout);
        assert_eq!(fmt.as_deref(), Some("251"));
        assert_eq!(abr, Some(128.5));
        assert_eq!(codec.as_deref(), Some("opus"));
        assert_eq!(
            parse_filepath_from_stdout(stdout),
            Some(PathBuf::from("/tmp/vid.webm"))
        );
    }
}
