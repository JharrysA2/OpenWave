//! Streaming de audio: extracción, caché de URLs, proxy Range y calidad baja.
//!
//! Decisiones F0:
//! - La extracción usa yt-dlp standalone con el cliente de audio `visionos`
//!   (URLs directas con rangos) y un runtime JS; si falla, se prueba el
//!   cliente por defecto como respaldo.
//! - `reqwest` estándar es el cliente principal para reenviar rangos a
//!   googlevideo; ante 401/403/404/410 se invalida la URL, se reextrae hasta
//!   unas pocas veces (YouTube da 403 intermitentes en URLs frescas) y, como
//!   último recurso, `/stream/play` cae a `yt-dlp -o -` con
//!   `Accept-Ranges: none`.
//! - La calidad «Baja» se sirve desde un M4A local re-codificado con ffmpeg a
//!   ~64 kb/s, escritura atómica `.part` → rename y poda LRU.
//!
//! Integración:
//! - Construcción canónica vía `StreamingManager::new(deps)` (la usa
//!   `state.rs`). Implementa `StreamingService`.
//! - Métodos públicos extra: `invalidate_url(video_id, quality)` para forzar
//!   una URL fresca y `cancel_in_flight(video_id, quality)` para descartar una
//!   extracción en vuelo. `prune_low_quality_cache(config)` es la poda LRU.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use bytes::Bytes;
use futures::StreamExt;
use reqwest::header::{HeaderName, HeaderValue, RANGE};
use serde_json::Value;
use tokio::sync::{mpsc, Notify, Semaphore};
use tokio_util::io::ReaderStream;

use crate::config::AppConfig;
use crate::contracts::{
    stream_cache_key, ByteStream, CachedUrl, ResolvedStream, StreamingService, UpstreamRange,
};
use crate::security::{ApiResult, AppError};
use crate::state::ServiceRegistry;
use crate::utils::require_valid_video_id;
use crate::ytdlp::{self, CancelSignal, ProcessOptions};

/// Extensión del M4A re-codificado a ~64 kb/s.
pub const LOWQ_EXT: &str = ".64k.m4a";
/// Timeout de la descarga con yt-dlp para calidad baja.
pub const LOWQ_YTDLP_TIMEOUT: Duration = Duration::from_secs(180);
/// Timeout de la conversión ffmpeg de calidad baja.
pub const LOWQ_FFMPEG_TIMEOUT: Duration = Duration::from_secs(120);
/// Concurrencia global máxima de transcodificaciones ffmpeg.
pub const TRANSCODE_CONCURRENCY: usize = 4;
/// Espera máxima de una petición que se engancha a una extracción en vuelo.
pub const IN_FLIGHT_TIMEOUT: Duration = Duration::from_secs(30);
/// Espera máxima de una petición que se engancha a una transcodificación.
pub const LOWQ_WAIT_TIMEOUT: Duration = Duration::from_secs(240);
/// Extracciones frescas máximas tras una URL rechazada por googlevideo: la
/// URL cacheada más hasta tres refrescos evitan caer al lento `yt-dlp -o -`.
pub const MAX_URL_REFRESHES: usize = 3;

static LOCAL_CACHE_TMP: AtomicU64 = AtomicU64::new(0);

/// Normaliza `quality` con whitelist (`low`/`standard`/`high`).
pub fn sanitize_quality(quality: &str) -> &str {
    match quality {
        "low" | "standard" | "high" => quality,
        _ => "standard",
    }
}

fn now_secs() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

// ---------------------------------------------------------------------------
// Caché local compatible con `url_cache.json`
// ---------------------------------------------------------------------------

#[derive(Default)]
struct LocalUrlCache {
    loaded: bool,
    entries: HashMap<String, (String, BTreeMap<String, String>, f64)>,
}

fn local_cache_load(state: &mut LocalUrlCache, path: &Path, ttl: Duration) {
    if state.loaded {
        return;
    }
    state.loaded = true;
    let Ok(raw) = std::fs::read_to_string(path) else {
        return;
    };
    let Ok(Value::Object(map)) = serde_json::from_str::<Value>(&raw) else {
        return;
    };
    let ahora = now_secs();
    for (key, value) in map {
        let Some(arr) = value.as_array() else {
            continue;
        };
        if arr.len() < 3 {
            continue;
        }
        let Some(url) = arr[0].as_str() else {
            continue;
        };
        let ts = arr[2].as_f64().unwrap_or(0.0);
        if ahora - ts >= ttl.as_secs_f64() || ahora < ts {
            continue;
        }
        let mut headers = BTreeMap::new();
        if let Some(obj) = arr[1].as_object() {
            for (k, v) in obj {
                if let Some(s) = v.as_str() {
                    headers.insert(k.clone(), s.to_string());
                }
            }
        }
        state.entries.insert(key, (url.to_string(), headers, ts));
    }
}

