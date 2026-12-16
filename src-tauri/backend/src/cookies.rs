//! Gestión del `cookies.txt` del usuario (formato Netscape).
//!
//! - Valida la forma del fichero sin salir a la red (7 campos, dominio de
//!   YouTube, cookies de sesión vigentes, máximo 512 KB, BOM/CRLF).
//! - Verifica la sesión contra YouTube con un hook (`SessionVerifier`) antes
//!   de guardar; en producción ejecuta `yt-dlp` con el fichero temporal y en
//!   tests se inyecta un mock.
//! - Guarda de forma atómica, con permisos 0600 en POSIX, nunca sobrescribe
//!   unas cookies válidas si la verificación falla y nunca expone el contenido
//!   por la API.

use std::collections::HashSet;
use std::ffi::OsString;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use chrono::{DateTime, Local};
use serde_json::{json, Value};

use crate::config::AppConfig;
use crate::contracts::CookiesService;
use crate::security::{ApiResult, AppError};
use crate::state::ServiceRegistry;
use crate::ytdlp::{self, ProcessError, ProcessOptions};

/// Tamaño máximo aceptado para un `cookies.txt` (512 KB).
pub const MAX_BYTES: usize = 512 * 1024;

/// Playlist que solo existe con una sesión válida de YouTube.
pub const URL_COMPROBACION: &str = "https://www.youtube.com/playlist?list=WL";

/// Nombres de cookies que emite una sesión iniciada de YouTube/Google.
pub const AUTH_COOKIES: &[&str] = &[
    "SID",
    "HSID",
    "SSID",
    "APISID",
    "SAPISID",
    "LOGIN_INFO",
    "__Secure-1PSID",
    "__Secure-3PSID",
    "__Secure-1PAPISID",
    "__Secure-3PAPISID",
];

/// Navegadores soportados por yt-dlp, en orden de prueba como respaldo.
pub const COOKIE_BROWSERS: &[&str] = &["chrome", "firefox", "edge", "brave"];

/// Tiempo máximo para comprobar la sesión con yt-dlp.
const VERIFY_TIMEOUT: Duration = Duration::from_secs(30);

fn error_json(mensaje: impl Into<String>) -> Value {
    json!({ "ok": false, "error": mensaje.into() })
}

#[cfg(test)]
fn clean_error(mensaje: &str) -> String {
    let texto = mensaje.split_whitespace().collect::<Vec<_>>().join(" ");
    texto.chars().take(240).collect()
}

/// Resultado del análisis de formato Netscape.
#[derive(Debug, Clone, PartialEq, Eq)]
struct CookieForm {
    ok: bool,
    error: Option<String>,
    cookies: usize,
    auth: usize,
}

impl CookieForm {
    fn failure(mensaje: impl Into<String>) -> Self {
        Self {
            ok: false,
            error: Some(mensaje.into()),
            cookies: 0,
            auth: 0,
        }
    }

    fn to_value(&self) -> Value {
        if self.ok {
            json!({
                "ok": true,
                "cookies": self.cookies,
                "auth": self.auth,
            })
        } else {
            error_json(self.error.clone().unwrap_or_default())
        }
    }

