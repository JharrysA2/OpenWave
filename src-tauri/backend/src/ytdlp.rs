//! Integración de bajo nivel con yt-dlp como proceso externo standalone.
//!
//! Decisiones F0 que aplica este módulo:
//! - Se usa el binario standalone `yt-dlp` 2026.11.23 (nunca Python/venv).
//! - Siempre se invoca con `--ignore-config`, caché dentro del directorio de
//!   datos de la app y sin `-U`.
//! - Para los retos JS se prefiere Node 22+ del sistema, luego `deno` y por
//!   último QuickJS-ng (`qjs`/`qjs.exe`) empaquetado o configurado.
//! - Las cookies son explícitas (`cookies.txt` o copia temporal 0600): no se
//!   leen navegadores por defecto y yt-dlp nunca recibe el fichero original,
//!   porque lo reescribe al terminar.
//! - Los procesos se agrupan (Unix) o se ocultan (Windows) para poder matar el
//!   árbol completo al cancelar o agotar el timeout.
//!
//! Integración:
//! - Construcción canónica vía `YtdlpClient::new(deps)` (la usa `state.rs`).
//! - Métodos públicos: `resolve_audio_url_raw`, `extract_info_raw` (trait
//!   `YtdlpService`) y `check_cookies_with_ytdlp(config, cookies_file)` para
//!   que el módulo de cookies valide la sesión sin tocar el `cookies.txt`
//!   original.
//! - Utilidades reutilizables por streaming/descargas/vídeo: `resolve_media_paths`,
//!   `run_process`, `spawn_streaming_process`, `build_download_command`,
//!   `build_stream_command`, `build_extract_url_command` y `watch_url`.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use async_trait::async_trait;
use bytes::Bytes;
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::{mpsc, oneshot, watch};

use crate::config::AppConfig;
use crate::contracts::{ByteStream, ResolvedStream, YtdlpService};
use crate::security::{ApiResult, AppError};
use crate::state::ServiceRegistry;
use crate::utils::require_valid_video_id;

/// Versión standalone pineada por F0.
pub const YT_DLP_VERSION: &str = "2026.11.23";
/// Cliente de YouTube para audio: `visionos` expone formatos de audio con
/// URLs directas y rangos HTTP, y evita la extracción doble del cliente por
/// defecto (tv + visiónOS + m3u8), bastante más lenta.
pub const AUDIO_PLAYER_CLIENT: &str = "visionos";
/// Tope de cookies.txt aceptado (mismo límite que el backend Python).
pub const MAX_COOKIES_BYTES: usize = 512 * 1024;
/// Timeout de una extracción de URL (`-J`).
pub const EXTRACT_TIMEOUT: Duration = Duration::from_secs(45);
/// Timeout de una extracción genérica (`extract_info`).
pub const INFO_TIMEOUT: Duration = Duration::from_secs(60);
/// Timeout de la comprobación de cookies (Watch Later).
pub const COOKIE_CHECK_TIMEOUT: Duration = Duration::from_secs(40);
/// Timeout de inactividad de `yt-dlp -o -` (sin bytes nuevos).
pub const STREAM_IDLE_TIMEOUT: Duration = Duration::from_secs(30);

// ---------------------------------------------------------------------------
// Resolución de binarios
// ---------------------------------------------------------------------------

/// Rutas y opciones externas necesarias para invocar yt-dlp/ffmpeg.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MediaPaths {
    pub ytdlp: PathBuf,
    pub ffmpeg: Option<PathBuf>,
    pub qjs: Option<PathBuf>,
    /// Valores que se pasan tras `--js-runtimes` (p. ej. `quickjs:/ruta/qjs`).
    pub js_runtimes: Vec<String>,
    /// Perfil de impersonación TLS; `None` si se desactiva explícitamente.
    pub impersonate: Option<String>,
}

fn names_for(base: &str) -> Vec<String> {
    if cfg!(windows) {
        vec![format!("{base}.exe"), base.to_string()]
    } else {
        vec![base.to_string(), format!("{base}.exe")]
    }
}

fn ytdlp_names() -> Vec<String> {
    if cfg!(windows) {
        vec!["yt-dlp.exe".to_string(), "yt-dlp".to_string()]
    } else {
        vec![
            "yt-dlp_linux".to_string(),
            "yt-dlp".to_string(),
            "yt-dlp.exe".to_string(),
        ]
    }
}

fn ffmpeg_names() -> Vec<String> {
    names_for("ffmpeg")
}

fn qjs_names() -> Vec<String> {
    if cfg!(windows) {
        vec![
            "qjs.exe".to_string(),
            "qjs-windows-x86_64.exe".to_string(),
            "qjs".to_string(),
        ]
    } else {
        vec![
            "qjs".to_string(),
            "qjs-linux-x86_64".to_string(),
            "qjs.exe".to_string(),
        ]
    }
}

fn search_roots(config: &AppConfig) -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    let mut push = |p: PathBuf| {
        if !p.as_os_str().is_empty() && !roots.contains(&p) {
            roots.push(p);
        }
    };

    push(config.base_dir.clone());
    if let Some(parent) = config.base_dir.parent() {
        push(parent.to_path_buf());
        if let Some(grandparent) = parent.parent() {
            push(grandparent.to_path_buf());
        }
    }

    if let Ok(cwd) = std::env::current_dir() {
        push(cwd.clone());
        push(cwd.join("build").join("staging-linux"));
        push(cwd.join("build").join("staging"));
        push(cwd.join("build").join("staging-windows"));
        push(cwd.join("src-tauri").join("resources"));
    }

    if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
        push(PathBuf::from(home).join(".local").join("bin"));
    }

    roots
}

fn find_in_path(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        if dir.as_os_str().is_empty() {
            continue;
        }
        let cand = dir.join(name);
        if cand.is_file() {
            return Some(cand);
        }
    }
    None
}

fn find_in_dir(dir: &Path, names: &[String]) -> Option<PathBuf> {
    for name in names {
        let cand = dir.join(name);
        if cand.is_file() {
            return Some(cand);
        }
    }
    None
}

fn resolve_from_env(env_vars: &[&str], names: &[String], subdirs: &[&str]) -> Option<PathBuf> {
    for var in env_vars {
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
            if let Some(found) = find_in_dir(&path, names) {
                return Some(found);
            }
            for sub in subdirs {
                if let Some(found) = find_in_dir(&path.join(sub), names) {
                    return Some(found);
                }
            }
        }
    }
    None
}

fn resolve_optional(
    config: &AppConfig,
    env_vars: &[&str],
    names: &[String],
    subdirs: &[&str],
    path_names: &[String],
) -> Option<PathBuf> {
    if let Some(found) = resolve_from_env(env_vars, names, subdirs) {
        return Some(found);
    }
    for root in search_roots(config) {
        for sub in subdirs {
            let dir = if sub.is_empty() {
                root.clone()
            } else {
                root.join(sub)
            };
            if let Some(found) = find_in_dir(&dir, names) {
                return Some(found);
            }
        }
    }
    for name in path_names {
        if let Some(found) = find_in_path(name) {
            return Some(found);
        }
    }
    None
}