fn local_cache_write(
    path: &Path,
    entries: &HashMap<String, (String, BTreeMap<String, String>, f64)>,
) {
    let mut root = serde_json::Map::new();
    for (key, (url, headers, ts)) in entries {
        let mut hmap = serde_json::Map::new();
        for (k, v) in headers {
            hmap.insert(k.clone(), Value::String(v.clone()));
        }
        let Some(num) = serde_json::Number::from_f64(*ts) else {
            continue;
        };
        root.insert(
            key.clone(),
            Value::Array(vec![
                Value::String(url.clone()),
                Value::Object(hmap),
                Value::Number(num),
            ]),
        );
    }
    let serializado = match serde_json::to_string(&Value::Object(root)) {
        Ok(s) => s,
        Err(_) => return,
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let n = LOCAL_CACHE_TMP.fetch_add(1, Ordering::Relaxed);
    let tmp = path.with_file_name(format!(
        ".{}.tmp-{}-{}",
        path.file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "url_cache.json".to_string()),
        std::process::id(),
        n
    ));
    if std::fs::write(&tmp, serializado).is_err() {
        let _ = std::fs::remove_file(&tmp);
        return;
    }
    if std::fs::rename(&tmp, path).is_err() {
        let _ = std::fs::remove_file(path);
        if std::fs::rename(&tmp, path).is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
    }
}

fn local_cache_get(
    slot: &StdMutex<LocalUrlCache>,
    config: &AppConfig,
    key: &str,
) -> Option<CachedUrl> {
    let mut guard = slot.lock().unwrap_or_else(|e| e.into_inner());
    local_cache_load(&mut guard, &config.url_cache_file, config.cache_ttl);
    let ahora = now_secs();
    if let Some((_, _, ts)) = guard.entries.get(key) {
        if ahora - *ts >= config.cache_ttl.as_secs_f64() || ahora < *ts {
            guard.entries.remove(key);
            return None;
        }
    }
    guard.entries.get(key).map(|(url, headers, _)| CachedUrl {
        url: url.clone(),
        headers: headers.clone(),
    })
}

fn local_cache_put(
    slot: &StdMutex<LocalUrlCache>,
    config: &AppConfig,
    key: &str,
    url: &str,
    headers: BTreeMap<String, String>,
) {
    let mut guard = slot.lock().unwrap_or_else(|e| e.into_inner());
    local_cache_load(&mut guard, &config.url_cache_file, config.cache_ttl);
    guard
        .entries
        .insert(key.to_string(), (url.to_string(), headers, now_secs()));
    local_cache_write(&config.url_cache_file, &guard.entries);
}

fn local_cache_invalidate(slot: &StdMutex<LocalUrlCache>, config: &AppConfig, key: &str) {
    let mut guard = slot.lock().unwrap_or_else(|e| e.into_inner());
    local_cache_load(&mut guard, &config.url_cache_file, config.cache_ttl);
    if guard.entries.remove(key).is_some() {
        local_cache_write(&config.url_cache_file, &guard.entries);
    }
}

// ---------------------------------------------------------------------------
// Deduplicación en vuelo
// ---------------------------------------------------------------------------

#[derive(Default)]
struct Flight<T> {
    result: StdMutex<Option<Result<T, AppError>>>,
    abandoned: AtomicBool,
    notify: Notify,
}

