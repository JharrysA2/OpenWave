//! Configuración y rutas de datos del backend Rust.
//!
//! Reproduce la política de `backend/config.py` y del resolvedor de
//! `src-tauri/src/lib.rs`: `OPENWAVE_DATA_DIR` manda siempre; en desarrollo
//! los datos viven junto al código si se puede escribir; en instalación se
//! usan `%PROGRAMDATA%\OpenWave` / `%LOCALAPPDATA%\OpenWave` en Windows y
//! `$XDG_DATA_HOME/OpenWave` (o `~/.local/share/OpenWave`) en Unix.

use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

pub const DEFAULT_API_HOST: &str = "127.0.0.1";
pub const DEFAULT_API_PORT: u16 = 8765;
pub const DEFAULT_APP_VERSION: &str = "dev";
/// Marca de layout empaquetado (junto a `backend/`, `yt-dlp/`, `qjs/` y
/// `ffmpeg/` en el directorio de recursos). Sustituye al antiguo hermano
/// `runtime/` de CPython; se mantiene este último como compatibilidad.
pub const INSTALL_MARKER: &str = ".openwave-installed";

/// TTL de las URLs de streaming cacheadas (6 horas).
pub const CACHE_TTL: Duration = Duration::from_secs(6 * 3600);
/// TTL de respuestas de API (10 minutos).
pub const API_CACHE_TTL: Duration = Duration::from_secs(600);
/// TTL de tendencias (30 minutos).
pub const TRENDING_TTL: Duration = Duration::from_secs(1800);
/// Tope de la caché de audio de baja calidad (512 MB).
pub const STREAM_CACHE_MAX_BYTES: u64 = 512 * 1024 * 1024;
/// Tope de la caché de vídeos de fondo (6 GB).
pub const VIDEO_CACHE_MAX_BYTES: u64 = 6 * 1024 * 1024 * 1024;

static PROBE_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Variables de entorno que deciden la raíz de datos.
///
/// Se separan de la lectura real del proceso para poder probar las ramas de
/// Windows/Linux sin tocar el entorno global (los tests corren en paralelo).
#[derive(Clone, Debug, Default)]
pub struct DataEnv {
    pub openwave_data_dir: Option<String>,
    pub program_data: Option<PathBuf>,
    pub local_app_data: Option<PathBuf>,
    pub xdg_data_home: Option<String>,
    pub home: Option<String>,
    pub is_windows: bool,
}

impl DataEnv {
    pub fn from_system() -> Self {
        let filtro = |v: String| (!v.is_empty()).then_some(v);
        Self {
            openwave_data_dir: std::env::var("OPENWAVE_DATA_DIR").ok().and_then(filtro),
            program_data: std::env::var_os("PROGRAMDATA").map(PathBuf::from),
            local_app_data: std::env::var_os("LOCALAPPDATA").map(PathBuf::from),
            xdg_data_home: std::env::var("XDG_DATA_HOME").ok().and_then(filtro),
            home: std::env::var("HOME").ok().and_then(filtro),
            is_windows: cfg!(target_os = "windows"),
        }
    }
}

/// ¿Se puede crear y escribir de verdad dentro de `path`?
///
/// Crea `path` (y sus padres) si falta y escribe un fichero de prueba muy
/// pequeño dentro: en Windows `os.access`/`stat` mienten con las ACLs de
/// Program Files y con directorios que aún no existen.
pub fn dir_writable(path: &Path) -> bool {
    if fs::create_dir_all(path).is_err() {
        return false;
    }
    let n = PROBE_COUNTER.fetch_add(1, Ordering::Relaxed);
    let probe = path.join(format!(".openwave-write-test-{}-{}", std::process::id(), n));
    let ok = match OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(&probe)
    {
        Ok(mut f) => f.write_all(b"").is_ok(),
        Err(_) => false,
    };
    let _ = fs::remove_file(&probe);
    ok
}

/// ¿`base_dir` pertenece a una instalación (no al repo)?
///
/// Se detecta por la ruta en `Program Files` (solo Windows), por el marcador
/// explícito `INSTALL_MARKER` junto a `backend/` (layout Rust) o, por
/// compatibilidad con paquetes antiguos, por el hermano `runtime/` del
/// runtime Python. Así el AppImage/instalaciones Linux escribibles no guardan
/// datos junto al código y Windows en Program Files nunca los mete ahí.
pub fn is_installed(base_dir: &Path, is_windows: bool) -> bool {
    if is_windows {
        let ruta = base_dir.to_string_lossy().to_lowercase();
        // Acepta tanto separadores Windows reales como paths simulados en
        // tests Unix con `Path::join("Program Files")`.
        let en_program_files = ruta.contains("\\program files\\")
            || ruta.contains("/program files/")
            || ruta.contains("\\program files (x86)\\")
            || ruta.contains("/program files (x86)/");
        if en_program_files {
            return true;
        }
    }
    base_dir
        .parent()
        .map(|raiz| raiz.join(INSTALL_MARKER).exists() || raiz.join("runtime").exists())
        .unwrap_or(false)
}