/// Localizar el binario standalone de yt-dlp.
///
/// Orden: variable de entorno (`OPENWAVE_YTDLP`/`OPENWAVE_YTDLP_BIN`, fichero o
/// directorio) → bundle/staging junto al ejecutable o al repo → PATH.
pub fn resolve_ytdlp(config: &AppConfig) -> ApiResult<PathBuf> {
    resolve_optional(
        config,
        &["OPENWAVE_YTDLP", "OPENWAVE_YTDLP_BIN"],
        &ytdlp_names(),
        &[
            "yt-dlp",
            "resources/yt-dlp",
            "Resources/yt-dlp",
            "bin",
            "",
        ],
        &ytdlp_names(),
    )
    .ok_or_else(|| {
        AppError::service_unavailable(format!(
            "yt-dlp no encontrado; instala el binario standalone {YT_DLP_VERSION} en el bundle o define OPENWAVE_YTDLP"
        ))
    })
}

/// Localizar ffmpeg (bundle/staging → PATH). Nunca se asume que exista.
pub fn resolve_ffmpeg(config: &AppConfig) -> Option<PathBuf> {
    resolve_optional(
        config,
        &["OPENWAVE_FFMPEG", "OPENWAVE_FFMPEG_BIN"],
        &ffmpeg_names(),
        &["ffmpeg", "resources/ffmpeg", "Resources/ffmpeg", "bin", ""],
        &ffmpeg_names(),
    )
}

/// Localizar QuickJS-ng (`qjs`/`qjs.exe`).
pub fn resolve_qjs(config: &AppConfig) -> Option<PathBuf> {
    resolve_optional(
        config,
        &["OPENWAVE_QJS", "OPENWAVE_QJS_BIN"],
        &qjs_names(),
        &[
            "qjs",
            "quickjs",
            "yt-dlp",
            "resources/qjs",
            "Resources/qjs",
            "bin",
            "",
        ],
        &qjs_names(),
    )
}

fn node_runtime_usable() -> bool {
    let Some(node) = find_in_path(if cfg!(windows) { "node.exe" } else { "node" })
        .or_else(|| find_in_path("node"))
    else {
        return false;
    };
    let Ok(salida) = std::process::Command::new(node).arg("--version").output() else {
        return false;
    };
    if !salida.status.success() {
        return false;
    }
    let version = String::from_utf8_lossy(&salida.stdout);
    version
        .trim()
        .trim_start_matches('v')
        .split('.')
        .next()
        .and_then(|mayor| mayor.parse::<u32>().ok())
        .is_some_and(|mayor| mayor >= 22)
}

fn resolve_js_runtimes(_config: &AppConfig, qjs: Option<&Path>) -> Vec<String> {
    if let Ok(raw) = std::env::var("OPENWAVE_JS_RUNTIMES") {
        let valores: Vec<String> = raw
            .split(',')
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(str::to_string)
            .collect();
        if !valores.is_empty() {
            return valores;
        }
    }
    // Node 22+ es bastante más rápido que QuickJS-ng resolviendo el reto
    // n-sig; se usa si está disponible y se cae a QuickJS empaquetado si no.
    if node_runtime_usable() {
        return vec!["node".to_string()];
    }
    if find_in_path(if cfg!(windows) { "deno.exe" } else { "deno" }).is_some()
        || find_in_path("deno").is_some()
    {
        return vec!["deno".to_string()];
    }
    if let Some(qjs) = qjs {
        return vec![format!("quickjs:{}", qjs.display())];
    }
    Vec::new()
}

/// Runtimes JS efectivos para este equipo (para módulos que construyen sus
/// propios comandos de yt-dlp, como la preparación de vídeo de fondo).
pub fn preferred_js_runtimes(config: &AppConfig) -> Vec<String> {
    let qjs = resolve_qjs(config);
    resolve_js_runtimes(config, qjs.as_deref())
}

fn resolve_impersonate() -> Option<String> {
    // La extracción anónima funciona sin impersonación y es bastante más
    // rápida; queda como opt-in explícito por entorno si YouTube la exige.
    match std::env::var("OPENWAVE_YTDLP_IMPERSONATE") {
        Ok(raw) => {
            let raw = raw.trim();
            if raw.is_empty() {
                None
            } else {
                Some(raw.to_string())
            }
        }
        Err(_) => None,
    }
}

/// Resolver todas las herramientas externas necesarias.
pub fn resolve_media_paths(config: &AppConfig) -> ApiResult<MediaPaths> {
    let ytdlp = resolve_ytdlp(config)?;
    let ffmpeg = resolve_ffmpeg(config);
    let qjs = resolve_qjs(config);
    let js_runtimes = resolve_js_runtimes(config, qjs.as_deref());
    Ok(MediaPaths {
        ytdlp,
        ffmpeg,
        qjs,
        js_runtimes,
        impersonate: resolve_impersonate(),
    })
}

// ---------------------------------------------------------------------------
// Cancelación y proceso
// ---------------------------------------------------------------------------

/// Señal de cancelación compartida para procesos y tareas de streaming.
#[derive(Clone, Debug)]
pub struct CancelSignal {
    tx: Arc<watch::Sender<bool>>,
}

impl Default for CancelSignal {
    fn default() -> Self {
        Self::new()
    }
}

impl CancelSignal {
    pub fn new() -> Self {
        let (tx, _rx) = watch::channel(false);
        Self { tx: Arc::new(tx) }
    }

    pub fn cancel(&self) {
        let _ = self.tx.send(true);
    }

    pub fn is_cancelled(&self) -> bool {
        *self.tx.borrow()
    }

    fn subscribe(&self) -> watch::Receiver<bool> {
        self.tx.subscribe()
    }
}

/// Progreso máquina-legible de descarga de yt-dlp.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct YtdlpProgress {
    pub percent: Option<f64>,
    pub downloaded: Option<u64>,
    pub total: Option<u64>,
    pub speed: Option<f64>,
}

/// Opciones de ejecución de un proceso yt-dlp/ffmpeg.
#[derive(Clone)]
pub struct ProcessOptions {
    pub timeout: Duration,
    pub cancel: Option<CancelSignal>,
    pub max_stdout_bytes: usize,
    pub max_stderr_bytes: usize,
    pub progress: Option<mpsc::UnboundedSender<YtdlpProgress>>,
}

impl Default for ProcessOptions {
    fn default() -> Self {
        Self {
            timeout: EXTRACT_TIMEOUT,
            cancel: None,
            max_stdout_bytes: 32 * 1024 * 1024,
            max_stderr_bytes: 128 * 1024,
            progress: None,
        }
    }
}

impl ProcessOptions {
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    pub fn with_cancel(mut self, cancel: CancelSignal) -> Self {
        self.cancel = Some(cancel);
        self
    }

    pub fn with_progress(mut self, tx: mpsc::UnboundedSender<YtdlpProgress>) -> Self {
        self.progress = Some(tx);
        self
    }
}