impl<T: Clone> Flight<T> {
    fn snapshot(&self) -> Option<Result<T, AppError>> {
        self.result
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    fn finish(&self, result: Result<T, AppError>) {
        *self.result.lock().unwrap_or_else(|e| e.into_inner()) = Some(result);
        self.notify.notify_waiters();
    }
}

struct FlightGuard<T> {
    map: Arc<StdMutex<HashMap<String, Arc<Flight<T>>>>>,
    key: String,
    flight: Arc<Flight<T>>,
}

impl<T> Drop for FlightGuard<T> {
    fn drop(&mut self) {
        let mut map = self.map.lock().unwrap_or_else(|e| e.into_inner());
        if map
            .get(&self.key)
            .map(|actual| Arc::ptr_eq(actual, &self.flight))
            .unwrap_or(false)
        {
            map.remove(&self.key);
        }
        drop(map);
        let terminado = self
            .flight
            .result
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_some();
        if !terminado {
            self.flight.abandoned.store(true, Ordering::SeqCst);
            self.flight.notify.notify_waiters();
        }
    }
}

async fn wait_flight<T: Clone>(
    flight: &Flight<T>,
    timeout: Duration,
    error_msg: &str,
) -> Result<Option<Result<T, AppError>>, AppError> {
    let inicio = tokio::time::Instant::now();
    loop {
        if let Some(res) = flight.snapshot() {
            return Ok(Some(res));
        }
        if flight.abandoned.load(Ordering::SeqCst) {
            return Ok(None);
        }
        let restante = timeout.saturating_sub(inicio.elapsed());
        if restante.is_zero() {
            return Err(AppError::bad_gateway(error_msg.to_string()));
        }
        let notified = flight.notify.notified();
        tokio::select! {
            _ = notified => {}
            _ = tokio::time::sleep(Duration::from_millis(50)) => {}
            _ = tokio::time::sleep(restante) => {
                return Err(AppError::bad_gateway(error_msg.to_string()));
            }
        }
    }
}

// ---------------------------------------------------------------------------
// StreamingManager
// ---------------------------------------------------------------------------

struct StreamingState {
    in_flight: Arc<StdMutex<HashMap<String, Arc<Flight<ResolvedStream>>>>>,
    lowq_flight: Arc<StdMutex<HashMap<String, Arc<Flight<PathBuf>>>>>,
    transcode_sem: Arc<Semaphore>,
    local_cache: StdMutex<LocalUrlCache>,
    cache_service_broken: AtomicBool,
}

impl StreamingState {
    fn new() -> Self {
        Self {
            in_flight: Arc::new(StdMutex::new(HashMap::new())),
            lowq_flight: Arc::new(StdMutex::new(HashMap::new())),
            transcode_sem: Arc::new(Semaphore::new(TRANSCODE_CONCURRENCY)),
            local_cache: StdMutex::new(LocalUrlCache::default()),
            cache_service_broken: AtomicBool::new(false),
        }
    }
}

/// Servicio de streaming de audio.
pub struct StreamingManager {
    pub(crate) deps: Arc<ServiceRegistry>,
    state: Arc<StreamingState>,
    client: Option<reqwest::Client>,
}

impl StreamingManager {
    pub fn new(deps: Arc<ServiceRegistry>) -> Self {
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .redirect(reqwest::redirect::Policy::limited(10))
            .build()
            .ok();
        Self {
            deps,
            state: Arc::new(StreamingState::new()),
            client,
        }
    }

    fn http_client(&self) -> reqwest::Client {
        self.client
            .clone()
            .unwrap_or_else(|| self.deps.http.clone())
    }

    fn cache_mark_broken(&self) {
        self.state
            .cache_service_broken
            .store(true, Ordering::Relaxed);
    }

    async fn cache_get(&self, key: &str) -> Option<CachedUrl> {
        let config = self.deps.config.as_ref();
        match self.deps.cache().get_cached_url(key).await {
            Ok(Some(cached)) => Some(cached),
            Ok(None) => {
                // Compatibilidad con un `url_cache.json` existente cuando el
                // servicio de caché aún no lo ha cargado.
                if let Some(local) = local_cache_get(&self.state.local_cache, config, key) {
                    let _ = self
                        .deps
                        .cache()
                        .cache_url(key, &local.url, local.headers.clone())
                        .await;
                    Some(local)
                } else {
                    None
                }
            }
            Err(_) => {
                self.cache_mark_broken();
                local_cache_get(&self.state.local_cache, config, key)
            }
        }
    }

    async fn cache_put(&self, key: &str, url: &str, headers: BTreeMap<String, String>) {
        let config = self.deps.config.as_ref();
        match self.deps.cache().cache_url(key, url, headers.clone()).await {
            Ok(()) => {}
            Err(_) => {
                self.cache_mark_broken();
                local_cache_put(&self.state.local_cache, config, key, url, headers);
            }
        }
    }

    async fn cache_invalidate(&self, key: &str) {
        let config = self.deps.config.as_ref();
        match self.deps.cache().invalidate_cached_url(key).await {
            Ok(()) => {}
            Err(_) => {
                self.cache_mark_broken();
            }
        }
        if self.state.cache_service_broken.load(Ordering::Relaxed) {
            local_cache_invalidate(&self.state.local_cache, config, key);
        } else {
            // El servicio de caché es el dueño del fichero; solo limpiamos
            // nuestra copia en memoria para no resucitar una URL caducada.
            let mut guard = self
                .state
                .local_cache
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            guard.entries.remove(key);
        }
    }

    async fn extract_and_store(
        &self,
        video_id: &str,
        quality: &str,
        key: &str,
        force_refresh: bool,
    ) -> ApiResult<ResolvedStream> {
        let resolved = match self
            .deps
            .ytdlp()
            .resolve_audio_url(video_id, quality, force_refresh)
            .await
        {
            Ok(resolved) => resolved,
            Err(err) => {
                return Err(AppError::internal(format!(
                    "Error al obtener stream: {}",
                    err.detail
                )));
            }
        };
        self.cache_put(key, &resolved.url, resolved.headers.clone())
            .await;
        Ok(resolved)
    }