    fn analyze(texto: &str) -> Self {
        if texto.trim().is_empty() {
            return Self::failure("Pega el contenido de cookies.txt o elige el fichero.");
        }
        let tam = texto.len();
        if tam > MAX_BYTES {
            return Self::failure(format!(
                "El archivo ocupa {} KB y el máximo es {} KB.",
                tam / 1024,
                MAX_BYTES / 1024
            ));
        }

        let normalizado = texto.replace("\r\n", "\n").replace('\r', "\n");
        let normalizado = normalizado.strip_prefix('\u{feff}').unwrap_or(&normalizado);
        let ahora = chrono::Utc::now().timestamp() as f64;
        let auth_set: HashSet<&str> = AUTH_COOKIES.iter().copied().collect();

        let mut total = 0usize;
        let mut auth: HashSet<String> = HashSet::new();
        let mut auth_vigente = false;
        let mut youtube = 0usize;

        for (indice, linea) in normalizado.split('\n').enumerate() {
            let numero = indice + 1;
            if linea.trim().is_empty() {
                continue;
            }
            if linea.starts_with('#') && !linea.starts_with("#HttpOnly_") {
                continue;
            }
            let campos: Vec<&str> = linea.split('\t').collect();
            if campos.len() != 7 {
                return Self::failure(format!(
                    "La línea {numero} no tiene 7 campos separados por tabuladores. \
                     El archivo debe estar en formato Netscape (cookies.txt)."
                ));
            }
            let mut dominio = campos[0];
            if let Some(resto) = dominio.strip_prefix("#HttpOnly_") {
                dominio = resto;
            }
            let dominio = dominio.trim().to_lowercase();
            let nombre = campos[5].trim();
            let caduca = campos[4].trim();
            let Ok(expira) = caduca.parse::<i64>() else {
                return Self::failure(format!(
                    "La línea {numero} tiene una fecha de caducidad que no es un número."
                ));
            };
            total += 1;
            if dominio.contains("youtube.com") {
                youtube += 1;
            }
            if (dominio.contains("youtube.com") || dominio.contains("google.com"))
                && auth_set.contains(nombre)
            {
                auth.insert(nombre.to_string());
                if expira == 0 || (expira as f64) > ahora {
                    auth_vigente = true;
                }
            }
        }

        if total == 0 {
            return Self::failure("El archivo no contiene ninguna cookie.");
        }
        if youtube == 0 {
            return Self::failure(
                "No hay cookies de youtube.com. Exporta las cookies desde una pestaña de \
                 YouTube con la sesión iniciada.",
            );
        }
        if auth.is_empty() {
            return Self::failure(
                "No se encontraron cookies de sesión de YouTube (SID, SAPISID…). \
                 Inicia sesión en YouTube antes de exportarlas.",
            );
        }
        if !auth_vigente {
            return Self::failure(
                "Las cookies de sesión están caducadas. Vuelve a iniciar sesión en \
                 YouTube y exporta cookies.txt de nuevo.",
            );
        }
        Self {
            ok: true,
            error: None,
            cookies: total,
            auth: auth.len(),
        }
    }
}

/// Validar la forma de un `cookies.txt` Netscape sin salir a la red.
///
/// Devuelve el mismo JSON que `cookies_store.analizar_cookies` de Python:
/// `{ok, error?}` o `{ok: true, cookies, auth}`.
pub fn analyze_cookies(texto: &str) -> Value {
    CookieForm::analyze(texto).to_value()
}

/// Verificador de sesión contra YouTube (inyectable en tests).
#[async_trait]
pub trait SessionVerifier: Send + Sync {
    /// Devuelve `{"ok": true, "metodo": "Watch Later"}` o
    /// `{"ok": false, "error": "..."}`. Nunca debe incluir el contenido de
    /// las cookies en el error.
    async fn verify(&self, cookie_file: &Path) -> Value;
}

fn classify_ytdlp_error(detalle: &str, config: Option<&AppConfig>) -> Value {
    let limpio = ytdlp::sanitize_error(detalle, config);
    let bajo = limpio.to_lowercase();
    if bajo.contains("playlist does not exist")
        || bajo.contains("sign in")
        || bajo.contains("login")
        || bajo.contains("private")
    {
        return error_json(
            "YouTube no reconoce una sesión válida con estas cookies. \
             Inicia sesión en el navegador, entra en YouTube y vuelve a \
             exportar cookies.txt.",
        );
    }
    if bajo.contains("unable to download webpage")
        || bajo.contains("timed out")
        || bajo.contains("getaddrinfo")
        || bajo.contains("connection")
        || bajo.contains("network")
    {
        return error_json(
            "No se pudo conectar con YouTube para comprobar las cookies. \
             Revisa tu conexión e inténtalo de nuevo; no se guardó nada.",
        );
    }
    error_json(format!("No se pudieron verificar las cookies: {limpio}"))
}

/// Verificador por defecto: ejecuta `yt-dlp` con el fichero de cookies
/// temporal sobre «Watch Later», sin ventana de consola en Windows.
pub struct YtdlpSessionVerifier {
    deps: Arc<ServiceRegistry>,
}

impl YtdlpSessionVerifier {
    pub fn new(deps: Arc<ServiceRegistry>) -> Self {
        Self { deps }
    }