/// Resultado de un proceso capturado. `status` es el código de salida si el
/// proceso terminó normalmente.
#[derive(Clone, Debug, Default)]
pub struct ProcessOutput {
    pub status: Option<i32>,
    pub stdout: Vec<u8>,
    pub stderr: String,
    pub timed_out: bool,
    pub cancelled: bool,
}

impl ProcessOutput {
    pub fn success(&self) -> bool {
        self.status == Some(0)
    }

    pub fn stdout_text(&self) -> String {
        String::from_utf8_lossy(&self.stdout).into_owned()
    }
}

/// Error de lanzamiento/espera de un proceso.
#[derive(Debug, Clone)]
pub enum ProcessError {
    Spawn(String),
    Timeout,
    Cancelled,
    Io(String),
}

impl std::fmt::Display for ProcessError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Spawn(msg) => write!(f, "no se pudo iniciar el proceso: {msg}"),
            Self::Timeout => write!(f, "tiempo de espera agotado"),
            Self::Cancelled => write!(f, "proceso cancelado"),
            Self::Io(msg) => write!(f, "error de E/S del proceso: {msg}"),
        }
    }
}

impl std::error::Error for ProcessError {}

#[cfg(unix)]
extern "C" {
    fn kill(pid: i32, sig: i32) -> i32;
}

#[cfg(unix)]
fn kill_group(pid: u32, signal: i32) {
    // El hijo se crea en su propio grupo (process_group(0)), así que el pgid
    // coincide con su pid. El signo negativo manda la señal a todo el grupo
    // (yt-dlp, ffmpeg, node/qjs…).
    if pid <= i32::MAX as u32 {
        unsafe {
            let _ = kill(-(pid as i32), signal);
        }
    }
}

