//! Vídeo de fondo de la pantalla de letras: preparación, caché y desfase.
//!
//! Descarga el mejor vídeo + el mejor audio de YouTube y los muxea con ffmpeg
//! (vía yt-dlp) en un único MP4 compatible con el `<video>` de la app. El
//! fichero queda cacheado en `VIDEO_DIR` (tope con evicción LRU) para que volver
//! a abrir la misma canción sea instantáneo: sin streaming ni descarga repetida.
//!
//! Con `usar_oficial` (por defecto) se descarga el **videoclip oficial** de la
//! canción, resuelto con [`crate::contracts::VideoClipResolver`]; si la canción
//! no tiene videoclip no se descarga nada y la pantalla de letras se queda con
//! la portada.
//!
//! ## Integración
//!
//! El constructor concreto es [`VideoBackgroundManager::new`] (usado por
//! `state.rs`) y las operaciones públicas son las de
//! [`VideoBackgroundService`](crate::contracts::VideoBackgroundService).
//!
//! La ejecución de `yt-dlp`/`ffmpeg` se aísla detrás del trait
//! [`VideoMediaBackend`](crate::video_background::VideoMediaBackend), cuya
//! implementación de producción es [`ProcessMediaBackend`] (procesos con
//! argumentos vectoriales, grupo de procesos propio, cancelación y limpieza).
//! Para pruebas se puede inyectar un backend falso con
//! [`VideoBackgroundManager::with_media`]. La cancelación de una preparación
//! en curso se expone con [`VideoBackgroundManager::cancel_video`] y también
//! la dispara `delete_video`/`delete_all_videos`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex as StdMutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use regex::Regex;
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::Command;
use tokio::sync::{mpsc, watch, Mutex as TokioMutex};

use crate::config::AppConfig;
use crate::contracts::{CachedVideo, Progress, VideoBackgroundService, VideoClearResult};
use crate::security::{ApiResult, AppError};
use crate::state::ServiceRegistry;
use crate::utils::{is_valid_video_id, require_valid_video_id, temp_dir};
use crate::videoclip::{DESAJUSTE_SIN_MEDIDA, VIGENCIA_SIN_CLIP};

/// Tope de resolución por defecto: 1080p.
pub const ALTO_DEFECTO: u32 = 1080;
pub const ALTO_MIN: u32 = 720;
pub const ALTO_MAX: u32 = 2160;
/// Techo que YouTube sirve sin cookies de sesión.
pub const TOPE_SESION: u32 = 1080;
/// Espera mínima entre reintentos de una descarga que no llegó al tope.
pub const REINTENTO_SEG: u64 = 2 * 60 * 60;

/// Extensiones de los ficheros finales de vídeo.
pub const FINAL_EXTS: [&str; 2] = ["mp4", "webm"];

/// Bloqueo de bots de YouTube: si algún intento choca con ese bloqueo, se
/// encola una repetición más con IPv4 forzada.
pub const IPV4_FORZADA: &str = "0.0.0.0";
pub const BOT_MARKERS: [&str; 2] = ["Sign in to confirm", "not a bot"];

const PROCESS_TIMEOUT: Duration = Duration::from_secs(20 * 60);
const PROBE_TIMEOUT: Duration = Duration::from_secs(60);
const STDERR_TAIL: usize = 16 * 1024;
const STDOUT_TAIL: usize = 2 * 1024;

/// Error interno cuando una preparación se cancela.
pub fn error_cancelado() -> AppError {
    AppError::internal("cancelado")
}

/// Marca de cancelación cooperativa para una preparación en curso.
#[derive(Clone)]
pub struct CancelToken {
    tx: watch::Sender<bool>,
}

impl Default for CancelToken {
    fn default() -> Self {
        Self::new()
    }
}

impl CancelToken {
    pub fn new() -> Self {
        let (tx, _rx) = watch::channel(false);
        Self { tx }
    }

    pub fn cancel(&self) {
        self.tx.send_replace(true);
    }

    pub fn is_cancelled(&self) -> bool {
        *self.tx.borrow()
    }

    /// Espera hasta que se cancele o se cierre el canal.
    pub async fn cancelled(&self) {
        let mut rx = self.tx.subscribe();
        if *rx.borrow() {
            return;
        }
        while rx.changed().await.is_ok() {
            if *rx.borrow() {
                return;
            }
        }
    }
}

/// Cómo se pide un intento de descarga de vídeo a yt-dlp.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DownloadAttempt {
    pub format: String,
    pub merge_output_format: Option<String>,
    pub player_client: Option<String>,
    pub cookie_file: Option<PathBuf>,
    pub browser: Option<String>,
    pub source_address: Option<String>,
}

impl DownloadAttempt {
    fn con_cookie(mut self, ruta: PathBuf) -> Self {
        self.cookie_file = Some(ruta);
        self
    }

    fn con_browser(mut self, navegador: String) -> Self {
        self.browser = Some(navegador);
        self
    }

    fn con_source_address(mut self, direccion: &str) -> Self {
        self.source_address = Some(direccion.to_string());
        self
    }
}

/// Escalera de formatos para un tope de resolución dado.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Escaleras {
    pub embedded: DownloadAttempt,
    pub mp4: DownloadAttempt,
    pub mp4_android: DownloadAttempt,
    pub webm_android: DownloadAttempt,
}

/// Intento de descarga de audio de la canción (para medir el desfase).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AudioAttempt {
    pub player_client: Option<String>,
    pub cookie_file: Option<PathBuf>,
    pub browser: Option<String>,
}

/// Evento de progreso emitido por el backend de medios.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MediaProgressEvent {
    Downloading(f64),
    Finished,
}

pub type ProgressCallback = Arc<dyn Fn(MediaProgressEvent) + Send + Sync>;

/// Abstracción de descarga/mux/medición de medios.
///
/// En producción la implementa [`ProcessMediaBackend`] (yt-dlp/ffmpeg como
/// subprocesos). En tests se inyecta un backend falso con
/// [`VideoBackgroundManager::with_media`].
#[async_trait]
pub trait VideoMediaBackend: Send + Sync {
    async fn download_video(
        &self,
        source_id: &str,
        attempt: &DownloadAttempt,
        out_template: &Path,
        cancel: &CancelToken,
        progress: ProgressCallback,
    ) -> ApiResult<()>;

    async fn download_audio(
        &self,
        video_id: &str,
        attempt: &AudioAttempt,
        out_template: &Path,
        cancel: &CancelToken,
    ) -> ApiResult<()>;

    async fn probe_resolution(
        &self,
        path: &Path,
        cancel: &CancelToken,
    ) -> ApiResult<Option<(u32, u32)>>;

    fn ffmpeg_bin(&self) -> Option<PathBuf>;
}

/// Sanea un tope de resolución: entero dentro de [720, 2160] (o el defecto).
pub fn cap_alto(max_alto: Option<u32>) -> u32 {
    match max_alto {
        Some(alto) => alto.clamp(ALTO_MIN, ALTO_MAX),
        None => ALTO_DEFECTO,
    }
}

/// Escaleras de formatos con el tope `alto` dado.
///
/// Se filtra solo con `height<=alto`, nunca con un alto exacto: YouTube anota
/// la altura REAL del fotograma incluso en los clips letterbox. Todas las
/// cadenas terminan en un fallback sin filtro.
pub fn escaleras(alto: u32) -> Escaleras {
    let cap = format!("height<={alto}");
    let cadena_mp4 = format!(
        "bv*[{cap}][ext=mp4][vcodec^=avc1]+ba[ext=m4a]/b[{cap}][ext=mp4][vcodec^=avc1]/bv*[{cap}]+ba/b[{cap}]/bv*+ba/b"
    );
    let cadena_mp4_android = format!(
        "bv*[{cap}][ext=mp4][vcodec^=avc1]+ba[ext=m4a]/b[{cap}][ext=mp4][vcodec^=avc1]/b[{cap}]/b"
    );
    let cadena_webm = format!("bv*[{cap}][ext=webm]+ba[ext=webm]/bv*[{cap}]+ba/bv*+ba/b");
    Escaleras {
        embedded: DownloadAttempt {
            format: cadena_mp4.clone(),
            merge_output_format: Some("mp4".to_string()),
            player_client: Some("web_embedded".to_string()),
            ..DownloadAttempt::default()
        },
        mp4: DownloadAttempt {
            format: cadena_mp4,
            merge_output_format: Some("mp4".to_string()),
            ..DownloadAttempt::default()
        },
        mp4_android: DownloadAttempt {
            format: cadena_mp4_android,
            merge_output_format: Some("mp4".to_string()),
            player_client: Some("android".to_string()),
            ..DownloadAttempt::default()
        },
        webm_android: DownloadAttempt {
            format: cadena_webm,
            merge_output_format: Some("webm".to_string()),
            player_client: Some("android".to_string()),
            ..DownloadAttempt::default()
        },
    }
}