    fn ytdlp_candidates(&self) -> Vec<PathBuf> {
        if let Ok(ruta) = std::env::var("OPENWAVE_YTDLP") {
            let ruta = ruta.trim();
            if !ruta.is_empty() {
                return vec![PathBuf::from(ruta)];
            }
        }
        let mut salida = Vec::new();
        let mut dirs: Vec<PathBuf> = vec![self.deps.config.base_dir.clone()];
        if let Some(parent) = self.deps.config.base_dir.parent() {
            dirs.push(parent.to_path_buf());
        }
        for dir in dirs {
            for nombre in ["yt-dlp.exe", "yt-dlp", "yt-dlp_linux"] {
                let candidato = dir.join(nombre);
                if candidato.is_file() {
                    salida.push(candidato);
                }
            }
        }
        if salida.is_empty() {
            salida.push(PathBuf::from("yt-dlp"));
        }
        salida
    }
}

#[async_trait]
impl SessionVerifier for YtdlpSessionVerifier {
    async fn verify(&self, cookie_file: &Path) -> Value {
        let config = self.deps.config.as_ref();
        let mut ultimo_error: Option<String> = None;
        for binario in self.ytdlp_candidates() {
            let args: Vec<OsString> = vec![
                "--ignore-config".into(),
                "--flat-playlist".into(),
                "--no-warnings".into(),
                "--no-progress".into(),
                "--socket-timeout".into(),
                "20".into(),
                "--cache-dir".into(),
                config.yt_dlp_cache_dir.as_os_str().to_os_string(),
                "--cookies".into(),
                cookie_file.as_os_str().to_os_string(),
                "--dump-single-json".into(),
                URL_COMPROBACION.into(),
            ];
            let options = ProcessOptions {
                timeout: VERIFY_TIMEOUT,
                max_stdout_bytes: 8 * 1024 * 1024,
                max_stderr_bytes: 128 * 1024,
                ..ProcessOptions::default()
            };
            let output = match ytdlp::run_process(&binario, &args, &options).await {
                Ok(output) => output,
                Err(ProcessError::Spawn(err)) => {
                    ultimo_error = Some(err);
                    continue;
                }
                Err(ProcessError::Timeout) => {
                    return error_json(
                        "No se pudo conectar con YouTube para comprobar las cookies. \
                         Revisa tu conexión e inténtalo de nuevo; no se guardó nada.",
                    );
                }
                Err(ProcessError::Cancelled) => {
                    return error_json(
                        "No se pudo conectar con YouTube para comprobar las cookies. \
                         Revisa tu conexión e inténtalo de nuevo; no se guardó nada.",
                    );
                }
                Err(err) => {
                    return error_json(format!(
                        "No se pudieron verificar las cookies: {}",
                        ytdlp::sanitize_error(&err.to_string(), Some(config))
                    ));
                }
            };
            if !output.success() {
                let detalle = if !output.stderr.trim().is_empty() {
                    output.stderr.clone()
                } else {
                    output.stdout_text()
                };
                return classify_ytdlp_error(detalle.trim(), Some(config));
            }
            let stdout = output.stdout_text();
            let info: Value = match serde_json::from_str(stdout.trim()) {
                Ok(Value::Object(map)) => Value::Object(map),
                Ok(_) => {
                    return error_json(
                        "YouTube devolvió una respuesta inesperada al comprobar la sesión.",
                    );
                }
                Err(_) => {
                    return error_json(
                        "YouTube devolvió una respuesta inesperada al comprobar la sesión.",
                    );
                }
            };
            if info.is_object() {
                return json!({ "ok": true, "metodo": "Watch Later" });
            }
        }
        error_json(format!(
            "No se pudieron verificar las cookies: {}",
            ytdlp::sanitize_error(
                &ultimo_error.unwrap_or_else(|| "yt-dlp no está disponible".to_string()),
                Some(config),
            )
        ))
    }
}

/// Gestor de `cookies.txt` y su estado de verificación.
pub struct CookiesManager {
    #[allow(dead_code)]
    pub(crate) deps: Arc<ServiceRegistry>,
    cookies_file: PathBuf,
    verifier: Arc<dyn SessionVerifier>,
    op_lock: tokio::sync::Mutex<()>,
}

impl CookiesManager {
    pub fn new(deps: Arc<ServiceRegistry>) -> Self {
        let verifier = Arc::new(YtdlpSessionVerifier::new(Arc::clone(&deps)));
        Self::with_verifier(deps, verifier)
    }

    /// Construir el gestor con un verificador alternativo (tests/inyección).
    pub fn with_verifier(deps: Arc<ServiceRegistry>, verifier: Arc<dyn SessionVerifier>) -> Self {
        let cookies_file = deps.config.cookies_file.clone();
        Self {
            deps,
            cookies_file,
            verifier,
            op_lock: tokio::sync::Mutex::new(()),
        }
    }