fn kill_tree_sync(pid: u32) {
    #[cfg(unix)]
    {
        kill_group(pid, 15);
        kill_group(pid, 9);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let _ = std::process::Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .creation_flags(CREATE_NO_WINDOW)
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

struct KillGuard {
    pid: Option<u32>,
    armed: bool,
}

impl KillGuard {
    fn new(pid: Option<u32>) -> Self {
        Self { pid, armed: true }
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for KillGuard {
    fn drop(&mut self) {
        if self.armed {
            if let Some(pid) = self.pid {
                kill_tree_sync(pid);
            }
        }
    }
}

async fn kill_process_tree(child: &mut Child, pid: Option<u32>) {
    #[cfg(unix)]
    {
        if let Some(pid) = pid {
            kill_group(pid, 15);
        }
        let espera = tokio::time::timeout(Duration::from_millis(500), child.wait()).await;
        if espera.is_err() {
            if let Some(pid) = pid {
                kill_group(pid, 9);
            }
            let _ = child.wait().await;
        }
    }
    #[cfg(windows)]
    {
        if let Some(pid) = pid {
            kill_tree_sync(pid);
        } else {
            let _ = child.kill().await;
        }
        let _ = child.wait().await;
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = pid;
        let _ = child.kill().await;
        let _ = child.wait().await;
    }
}

fn spawn_error(program: &Path, err: std::io::Error) -> ProcessError {
    let name = program
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "proceso".to_string());
    ProcessError::Spawn(format!("{name}: {err}"))
}

fn prepare_command(program: &Path, args: &[OsString]) -> Command {
    let mut cmd = Command::new(program);
    cmd.args(args);
    cmd.stdin(Stdio::null());
    cmd.stdout(Stdio::piped());
    cmd.stderr(Stdio::piped());
    cmd.env("NO_COLOR", "1");
    #[cfg(unix)]
    {
        cmd.process_group(0);
    }
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

fn parse_number_u64(raw: &str) -> Option<u64> {
    let raw = raw.trim();
    if raw.is_empty() || matches!(raw, "NA" | "N/A" | "None" | "none") {
        return None;
    }
    raw.parse::<u64>().ok().or_else(|| {
        raw.parse::<f64>()
            .ok()
            .filter(|v| *v >= 0.0)
            .map(|v| v as u64)
    })
}

fn parse_number_f64(raw: &str) -> Option<f64> {
    let raw = raw.trim().trim_end_matches('%').trim();
    if raw.is_empty() || matches!(raw, "NA" | "N/A" | "None" | "none") {
        return None;
    }
    raw.parse::<f64>().ok()
}

/// Parsear una línea `--progress-template` de yt-dlp.
pub fn parse_progress_line(line: &str) -> Option<YtdlpProgress> {
    let limpio = line.trim_matches(|c: char| c == '\r' || c == '\n' || c.is_whitespace());
    let pos = limpio.find("OWPROG:")?;
    let resto = &limpio[pos + "OWPROG:".len()..];
    let campos: Vec<&str> = resto.split('|').collect();
    let percent = campos.first().and_then(|v| parse_number_f64(v));
    let downloaded = campos.get(1).and_then(|v| parse_number_u64(v));
    let total_directo = campos.get(2).and_then(|v| parse_number_u64(v));
    let total_estimado = campos.get(3).and_then(|v| parse_number_u64(v));
    let speed = campos.get(4).and_then(|v| parse_number_f64(v));
    let total = total_directo.or(total_estimado);
    let percent = percent.or_else(|| match (downloaded, total) {
        (Some(d), Some(t)) if t > 0 => Some((d as f64 / t as f64) * 100.0),
        _ => None,
    });
    if percent.is_none() && downloaded.is_none() && total.is_none() && speed.is_none() {
        return None;
    }
    Some(YtdlpProgress {
        percent,
        downloaded,
        total,
        speed,
    })
}

fn process_line(line: &[u8], progress: Option<&mpsc::UnboundedSender<YtdlpProgress>>) {
    if let Some(tx) = progress {
        if let Ok(texto) = std::str::from_utf8(line) {
            if let Some(p) = parse_progress_line(texto) {
                let _ = tx.send(p);
            }
        }
    }
}

async fn read_stdout_bounded(
    mut stdout: tokio::process::ChildStdout,
    max_bytes: usize,
    progress: Option<mpsc::UnboundedSender<YtdlpProgress>>,
) -> std::io::Result<Vec<u8>> {
    let mut reader = BufReader::new(&mut stdout);
    let mut salida = Vec::new();
    let mut linea = Vec::new();
    loop {
        linea.clear();
        let n = reader.read_until(b'\n', &mut linea).await?;
        if n == 0 {
            break;
        }
        process_line(&linea, progress.as_ref());
        if salida.len() < max_bytes {
            let libre = max_bytes - salida.len();
            salida.extend_from_slice(&linea[..linea.len().min(libre)]);
        }
        // Si se supera el tope seguimos drenando para no bloquear al hijo.
    }
    Ok(salida)
}

async fn read_stderr_bounded(
    mut stderr: tokio::process::ChildStderr,
    max_bytes: usize,
    progress: Option<mpsc::UnboundedSender<YtdlpProgress>>,
) -> std::io::Result<String> {
    let mut reader = BufReader::new(&mut stderr);
    let mut acumulado: Vec<u8> = Vec::new();
    let mut linea = Vec::new();
    loop {
        linea.clear();
        let n = reader.read_until(b'\n', &mut linea).await?;
        if n == 0 {
            break;
        }
        process_line(&linea, progress.as_ref());
        acumulado.extend_from_slice(&linea);
        if acumulado.len() > max_bytes {
            let sobra = acumulado.len() - max_bytes;
            acumulado.drain(..sobra);
        }
    }
    Ok(String::from_utf8_lossy(&acumulado).into_owned())
}

/// Ejecutar un proceso capturando stdout/stderr con timeout y cancelación.
pub async fn run_process(
    program: &Path,
    args: &[OsString],
    options: &ProcessOptions,
) -> Result<ProcessOutput, ProcessError> {
    let mut cmd = prepare_command(program, args);
    let mut child = cmd.spawn().map_err(|e| spawn_error(program, e))?;
    let pid = child.id();
    let mut guard = KillGuard::new(pid);

    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| ProcessError::Io("yt-dlp no abrió stdout".to_string()))?;
    let stderr = child
        .stderr
        .take()
        .ok_or_else(|| ProcessError::Io("yt-dlp no abrió stderr".to_string()))?;

    let stdout_task = tokio::spawn(read_stdout_bounded(
        stdout,
        options.max_stdout_bytes,
        options.progress.clone(),
    ));
    let stderr_task = tokio::spawn(read_stderr_bounded(
        stderr,
        options.max_stderr_bytes,
        options.progress.clone(),
    ));

    let deadline = tokio::time::Instant::now() + options.timeout;
    let mut cancel_rx = options.cancel.as_ref().map(CancelSignal::subscribe);
    let mut timed_out = false;
    let mut cancelled = false;
    let mut status: Option<i32> = None;

    loop {
        if let Some(rx) = cancel_rx.as_mut() {
            if *rx.borrow() {
                cancelled = true;
                break;
            }
            tokio::select! {
                biased;
                _ = rx.changed() => {
                    if *rx.borrow() {
                        cancelled = true;
                        break;
                    }
                }
                _ = tokio::time::sleep_until(deadline) => {
                    timed_out = true;
                    break;
                }
                res = child.wait() => {
                    match res {
                        Ok(st) => status = st.code(),
                        Err(err) => {
                            guard.disarm();
                            return Err(ProcessError::Io(err.to_string()));
                        }
                    }
                    break;
                }
            }
        } else {
            tokio::select! {
                biased;
                _ = tokio::time::sleep_until(deadline) => {
                    timed_out = true;
                    break;
                }
                res = child.wait() => {
                    match res {
                        Ok(st) => status = st.code(),
                        Err(err) => {
                            guard.disarm();
                            return Err(ProcessError::Io(err.to_string()));
                        }
                    }
                    break;
                }
            }
        }
    }

    if timed_out || cancelled {
        kill_process_tree(&mut child, pid).await;
        guard.disarm();
        // Drenar/cerrar tareas lectoras sin colgarse si un nieto quedó vivo.
        let _ = tokio::time::timeout(Duration::from_secs(1), stdout_task).await;
        let _ = tokio::time::timeout(Duration::from_secs(1), stderr_task).await;
        return Err(if cancelled {
            ProcessError::Cancelled
        } else {
            ProcessError::Timeout
        });
    }

    guard.disarm();
    let stdout = stdout_task
        .await
        .map_err(|e| ProcessError::Io(format!("lector stdout: {e}")))?
        .map_err(|e| ProcessError::Io(format!("stdout: {e}")))?;
    let stderr = stderr_task
        .await
        .map_err(|e| ProcessError::Io(format!("lector stderr: {e}")))?
        .map_err(|e| ProcessError::Io(format!("stderr: {e}")))?;

    Ok(ProcessOutput {
        status,
        stdout,
        stderr,
        timed_out: false,
        cancelled: false,
    })
}

/// Proceso en streaming (`yt-dlp -o -`) con stdout troceado y resultado final.
pub struct StreamingProcess {
    pub chunks: mpsc::Receiver<Result<Bytes, std::io::Error>>,
    pub outcome: oneshot::Receiver<ProcessOutput>,
    pub cancel: CancelSignal,
}

/// Lanzar un proceso cuyo stdout se consume como flujo de bytes.
pub fn spawn_streaming_process(
    program: &Path,
    args: &[OsString],
    cancel: Option<CancelSignal>,
    idle_timeout: Duration,
) -> Result<StreamingProcess, ProcessError> {
    let cancel = cancel.unwrap_or_default();
    let mut cmd = prepare_command(program, args);
    let mut child = cmd.spawn().map_err(|e| spawn_error(program, e))?;
    let pid = child.id();
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| ProcessError::Io("yt-dlp no abrió stdout".to_string()))?;
    let stderr = child
        .stderr
        .take()
        .ok_or_else(|| ProcessError::Io("yt-dlp no abrió stderr".to_string()))?;

    let (chunk_tx, chunk_rx) = mpsc::channel::<Result<Bytes, std::io::Error>>(16);
    let (out_tx, out_rx) = oneshot::channel();
    let cancel_task = cancel.clone();

    tokio::spawn(async move {
        let mut guard = KillGuard::new(pid);
        let cancel_stdout = cancel_task.clone();
        let stdout_task = tokio::spawn(async move {
            let mut stdout = stdout;
            let mut buf = vec![0u8; 64 * 1024];
            loop {
                let lectura = tokio::time::timeout(idle_timeout, stdout.read(&mut buf)).await;
                let n = match lectura {
                    Ok(Ok(0)) => break,
                    Ok(Ok(n)) => n,
                    Ok(Err(_)) => break,
                    Err(_) => {
                        // Sin datos nuevos: cortar el proceso para que el
                        // cliente no se quede colgado.
                        cancel_stdout.cancel();
                        break;
                    }
                };
                if chunk_tx
                    .send(Ok(Bytes::copy_from_slice(&buf[..n])))
                    .await
                    .is_err()
                {
                    cancel_stdout.cancel();
                    break;
                }
            }
        });

        let stderr_task = tokio::spawn(read_stderr_bounded(stderr, 128 * 1024, None));

        let mut cancel_rx = cancel_task.subscribe();
        let mut cancelled = false;
        let mut status: Option<i32> = None;
        loop {
            if *cancel_rx.borrow() {
                cancelled = true;
                break;
            }
            tokio::select! {
                biased;
                _ = cancel_rx.changed() => {
                    if *cancel_rx.borrow() {
                        cancelled = true;
                        break;
                    }
                }
                res = child.wait() => {
                    match res {
                        Ok(st) => status = st.code(),
                        Err(_) => status = None,
                    }
                    break;
                }
            }
        }

        if cancelled {
            kill_process_tree(&mut child, pid).await;
        }
        guard.disarm();

        let stderr = stderr_task
            .await
            .unwrap_or_else(|_| Ok(String::new()))
            .unwrap_or_default();
        let _ = tokio::time::timeout(Duration::from_secs(2), stdout_task).await;

        let _ = out_tx.send(ProcessOutput {
            status,
            stdout: Vec::new(),
            stderr,
            timed_out: false,
            cancelled,
        });
    });

    Ok(StreamingProcess {
        chunks: chunk_rx,
        outcome: out_rx,
        cancel,
    })
}

/// Convertir un canal de chunks en el `ByteStream` del contrato.
pub fn receiver_to_byte_stream(rx: mpsc::Receiver<Result<Bytes, std::io::Error>>) -> ByteStream {
    Box::pin(futures::stream::unfold(rx, |mut rx| async move {
        rx.recv().await.map(|item| (item, rx))
    }))
}

// ---------------------------------------------------------------------------
// Cookies y argumentos
// ---------------------------------------------------------------------------

/// Copia temporal 0600 de `cookies.txt` que se borra al soltarse.
pub struct CookieGuard {
    temp: Option<tempfile::TempPath>,
}

impl CookieGuard {
    /// Preparar la copia temporal si `source` es un fichero válido. Nunca se
    /// modifica el original ni se registra su contenido.
    pub fn prepare(config: &AppConfig, source: Option<&Path>) -> Self {
        let Some(source) = source else {
            return Self { temp: None };
        };
        let meta = match std::fs::metadata(source) {
            Ok(meta) if meta.is_file() => meta,
            _ => return Self { temp: None },
        };
        if meta.len() == 0 {
            return Self { temp: None };
        }
        if meta.len() as usize > MAX_COOKIES_BYTES {
            tracing::warn!(
                "cookies.txt ignorado: ocupa {} bytes y el máximo es {}",
                meta.len(),
                MAX_COOKIES_BYTES
            );
            return Self { temp: None };
        }
        let contenido = match std::fs::read(source) {
            Ok(data) => data,
            Err(err) => {
                tracing::warn!("no se pudo leer cookies.txt: {err}");
                return Self { temp: None };
            }
        };
        let mut builder = tempfile::Builder::new();
        builder.prefix(".openwave-cookies-").suffix(".txt");
        let mut named = match builder.tempfile_in(&config.data_dir) {
            Ok(f) => f,
            Err(_) => match builder.tempfile() {
                Ok(f) => f,
                Err(err) => {
                    tracing::warn!("no se pudo crear la copia temporal de cookies: {err}");
                    return Self { temp: None };
                }
            },
        };
        if let Err(err) = std::io::Write::write_all(&mut named, &contenido) {
            tracing::warn!("no se pudo escribir la copia temporal de cookies: {err}");
            return Self { temp: None };
        }
        let _ = std::io::Write::flush(&mut named);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(named.path(), std::fs::Permissions::from_mode(0o600));
        }
        let temp = named.into_temp_path();
        Self { temp: Some(temp) }
    }

    pub fn path(&self) -> Option<&Path> {
        self.temp.as_deref()
    }
}

/// Resolver la ruta de cookies explícita (servicio de cookies o fichero de
/// configuración), sin leer navegadores.
pub async fn resolve_cookie_file(deps: &ServiceRegistry) -> Option<PathBuf> {
    if let Ok(Some(path)) = deps.cookies().cookie_file().await {
        if path.is_file() {
            return Some(path);
        }
    }
    if deps.config.cookies_file.is_file() {
        return Some(deps.config.cookies_file.clone());
    }
    None
}

fn push_arg(args: &mut Vec<OsString>, value: impl Into<OsString>) {
    args.push(value.into());
}

/// Argumentos comunes de toda invocación a yt-dlp.
pub fn base_args(config: &AppConfig, paths: &MediaPaths) -> Vec<OsString> {
    let mut args: Vec<OsString> = Vec::new();
    push_arg(&mut args, "--ignore-config");
    push_arg(&mut args, "--cache-dir");
    push_arg(
        &mut args,
        config.yt_dlp_cache_dir.as_os_str().to_os_string(),
    );
    for runtime in &paths.js_runtimes {
        push_arg(&mut args, "--js-runtimes");
        push_arg(&mut args, runtime.clone());
    }
    if let Some(perfil) = &paths.impersonate {
        push_arg(&mut args, "--impersonate");
        push_arg(&mut args, perfil.clone());
    }
    args
}

/// Añadir `--ffmpeg-location` si hay ffmpeg resuelto.
pub fn push_ffmpeg_location(args: &mut Vec<OsString>, paths: &MediaPaths) {
    if let Some(ffmpeg) = &paths.ffmpeg {
        let location = ffmpeg
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(ffmpeg);
        push_arg(args, "--ffmpeg-location");
        push_arg(args, location.as_os_str().to_os_string());
    }
}

fn push_cookie_args(args: &mut Vec<OsString>, guard: &CookieGuard) {
    if let Some(path) = guard.path() {
        push_arg(args, "--cookies");
        push_arg(args, path.as_os_str().to_os_string());
    }
}

/// URL de vídeo de YouTube usada por todas las operaciones de media.
pub fn watch_url(video_id: &str) -> String {
    format!("https://www.youtube.com/watch?v={video_id}")
}

/// Comando de descarga con su guard de cookies vivo hasta ejecutar.
pub struct DownloadCommand {
    pub program: PathBuf,
    pub args: Vec<OsString>,
    pub cookies: CookieGuard,
}

pub fn build_download_command(
    config: &AppConfig,
    paths: &MediaPaths,
    format: &str,
    output_template: &Path,
    cookie_source: Option<&Path>,
    force_ipv4: bool,
    url: &str,
) -> DownloadCommand {
    let cookies = CookieGuard::prepare(config, cookie_source);
    let mut args = base_args(config, paths);
    push_arg(&mut args, "--no-playlist");
    push_arg(&mut args, "--no-warnings");
    push_arg(&mut args, "--no-simulate");
    push_arg(&mut args, "--print");
    push_arg(
        &mut args,
        "before_dl:OWMETA:%(format_id)s|%(abr)s|%(acodec)s",
    );
    push_arg(&mut args, "--print");
    push_arg(&mut args, "after_move:OWFILE:%(filepath)s");
    push_arg(&mut args, "--newline");
    push_arg(&mut args, "--progress");
    push_arg(&mut args, "--progress-template");
    push_arg(
        &mut args,
        "download:OWPROG:%(progress._percent_str)s|%(progress.downloaded_bytes)s|%(progress.total_bytes)s|%(progress.total_bytes_estimate)s|%(progress.speed)s",
    );
    push_arg(&mut args, "-f");
    push_arg(&mut args, format);
    push_arg(&mut args, "-o");
    push_arg(&mut args, output_template.as_os_str().to_os_string());
    push_ffmpeg_location(&mut args, paths);
    push_cookie_args(&mut args, &cookies);
    if force_ipv4 {
        push_arg(&mut args, "--force-ipv4");
    }
    push_arg(&mut args, url.to_string());
    DownloadCommand {
        program: paths.ytdlp.clone(),
        args,
        cookies,
    }
}

/// Argumentos de streaming `yt-dlp -o -`.
pub fn build_stream_command(
    config: &AppConfig,
    paths: &MediaPaths,
    format: &str,
    cookie_source: Option<&Path>,
    force_ipv4: bool,
    url: &str,
) -> DownloadCommand {
    let cookies = CookieGuard::prepare(config, cookie_source);
    let mut args = base_args(config, paths);
    push_arg(&mut args, "--no-playlist");
    push_arg(&mut args, "--quiet");
    push_arg(&mut args, "--no-warnings");
    push_arg(&mut args, "--extractor-args");
    push_arg(
        &mut args,
        format!("youtube:player_client={AUDIO_PLAYER_CLIENT};playback_wait=0"),
    );
    push_arg(&mut args, "-f");
    push_arg(&mut args, format);
    push_arg(&mut args, "-o");
    push_arg(&mut args, "-");
    push_cookie_args(&mut args, &cookies);
    if force_ipv4 {
        push_arg(&mut args, "--force-ipv4");
    }
    push_arg(&mut args, url.to_string());
    DownloadCommand {
        program: paths.ytdlp.clone(),
        args,
        cookies,
    }
}

/// Argumentos de extracción de URL de audio (`-J`).
pub fn build_extract_url_command(
    config: &AppConfig,
    paths: &MediaPaths,
    video_id: &str,
    quality: &str,
    cookie_source: Option<&Path>,
    force_ipv4: bool,
    player_client: Option<&str>,
) -> DownloadCommand {
    let cookies = CookieGuard::prepare(config, cookie_source);
    let mut args = base_args(config, paths);
    push_arg(&mut args, "--no-playlist");
    push_arg(&mut args, "--no-warnings");
    push_arg(&mut args, "--no-progress");
    push_arg(&mut args, "-J");
    push_arg(&mut args, "--skip-download");
    if let Some(client) = player_client {
        push_arg(&mut args, "--extractor-args");
        push_arg(&mut args, format!("youtube:player_client={client}"));
    }
    push_arg(&mut args, "-f");
    push_arg(&mut args, format_for_quality(quality));
    push_arg(&mut args, "--socket-timeout");
    push_arg(&mut args, "8");
    push_arg(&mut args, "--retries");
    push_arg(&mut args, "0");
    push_arg(&mut args, "--extractor-retries");
    push_arg(&mut args, "0");
    push_cookie_args(&mut args, &cookies);
    if force_ipv4 {
        push_arg(&mut args, "--force-ipv4");
    }
    push_arg(&mut args, watch_url(video_id));
    DownloadCommand {
        program: paths.ytdlp.clone(),
        args,
        cookies,
    }
}

/// Escalera de formatos por calidad. Se prefieren formatos solo-audio (m4a
/// AAC u opus webm): el formato 18 (vídeo+audio) devuelve 403 al proxearlo en
/// muchos vídeos y pesa más.
pub fn format_for_quality(quality: &str) -> &'static str {
    match quality {
        "high" => "251/140/bestaudio",
        "low" | "standard" => "140/bestaudio",
        _ => "140/bestaudio",
    }
}