/// Altura equivalente 16:9 de una resolución.
pub fn clase_alto(ancho: u32, alto: u32) -> u32 {
    let equivalente = (ancho as u64 * 9 / 16) as u32;
    alto.max(equivalente)
}

/// ¿Pertenece el clip a la clase de resolución `tope` o la supera?
pub fn alcanza(ancho: Option<u32>, alto: Option<u32>, tope: u32) -> bool {
    if alto.is_some_and(|h| h >= tope) {
        return true;
    }
    ancho.is_some_and(|w| w as u64 >= tope as u64 * 16 / 9)
}

/// Ruta determinista del vídeo final (exista o no).
pub fn ruta_video(config: &AppConfig, video_id: &str) -> PathBuf {
    config.video_dir.join(format!("{video_id}.mp4"))
}

/// Ruta del vídeo preparado si existe (`mp4` o `webm`).
pub fn ruta_salida(config: &AppConfig, video_id: &str) -> Option<PathBuf> {
    if !is_valid_video_id(video_id) {
        return None;
    }
    for ext in FINAL_EXTS {
        let p = config.video_dir.join(format!("{video_id}.{ext}"));
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

fn ruta_calidad(config: &AppConfig, video_id: &str) -> PathBuf {
    config.video_dir.join(format!("{video_id}.calidad"))
}

fn leer_sidecar(config: &AppConfig, video_id: &str) -> Option<String> {
    let texto = std::fs::read_to_string(ruta_calidad(config, video_id)).ok()?;
    Some(texto.trim().to_string())
}

/// Resolución medida `(ancho, alto)` anotada en el sidecar, si la hay.
fn medida_dims(config: &AppConfig, video_id: &str) -> Option<(Option<u32>, u32)> {
    let texto = leer_sidecar(config, video_id)?;
    let bruto = texto.strip_prefix("medida=")?;
    if let Some((ancho_s, alto_s)) = bruto.split_once('x') {
        let ancho = ancho_s.parse::<u32>().ok()?;
        let alto = alto_s.parse::<u32>().ok()?;
        return Some((Some(ancho), alto));
    }
    let alto = bruto.parse::<u32>().ok()?;
    Some((None, alto))
}

/// Altura (píxeles) medida en la última comprobación, o `None`.
pub fn calidad_guardada(config: &AppConfig, video_id: &str) -> Option<u32> {
    medida_dims(config, video_id).map(|(_, alto)| alto)
}

/// Clase de resolución medida (16:9), o `None` si no hay medida.
pub fn clase_guardada(config: &AppConfig, video_id: &str) -> Option<u32> {
    let (ancho, alto) = medida_dims(config, video_id)?;
    Some(match ancho {
        Some(w) => clase_alto(w, alto),
        None => alto,
    })
}

fn calidad_prometida(config: &AppConfig, video_id: &str) -> Option<u32> {
    let texto = leer_sidecar(config, video_id)?;
    texto.strip_prefix("pedida=")?.parse::<u32>().ok()
}

fn guardar_medida(config: &AppConfig, video_id: &str, ancho: u32, alto: u32) {
    if let Err(e) = std::fs::create_dir_all(&config.video_dir) {
        tracing::debug!("vídeo {video_id}: no se pudo crear el directorio: {e}");
        return;
    }
    if let Err(e) = std::fs::write(
        ruta_calidad(config, video_id),
        format!("medida={ancho}x{alto}"),
    ) {
        tracing::debug!("vídeo {video_id}: no se pudo guardar la medida: {e}");
    }
}

fn guardar_prometida(config: &AppConfig, video_id: &str, alto: u32) {
    if let Err(e) = std::fs::create_dir_all(&config.video_dir) {
        tracing::debug!("vídeo {video_id}: no se pudo crear el directorio: {e}");
        return;
    }
    if let Err(e) = std::fs::write(ruta_calidad(config, video_id), format!("pedida={alto}")) {
        tracing::debug!("vídeo {video_id}: no se pudo guardar la promesa: {e}");
    }
}

fn es_final(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| FINAL_EXTS.contains(&ext))
}

fn mtime_epoch(meta: &std::fs::Metadata) -> i64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn mtime_orden(meta: &std::fs::Metadata) -> (u64, u32) {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| (d.as_secs(), d.subsec_nanos()))
        .unwrap_or((0, 0))
}

// ---------------------------------------------------------------------------
// Backend de procesos reales (yt-dlp / ffmpeg)
// ---------------------------------------------------------------------------

/// Directorios donde se busca el ffmpeg empaquetado o preparado en desarrollo.
fn directorios_binarios(config: &AppConfig) -> Vec<PathBuf> {
    let mut dirs = vec![
        config.base_dir.join("ffmpeg"),
        config.base_dir.join("qjs"),
        config.base_dir.join("yt-dlp"),
        config.base_dir.join("build").join("staging").join("ffmpeg"),
        config.base_dir.clone(),
        config.base_dir.join("backend"),
        config.base_dir.join("bin"),
    ];
    if let Some(parent) = config.base_dir.parent() {
        dirs.push(parent.to_path_buf());
        dirs.push(parent.join("ffmpeg"));
        dirs.push(parent.join("qjs"));
        dirs.push(parent.join("yt-dlp"));
        dirs.push(parent.join("build").join("staging").join("ffmpeg"));
        dirs.push(parent.join("build").join("staging").join("qjs"));
        dirs.push(parent.join("build").join("staging").join("yt-dlp"));
        if let Some(root) = parent.parent() {
            dirs.push(root.join("build").join("staging-linux").join("ffmpeg"));
            dirs.push(root.join("build").join("staging-linux").join("qjs"));
            dirs.push(root.join("build").join("staging-linux").join("yt-dlp"));
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        for staging in ["staging-linux", "staging"] {
            let base = cwd.join("build").join(staging);
            for sub in ["ffmpeg", "qjs", "yt-dlp"] {
                dirs.push(base.join(sub));
            }
        }
    }
    if let Some(home) = std::env::var_os("HOME") {
        dirs.push(PathBuf::from(home).join("Downloads"));
    }
    dirs
}

fn env_override(vars: &[&str]) -> Option<PathBuf> {
    for var in vars {
        let Ok(raw) = std::env::var(var) else {
            continue;
        };
        let raw = raw.trim();
        if raw.is_empty() {
            continue;
        }
        let path = PathBuf::from(raw);
        if path.is_file() {
            return Some(path);
        }
        if path.is_dir() {
            for nombre in [
                "ffmpeg.exe",
                "ffmpeg",
                "yt-dlp.exe",
                "yt-dlp_linux",
                "yt-dlp",
                "qjs.exe",
                "qjs",
            ] {
                let candidato = path.join(nombre);
                if candidato.is_file() {
                    return Some(candidato);
                }
            }
        }
    }
    None
}

fn buscar_por_nombres(dirs: &[PathBuf], nombres: &[&str]) -> Option<PathBuf> {
    for dir in dirs {
        for nombre in nombres {
            let candidato = dir.join(nombre);
            if candidato.is_file() {
                return Some(candidato);
            }
        }
    }
    None
}

/// Directorio con el ffmpeg empaquetado (MSI) o preparado en desarrollo.
pub fn buscar_ffmpeg_dir(config: &AppConfig) -> Option<PathBuf> {
    for dir in directorios_binarios(config) {
        if dir.join("ffmpeg.exe").is_file() || dir.join("ffmpeg").is_file() {
            return Some(dir);
        }
    }
    None
}

/// Ruta del binario ffmpeg empaquetado, o `None` si no está.
pub fn buscar_ffmpeg_bin(config: &AppConfig) -> Option<PathBuf> {
    if let Some(path) = env_override(&["OPENWAVE_FFMPEG", "OPENWAVE_FFMPEG_BIN"]) {
        return Some(path);
    }
    for dir in directorios_binarios(config) {
        for nombre in ["ffmpeg.exe", "ffmpeg"] {
            let candidato = dir.join(nombre);
            if candidato.is_file() {
                return Some(candidato);
            }
        }
    }
    None
}

/// Busca yt-dlp en el bundle, en desarrollo y por último en el PATH.
pub fn buscar_ytdlp_bin(config: &AppConfig) -> Option<PathBuf> {
    if let Some(path) = env_override(&["OPENWAVE_YTDLP", "OPENWAVE_YTDLP_BIN"]) {
        return Some(path);
    }
    let nombres = ["yt-dlp.exe", "yt-dlp_linux", "yt-dlp"];
    if let Some(encontrado) = buscar_por_nombres(&directorios_binarios(config), &nombres) {
        return Some(encontrado);
    }
    if let Some(path_env) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_env) {
            for nombre in nombres {
                let candidato = dir.join(nombre);
                if candidato.is_file() {
                    return Some(candidato);
                }
            }
        }
    }
    None
}