    /// Ruta del fichero de estado de la última verificación.
    pub fn state_file(&self) -> PathBuf {
        self.cookies_file.with_file_name("cookies.estado.json")
    }

    /// Ruta del `cookies.txt` configurado.
    pub fn cookies_file(&self) -> &Path {
        &self.cookies_file
    }

    fn read_state(&self) -> Value {
        let Ok(texto) = fs::read_to_string(self.state_file()) else {
            return Value::Null;
        };
        match serde_json::from_str::<Value>(&texto) {
            Ok(valor @ Value::Object(_)) => valor,
            _ => Value::Null,
        }
    }

    fn write_state(&self, datos: &Value) {
        let ruta = self.state_file();
        let resultado = (|| -> std::io::Result<()> {
            let parent = ruta
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or_else(|| Path::new("."));
            fs::create_dir_all(parent)?;
            let bytes = serde_json::to_vec_pretty(datos).unwrap_or_else(|_| b"{}".to_vec());
            let mut tmp = tempfile::Builder::new()
                .prefix(".cookies-estado-")
                .tempfile_in(parent)?;
            tmp.write_all(&bytes)?;
            set_owner_only(tmp.path());
            tmp.persist(&ruta).map(|_| ()).map_err(|e| e.error)
        })();
        if let Err(err) = resultado {
            tracing::warn!("cookies: no se pudo escribir el estado: {err}");
        }
    }

    fn seal_verification(&self, resultado: Value) -> Value {
        let mut datos = match resultado {
            Value::Object(map) => Value::Object(map),
            otro => json!({ "resultado": otro }),
        };
        if let Value::Object(map) = &mut datos {
            map.insert("validado_en".to_string(), Value::String(local_iso_now()));
        }
        self.write_state(&datos);
        datos
    }

    async fn verify_content(&self, texto: &str) -> ApiResult<Value> {
        let forma = CookieForm::analyze(texto);
        if !forma.ok {
            return Ok(forma.to_value());
        }
        let parent = self
            .cookies_file
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        fs::create_dir_all(parent).map_err(|e| {
            AppError::internal(format!("No se pudo preparar el directorio de cookies: {e}"))
        })?;

        let mut tmp = tempfile::Builder::new()
            .prefix(".cookies-verificacion-")
            .suffix(".txt")
            .tempfile_in(parent)
            .map_err(|e| {
                AppError::internal(format!("No se pudo crear el temporal de cookies: {e}"))
            })?;
        tmp.write_all(texto.as_bytes()).map_err(|e| {
            AppError::internal(format!("No se pudo escribir el temporal de cookies: {e}"))
        })?;
        tmp.flush().ok();
        set_owner_only(tmp.path());

        let mut resultado = self.verifier.verify(tmp.path()).await;
        drop(tmp);
        if resultado
            .get("ok")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        {
            if let Value::Object(map) = &mut resultado {
                map.insert("cookies".to_string(), json!(forma.cookies));
            }
        }
        Ok(resultado)
    }
}

fn local_iso_now() -> String {
    Local::now().format("%Y-%m-%dT%H:%M:%S%:z").to_string()
}

fn system_time_iso_local(tiempo: std::time::SystemTime) -> String {
    let dt: DateTime<Local> = tiempo.into();
    dt.format("%Y-%m-%dT%H:%M:%S%:z").to_string()
}

fn set_owner_only(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
}

#[async_trait]
impl CookiesService for CookiesManager {
    async fn status(&self) -> ApiResult<Value> {
        let Ok(info) = fs::metadata(&self.cookies_file) else {
            return Ok(json!({ "configurado": false }));
        };
        let modificado = info
            .modified()
            .map(system_time_iso_local)
            .unwrap_or_else(|_| local_iso_now());
        Ok(json!({
            "configurado": true,
            "bytes": info.len(),
            "modificado": modificado,
            "verificacion": self.read_state(),
        }))
    }