    async fn get_audio_url_inner(
        &self,
        video_id: &str,
        quality: &str,
        force_refresh: bool,
    ) -> ApiResult<ResolvedStream> {
        require_valid_video_id(video_id)?;
        let quality = sanitize_quality(quality);
        let key = stream_cache_key(video_id, quality);

        if !force_refresh {
            if let Some(cached) = self.cache_get(&key).await {
                return Ok(ResolvedStream {
                    url: cached.url,
                    headers: cached.headers,
                    duration: 0,
                });
            }
        }

        loop {
            let (flight, es_lider) = {
                let mut map = self
                    .state
                    .in_flight
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                if let Some(existing) = map.get(&key).cloned() {
                    (existing, false)
                } else {
                    let flight = Arc::new(Flight::default());
                    map.insert(key.clone(), Arc::clone(&flight));
                    (flight, true)
                }
            };
            if !es_lider {
                if let Some(result) = flight.snapshot() {
                    return result;
                }
                if flight.abandoned.load(Ordering::SeqCst) {
                    continue;
                }
                match wait_flight(&flight, IN_FLIGHT_TIMEOUT, "Sin audio").await? {
                    Some(result) => return result,
                    None => continue,
                }
            }
            let guard = FlightGuard {
                map: Arc::clone(&self.state.in_flight),
                key: key.clone(),
                flight: Arc::clone(&flight),
            };
            let result = self
                .extract_and_store(video_id, quality, &key, force_refresh)
                .await;
            flight.finish(result.clone());
            drop(guard);
            return result;
        }
    }

    /// Invalidar la URL cacheada de un vídeo/calidad.
    pub async fn invalidate_url(&self, video_id: &str, quality: &str) -> ApiResult<()> {
        require_valid_video_id(video_id)?;
        let quality = sanitize_quality(quality);
        let key = stream_cache_key(video_id, quality);
        self.cache_invalidate(&key).await;
        Ok(())
    }

    fn lowq_path(&self, video_id: &str) -> ApiResult<PathBuf> {
        require_valid_video_id(video_id)?;
        Ok(self
            .deps
            .config
            .stream_cache_dir
            .join(format!("{video_id}{LOWQ_EXT}")))
    }

    /// Construir/reutilizar el M4A de calidad baja (atómico).
    async fn build_low_quality(&self, video_id: &str) -> ApiResult<PathBuf> {
        let config = Arc::clone(&self.deps.config);
        let out = self.lowq_path(video_id)?;
        if out.is_file()
            && std::fs::metadata(&out)
                .map(|m| m.len() > 0)
                .unwrap_or(false)
        {
            return Ok(out);
        }
        let paths = ytdlp::resolve_media_paths(&config)?;
        let ffmpeg = paths.ffmpeg.clone().ok_or_else(|| {
            AppError::bad_gateway(
                "Audio en baja calidad no disponible: ffmpeg no encontrado".to_string(),
            )
        })?;
        let _permit = self
            .state
            .transcode_sem
            .acquire()
            .await
            .map_err(|_| AppError::bad_gateway("Audio en baja calidad no disponible"))?;
        let _ = std::fs::create_dir_all(&config.stream_cache_dir);

        let workdir = tempfile::Builder::new()
            .prefix(&format!(".{video_id}.src-"))
            .tempdir_in(&config.stream_cache_dir)
            .map_err(|e| {
                AppError::bad_gateway(format!(
                    "Audio en baja calidad no disponible: no se pudo crear temporal: {e}"
                ))
            })?;
        let template = workdir.path().join(format!("{video_id}.%(ext)s"));
        let cookie_source = ytdlp::resolve_cookie_file(&self.deps).await;

        let mut last_error = String::new();
        let mut descargado = false;
        for force_ipv4 in [false, true] {
            let url = ytdlp::watch_url(video_id);
            let cmd = ytdlp::build_download_command(
                &config,
                &paths,
                ytdlp::format_for_quality("low"),
                &template,
                cookie_source.as_deref(),
                force_ipv4,
                &url,
            );
            let options = ProcessOptions {
                timeout: LOWQ_YTDLP_TIMEOUT,
                ..ProcessOptions::default()
            };
            let output = ytdlp::run_process(&cmd.program, &cmd.args, &options)
                .await
                .map_err(|e| {
                    AppError::bad_gateway(format!("Audio en baja calidad no disponible: {e}"))
                })?;
            if output.success() {
                descargado = true;
                break;
            }
            last_error = ytdlp::sanitize_error(&output.stderr, Some(&config));
            if !force_ipv4 && ytdlp::is_bot_check(&output.stderr) {
                tracing::info!(
                    "audio bajo {}: bloqueo de bots; reintento con --force-ipv4",
                    video_id
                );
                // Limpiar parciales antes del reintento.
                let _ = limpiar_partiales(workdir.path());
                continue;
            }
            break;
        }
        if !descargado {
            return Err(AppError::bad_gateway(format!(
                "Audio en baja calidad no disponible: {}",
                if last_error.is_empty() {
                    "yt-dlp no pudo descargar el audio".to_string()
                } else {
                    last_error
                }
            )));
        }

        let src = encontrar_audio_descargado(workdir.path()).ok_or_else(|| {
            AppError::bad_gateway(
                "Audio en baja calidad no disponible: yt-dlp no produjo ningún archivo de audio"
                    .to_string(),
            )
        })?;

        // Nombre exacto: `<id>.64k.m4a.part`, en el mismo directorio para que
        // el rename sea atómico.
        let nombre_out = out
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| format!("{video_id}{LOWQ_EXT}"));
        let tmp = out.with_file_name(format!("{nombre_out}.part"));
        let _ = std::fs::remove_file(&tmp);