/// ¿El stderr/error indica el bloqueo de bots de YouTube?
pub fn is_bot_check(text: &str) -> bool {
    let bajo = text.to_ascii_lowercase();
    bajo.contains("sign in to confirm") || bajo.contains("not a bot")
}

/// Limpiar un error de yt-dlp: sin URLs firmadas, ni rutas de datos, ni
/// secretos; una sola línea corta.
pub fn sanitize_error(raw: &str, config: Option<&AppConfig>) -> String {
    static URL_RE: OnceLock<regex::Regex> = OnceLock::new();
    static HEADER_RE: OnceLock<regex::Regex> = OnceLock::new();
    static BEARER_RE: OnceLock<regex::Regex> = OnceLock::new();
    static COOKIE_VALUE_RE: OnceLock<regex::Regex> = OnceLock::new();

    let mut texto = raw.to_string();
    if let Some(cfg) = config {
        let data = cfg.data_dir.display().to_string();
        if !data.is_empty() {
            texto = texto.replace(&data, "<datos>");
        }
    }
    // El qué: cualquier URL (puede llevar firmas/tokens) se resume.
    let url_re = URL_RE.get_or_init(|| regex::Regex::new(r#"https?://[^\s'"<>]+"#).expect("regex"));
    texto = url_re.replace_all(&texto, "<url>").into_owned();
    // Cabeceras sensibles (aunque vengan dentro de otra línea de log) y
    // valores de cookies de sesión/portadores: nunca deben acabar en logs ni
    // respuestas de error.
    let header_re = HEADER_RE.get_or_init(|| {
        regex::Regex::new(r"(?i)\b(?:cookie|set-cookie|authorization)\s*:\s*[^\r\n]+")
            .expect("regex")
    });
    texto = header_re.replace_all(&texto, "<redacted>").into_owned();
    let bearer_re = BEARER_RE
        .get_or_init(|| regex::Regex::new(r"(?i)\bbearer\s+[A-Za-z0-9._~+/=-]+").expect("regex"));
    texto = bearer_re
        .replace_all(&texto, "Bearer <redacted>")
        .into_owned();
    let cookie_value_re = COOKIE_VALUE_RE.get_or_init(|| {
        regex::Regex::new(
            r"(?i)\b(?:SID|HSID|SSID|APISID|SAPISID|LOGIN_INFO|__Secure-[13]PSID|__Secure-[13]PAPISID)=[^;\s]+",
        )
        .expect("regex")
    });
    texto = cookie_value_re
        .replace_all(&texto, "<redacted>")
        .into_owned();
    // Líneas de cabeceras/cookies si aparecieran.
    let mut lineas: Vec<String> = texto
        .lines()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty())
        .filter(|l| {
            let bajo = l.to_ascii_lowercase();
            !bajo.starts_with("cookie:")
                && !bajo.starts_with("authorization:")
                && !bajo.starts_with("set-cookie:")
        })
        .map(|l| l.to_string())
        .collect();
    let preferida = lineas
        .iter()
        .rev()
        .find(|l| l.to_ascii_uppercase().contains("ERROR:"))
        .cloned()
        .or_else(|| lineas.pop());
    let mut limpio = preferida.unwrap_or_default();
    if let Some(pos) = limpio.to_ascii_uppercase().find("ERROR:") {
        limpio = limpio[pos + "ERROR:".len()..].trim().to_string();
    }
    let limpio = limpio.split_whitespace().collect::<Vec<_>>().join(" ");
    if limpio.chars().count() > 240 {
        limpio.chars().take(240).collect::<String>() + "…"
    } else {
        limpio
    }
}

fn output_error(output: &ProcessOutput, config: &AppConfig) -> String {
    let base = if !output.stderr.trim().is_empty() {
        output.stderr.as_str()
    } else {
        std::str::from_utf8(&output.stdout).unwrap_or("")
    };
    let limpio = sanitize_error(base, Some(config));
    if limpio.is_empty() {
        match output.status {
            Some(code) => format!("yt-dlp terminó con código {code}"),
            None => "yt-dlp terminó sin código de salida".to_string(),
        }
    } else {
        limpio
    }
}

fn headers_from_value(value: Option<&Value>) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let Some(map) = value.and_then(Value::as_object) else {
        return out;
    };
    for (k, v) in map {
        if let Some(s) = v.as_str() {
            if !k.eq_ignore_ascii_case("range")
                && !k.eq_ignore_ascii_case("host")
                && !k.eq_ignore_ascii_case("content-length")
            {
                out.insert(k.clone(), s.to_string());
            }
        }
    }
    out
}