fn buscar_qjs(config: &AppConfig) -> Option<PathBuf> {
    if let Some(path) = env_override(&["OPENWAVE_QJS", "OPENWAVE_QJS_BIN"]) {
        return Some(path);
    }
    let nombres = if cfg!(windows) {
        ["qjs.exe", "qjs-windows-x86_64.exe", "qjs"]
    } else {
        ["qjs", "qjs-linux-x86_64", "qjs.exe"]
    };
    buscar_por_nombres(&directorios_binarios(config), &nombres)
}

/// Implementación de producción de [`VideoMediaBackend`] con yt-dlp/ffmpeg.
pub struct ProcessMediaBackend {
    config: Arc<AppConfig>,
    ytdlp_override: Option<PathBuf>,
    ffmpeg_override: Option<PathBuf>,
}

impl ProcessMediaBackend {
    pub fn new(config: Arc<AppConfig>) -> Self {
        Self {
            config,
            ytdlp_override: None,
            ffmpeg_override: None,
        }
    }

    /// Constructor para pruebas manuales: fuerza las rutas de los binarios.
    pub fn with_binaries(
        config: Arc<AppConfig>,
        ytdlp: Option<PathBuf>,
        ffmpeg: Option<PathBuf>,
    ) -> Self {
        Self {
            config,
            ytdlp_override: ytdlp,
            ffmpeg_override: ffmpeg,
        }
    }

    fn ytdlp_bin(&self) -> Option<PathBuf> {
        self.ytdlp_override
            .clone()
            .or_else(|| buscar_ytdlp_bin(&self.config))
    }

    fn ffmpeg_path(&self) -> Option<PathBuf> {
        self.ffmpeg_override
            .clone()
            .or_else(|| buscar_ffmpeg_bin(&self.config))
    }

    fn add_common_args(&self, cmd: &mut Command, progress_template: bool) {
        cmd.arg("--ignore-config")
            .arg("--no-playlist")
            .arg("--no-warnings")
            .arg("--newline")
            .arg("--socket-timeout")
            .arg("30")
            .arg("--cache-dir")
            .arg(&self.config.yt_dlp_cache_dir);
        if progress_template {
            cmd.arg("--progress-template")
                .arg("download:OWPROGRESS %(progress._percent_str)s %(progress.status)s");
        }
        for runtime in ["deno", "node", "bun"] {
            cmd.arg("--js-runtimes").arg(runtime);
        }
        let quickjs = match buscar_qjs(&self.config) {
            Some(ruta) => format!("quickjs:{}", ruta.display()),
            None => "quickjs".to_string(),
        };
        cmd.arg("--js-runtimes").arg(quickjs);
        if let Some(ffmpeg) = self.ffmpeg_path() {
            if let Some(dir) = ffmpeg.parent().filter(|d| !d.as_os_str().is_empty()) {
                cmd.arg("--ffmpeg-location").arg(dir);
            }
        }
    }

    fn build_video_command(
        &self,
        source_id: &str,
        attempt: &DownloadAttempt,
        out_template: &Path,
    ) -> ApiResult<Command> {
        let bin = self
            .ytdlp_bin()
            .ok_or_else(|| AppError::service_unavailable("yt-dlp no disponible"))?;
        let mut cmd = Command::new(bin);
        self.add_common_args(&mut cmd, true);
        cmd.arg("-f").arg(&attempt.format);
        if let Some(merge) = &attempt.merge_output_format {
            cmd.arg("--merge-output-format").arg(merge);
        }
        if let Some(client) = &attempt.player_client {
            cmd.arg("--extractor-args")
                .arg(format!("youtube:player_client={client}"));
        }
        if let Some(cookie) = &attempt.cookie_file {
            if cookie.is_file() {
                cmd.arg("--cookies").arg(cookie);
            }
        }
        if let Some(browser) = &attempt.browser {
            cmd.arg("--cookies-from-browser").arg(browser);
        }
        if let Some(addr) = &attempt.source_address {
            cmd.arg("--source-address").arg(addr);
        }
        cmd.arg("-o").arg(out_template);
        cmd.arg(format!("https://www.youtube.com/watch?v={source_id}"));
        Ok(cmd)
    }

    fn build_audio_command(
        &self,
        video_id: &str,
        attempt: &AudioAttempt,
        out_template: &Path,
    ) -> ApiResult<Command> {
        let bin = self
            .ytdlp_bin()
            .ok_or_else(|| AppError::service_unavailable("yt-dlp no disponible"))?;
        let mut cmd = Command::new(bin);
        self.add_common_args(&mut cmd, false);
        cmd.arg("-f").arg("bestaudio/best");
        if let Some(client) = &attempt.player_client {
            cmd.arg("--extractor-args")
                .arg(format!("youtube:player_client={client}"));
        }
        if let Some(cookie) = &attempt.cookie_file {
            if cookie.is_file() {
                cmd.arg("--cookies").arg(cookie);
            }
        }
        if let Some(browser) = &attempt.browser {
            cmd.arg("--cookies-from-browser").arg(browser);
        }
        cmd.arg("-o").arg(out_template);
        cmd.arg(format!("https://www.youtube.com/watch?v={video_id}"));
        Ok(cmd)
    }
}

#[async_trait]
impl VideoMediaBackend for ProcessMediaBackend {
    async fn download_video(
        &self,
        source_id: &str,
        attempt: &DownloadAttempt,
        out_template: &Path,
        cancel: &CancelToken,
        progress: ProgressCallback,
    ) -> ApiResult<()> {
        let cmd = self.build_video_command(source_id, attempt, out_template)?;
        let finished = Arc::new(AtomicBool::new(false));
        let cb_wrap: ProgressCallback = {
            let cb = progress.clone();
            let fin = Arc::clone(&finished);
            Arc::new(move |ev| {
                if matches!(ev, MediaProgressEvent::Finished) {
                    fin.store(true, Ordering::SeqCst);
                }
                cb(ev);
            })
        };
        let salida = run_process(
            cmd,
            cancel,
            Some(PROCESS_TIMEOUT),
            Some(Arc::clone(&cb_wrap)),
        )
        .await?;
        if !salida.success {
            let detalle = sanitize_error_text(
                &String::from_utf8_lossy(&salida.stderr_tail),
                attempt.cookie_file.as_deref(),
                &salida.stdout_tail,
            );
            return Err(AppError::internal(format!("yt-dlp falló: {detalle}")));
        }
        if !finished.load(Ordering::SeqCst) {
            cb_wrap(MediaProgressEvent::Finished);
        }
        Ok(())
    }

    async fn download_audio(
        &self,
        video_id: &str,
        attempt: &AudioAttempt,
        out_template: &Path,
        cancel: &CancelToken,
    ) -> ApiResult<()> {
        let cmd = self.build_audio_command(video_id, attempt, out_template)?;
        let salida = run_process(cmd, cancel, Some(PROCESS_TIMEOUT), None).await?;
        if !salida.success {
            let detalle = sanitize_error_text(
                &String::from_utf8_lossy(&salida.stderr_tail),
                attempt.cookie_file.as_deref(),
                &salida.stdout_tail,
            );
            return Err(AppError::internal(format!("yt-dlp falló: {detalle}")));
        }
        Ok(())
    }

    async fn probe_resolution(
        &self,
        path: &Path,
        cancel: &CancelToken,
    ) -> ApiResult<Option<(u32, u32)>> {
        let Some(ffmpeg) = self.ffmpeg_path() else {
            return Ok(None);
        };
        let mut cmd = Command::new(ffmpeg);
        cmd.arg("-hide_banner").arg("-i").arg(path);
        match run_process(cmd, cancel, Some(PROBE_TIMEOUT), None).await {
            Err(e) => {
                if cancel.is_cancelled() {
                    Err(e)
                } else {
                    tracing::debug!("vídeo: no se pudo medir la resolución: {e}");
                    Ok(None)
                }
            }
            Ok(salida) => {
                let salida_texto = String::from_utf8_lossy(&salida.stderr_tail);
                let estandar = String::from_utf8_lossy(&salida.stdout_tail);
                Ok(parsear_resolucion_ffmpeg(&salida_texto)
                    .or_else(|| parsear_resolucion_ffmpeg(&estandar)))
            }
        }
    }