        let ff_args: Vec<std::ffi::OsString> = vec![
            "-y".into(),
            "-i".into(),
            src.as_os_str().to_os_string(),
            "-vn".into(),
            "-c:a".into(),
            "aac".into(),
            "-b:a".into(),
            "64k".into(),
            "-ac".into(),
            "2".into(),
            "-movflags".into(),
            "+faststart".into(),
            "-f".into(),
            "mp4".into(),
            tmp.as_os_str().to_os_string(),
        ];
        let ff_options = ProcessOptions {
            timeout: LOWQ_FFMPEG_TIMEOUT,
            max_stdout_bytes: 256 * 1024,
            ..ProcessOptions::default()
        };
        let ff_output = ytdlp::run_process(&ffmpeg, &ff_args, &ff_options).await;
        let ff_ok = match &ff_output {
            Ok(o) if o.success() => true,
            _ => false,
        };
        if !ff_ok {
            let razon = match ff_output {
                Ok(o) => ytdlp::sanitize_error(&o.stderr, Some(&config)),
                Err(e) => e.to_string(),
            };
            let _ = std::fs::remove_file(&tmp);
            return Err(AppError::bad_gateway(format!(
                "Audio en baja calidad no disponible: ffmpeg falló: {razon}"
            )));
        }
        if let Some(parent) = out.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if std::fs::rename(&tmp, &out).is_err() {
            let _ = std::fs::remove_file(&tmp);
            return Err(AppError::bad_gateway(
                "Audio en baja calidad no disponible: no se pudo publicar el archivo",
            ));
        }
        // El TempDir se borra al salir; limpiamos por si acaso antes de podar.
        drop(workdir);
        let _ = prune_low_quality_cache(&config);
        Ok(out)
    }

    async fn ensure_low_quality_inner(&self, video_id: &str) -> ApiResult<PathBuf> {
        let path = self.lowq_path(video_id)?;
        if path.is_file()
            && std::fs::metadata(&path)
                .map(|m| m.len() > 0)
                .unwrap_or(false)
        {
            return Ok(path);
        }
        loop {
            let (flight, es_lider) = {
                let mut map = self
                    .state
                    .lowq_flight
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                if let Some(existing) = map.get(video_id).cloned() {
                    (existing, false)
                } else {
                    let flight = Arc::new(Flight::default());
                    map.insert(video_id.to_string(), Arc::clone(&flight));
                    (flight, true)
                }
            };
            if !es_lider {
                if let Some(result) = flight.snapshot() {
                    return result;
                }
                if flight.abandoned.load(Ordering::SeqCst) {
                    continue;
                }
                match wait_flight(
                    &flight,
                    LOWQ_WAIT_TIMEOUT,
                    "Audio en baja calidad no disponible",
                )
                .await?
                {
                    Some(result) => return result,
                    None => continue,
                }
            }
            let guard = FlightGuard {
                map: Arc::clone(&self.state.lowq_flight),
                key: video_id.to_string(),
                flight: Arc::clone(&flight),
            };
            let result = self.build_low_quality(video_id).await;
            flight.finish(result.clone());
            drop(guard);
            return result;
        }
    }

    /// Cancelar/descartar una extracción en vuelo (los waiters reintentan).
    pub fn cancel_in_flight(&self, video_id: &str, quality: &str) {
        let key = stream_cache_key(video_id, sanitize_quality(quality));
        let mut map = self
            .state
            .in_flight
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Some(flight) = map.remove(&key) {
            flight.abandoned.store(true, Ordering::SeqCst);
            flight.notify.notify_waiters();
        }
    }
}

fn limpiar_partiales(dir: &Path) -> std::io::Result<()> {
    if let Ok(lectura) = std::fs::read_dir(dir) {
        for entrada in lectura.flatten() {
            let path = entrada.path();
            if path
                .file_name()
                .map(|n| n.to_string_lossy().ends_with(".part"))
                .unwrap_or(false)
            {
                let _ = std::fs::remove_file(path);
            }
        }
    }
    Ok(())
}

fn encontrar_audio_descargado(dir: &Path) -> Option<PathBuf> {
    let mut candidatos: Vec<PathBuf> = Vec::new();
    if let Ok(lectura) = std::fs::read_dir(dir) {
        for entrada in lectura.flatten() {
            let path = entrada.path();
            if !path.is_file() {
                continue;
            }
            let nombre = entrada.file_name().to_string_lossy().into_owned();
            if nombre.ends_with(".part") || nombre.ends_with(".ytdl") {
                continue;
            }
            candidatos.push(path);
        }
    }
    candidatos.sort();
    candidatos.into_iter().next()
}