    async fn save(&self, content: String) -> ApiResult<Value> {
        let _guard = self.op_lock.lock().await;
        let resultado = self.verify_content(&content).await?;
        if !resultado
            .get("ok")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        {
            return Ok(self.seal_verification(resultado));
        }
        let cookies_count = resultado
            .get("cookies")
            .and_then(Value::as_u64)
            .unwrap_or(0);

        let parent = self
            .cookies_file
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let normalizado = content.replace("\r\n", "\n").replace('\r', "\n");
        let escrito = (|| -> std::io::Result<()> {
            fs::create_dir_all(parent)?;
            let mut tmp = tempfile::Builder::new()
                .prefix(".cookies-nuevas-")
                .suffix(".txt")
                .tempfile_in(parent)?;
            tmp.write_all(normalizado.as_bytes())?;
            tmp.flush()?;
            set_owner_only(tmp.path());
            tmp.persist(&self.cookies_file)
                .map(|_| ())
                .map_err(|e| e.error)
        })();
        if let Err(err) = escrito {
            tracing::error!("cookies: no se pudo guardar: {err}");
            return Ok(error_json(
                "No se pudo guardar cookies.txt en el directorio de datos. \
                 Revisa los permisos e inténtalo de nuevo.",
            ));
        }
        tracing::info!(
            "cookies: guardadas y verificadas ({} bytes)",
            content.chars().count()
        );
        Ok(self.seal_verification(json!({
            "ok": true,
            "metodo": "Watch Later",
            "cookies": cookies_count,
        })))
    }

    async fn check_saved(&self) -> ApiResult<Value> {
        let _guard = self.op_lock.lock().await;
        let texto = match fs::read_to_string(&self.cookies_file) {
            Ok(texto) => texto,
            Err(_) => return Ok(error_json("No hay cookies guardadas que comprobar.")),
        };
        let resultado = self.verify_content(&texto).await?;
        Ok(self.seal_verification(resultado))
    }

    async fn delete(&self) -> ApiResult<Value> {
        let _guard = self.op_lock.lock().await;
        for ruta in [self.cookies_file.clone(), self.state_file()] {
            match fs::remove_file(&ruta) {
                Ok(()) => {}
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                Err(err) => {
                    tracing::warn!("cookies: no se pudo borrar {}: {err}", ruta.display());
                    return Ok(error_json("No se pudieron borrar las cookies guardadas."));
                }
            }
        }
        tracing::info!("cookies: eliminadas por el usuario");
        Ok(json!({ "ok": true }))
    }

    async fn cookie_file(&self) -> ApiResult<Option<PathBuf>> {
        match fs::metadata(&self.cookies_file) {
            Ok(meta) if meta.is_file() => Ok(Some(self.cookies_file.clone())),
            _ => Ok(None),
        }
    }

    async fn auth_variants(&self) -> ApiResult<Vec<Value>> {
        let mut variantes = Vec::new();
        if let Some(ruta) = self.cookie_file().await? {
            variantes.push(json!({
                "cookiefile": ruta.to_string_lossy().into_owned()
            }));
        }
        for navegador in COOKIE_BROWSERS {
            variantes.push(json!({
                "cookiesfrombrowser": [navegador]
            }));
        }
        Ok(variantes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clasifica_errores_de_ytdlp_como_python() {
        let sin_sesion = classify_ytdlp_error(
            "ERROR: [youtube:tab] WL: YouTube said: The playlist does not exist.",
            None,
        );
        assert_eq!(sin_sesion["ok"], false);
        assert!(sin_sesion["error"]
            .as_str()
            .unwrap()
            .contains("sesión válida"));

        let red = classify_ytdlp_error("Unable to download webpage: timed out", None);
        assert_eq!(red["ok"], false);
        assert!(red["error"].as_str().unwrap().contains("conectar"));

        let otro = classify_ytdlp_error("boom interno", None);
        assert_eq!(otro["ok"], false);
        assert!(otro["error"].as_str().unwrap().contains("boom interno"));

        let secreto = classify_ytdlp_error(
            "ERROR: fallo con Cookie: SID=secreto123; Authorization: Bearer abc.def \
             en https://youtube.test/x?token=topsecret",
            None,
        );
        let texto = secreto["error"].as_str().unwrap();
        assert!(!texto.contains("secreto123"));
        assert!(!texto.contains("abc.def"));
        assert!(!texto.contains("topsecret"));
        assert!(texto.contains("fallo con"));
        assert!(clean_error("  una\n   dos  ").chars().count() <= 240);
    }

    #[test]
    fn clean_error_colapsa_espacios_y_recorta() {
        assert_eq!(clean_error("a  \n b\tc"), "a b c");
        let largo = "x".repeat(300);
        assert_eq!(clean_error(&largo).len(), 240);
    }
}