    fn ffmpeg_bin(&self) -> Option<PathBuf> {
        self.ffmpeg_path()
    }
}

struct ProcessOutput {
    success: bool,
    stdout_tail: Vec<u8>,
    stderr_tail: Vec<u8>,
}

struct ProcessGuard {
    pid: u32,
    armed: bool,
}

impl ProcessGuard {
    fn new(pid: u32) -> Self {
        Self {
            pid,
            armed: pid != 0,
        }
    }
    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for ProcessGuard {
    fn drop(&mut self) {
        if self.armed {
            kill_tree_immediate(self.pid);
        }
    }
}

fn kill_tree_immediate(pid: u32) {
    if pid == 0 {
        return;
    }
    #[cfg(unix)]
    {
        const SIGKILL: i32 = 9;
        extern "C" {
            fn kill(pid: i32, sig: i32) -> i32;
        }
        // El hijo se crea en su propio grupo de procesos (pgid == pid).
        unsafe {
            kill(-(pid as i32), SIGKILL);
            kill(pid as i32, SIGKILL);
        }
    }
    #[cfg(windows)]
    {
        let _ = std::process::Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = pid;
    }
}

fn parsear_resolucion_ffmpeg(texto: &str) -> Option<(u32, u32)> {
    static RES_RE: OnceLock<Regex> = OnceLock::new();
    let re = RES_RE.get_or_init(|| Regex::new(r"Video:.*?(\d{2,5})x(\d{2,5})").expect("regex"));
    let caps = re.captures(texto)?;
    let ancho = caps.get(1)?.as_str().parse::<u32>().ok()?;
    let alto = caps.get(2)?.as_str().parse::<u32>().ok()?;
    Some((ancho, alto))
}

fn sanitize_error_text(stderr: &str, cookie_file: Option<&Path>, stdout: &[u8]) -> String {
    static URL_RE: OnceLock<Regex> = OnceLock::new();
    static HEADER_RE: OnceLock<Regex> = OnceLock::new();
    static BEARER_RE: OnceLock<Regex> = OnceLock::new();
    static COOKIE_VALUE_RE: OnceLock<Regex> = OnceLock::new();
    let re = URL_RE.get_or_init(|| Regex::new(r"https?://\S+").expect("regex"));
    let mut texto = if stderr.trim().is_empty() {
        String::from_utf8_lossy(stdout).to_string()
    } else {
        stderr.to_string()
    };
    texto = re.replace_all(&texto, "[url]").into_owned();
    if let Some(cookie) = cookie_file {
        if let Some(ruta) = cookie.to_str() {
            texto = texto.replace(ruta, "<cookies>");
        }
        if let Some(nombre) = cookie.file_name().and_then(|n| n.to_str()) {
            texto = texto.replace(nombre, "<cookies>");
        }
    }
    let header_re = HEADER_RE.get_or_init(|| {
        Regex::new(r"(?i)\b(?:cookie|set-cookie|authorization)\s*:\s*[^\r\n]+").expect("regex")
    });
    texto = header_re.replace_all(&texto, "<redacted>").into_owned();
    let bearer_re =
        BEARER_RE.get_or_init(|| Regex::new(r"(?i)\bbearer\s+[A-Za-z0-9._~+/=-]+").expect("regex"));
    texto = bearer_re
        .replace_all(&texto, "Bearer <redacted>")
        .into_owned();
    let cookie_value_re = COOKIE_VALUE_RE.get_or_init(|| {
        Regex::new(
            r"(?i)\b(?:SID|HSID|SSID|APISID|SAPISID|LOGIN_INFO|__Secure-[13]PSID|__Secure-[13]PAPISID)=[^;\s]+",
        )
        .expect("regex")
    });
    texto = cookie_value_re
        .replace_all(&texto, "<redacted>")
        .into_owned();
    texto = texto
        .lines()
        .filter(|linea| {
            let bajo = linea.trim_start().to_ascii_lowercase();
            !bajo.starts_with("cookie:")
                && !bajo.starts_with("authorization:")
                && !bajo.starts_with("set-cookie:")
        })
        .collect::<Vec<_>>()
        .join("\n");
    let limpio = texto.trim();
    let mut recorte: String = limpio
        .chars()
        .rev()
        .take(600)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    if recorte.is_empty() {
        recorte = "sin detalle".to_string();
    }
    recorte
}

async fn read_stream<R: AsyncRead + Unpin>(
    mut reader: R,
    max_tail: usize,
    progress: Option<ProgressCallback>,
) -> Vec<u8> {
    let mut tail = Vec::new();
    let mut line = Vec::new();
    let mut buf = [0u8; 4096];
    loop {
        let n = match reader.read(&mut buf).await {
            Ok(0) => break,
            Ok(n) => n,
            Err(_) => break,
        };
        let chunk = &buf[..n];
        tail.extend_from_slice(chunk);
        if tail.len() > max_tail {
            let cut = tail.len() - max_tail;
            tail.drain(..cut);
        }
        line.extend_from_slice(chunk);
        while let Some(pos) = line.iter().position(|b| *b == b'\n') {
            let l: Vec<u8> = line.drain(..=pos).collect();
            if let Some(cb) = &progress {
                let texto = String::from_utf8_lossy(&l);
                parse_progress_line(texto.trim_end_matches(|c| c == '\r' || c == '\n'), cb);
            }
        }
        if line.len() > 8192 {
            line.clear();
        }
    }
    if let Some(cb) = &progress {
        if !line.is_empty() {
            let texto = String::from_utf8_lossy(&line);
            parse_progress_line(texto.trim(), cb);
        }
    }
    tail
}

fn parse_progress_line(line: &str, cb: &ProgressCallback) {
    if let Some((_, resto)) = line.split_once("OWPROGRESS") {
        let tokens: Vec<&str> = resto.split_whitespace().collect();
        let pct = tokens.iter().find_map(|t| {
            let limpio = t.trim_end_matches('%');
            limpio.parse::<f64>().ok()
        });
        let finished = tokens.iter().any(|t| *t == "finished");
        if finished {
            cb(MediaProgressEvent::Finished);
        } else if let Some(pct) = pct {
            cb(MediaProgressEvent::Downloading(pct));
        }
        return;
    }
    let recortado = line.trim_start();
    if recortado.starts_with("[download]") {
        for token in recortado.split_whitespace() {
            if let Some(pct) = token.strip_suffix('%') {
                if let Ok(valor) = pct.parse::<f64>() {
                    cb(MediaProgressEvent::Downloading(valor));
                    return;
                }
            }
        }
    }
}

async fn run_process(
    mut cmd: Command,
    cancel: &CancelToken,
    timeout: Option<Duration>,
    progress: Option<ProgressCallback>,
) -> ApiResult<ProcessOutput> {
    if cancel.is_cancelled() {
        return Err(error_cancelado());
    }
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(unix)]
    {
        cmd.process_group(0);
    }
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = cmd
        .spawn()
        .map_err(|e| AppError::internal(format!("No se pudo lanzar el proceso: {e}")))?;
    let pid = child.id().unwrap_or(0);
    let mut guard = ProcessGuard::new(pid);
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let cb_out = progress.clone();
    let cb_err = progress;
    let out_task = tokio::spawn(async move {
        match stdout {
            Some(s) => read_stream(s, STDOUT_TAIL, cb_out).await,
            None => Vec::new(),
        }
    });
    let err_task = tokio::spawn(async move {
        match stderr {
            Some(s) => read_stream(s, STDERR_TAIL, cb_err).await,
            None => Vec::new(),
        }
    });

    enum Fin {
        Exited(std::io::Result<std::process::ExitStatus>),
        Cancelado,
        Timeout,
    }