/// Elegir la raíz de datos a partir del entorno. Ver [`resolve_data_dir`].
pub fn resolve_data_dir(base_dir: &Path, env: &DataEnv) -> PathBuf {
    if let Some(dir) = env.openwave_data_dir.as_deref().filter(|v| !v.is_empty()) {
        return PathBuf::from(dir);
    }

    if !is_installed(base_dir, env.is_windows) && dir_writable(base_dir) {
        return base_dir.to_path_buf();
    }

    if env.is_windows {
        // «Datos de Programas» (`%PROGRAMDATA%\OpenWave`): raíz compartida,
        // estable y que sobrevive a desinstalar/reinstalar. Solo cuenta si
        // se puede crear y escribir de verdad.
        if let Some(program_data) = &env.program_data {
            let candidato = program_data.join("OpenWave");
            if dir_writable(&candidato) {
                return candidato;
            }
        }
        // Fallback por usuario (funciona sin privilegios): LOCALAPPDATA o,
        // si no existe, `~/AppData/Local` como en config.py.
        if let Some(local) = &env.local_app_data {
            return local.join("OpenWave");
        }
        if let Some(home) = &env.home {
            return PathBuf::from(home)
                .join("AppData")
                .join("Local")
                .join("OpenWave");
        }
        return PathBuf::from(".");
    }

    // Unix/Linux/macOS: XDG o `~/.local/share`.
    if let Some(xdg) = &env.xdg_data_home {
        return PathBuf::from(xdg).join("OpenWave");
    }
    match &env.home {
        Some(home) => PathBuf::from(home)
            .join(".local")
            .join("share")
            .join("OpenWave"),
        None => PathBuf::from("."),
    }
}

/// `OPENWAVE_LOG_FILE` si viene no vacío; si no, `<DATA_DIR>/openwave.log`.
pub fn resolve_log_file(data_dir: &Path, override_value: Option<&str>) -> PathBuf {
    match override_value.map(str::trim).filter(|v| !v.is_empty()) {
        Some(path) => PathBuf::from(path),
        None => data_dir.join("openwave.log"),
    }
}

fn default_base_dir() -> PathBuf {
    // Equivale al directorio `backend/` de Python: el directorio del
    // ejecutable actual. En la app instalada Tauri pasa `OPENWAVE_DATA_DIR`,
    // así que esta base solo se usa como pista de desarrollo/instalación.
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf))
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from("."))
}

#[derive(Debug, Clone)]
pub struct ConfigError {
    pub message: String,
}

impl ConfigError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ConfigError {}

/// Configuración completa del backend. Inmutable y compartida por `Arc`.
#[derive(Clone, Debug)]
pub struct AppConfig {
    pub base_dir: PathBuf,
    pub data_dir: PathBuf,
    /// Descargas del usuario (`<DATA_DIR>/downloads`).
    pub music_dir: PathBuf,
    /// Portadas descargadas (`<DATA_DIR>/downloads/covers`).
    pub covers_dir: PathBuf,
    /// Letras locales (`<DATA_DIR>/lyrics`).
    pub lyrics_dir: PathBuf,
    pub db_file: PathBuf,
    pub url_cache_file: PathBuf,
    /// Caché derivada de audio re-codificado a baja calidad.
    pub stream_cache_dir: PathBuf,
    /// Vídeo de fondo muxado por canción.
    pub video_dir: PathBuf,
    pub cookies_file: PathBuf,
    pub yt_dlp_cache_dir: PathBuf,
    pub log_file: PathBuf,
    pub api_host: String,
    pub api_port: u16,
    pub app_version: String,
    pub lifecycle_stdin: bool,
    pub cache_ttl: Duration,
    pub api_cache_ttl: Duration,
    pub trending_ttl: Duration,
    pub stream_cache_max_bytes: u64,
    pub video_cache_max_bytes: u64,
}

impl AppConfig {
    /// Construir la configuración leyendo las variables de entorno actuales.
    pub fn from_env() -> Result<Self, ConfigError> {
        let base_dir = default_base_dir();
        let env = DataEnv::from_system();
        Self::from_env_for_base(base_dir, &env)
    }