fn pick_url_from_info(info: &Value) -> Option<(String, BTreeMap<String, String>)> {
    if let Some(url) = info.get("url").and_then(Value::as_str) {
        if !url.is_empty() {
            let headers = headers_from_value(info.get("http_headers"));
            return Some((url.to_string(), headers));
        }
    }
    if let Some(req) = info
        .get("requested_downloads")
        .and_then(Value::as_array)
        .and_then(|arr| arr.first())
    {
        if let Some(url) = req.get("url").and_then(Value::as_str) {
            if !url.is_empty() {
                let mut headers = headers_from_value(info.get("http_headers"));
                if headers.is_empty() {
                    headers = headers_from_value(req.get("http_headers"));
                }
                return Some((url.to_string(), headers));
            }
        }
    }
    let formats = info.get("formats").and_then(Value::as_array)?;
    let mut candidatos: Vec<&Value> = formats
        .iter()
        .filter(|f| {
            let acodec = f.get("acodec").and_then(Value::as_str).unwrap_or("");
            let vcodec = f.get("vcodec").and_then(Value::as_str).unwrap_or("");
            acodec != "none" && vcodec == "none" && f.get("url").and_then(Value::as_str).is_some()
        })
        .collect();
    if candidatos.is_empty() {
        candidatos = formats
            .iter()
            .filter(|f| f.get("url").and_then(Value::as_str).is_some())
            .collect();
    }
    candidatos.sort_by(|a, b| {
        let abr_a = a.get("abr").and_then(Value::as_f64).unwrap_or(0.0);
        let abr_b = b.get("abr").and_then(Value::as_f64).unwrap_or(0.0);
        abr_b
            .partial_cmp(&abr_a)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let elegido = candidatos.first()?;
    let url = elegido.get("url").and_then(Value::as_str)?.to_string();
    let mut headers = headers_from_value(info.get("http_headers"));
    if headers.is_empty() {
        headers = headers_from_value(elegido.get("http_headers"));
    }
    Some((url, headers))
}

fn parse_info_json(stdout: &[u8]) -> Result<Value, String> {
    if let Ok(v) = serde_json::from_slice::<Value>(stdout) {
        return Ok(v);
    }
    let texto = String::from_utf8_lossy(stdout);
    if let (Some(inicio), Some(fin)) = (texto.find('{'), texto.rfind('}')) {
        if inicio < fin {
            if let Ok(v) = serde_json::from_str::<Value>(&texto[inicio..=fin]) {
                return Ok(v);
            }
        }
    }
    Err("yt-dlp no devolvió JSON válido".to_string())
}

async fn extract_audio_once(
    config: &AppConfig,
    paths: &MediaPaths,
    video_id: &str,
    quality: &str,
    cookie_source: Option<&Path>,
    force_ipv4: bool,
    player_client: Option<&str>,
) -> Result<ResolvedStream, (String, bool)> {
    let cmd = build_extract_url_command(
        config,
        paths,
        video_id,
        quality,
        cookie_source,
        force_ipv4,
        player_client,
    );
    let _cookies = &cmd.cookies;
    let options = ProcessOptions {
        timeout: EXTRACT_TIMEOUT,
        ..ProcessOptions::default()
    };
    let output = match run_process(&cmd.program, &cmd.args, &options).await {
        Ok(out) => out,
        Err(err) => return Err((err.to_string(), false)),
    };
    if !output.success() {
        let bot = is_bot_check(&output.stderr) || is_bot_check(&output.stdout_text());
        return Err((output_error(&output, config), bot));
    }
    let info = match parse_info_json(&output.stdout) {
        Ok(v) => v,
        Err(msg) => return Err((msg, false)),
    };
    let Some((url, headers)) = pick_url_from_info(&info) else {
        return Err((format!("Sin URL para {video_id}"), false));
    };
    Ok(ResolvedStream {
        url,
        headers,
        duration: 0,
    })
}

// ---------------------------------------------------------------------------
// Cliente yt-dlp
// ---------------------------------------------------------------------------

/// Cliente yt-dlp (proceso externo standalone).
pub struct YtdlpClient {
    pub(crate) deps: Arc<ServiceRegistry>,
}

impl YtdlpClient {
    pub fn new(deps: Arc<ServiceRegistry>) -> Self {
        Self { deps }
    }

    /// Extracción cruda de URL con escalera de auth/fallbacks.
    ///
    /// La caché de URLs y la deduplicación de vuelos viven en
    /// [`crate::streaming::StreamingManager`], que es quien llama a este
    /// método. `force_refresh` se conserva por contrato.
    pub async fn resolve_audio_url_raw(
        &self,
        video_id: &str,
        quality: &str,
        _force_refresh: bool,
    ) -> ApiResult<ResolvedStream> {
        require_valid_video_id(video_id)?;
        let config = self.deps.config.as_ref();
        let paths = resolve_media_paths(config)?;
        let cookie_source = resolve_cookie_file(&self.deps).await;
        let mut fuentes: Vec<Option<PathBuf>> = vec![None];
        if let Some(cookie) = cookie_source {
            fuentes.push(Some(cookie));
        }

        let mut errores: Vec<String> = Vec::new();
        // Primero visiónOS (rápido y con URLs directas); si la extracción
        // falla, se prueba el cliente por defecto como respaldo.
        for player_client in [Some(AUDIO_PLAYER_CLIENT), None] {
            for cookie in &fuentes {
                let cookie_ref = cookie.as_deref();
                // Intento sin IPv4 forzada; si choca con el bot-check,
                // repetición única con --force-ipv4.
                match extract_audio_once(
                    config,
                    &paths,
                    video_id,
                    quality,
                    cookie_ref,
                    false,
                    player_client,
                )
                .await
                {
                    Ok(resolved) => return Ok(resolved),
                    Err((msg, bot)) => {
                        errores.push(msg);
                        if bot {
                            match extract_audio_once(
                                config,
                                &paths,
                                video_id,
                                quality,
                                cookie_ref,
                                true,
                                player_client,
                            )
                            .await
                            {
                                Ok(resolved) => return Ok(resolved),
                                Err((msg2, _)) => errores.push(msg2),
                            }
                        }
                    }
                }
            }
        }

        Err(AppError::internal(format!(
            "Sin audio para {video_id}. Errores: {}",
            errores.join("; ")
        )))
    }

    pub async fn extract_info_raw(&self, url: &str) -> ApiResult<Value> {
        let config = self.deps.config.as_ref();
        let paths = resolve_media_paths(config)?;
        let cookie_source = resolve_cookie_file(&self.deps).await;
        let cookies = CookieGuard::prepare(config, cookie_source.as_deref());
        let mut args = base_args(config, &paths);
        push_arg(&mut args, "--no-warnings");
        push_arg(&mut args, "--no-progress");
        push_arg(&mut args, "-J");
        push_arg(&mut args, "--skip-download");
        if url.starts_with("ytsearch") {
            push_arg(&mut args, "--flat-playlist");
        }
        push_arg(&mut args, "--socket-timeout");
        push_arg(&mut args, "8");
        push_arg(&mut args, "--retries");
        push_arg(&mut args, "1");
        push_arg(&mut args, "--extractor-retries");
        push_arg(&mut args, "1");
        push_cookie_args(&mut args, &cookies);
        push_arg(&mut args, url);

        let options = ProcessOptions {
            timeout: INFO_TIMEOUT,
            ..ProcessOptions::default()
        };
        let output = run_process(&paths.ytdlp, &args, &options)
            .await
            .map_err(|e| AppError::internal(format!("yt-dlp: {e}")))?;
        if !output.success() {
            return Err(AppError::internal(format!(
                "yt-dlp: {}",
                output_error(&output, config)
            )));
        }
        parse_info_json(&output.stdout).map_err(AppError::internal)
    }
}

#[async_trait]
impl YtdlpService for YtdlpClient {
    async fn resolve_audio_url(
        &self,
        video_id: &str,
        quality: &str,
        force_refresh: bool,
    ) -> ApiResult<ResolvedStream> {
        self.resolve_audio_url_raw(video_id, quality, force_refresh)
            .await
    }

    async fn extract_info(&self, url: &str) -> ApiResult<Value> {
        self.extract_info_raw(url).await
    }
}

// ---------------------------------------------------------------------------
// Verificación de cookies (Watch Later) con yt-dlp
// ---------------------------------------------------------------------------

/// URL de prueba de sesión (solo existe con cookies de YouTube válidas).
pub const COOKIES_CHECK_URL: &str = "https://www.youtube.com/playlist?list=WL";

fn cookies_error_landscape(stderr: &str) -> String {
    let bajo = stderr.to_ascii_lowercase();
    if bajo.contains("playlist does not exist")
        || bajo.contains("sign in")
        || bajo.contains("login")
        || bajo.contains("private")
    {
        return "YouTube no reconoce una sesión válida con estas cookies. Inicia sesión en el navegador, entra en YouTube y vuelve a exportar cookies.txt.".to_string();
    }
    if bajo.contains("unable to download webpage")
        || bajo.contains("timed out")
        || bajo.contains("getaddrinfo")
        || bajo.contains("connection")
        || bajo.contains("network")
    {
        return "No se pudo conectar con YouTube para comprobar las cookies. Revisa tu conexión e inténtalo de nuevo; no se guardó nada.".to_string();
    }
    "No se pudieron verificar las cookies.".to_string()
}

/// Comprobar que un `cookies.txt` abre «Watch Later» con yt-dlp.
///
/// Devuelve siempre un objeto JSON `{ok, error?, metodo?}` compatible con
/// `/settings/cookies`, sin lanzar errores de red. Usa una copia temporal 0600
/// para no reescribir el fichero del usuario.
pub async fn check_cookies_with_ytdlp(config: &AppConfig, cookies_file: &Path) -> Value {
    let fail = |msg: String| serde_json::json!({ "ok": false, "error": msg });

    if !cookies_file.is_file() {
        return fail("No hay cookies guardadas que comprobar.".to_string());
    }
    let paths = match resolve_media_paths(config) {
        Ok(p) => p,
        Err(err) => {
            return fail(format!(
                "No se pudieron verificar las cookies: {}",
                sanitize_error(&err.detail, Some(config))
            ))
        }
    };
    let cookies = CookieGuard::prepare(config, Some(cookies_file));
    if cookies.path().is_none() {
        return fail(
            "No se pudieron verificar las cookies: el archivo no es legible o supera el tamaño máximo."
                .to_string(),
        );
    }
    let mut args = base_args(config, &paths);
    push_arg(&mut args, "--no-warnings");
    push_arg(&mut args, "--no-progress");
    push_arg(&mut args, "-J");
    push_arg(&mut args, "--flat-playlist");
    push_arg(&mut args, "--skip-download");
    push_arg(&mut args, "--socket-timeout");
    push_arg(&mut args, "20");
    push_arg(&mut args, "--retries");
    push_arg(&mut args, "1");
    push_arg(&mut args, "--extractor-retries");
    push_arg(&mut args, "1");
    push_cookie_args(&mut args, &cookies);
    push_arg(&mut args, COOKIES_CHECK_URL);

    let options = ProcessOptions {
        timeout: COOKIE_CHECK_TIMEOUT,
        ..ProcessOptions::default()
    };
    let output = match run_process(&paths.ytdlp, &args, &options).await {
        Ok(out) => out,
        Err(ProcessError::Timeout) => {
            return fail(cookies_error_landscape("timed out"));
        }
        Err(err) => {
            return fail(format!(
                "No se pudieron verificar las cookies: {}",
                sanitize_error(&err.to_string(), Some(config))
            ))
        }
    };
    if !output.success() {
        let mensaje = cookies_error_landscape(&output.stderr);
        if mensaje == "No se pudieron verificar las cookies." {
            let limpio = output_error(&output, config);
            if !limpio.is_empty() {
                return fail(format!("No se pudieron verificar las cookies: {limpio}"));
            }
        }
        return fail(mensaje);
    }
    match parse_info_json(&output.stdout) {
        Ok(Value::Object(_)) => serde_json::json!({ "ok": true, "metodo": "Watch Later" }),
        _ => fail("YouTube devolvió una respuesta inesperada al comprobar la sesión.".to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_progress_line_acepta_plantilla() {
        let p = parse_progress_line("OWPROG: 42.5%|123456|290000|NA|1024.5\r\n").unwrap();
        assert!((p.percent.unwrap() - 42.5).abs() < 1e-6);
        assert_eq!(p.downloaded, Some(123456));
        assert_eq!(p.total, Some(290000));
        assert_eq!(p.speed, Some(1024.5));
    }

    #[test]
    fn parse_progress_line_calcula_porcentaje_si_falta() {
        let p = parse_progress_line("OWPROG:NA|50|200|NA|NA").unwrap();
        assert!((p.percent.unwrap() - 25.0).abs() < 1e-6);
    }

    #[test]
    fn parse_progress_line_ignora_lineas_ajenas() {
        assert!(parse_progress_line("[youtube] descargando").is_none());
    }

    #[test]
    fn sanitize_error_quita_urls_y_rutas_de_datos() {
        let config =
            AppConfig::for_test_dir(std::env::temp_dir().join("openwave-sanitize-test"), 8765);
        let raw = format!(
            "ERROR: Sign in https://example.test/video?token=secreto en {}",
            config.data_dir.display()
        );
        let limpio = sanitize_error(&raw, Some(&config));
        assert!(!limpio.contains("token=secreto"));
        assert!(!limpio.contains(&config.data_dir.display().to_string()));
        assert!(limpio.contains("Sign in"));
    }

    #[test]
    fn detecta_bloqueo_de_bots() {
        assert!(is_bot_check("ERROR: Sign in to confirm you're not a bot"));
        assert!(is_bot_check("unable to sign in to confirm ... NOT A BOT."));
        assert!(!is_bot_check("Requested format is not available"));
    }
}