    let mut wait_fut = Box::pin(child.wait());
    let mut sleep_fut = Box::pin(tokio::time::sleep(
        timeout.unwrap_or(Duration::from_secs(24 * 3600)),
    ));
    let fin = tokio::select! {
        res = &mut wait_fut => Fin::Exited(res),
        _ = cancel.cancelled() => {
            kill_tree_immediate(pid);
            guard.disarm();
            let _ = (&mut wait_fut).await;
            Fin::Cancelado
        }
        _ = &mut sleep_fut, if timeout.is_some() => {
            kill_tree_immediate(pid);
            guard.disarm();
            let _ = (&mut wait_fut).await;
            Fin::Timeout
        }
    };
    if matches!(fin, Fin::Exited(_)) {
        guard.disarm();
    }
    let out_tail = out_task.await.unwrap_or_default();
    let err_tail = err_task.await.unwrap_or_default();
    match fin {
        Fin::Exited(Ok(status)) => Ok(ProcessOutput {
            success: status.success(),
            stdout_tail: out_tail,
            stderr_tail: err_tail,
        }),
        Fin::Exited(Err(e)) => Err(AppError::internal(format!(
            "No se pudo esperar al proceso: {e}"
        ))),
        Fin::Cancelado => Err(error_cancelado()),
        Fin::Timeout => Err(AppError::internal("El proceso agotó el tiempo de espera")),
    }
}

// ---------------------------------------------------------------------------
// Gestor del vídeo de fondo
// ---------------------------------------------------------------------------

/// Gestor del vídeo de fondo.
pub struct VideoBackgroundManager {
    pub(crate) deps: Arc<ServiceRegistry>,
    media: Arc<dyn VideoMediaBackend>,
    locks: StdMutex<HashMap<String, Arc<TokioMutex<()>>>>,
    active: StdMutex<HashMap<String, CancelToken>>,
}

impl VideoBackgroundManager {
    /// Constructor concreto usado por `state.rs`.
    pub fn new(deps: Arc<ServiceRegistry>) -> Self {
        let media: Arc<dyn VideoMediaBackend> =
            Arc::new(ProcessMediaBackend::new(Arc::clone(&deps.config)));
        Self::with_media(deps, media)
    }

    /// Construye el gestor con un backend de medios inyectado (tests/manual).
    pub fn with_media(deps: Arc<ServiceRegistry>, media: Arc<dyn VideoMediaBackend>) -> Self {
        Self {
            deps,
            media,
            locks: StdMutex::new(HashMap::new()),
            active: StdMutex::new(HashMap::new()),
        }
    }

    /// Cancela la preparación en curso de un vídeo (si la hay).
    pub fn cancel_video(&self, video_id: &str) -> bool {
        let guard = self
            .active
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        if let Some(token) = guard.get(video_id) {
            token.cancel();
            true
        } else {
            false
        }
    }

    fn lock_for(&self, video_id: &str) -> Arc<TokioMutex<()>> {
        let mut guard = self
            .locks
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        guard
            .entry(video_id.to_string())
            .or_insert_with(|| Arc::new(TokioMutex::new(())))
            .clone()
    }

    async fn set_progress_async(&self, video_id: &str, progress: Progress) {
        if let Err(e) = self
            .deps
            .cache()
            .set_video_progress(video_id, progress)
            .await
        {
            tracing::warn!("vídeo {video_id}: no se pudo guardar el progreso: {e}");
        }
    }

    async fn cookie_path(&self) -> Option<PathBuf> {
        match self.deps.cookies().cookie_file().await {
            Ok(path) => path,
            Err(e) => {
                tracing::debug!("vídeo: cookies.txt no disponible: {e}");
                None
            }
        }
    }

    async fn browser_variants(&self) -> Vec<String> {
        match self.deps.cookies().auth_variants().await {
            Ok(variants) => parse_browser_variants(&variants),
            Err(e) => {
                tracing::debug!("vídeo: variantes de cookies no disponibles: {e}");
                Vec::new()
            }
        }
    }

    async fn probe_resolution_cancel(
        &self,
        path: &Path,
        cancel: &CancelToken,
    ) -> ApiResult<Option<(u32, u32)>> {
        self.media.probe_resolution(path, cancel).await
    }

    async fn resolucion_fichero(&self, path: &Path) -> Option<(u32, u32)> {
        let cancel = CancelToken::new();
        match self.media.probe_resolution(path, &cancel).await {
            Ok(res) => res,
            Err(e) => {
                tracing::debug!("vídeo: no se pudo medir la resolución: {e}");
                None
            }
        }
    }

    async fn resolucion_real(&self, video_id: &str) -> Option<(u32, u32)> {
        let path = ruta_salida(&self.deps.config, video_id)?;
        self.resolucion_fichero(&path).await
    }

    async fn clase_fichero(&self, path: &Path) -> Option<u32> {
        let (ancho, alto) = self.resolucion_fichero(path).await?;
        Some(clase_alto(ancho, alto))
    }

    async fn cookies_nuevas_tras(&self, ruta: &Path) -> bool {
        let Some(cookies) = self.cookie_path().await else {
            return false;
        };
        let (Ok(cookies_meta), Ok(video_meta)) =
            (std::fs::metadata(&cookies), std::fs::metadata(ruta))
        else {
            return false;
        };
        let (Ok(cookies_mtime), Ok(video_mtime)) = (cookies_meta.modified(), video_meta.modified())
        else {
            return false;
        };
        match video_mtime.checked_add(Duration::from_secs(1)) {
            Some(limite) => cookies_mtime > limite,
            None => false,
        }
    }

    async fn calidad_suficiente_interna(
        &self,
        video_id: &str,
        max_alto: Option<u32>,
    ) -> ApiResult<bool> {
        if !is_valid_video_id(video_id) || ruta_salida(&self.deps.config, video_id).is_none() {
            return Ok(false);
        }
        let tope = cap_alto(max_alto);
        let mut dims = medida_dims(&self.deps.config, video_id);
        if dims.is_none() {
            let real = self.resolucion_real(video_id).await;
            if let Some((ancho, alto)) = real {
                guardar_medida(&self.deps.config, video_id, ancho, alto);
                dims = Some((Some(ancho), alto));
            } else {
                let prometida = calidad_prometida(&self.deps.config, video_id);
                let alto_v = prometida.unwrap_or(ALTO_DEFECTO);
                dims = Some((None, alto_v));
            }
        }
        let (ancho, alto) = dims.expect("dims siempre presente");
        if alcanza(ancho, Some(alto), tope) {
            return Ok(true);
        }
        if tope > TOPE_SESION
            && alcanza(ancho, Some(alto), TOPE_SESION)
            && self.cookie_path().await.is_none()
        {
            // Sin cookies.txt YouTube no sirve más de 1080p.
            return Ok(true);
        }
        let Some(ruta) = ruta_salida(&self.deps.config, video_id) else {
            return Ok(false);
        };
        let Ok(meta) = std::fs::metadata(&ruta) else {
            return Ok(false);
        };
        let Ok(mtime) = meta.modified() else {
            return Ok(false);
        };
        let edad = SystemTime::now()
            .duration_since(mtime)
            .unwrap_or(Duration::ZERO);
        Ok(edad < Duration::from_secs(REINTENTO_SEG) && !self.cookies_nuevas_tras(&ruta).await)
    }

    fn limpiar_temporales(&self, video_id: &str) {
        let prefijo = format!("{video_id}.try");
        let Ok(entries) = std::fs::read_dir(&self.deps.config.video_dir) else {
            return;
        };
        for entry in entries.flatten() {
            let nombre = entry.file_name();
            let Some(nombre) = nombre.to_str() else {
                continue;
            };
            if nombre.starts_with(&prefijo) {
                if let Ok(meta) = entry.metadata() {
                    if meta.is_file() {
                        let _ = std::fs::remove_file(entry.path());
                    }
                }
            }
        }
    }

    fn temporal(&self, video_id: &str, intento: usize) -> Option<PathBuf> {
        for ext in FINAL_EXTS {
            let p = self
                .deps
                .config
                .video_dir
                .join(format!("{video_id}.try{intento}.{ext}"));
            if p.is_file() {
                return Some(p);
            }
        }
        None
    }

    async fn descargar(
        &self,
        video_id: &str,
        fuente_id: &str,
        max_alto: Option<u32>,
        cancel: &CancelToken,
        progress: &ProgressCallback,
    ) -> ApiResult<()> {
        self.limpiar_temporales(video_id);
        let resultado = self
            .descargar_interna(video_id, fuente_id, max_alto, cancel, progress)
            .await;
        self.limpiar_temporales(video_id);
        resultado
    }