/// Poda LRU de la caché de audio de baja calidad.
pub fn prune_low_quality_cache(config: &AppConfig) -> usize {
    prune_low_quality_dir(&config.stream_cache_dir, config.stream_cache_max_bytes)
}

fn prune_low_quality_dir(dir: &Path, max_bytes: u64) -> usize {
    let mut archivos: Vec<(SystemTime, u64, PathBuf)> = Vec::new();
    let Ok(lectura) = std::fs::read_dir(dir) else {
        return 0;
    };
    for entrada in lectura.flatten() {
        let path = entrada.path();
        let nombre = entrada.file_name().to_string_lossy().into_owned();
        if !nombre.ends_with(LOWQ_EXT) {
            continue;
        }
        let Ok(meta) = entrada.metadata() else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        archivos.push((meta.modified().unwrap_or(UNIX_EPOCH), meta.len(), path));
    }
    archivos.sort_by(|a, b| a.0.cmp(&b.0));
    let mut total: u64 = archivos.iter().map(|(_, len, _)| *len).sum();
    let mut borrados = 0;
    for (_, len, path) in archivos {
        if total <= max_bytes {
            break;
        }
        if std::fs::remove_file(&path).is_ok() {
            total = total.saturating_sub(len);
            borrados += 1;
        }
    }
    borrados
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

#[async_trait]
impl StreamingService for StreamingManager {
    async fn get_audio_url(&self, video_id: &str, quality: &str) -> ApiResult<ResolvedStream> {
        self.get_audio_url_inner(video_id, quality, false).await
    }

    async fn upstream_range_stream(
        &self,
        video_id: &str,
        quality: &str,
        range_header: Option<&str>,
    ) -> ApiResult<UpstreamRange> {
        require_valid_video_id(video_id)?;
        let quality = sanitize_quality(quality);
        let key = stream_cache_key(video_id, quality);

        let mut ultimo_error: Option<AppError> = None;
        for intento in 0..=MAX_URL_REFRESHES {
            let force_refresh = intento > 0;
            if force_refresh {
                self.cache_invalidate(&key).await;
            }
            let resolved = match self
                .get_audio_url_inner(video_id, quality, force_refresh)
                .await
            {
                Ok(r) => r,
                Err(err) => {
                    ultimo_error = Some(err);
                    continue;
                }
            };

            let mut headers = reqwest::header::HeaderMap::new();
            for (k, v) in &resolved.headers {
                if let (Ok(name), Ok(value)) = (
                    HeaderName::from_bytes(k.as_bytes()),
                    HeaderValue::from_str(v),
                ) {
                    if name != RANGE {
                        headers.insert(name, value);
                    }
                }
            }
            let range_value = range_header.unwrap_or("bytes=0-");
            if let Ok(value) = HeaderValue::from_str(range_value) {
                headers.insert(RANGE, value);
            }

            let client = self.http_client();
            let respuesta = client.get(&resolved.url).headers(headers).send().await;
            match respuesta {
                Ok(resp) => {
                    let status = resp.status().as_u16();
                    if matches!(status, 401 | 403 | 404 | 410) {
                        if intento < MAX_URL_REFRESHES {
                            tracing::info!(
                                "proxy audio {}: upstream {} {}; refrescando URL",
                                video_id,
                                status,
                                if intento == 0 {
                                    "con URL cacheada"
                                } else {
                                    "con URL fresca"
                                }
                            );
                            ultimo_error =
                                Some(AppError::bad_gateway(format!("upstream HTTP {status}")));
                            continue;
                        }
                        return Err(AppError::bad_gateway(format!("upstream HTTP {status}")));
                    }
                    if status >= 400 {
                        return Err(AppError::bad_gateway(format!("upstream HTTP {status}")));
                    }

                    let mut out = BTreeMap::new();
                    for nombre in [
                        "content-type",
                        "content-length",
                        "content-range",
                        "accept-ranges",
                        "etag",
                        "last-modified",
                    ] {
                        if let Some(valor) =
                            resp.headers().get(nombre).and_then(|v| v.to_str().ok())
                        {
                            out.insert(nombre.to_string(), valor.to_string());
                        }
                    }
                    if range_header.is_some() && status != 206 {
                        out.remove("accept-ranges");
                    } else {
                        out.entry("accept-ranges".to_string())
                            .or_insert_with(|| "bytes".to_string());
                    }
                    let cuerpo = resp.bytes_stream().map(|res| {
                        res.map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))
                    });
                    return Ok(UpstreamRange {
                        status,
                        headers: out,
                        body: Box::pin(cuerpo),
                    });
                }
                Err(err) => {
                    let detalle =
                        ytdlp::sanitize_error(&err.to_string(), Some(self.deps.config.as_ref()));
                    if intento < MAX_URL_REFRESHES {
                        ultimo_error = Some(AppError::bad_gateway(format!("upstream: {detalle}")));
                        continue;
                    }
                    return Err(AppError::bad_gateway(format!("upstream: {detalle}")));
                }
            }
        }
        Err(ultimo_error.unwrap_or_else(|| AppError::bad_gateway("upstream falló")))
    }

    async fn stream_audio_generator(&self, video_id: &str, quality: &str) -> ApiResult<ByteStream> {
        require_valid_video_id(video_id)?;
        let quality = sanitize_quality(quality).to_string();

        if quality == "low" {
            match self.ensure_low_quality_inner(video_id).await {
                Ok(path) if path.is_file() => {
                    let file = tokio::fs::File::open(&path)
                        .await
                        .map_err(|e| AppError::bad_gateway(format!("stream: {e}")))?;
                    let stream = ReaderStream::with_capacity(file, 64 * 1024)
                        .map(|r| r.map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e)));
                    return Ok(Box::pin(stream));
                }
                Ok(_) => {}
                Err(err) => {
                    tracing::warn!(
                        "stream {} baja no disponible ({}); usando formato normal",
                        video_id,
                        err.detail
                    );
                }
            }
        }

        let (tx, rx) = mpsc::channel::<Result<Bytes, std::io::Error>>(16);
        let deps = Arc::clone(&self.deps);
        let client = self.http_client();
        let video_id_owned = video_id.to_string();
        let quality_owned = quality;
        spawn_background(async move {
            if let Err(err) =
                stream_via_ytdlp_or_http(deps, client, &video_id_owned, &quality_owned, tx).await
            {
                tracing::warn!("stream {}: {}", video_id_owned, err);
            }
        });
        Ok(ytdlp::receiver_to_byte_stream(rx))
    }

    async fn prefetch(&self, video_id: &str, quality: &str) -> ApiResult<()> {
        require_valid_video_id(video_id)?;
        let quality = sanitize_quality(quality);
        if quality == "low" {
            return self.warm_low_quality(video_id).await;
        }
        let key = stream_cache_key(video_id, quality);
        if self.cache_get(&key).await.is_some() {
            return Ok(());
        }
        let _ = self.get_audio_url_inner(video_id, quality, false).await;
        Ok(())
    }

    async fn ensure_low_quality(&self, video_id: &str) -> ApiResult<PathBuf> {
        self.ensure_low_quality_inner(video_id).await
    }

    async fn warm_low_quality(&self, video_id: &str) -> ApiResult<()> {
        require_valid_video_id(video_id)?;
        let path = self.lowq_path(video_id)?;
        if path.is_file() {
            return Ok(());
        }
        let deps = Arc::clone(&self.deps);
        let state = Arc::clone(&self.state);
        let vid = video_id.to_string();
        spawn_background(async move {
            let manager = StreamingManager {
                deps,
                state,
                client: None,
            };
            if let Err(err) = manager.ensure_low_quality_inner(&vid).await {
                tracing::debug!("warm low {}: {}", vid, err.detail);
            }
        });
        Ok(())
    }

    async fn low_quality_path(&self, video_id: &str) -> ApiResult<PathBuf> {
        self.lowq_path(video_id)
    }
}