    /// Variante pura para tests: misma resolución que `from_env` con un
    /// entorno y una base inyectados.
    pub fn from_env_for_base(base_dir: PathBuf, data_env: &DataEnv) -> Result<Self, ConfigError> {
        let data_dir = resolve_data_dir(&base_dir, data_env);
        let port_raw =
            std::env::var("OPENWAVE_API_PORT").unwrap_or_else(|_| DEFAULT_API_PORT.to_string());
        let api_port = port_raw
            .trim()
            .parse::<u16>()
            .map_err(|_| ConfigError::new(format!("OPENWAVE_API_PORT inválido: {:?}", port_raw)))?;
        let log_override = std::env::var("OPENWAVE_LOG_FILE").ok();
        let log_file = resolve_log_file(&data_dir, log_override.as_deref());
        let app_version = std::env::var("OPENWAVE_APP_VERSION")
            .ok()
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| DEFAULT_APP_VERSION.to_string());
        let lifecycle_stdin = std::env::var("OPENWAVE_LIFECYCLE_STDIN")
            .map(|v| v == "1")
            .unwrap_or(false);
        Ok(Self::build(
            base_dir,
            data_dir,
            api_port,
            app_version,
            log_file,
            lifecycle_stdin,
        ))
    }

    /// Configuración para tests con un directorio temporal y un puerto dado.
    pub fn for_test_dir(data_dir: PathBuf, api_port: u16) -> Self {
        let config = Self::build(
            data_dir.clone(),
            data_dir.clone(),
            api_port,
            DEFAULT_APP_VERSION.to_string(),
            data_dir.join("openwave.log"),
            false,
        );
        let _ = config.ensure_directories();
        config
    }

    fn build(
        base_dir: PathBuf,
        data_dir: PathBuf,
        api_port: u16,
        app_version: String,
        log_file: PathBuf,
        lifecycle_stdin: bool,
    ) -> Self {
        let music_dir = data_dir.join("downloads");
        let covers_dir = music_dir.join("covers");
        let lyrics_dir = data_dir.join("lyrics");
        let db_file = data_dir.join("openwave.db");
        let url_cache_file = data_dir.join("url_cache.json");
        let stream_cache_dir = data_dir.join("stream_cache");
        let video_dir = data_dir.join("video");
        let cookies_file = data_dir.join("cookies.txt");
        let yt_dlp_cache_dir = data_dir.join("yt-dlp-cache");
        Self {
            base_dir,
            data_dir,
            music_dir,
            covers_dir,
            lyrics_dir,
            db_file,
            url_cache_file,
            stream_cache_dir,
            video_dir,
            cookies_file,
            yt_dlp_cache_dir,
            log_file,
            api_host: DEFAULT_API_HOST.to_string(),
            api_port,
            app_version,
            lifecycle_stdin,
            cache_ttl: CACHE_TTL,
            api_cache_ttl: API_CACHE_TTL,
            trending_ttl: TRENDING_TTL,
            stream_cache_max_bytes: STREAM_CACHE_MAX_BYTES,
            video_cache_max_bytes: VIDEO_CACHE_MAX_BYTES,
        }
    }

    pub fn api_base(&self) -> String {
        format!("http://{}:{}", self.api_host, self.api_port)
    }

    /// Crear los directorios de datos. Un fallo de permisos no tumba el
    /// arranque: se devuelve la lista de errores para que `main` los loguee.
    pub fn ensure_directories(&self) -> Vec<(PathBuf, String)> {
        let mut errores = Vec::new();
        for dir in [
            &self.music_dir,
            &self.covers_dir,
            &self.lyrics_dir,
            &self.stream_cache_dir,
            &self.video_dir,
            &self.yt_dlp_cache_dir,
        ] {
            if let Err(err) = fs::create_dir_all(dir) {
                errores.push((dir.clone(), err.to_string()));
            }
        }
        if let Some(parent) = self.log_file.parent() {
            if !parent.as_os_str().is_empty() {
                if let Err(err) = fs::create_dir_all(parent) {
                    errores.push((parent.to_path_buf(), err.to_string()));
                }
            }
        }
        errores
    }

    /// Ruta del MP3 de una canción validando el video_id (defensa contra
    /// path traversal).
    pub fn mp3_path(&self, video_id: &str) -> Option<PathBuf> {
        crate::utils::is_valid_video_id(video_id)
            .then(|| self.music_dir.join(format!("{video_id}.mp3")))
    }

    /// Ruta de la portada de una canción validando el video_id.
    pub fn cover_path(&self, video_id: &str) -> Option<PathBuf> {
        crate::utils::is_valid_video_id(video_id)
            .then(|| self.covers_dir.join(format!("{video_id}.jpg")))
    }
}