    async fn descargar_interna(
        &self,
        video_id: &str,
        fuente_id: &str,
        max_alto: Option<u32>,
        cancel: &CancelToken,
        progress: &ProgressCallback,
    ) -> ApiResult<()> {
        let tope = cap_alto(max_alto);
        let esc = escaleras(tope);
        let mut attempts: Vec<DownloadAttempt> = Vec::new();
        let file_auth = self.cookie_path().await;
        if let Some(cookie) = file_auth {
            attempts.push(esc.mp4.clone().con_cookie(cookie));
        }
        attempts.extend([
            esc.embedded.clone(),
            esc.mp4.clone(),
            esc.mp4_android.clone(),
            esc.webm_android.clone(),
        ]);
        for browser in self.browser_variants().await {
            attempts.push(esc.mp4.clone().con_browser(browser.clone()));
            attempts.push(esc.webm_android.clone().con_browser(browser));
        }
        attempts.push(esc.embedded.clone());
        attempts.push(esc.mp4.clone());

        let mut mejor: Option<(u32, PathBuf)> = None;
        let mut last_error: Option<String> = None;
        let mut ipv4_encolada = false;
        let mut n = 0usize;
        while n < attempts.len() {
            if cancel.is_cancelled() {
                return Err(error_cancelado());
            }
            let attempt = attempts[n].clone();
            let outtmpl = self
                .deps
                .config
                .video_dir
                .join(format!("{video_id}.try{n}.%(ext)s"));
            let resultado = self
                .media
                .download_video(fuente_id, &attempt, &outtmpl, cancel, Arc::clone(progress))
                .await;
            if let Err(e) = resultado {
                if cancel.is_cancelled() {
                    return Err(error_cancelado());
                }
                tracing::warn!("vídeo {video_id} intento {n} fallido: {}", e.detail);
                let bloqueo = BOT_MARKERS.iter().any(|marca| e.detail.contains(marca));
                if !ipv4_encolada && bloqueo {
                    ipv4_encolada = true;
                    tracing::info!(
                        "vídeo {video_id}: bloqueo de bots de YouTube; reintento forzado a IPv4"
                    );
                    attempts.push(esc.embedded.clone().con_source_address(IPV4_FORZADA));
                    attempts.push(esc.mp4.clone().con_source_address(IPV4_FORZADA));
                }
                last_error = Some(e.detail);
                n += 1;
                continue;
            }
            let Some(nuevo) = self.temporal(video_id, n) else {
                n += 1;
                continue;
            };
            let clase = match self.probe_resolution_cancel(&nuevo, cancel).await {
                Ok(res) => res.map(|(w, h)| clase_alto(w, h)),
                Err(e) => {
                    if cancel.is_cancelled() {
                        return Err(error_cancelado());
                    }
                    tracing::debug!(
                        "vídeo {video_id}: no se pudo medir el intento: {}",
                        e.detail
                    );
                    None
                }
            };
            match clase {
                None => {
                    if mejor.is_none() {
                        mejor = Some((0, nuevo));
                    }
                    break;
                }
                Some(clase) => {
                    if mejor
                        .as_ref()
                        .is_none_or(|(mejor_clase, _)| clase > *mejor_clase)
                    {
                        if let Some((_, viejo)) = mejor.take() {
                            let _ = std::fs::remove_file(viejo);
                        }
                        mejor = Some((clase, nuevo));
                    } else {
                        let _ = std::fs::remove_file(&nuevo);
                    }
                    if clase >= tope / 2 {
                        break;
                    }
                }
            }
            n += 1;
        }
        self.publicar_mejor(video_id, mejor, last_error).await
    }

    async fn publicar_mejor(
        &self,
        video_id: &str,
        mejor: Option<(u32, PathBuf)>,
        last_error: Option<String>,
    ) -> ApiResult<()> {
        let Some((clase, ruta)) = mejor else {
            if ruta_salida(&self.deps.config, video_id).is_some() {
                tracing::warn!(
                    "vídeo {video_id}: la descarga nueva falló{}; se conserva el clip en disco",
                    last_error
                        .as_ref()
                        .map(|e| format!(" ({e})"))
                        .unwrap_or_default()
                );
                return Ok(());
            }
            let detalle = last_error.map(|e| format!(": {e}")).unwrap_or_default();
            return Err(AppError::internal(format!(
                "No se pudo preparar el vídeo{detalle}"
            )));
        };
        let actual = ruta_salida(&self.deps.config, video_id);
        if clase > 0 {
            if let Some(actual_path) = &actual {
                let clase_actual = self.clase_fichero(actual_path).await;
                if clase_actual.is_some_and(|c| c >= clase) {
                    let _ = std::fs::remove_file(&ruta);
                    tracing::info!(
                        "vídeo {video_id}: la descarga nueva no mejora el clip en disco"
                    );
                    return Ok(());
                }
            }
        }
        if let Some(actual_path) = &actual {
            let _ = std::fs::remove_file(actual_path);
        }
        if let Err(e) = std::fs::create_dir_all(&self.deps.config.video_dir) {
            return Err(AppError::internal(format!(
                "No se pudo crear el directorio de vídeo: {e}"
            )));
        }
        let ext = ruta.extension().and_then(|e| e.to_str()).unwrap_or("mp4");
        let destino = self.deps.config.video_dir.join(format!("{video_id}.{ext}"));
        std::fs::rename(&ruta, &destino)
            .map_err(|e| AppError::internal(format!("No se pudo publicar el vídeo: {e}")))?;
        Ok(())
    }

    async fn guardar_desfase_silencioso(&self, video_id: &str, desfase: f64) {
        if let Err(e) = self
            .deps
            .database()
            .set_desfase_videoclip(video_id, Some(desfase))
            .await
        {
            tracing::debug!("vídeo {video_id}: no se pudo guardar el desfase: {e}");
        }
    }

    async fn descargar_audio_cancion(
        &self,
        video_id: &str,
        destino: &Path,
        cancel: &CancelToken,
    ) -> ApiResult<PathBuf> {
        let mut attempts: Vec<AudioAttempt> = Vec::new();
        if let Some(cookie) = self.cookie_path().await {
            attempts.push(AudioAttempt {
                cookie_file: Some(cookie),
                ..AudioAttempt::default()
            });
        }
        attempts.push(AudioAttempt {
            player_client: Some("web_embedded".to_string()),
            ..AudioAttempt::default()
        });
        attempts.push(AudioAttempt::default());
        attempts.push(AudioAttempt {
            player_client: Some("android".to_string()),
            ..AudioAttempt::default()
        });
        for browser in self.browser_variants().await {
            attempts.push(AudioAttempt {
                browser: Some(browser),
                ..AudioAttempt::default()
            });
        }
        let outtmpl = destino.join("cancion.%(ext)s");
        let mut ultimo: Option<String> = None;
        for attempt in attempts {
            if cancel.is_cancelled() {
                return Err(error_cancelado());
            }
            match self
                .media
                .download_audio(video_id, &attempt, &outtmpl, cancel)
                .await
            {
                Ok(()) => {
                    if let Some(producido) = buscar_audio_producido(destino) {
                        return Ok(producido);
                    }
                }
                Err(e) => {
                    if cancel.is_cancelled() {
                        return Err(error_cancelado());
                    }
                    tracing::warn!("desfase: descarga de audio fallida: {}", e.detail);
                    ultimo = Some(e.detail);
                }
            }
        }
        Err(AppError::internal(format!(
            "No se pudo descargar la canción para medir el desfase{}",
            ultimo.map(|e| format!(": {e}")).unwrap_or_default()
        )))
    }

    async fn resolver_desfase(
        &self,
        video_id: &str,
        fuente_id: &str,
        usar_oficial: bool,
        cancel: &CancelToken,
    ) -> ApiResult<Option<f64>> {
        let (desajuste, guardado) = self.deps.database().get_desfase_videoclip(video_id).await?;
        if let Some(guardado) = guardado {
            return Ok(Some(guardado));
        }
        if desajuste.is_none() && usar_oficial && fuente_id != video_id {
            return Ok(None);
        }
        if !usar_oficial
            || fuente_id == video_id
            || desajuste.is_some_and(|d| d <= DESAJUSTE_SIN_MEDIDA)
        {
            self.guardar_desfase_silencioso(video_id, 0.0).await;
            return Ok(Some(0.0));
        }
        let Some(video_path) = ruta_salida(&self.deps.config, video_id) else {
            tracing::warn!("desfase: no hay fichero de vídeo para medir {video_id}");
            self.guardar_desfase_silencioso(video_id, 0.0).await;
            return Ok(Some(0.0));
        };
        let Some(ffmpeg) = self.media.ffmpeg_bin() else {
            tracing::warn!("desfase: no hay ffmpeg para medir el desfase de {video_id}");
            self.guardar_desfase_silencioso(video_id, 0.0).await;
            return Ok(Some(0.0));
        };
        let ffmpeg_str = ffmpeg.to_string_lossy().to_string();
        let destino = temp_dir("ow-desfase-")
            .map_err(|e| AppError::internal(format!("No se pudo crear el temporal: {e}")))?;
        let ruta_cancion = self
            .descargar_audio_cancion(video_id, destino.path(), cancel)
            .await?;
        let offset = self
            .deps
            .desfase()
            .measure(&video_path, &ruta_cancion, &ffmpeg_str)
            .await?;
        drop(destino);
        match offset {
            None => Ok(None),
            Some(valor) => {
                self.guardar_desfase_silencioso(video_id, valor).await;
                tracing::info!("desfase de {video_id}: {valor:+.2} s");
                Ok(Some(valor))
            }
        }
    }