async fn stream_via_ytdlp_or_http(
    deps: Arc<ServiceRegistry>,
    client: reqwest::Client,
    video_id: &str,
    quality: &str,
    tx: mpsc::Sender<Result<Bytes, std::io::Error>>,
) -> Result<(), String> {
    let config = deps.config.as_ref();
    let paths = ytdlp::resolve_media_paths(config)
        .map_err(|e| ytdlp::sanitize_error(&e.detail, Some(config)))?;
    let cookie_source = ytdlp::resolve_cookie_file(&deps).await;

    let mut ultimo_error = String::new();
    for force_ipv4 in [false, true] {
        let url = ytdlp::watch_url(video_id);
        let cmd = ytdlp::build_stream_command(
            config,
            &paths,
            ytdlp::format_for_quality(quality),
            cookie_source.as_deref(),
            force_ipv4,
            &url,
        );
        let mut proceso = match ytdlp::spawn_streaming_process(
            &cmd.program,
            &cmd.args,
            Some(CancelSignal::new()),
            ytdlp::STREAM_IDLE_TIMEOUT,
        ) {
            Ok(p) => p,
            Err(err) => {
                ultimo_error = err.to_string();
                break;
            }
        };
        let mut con_datos = false;
        let mut cancelado = false;
        loop {
            tokio::select! {
                _ = tx.closed() => {
                    cancelado = true;
                    proceso.cancel.cancel();
                    break;
                }
                maybe = proceso.chunks.recv() => {
                    match maybe {
                        Some(Ok(chunk)) => {
                            con_datos = true;
                            if tx.send(Ok(chunk)).await.is_err() {
                                cancelado = true;
                                proceso.cancel.cancel();
                                break;
                            }
                        }
                        Some(Err(_err)) => {
                            break;
                        }
                        None => break,
                    }
                }
            }
        }
        if cancelado {
            return Ok(());
        }
        let outcome = match tokio::time::timeout(Duration::from_secs(3), proceso.outcome).await {
            Ok(Ok(out)) => out,
            _ => ytdlp::ProcessOutput::default(),
        };
        if con_datos {
            tracing::info!("stream {}: yt-dlp OK", video_id);
            return Ok(());
        }
        let stderr = outcome.stderr;
        ultimo_error = ytdlp::sanitize_error(&stderr, Some(config));
        if !force_ipv4 && ytdlp::is_bot_check(&stderr) {
            tracing::info!(
                "stream {}: bloqueo de bots; reintento con --force-ipv4",
                video_id
            );
            continue;
        }
        tracing::debug!("stream {}: yt-dlp sin datos: {}", video_id, ultimo_error);
        break;
    }

    // Fallback HTTP sin Range: reextraer URL fresca y volcar chunks.
    for force in [false, true] {
        let resolved = match deps
            .ytdlp()
            .resolve_audio_url(video_id, quality, force)
            .await
        {
            Ok(r) => r,
            Err(err) => {
                ultimo_error = ytdlp::sanitize_error(&err.detail, Some(config));
                continue;
            }
        };
        let mut headers = reqwest::header::HeaderMap::new();
        for (k, v) in &resolved.headers {
            if let (Ok(name), Ok(value)) = (
                HeaderName::from_bytes(k.as_bytes()),
                HeaderValue::from_str(v),
            ) {
                if name != RANGE {
                    headers.insert(name, value);
                }
            }
        }
        match client.get(&resolved.url).headers(headers).send().await {
            Ok(resp) if resp.status().is_success() => {
                let mut stream = resp.bytes_stream();
                while let Some(item) = stream.next().await {
                    match item {
                        Ok(chunk) => {
                            if tx.send(Ok(chunk)).await.is_err() {
                                return Ok(());
                            }
                        }
                        Err(err) => {
                            tracing::debug!(
                                "stream {}: error leyendo HTTP: {}",
                                video_id,
                                ytdlp::sanitize_error(&err.to_string(), Some(config))
                            );
                            break;
                        }
                    }
                }
                tracing::info!("stream {}: HTTP OK", video_id);
                return Ok(());
            }
            Ok(resp) => {
                ultimo_error = format!("upstream HTTP {}", resp.status());
                if !force {
                    continue;
                }
            }
            Err(err) => {
                ultimo_error = ytdlp::sanitize_error(&err.to_string(), Some(config));
                if !force {
                    continue;
                }
            }
        }
    }

    Err(if ultimo_error.is_empty() {
        "todos los métodos fallaron".to_string()
    } else {
        ultimo_error
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_quality_whitelist() {
        assert_eq!(sanitize_quality("low"), "low");
        assert_eq!(sanitize_quality("standard"), "standard");
        assert_eq!(sanitize_quality("high"), "high");
        assert_eq!(sanitize_quality("ultra"), "standard");
        assert_eq!(sanitize_quality(""), "standard");
    }

    #[test]
    fn prune_low_quality_respeta_tope_y_lru() {
        let tmp = tempfile::tempdir().unwrap();
        let viejo = tmp.path().join("viejo.64k.m4a");
        let nuevo = tmp.path().join("nuevo.64k.m4a");
        std::fs::write(&viejo, vec![0u8; 100]).unwrap();
        std::fs::write(&nuevo, vec![0u8; 100]).unwrap();
        let hace = SystemTime::now() - Duration::from_secs(60);
        let f = std::fs::File::options().write(true).open(&viejo).unwrap();
        f.set_modified(hace).unwrap();
        drop(f);
        let borrados = prune_low_quality_dir(tmp.path(), 150);
        assert_eq!(borrados, 1);
        assert!(!viejo.exists());
        assert!(nuevo.exists());
    }

    #[test]
    fn url_cache_local_formato_python() {
        let tmp = tempfile::tempdir().unwrap();
        let config = AppConfig::for_test_dir(tmp.path().to_path_buf(), 8765);
        let ts = now_secs();
        let raw = serde_json::json!({
            "vid1": ["https://upstream.test/a", {"User-Agent": "UA"}, ts],
        });
        std::fs::write(&config.url_cache_file, raw.to_string()).unwrap();
        let slot = StdMutex::new(LocalUrlCache::default());
        let cached = local_cache_get(&slot, &config, "vid1").unwrap();
        assert_eq!(cached.url, "https://upstream.test/a");
        assert_eq!(
            cached.headers.get("User-Agent").map(String::as_str),
            Some("UA")
        );
        local_cache_invalidate(&slot, &config, "vid1");
        assert!(local_cache_get(&slot, &config, "vid1").is_none());
        let escrito: Value =
            serde_json::from_str(&std::fs::read_to_string(&config.url_cache_file).unwrap())
                .unwrap();
        assert_eq!(escrito.as_object().unwrap().len(), 0);
    }
}