    async fn prepare_video_inner(
        &self,
        video_id: &str,
        use_official: bool,
        max_height: Option<u32>,
        cancel: &CancelToken,
    ) -> ApiResult<()> {
        self.set_progress_async(
            video_id,
            Progress {
                status: "downloading".to_string(),
                progress: 0.0,
                ..Progress::default()
            },
        )
        .await;

        let fuente_id = if use_official {
            match self
                .deps
                .videoclip()
                .resolve_videoclip(video_id, true)
                .await?
            {
                Some(id) => id,
                None => {
                    tracing::info!("vídeo {video_id}: sin videoclip oficial, se usa la portada");
                    self.set_progress_async(
                        video_id,
                        Progress {
                            status: "sin_video".to_string(),
                            progress: 100.0,
                            ..Progress::default()
                        },
                    )
                    .await;
                    return Ok(());
                }
            }
        } else {
            video_id.to_string()
        };
        if cancel.is_cancelled() {
            return Err(error_cancelado());
        }

        if self
            .calidad_suficiente_interna(video_id, max_height)
            .await?
        {
            tracing::info!("skip descarga {video_id}: ya preparado");
        } else {
            if ruta_salida(&self.deps.config, video_id).is_some() {
                tracing::info!(
                    "vídeo {video_id}: se repite la descarga con tope {}p",
                    cap_alto(max_height)
                );
            }
            let (tx, mut rx) = mpsc::unbounded_channel::<MediaProgressEvent>();
            let progress: ProgressCallback = Arc::new(move |ev| {
                let _ = tx.send(ev);
            });
            let cache = self.deps.cache();
            let vid_cache = video_id.to_string();
            let progress_task = tokio::spawn(async move {
                while let Some(ev) = rx.recv().await {
                    let progress = match ev {
                        MediaProgressEvent::Downloading(pct) => Progress {
                            status: "downloading".to_string(),
                            progress: pct,
                            ..Progress::default()
                        },
                        MediaProgressEvent::Finished => Progress {
                            status: "muxing".to_string(),
                            progress: 100.0,
                            ..Progress::default()
                        },
                    };
                    if let Err(e) = cache.set_video_progress(&vid_cache, progress).await {
                        tracing::warn!("vídeo {vid_cache}: no se pudo guardar el progreso: {e}");
                    }
                }
            });
            let resultado = self
                .descargar(video_id, &fuente_id, max_height, cancel, &progress)
                .await;
            drop(progress);
            let _ = progress_task.await;
            resultado?;

            let real = match self
                .probe_resolution_cancel(
                    &ruta_salida(&self.deps.config, video_id)
                        .unwrap_or_else(|| ruta_video(&self.deps.config, video_id)),
                    cancel,
                )
                .await
            {
                Ok(res) => res,
                Err(e) => {
                    if cancel.is_cancelled() {
                        return Err(error_cancelado());
                    }
                    tracing::debug!(
                        "vídeo {video_id}: no se pudo medir la resolución final: {}",
                        e.detail
                    );
                    None
                }
            };
            if let Some((ancho, alto)) = real {
                guardar_medida(&self.deps.config, video_id, ancho, alto);
            } else {
                guardar_prometida(&self.deps.config, video_id, cap_alto(max_height));
            }
            self.evict_if_needed_interna().await?;
        }

        if cancel.is_cancelled() {
            return Err(error_cancelado());
        }
        let desfase = self
            .resolver_desfase(video_id, &fuente_id, use_official, cancel)
            .await?;
        let desfase_valor = match desfase {
            Some(valor) => valor,
            None => {
                tracing::warn!("vídeo {video_id}: desfase no medible; se reproduce a la par");
                self.guardar_desfase_silencioso(video_id, 0.0).await;
                0.0
            }
        };
        self.set_progress_async(
            video_id,
            Progress {
                status: "done".to_string(),
                progress: 100.0,
                desfase: Some(desfase_valor),
                ..Progress::default()
            },
        )
        .await;
        tracing::info!("vídeo listo {video_id} (fuente {fuente_id}, desfase {desfase_valor})");
        Ok(())
    }

    async fn evict_if_needed_interna(&self) -> ApiResult<usize> {
        let limite = self.deps.config.video_cache_max_bytes;
        let mut total = self.cache_size_sync();
        if total <= limite {
            return Ok(0);
        }
        let mut archivos: Vec<((u64, u32), u64, PathBuf)> = Vec::new();
        let Ok(entries) = std::fs::read_dir(&self.deps.config.video_dir) else {
            return Ok(0);
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !es_final(&path) {
                continue;
            }
            let Ok(meta) = std::fs::metadata(&path) else {
                continue;
            };
            if !meta.is_file() {
                continue;
            }
            archivos.push((mtime_orden(&meta), meta.len(), path));
        }
        archivos.sort_by_key(|(orden, _, _)| *orden);
        let mut removed = 0usize;
        for (_, size, path) in archivos {
            if total <= limite {
                break;
            }
            if std::fs::remove_file(&path).is_ok() {
                let sidecar = path.with_extension("calidad");
                let _ = std::fs::remove_file(sidecar);
                total = total.saturating_sub(size);
                removed += 1;
            }
        }
        if removed > 0 {
            tracing::info!("Evicción de vídeos: {removed} eliminado(s)");
        }
        Ok(removed)
    }

    fn cache_size_sync(&self) -> u64 {
        let mut total = 0u64;
        let Ok(entries) = std::fs::read_dir(&self.deps.config.video_dir) else {
            return 0;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !es_final(&path) {
                continue;
            }
            if let Ok(meta) = std::fs::metadata(&path) {
                if meta.is_file() {
                    total = total.saturating_add(meta.len());
                }
            }
        }
        total
    }
}

fn parse_browser_variants(variants: &[serde_json::Value]) -> Vec<String> {
    let mut salida = Vec::new();
    for variant in variants {
        let Some(obj) = variant.as_object() else {
            if let Some(texto) = variant.as_str() {
                let texto = texto.trim();
                if !texto.is_empty() && !texto.contains('/') {
                    salida.push(texto.to_string());
                }
            }
            continue;
        };
        if obj.contains_key("cookiefile") {
            continue;
        }
        let Some(browser) = obj.get("cookiesfrombrowser") else {
            continue;
        };
        let nombre = match browser {
            serde_json::Value::Array(items) => {
                items.first().and_then(|v| v.as_str()).map(str::to_string)
            }
            serde_json::Value::String(s) => Some(s.clone()),
            serde_json::Value::Object(map) => map
                .get("browser")
                .and_then(|v| v.as_str())
                .map(str::to_string),
            _ => None,
        };
        if let Some(nombre) = nombre {
            if !nombre.is_empty() {
                salida.push(nombre);
            }
        }
    }
    salida
}

fn buscar_audio_producido(destino: &Path) -> Option<PathBuf> {
    let mut candidatos: Vec<PathBuf> = Vec::new();
    let entries = std::fs::read_dir(destino).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(nombre) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !nombre.starts_with("cancion.") {
            continue;
        }
        if nombre.ends_with(".part") || nombre.ends_with(".ytdl") {
            continue;
        }
        candidatos.push(path);
    }
    candidatos.sort();
    candidatos.into_iter().next()
}

#[async_trait]
impl VideoBackgroundService for VideoBackgroundManager {
    async fn prepare_video(
        &self,
        video_id: &str,
        use_official: bool,
        max_height: Option<u32>,
    ) -> ApiResult<()> {
        require_valid_video_id(video_id)?;
        let lock = self.lock_for(video_id);
        let _guard = lock.lock().await;
        let cancel = CancelToken::new();
        {
            let mut active = self
                .active
                .lock()
                .unwrap_or_else(|poison| poison.into_inner());
            active.insert(video_id.to_string(), cancel.clone());
        }
        let resultado = self
            .prepare_video_inner(video_id, use_official, max_height, &cancel)
            .await;
        {
            let mut active = self
                .active
                .lock()
                .unwrap_or_else(|poison| poison.into_inner());
            active.remove(video_id);
        }
        match resultado {
            Ok(()) => Ok(()),
            Err(err) => {
                // Fallo transitorio (red, yt-dlp, ffmpeg…): NO se cachea como
                // «sin videoclip». Si el fichero ya estaba descargado se
                // conserva, así el reintento solo repite la medición.
                tracing::error!(
                    "Vídeo de fondo: error al preparar {video_id}: {}",
                    err.detail
                );
                self.set_progress_async(
                    video_id,
                    Progress {
                        status: "error".to_string(),
                        progress: 0.0,
                        error: Some(err.detail.clone()),
                        ..Progress::default()
                    },
                )
                .await;
                Ok(())
            }
        }
    }

    async fn quality_sufficient(&self, video_id: &str, max_height: Option<u32>) -> ApiResult<bool> {
        self.calidad_suficiente_interna(video_id, max_height).await
    }

    async fn is_prepared(&self, video_id: &str) -> ApiResult<bool> {
        Ok(ruta_salida(&self.deps.config, video_id).is_some())
    }

    async fn output_path(&self, video_id: &str) -> ApiResult<Option<PathBuf>> {
        let ruta = ruta_salida(&self.deps.config, video_id);
        if ruta.is_some() {
            return Ok(ruta);
        }
        // Comprobar la disponibilidad del servicio de cookies (necesario para
        // preparar el vídeo) preserva el error controlado si el servicio aún
        // no está inicializado.
        if let Err(err) = self.deps.cookies().cookie_file().await {
            return Err(AppError::new(
                err.status.as_u16(),
                format!("video_background.output_path: {}", err.detail),
            ));
        }
        Ok(None)
    }

    async fn sin_videoclip(&self, video_id: &str) -> ApiResult<bool> {
        let (consultado, oficial) = self
            .deps
            .database()
            .get_videoclip_oficial(video_id, Some(VIGENCIA_SIN_CLIP))
            .await?;
        Ok(consultado && oficial.is_none())
    }

    async fn saved_desfase(&self, video_id: &str) -> ApiResult<f64> {
        let (_, desfase) = self.deps.database().get_desfase_videoclip(video_id).await?;
        Ok(desfase.unwrap_or(0.0))
    }

    async fn list_cached_videos(&self) -> ApiResult<Vec<CachedVideo>> {
        let mut entradas = Vec::new();
        let Ok(entries) = std::fs::read_dir(&self.deps.config.video_dir) else {
            return Ok(entradas);
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !es_final(&path) {
                continue;
            }
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            if stem.contains('.') {
                continue;
            }
            let Ok(meta) = std::fs::metadata(&path) else {
                continue;
            };
            if !meta.is_file() {
                continue;
            }
            entradas.push(CachedVideo {
                video_id: stem.to_string(),
                size: meta.len(),
                date: mtime_epoch(&meta),
                quality: clase_guardada(&self.deps.config, stem).map(|c| c as i32),
            });
        }
        entradas.sort_by(|a, b| b.date.cmp(&a.date));
        Ok(entradas)
    }

    async fn cache_size(&self) -> ApiResult<u64> {
        Ok(self.cache_size_sync())
    }

    async fn evict_if_needed(&self) -> ApiResult<usize> {
        self.evict_if_needed_interna().await
    }

    async fn delete_video(&self, video_id: &str) -> ApiResult<bool> {
        if !is_valid_video_id(video_id) {
            return Ok(false);
        }
        self.cancel_video(video_id);
        let mut removed = false;
        let prefijo = format!("{video_id}.");
        if let Ok(entries) = std::fs::read_dir(&self.deps.config.video_dir) {
            for entry in entries.flatten() {
                let nombre = entry.file_name();
                let Some(nombre) = nombre.to_str() else {
                    continue;
                };
                if nombre.starts_with(&prefijo) {
                    if let Ok(meta) = entry.metadata() {
                        if meta.is_file() && std::fs::remove_file(entry.path()).is_ok() {
                            removed = true;
                        }
                    }
                }
            }
        }
        if let Err(e) = self
            .deps
            .database()
            .delete_videoclip_oficial(video_id)
            .await
        {
            tracing::debug!("vídeo {video_id}: no se pudo olvidar el videoclip: {e}");
        }
        Ok(removed)
    }

    async fn delete_all_videos(&self) -> ApiResult<VideoClearResult> {
        {
            let active = self
                .active
                .lock()
                .unwrap_or_else(|poison| poison.into_inner());
            for token in active.values() {
                token.cancel();
            }
        }
        let mut n = 0usize;
        let mut bytes = 0u64;
        if let Ok(entries) = std::fs::read_dir(&self.deps.config.video_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                let Ok(meta) = std::fs::metadata(&path) else {
                    continue;
                };
                if !meta.is_file() {
                    continue;
                }
                let size = meta.len();
                if std::fs::remove_file(&path).is_ok() {
                    n += 1;
                    bytes = bytes.saturating_add(size);
                }
            }
        }
        if let Err(e) = self.deps.database().delete_all_videoclip_oficial().await {
            tracing::debug!("vídeos: no se pudieron olvidar los videoclips: {e}");
        }
        if n > 0 {
            tracing::info!(
                "Caché de vídeos vaciada: {n} fichero(s), {:.1} MB",
                bytes as f64 / 1_048_576.0
            );
        }
        Ok(VideoClearResult { n, bytes })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tope_y_escaleras() {
        assert_eq!(cap_alto(None), 1080);
        assert_eq!(cap_alto(Some(0)), 720);
        assert_eq!(cap_alto(Some(720)), 720);
        assert_eq!(cap_alto(Some(2160)), 2160);
        assert_eq!(cap_alto(Some(4320)), 2160);

        let esc = escaleras(1080);
        for e in [&esc.embedded, &esc.mp4, &esc.mp4_android, &esc.webm_android] {
            assert!(e.format.contains("height<=1080"));
            assert!(!e.format.contains("[height=1080]"));
        }
        assert!(esc.mp4.format.ends_with("/bv*+ba/b"));
        assert!(esc.embedded.format.ends_with("/bv*+ba/b"));

        let esc4k = escaleras(2160);
        for e in [
            &esc4k.embedded,
            &esc4k.mp4,
            &esc4k.mp4_android,
            &esc4k.webm_android,
        ] {
            assert!(e.format.contains("height<=2160"));
            assert!(!e.format.contains("[height=2160]"));
        }
    }

    #[test]
    fn clase_y_alcance() {
        assert_eq!(clase_alto(1920, 720), 1080);
        assert_eq!(clase_alto(1920, 1038), 1080);
        assert!(alcanza(Some(1920), Some(720), 1080));
        assert!(!alcanza(Some(1280), Some(720), 1080));
        assert!(alcanza(None, Some(2160), 2160));
    }

    #[test]
    fn parsea_resolucion_de_ffmpeg() {
        assert_eq!(
            parsear_resolucion_ffmpeg("Stream #0:0: Video: vp9, yuv420p, 1920x1080, 30 fps"),
            Some((1920, 1080))
        );
        assert_eq!(parsear_resolucion_ffmpeg("moov atom not found"), None);
    }

    #[test]
    fn variantes_de_cookies_de_navegador() {
        let variants = vec![
            serde_json::json!({"cookiefile": "/tmp/ck.txt"}),
            serde_json::json!({"cookiesfrombrowser": ["chrome"]}),
            serde_json::json!({"cookiesfrombrowser": "firefox"}),
        ];
        assert_eq!(parse_browser_variants(&variants), vec!["chrome", "firefox"]);
    }

    #[test]
    fn sanitize_error_text_oculta_urls_y_secretos() {
        let limpio = sanitize_error_text(
            "ERROR: Cookie: SID=secreto; Authorization: Bearer abc.def \
             https://youtube.test/x?token=topsecret /tmp/cookies.txt",
            Some(Path::new("/tmp/cookies.txt")),
            b"",
        );
        assert!(!limpio.contains("secreto"));
        assert!(!limpio.contains("abc.def"));
        assert!(!limpio.contains("topsecret"));
        assert!(!limpio.contains("/tmp/cookies.txt"));
        assert!(limpio.contains("<redacted>") || limpio.contains("[url]"));

        let vacio = sanitize_error_text("", None, b"");
        assert_eq!(vacio, "sin detalle");
    }
}
