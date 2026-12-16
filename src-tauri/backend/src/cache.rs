//! Cachés en memoria y disco: respuestas de API, URLs de streaming con su
//! volcado `url_cache.json` y progreso de descarga/vídeo.
//!
//! Mantiene la semántica de `backend/cache.py`: TTL, poda al superar 500
//! entradas, escritura diferida con debounce del volcado de URLs y formato
//! JSON `{"clave": [url, cabeceras, marca_epoch]}`.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use serde_json::Value;

use crate::contracts::{CacheClearResult, CacheService, CacheStats, CachedUrl, Progress};
use crate::security::ApiResult;
use crate::state::ServiceRegistry;

/// Límite de entradas por caché: al superarlo se podan las expiradas.
const MAX_CACHE_ENTRIES: usize = 500;
/// Retardo del escritor diferido de `url_cache.json` (coalesce ráfagas).
const URL_CACHE_DEBOUNCE: Duration = Duration::from_millis(500);

#[derive(Clone)]
struct UrlEntry {
    url: String,
    headers: BTreeMap<String, String>,
    timestamp: f64,
}

#[derive(Clone)]
struct ApiEntry {
    value: Value,
    timestamp: f64,
}

struct CacheState {
    stream_cache: HashMap<String, UrlEntry>,
    url_disk_cache: HashMap<String, UrlEntry>,
    disk_order: Vec<String>,
    api_cache: HashMap<String, ApiEntry>,
    download_progress: HashMap<String, Progress>,
    video_progress: HashMap<String, Progress>,
    url_dirty: bool,
    url_writer_active: bool,
}

impl Default for CacheState {
    fn default() -> Self {
        Self {
            stream_cache: HashMap::new(),
            url_disk_cache: HashMap::new(),
            disk_order: Vec::new(),
            api_cache: HashMap::new(),
            download_progress: HashMap::new(),
            video_progress: HashMap::new(),
            url_dirty: false,
            url_writer_active: false,
        }
    }
}

fn now_secs_f64() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

struct LoadedUrlCache {
    entries: HashMap<String, UrlEntry>,
    order: Vec<String>,
}

fn load_url_cache(path: &Path, ttl: Duration) -> LoadedUrlCache {
    let mut vacio = LoadedUrlCache {
        entries: HashMap::new(),
        order: Vec::new(),
    };
    if !path.exists() {
        return vacio;
    }
    let Ok(texto) = fs::read_to_string(path) else {
        return vacio;
    };
    let Ok(Value::Object(mapa)) = serde_json::from_str::<Value>(&texto) else {
        return vacio;
    };
    let ahora = now_secs_f64();
    let ttl_secs = ttl.as_secs_f64();
    let mut entries = HashMap::new();
    let mut order = Vec::new();
    for (clave, valor) in mapa {
        let Value::Array(items) = valor else {
            return vacio;
        };
        if items.len() < 3 {
            return vacio;
        }
        let Some(url) = items[0].as_str() else {
            return vacio;
        };
        let Some(headers) = items[1].as_object() else {
            return vacio;
        };
        let Some(ts) = items[2].as_f64() else {
            return vacio;
        };
        let mut cabeceras = BTreeMap::new();
        for (k, v) in headers {
            let Some(v) = v.as_str() else {
                return vacio;
            };
            cabeceras.insert(k.clone(), v.to_string());
        }
        if ahora - ts < ttl_secs {
            if !entries.contains_key(&clave) {
                order.push(clave.clone());
            }
            entries.insert(
                clave,
                UrlEntry {
                    url: url.to_string(),
                    headers: cabeceras,
                    timestamp: ts,
                },
            );
        }
    }
    vacio.entries = entries;
    vacio.order = order;
    vacio
}

/// Serialización JSON recursiva con los separadores de `json.dumps` de Python
/// (`", "` y `": "`) y sin escapar Unicode (`ensure_ascii=False`).
fn python_json(value: &Value) -> String {
    match value {
        Value::Null => "null".to_string(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => serde_json::to_string(s).unwrap_or_else(|_| "\"\"".to_string()),
        Value::Array(items) => {
            let partes: Vec<String> = items.iter().map(python_json).collect();
            format!("[{}]", partes.join(", "))
        }
        Value::Object(map) => {
            let partes: Vec<String> = map
                .iter()
                .map(|(k, v)| {
                    format!(
                        "{}: {}",
                        serde_json::to_string(k).unwrap_or_else(|_| "\"\"".to_string()),
                        python_json(v)
                    )
                })
                .collect();
            format!("{{{}}}", partes.join(", "))
        }
    }
}

/// Serializa el volcado en el formato exacto de Python:
/// `{"video_id": ["url", {"Header": "valor"}, 1730000000.123]}`.
fn serialize_url_cache(state: &CacheState) -> String {
    let mut salida = String::from("{");
    let mut primero = true;
    for clave in &state.disk_order {
        let Some(entry) = state.url_disk_cache.get(clave) else {
            continue;
        };
        if !primero {
            salida.push_str(", ");
        }
        primero = false;
        salida.push_str(&serde_json::to_string(clave).unwrap_or_else(|_| "\"\"".to_string()));
        salida.push_str(": ");
        let mut cabeceras = serde_json::Map::new();
        for (k, v) in &entry.headers {
            cabeceras.insert(k.clone(), Value::String(v.clone()));
        }
        let valor = serde_json::json!([entry.url, Value::Object(cabeceras), entry.timestamp]);
        salida.push_str(&python_json(&valor));
    }
    salida.push('}');
    salida
}

fn write_atomic(path: &Path, contenido: &str) -> std::io::Result<()> {
    let parent = path.parent().filter(|p| !p.as_os_str().is_empty());
    if let Some(parent) = parent {
        fs::create_dir_all(parent)?;
    }
    let dir = parent.unwrap_or_else(|| Path::new("."));
    let mut tmp = tempfile::Builder::new()
        .prefix(".url-cache-")
        .tempfile_in(dir)?;
    tmp.write_all(contenido.as_bytes())?;
    tmp.as_file().sync_all().ok();
    tmp.persist(path).map(|_| ()).map_err(|e| e.error)
}

fn insert_disk(state: &mut CacheState, key: String, entry: UrlEntry) {
    if !state.url_disk_cache.contains_key(&key) {
        state.disk_order.push(key.clone());
    }
    state.url_disk_cache.insert(key, entry);
}

fn remove_disk(state: &mut CacheState, key: &str) {
    state.url_disk_cache.remove(key);
    state.disk_order.retain(|k| k != key);
}

fn prune_url_cache(
    cache: &mut HashMap<String, UrlEntry>,
    ttl: Duration,
    order: Option<&mut Vec<String>>,
) {
    if cache.len() < MAX_CACHE_ENTRIES {
        return;
    }
    let ahora = now_secs_f64();
    let ttl_secs = ttl.as_secs_f64();
    let stale: Vec<String> = cache
        .iter()
        .filter(|(_, entry)| ahora - entry.timestamp > ttl_secs)
        .map(|(k, _)| k.clone())
        .collect();
    for clave in &stale {
        cache.remove(clave);
    }
    if let Some(order) = order {
        order.retain(|k| cache.contains_key(k));
    }
}

fn prune_api_cache(cache: &mut HashMap<String, ApiEntry>, ttl: Duration) {
    if cache.len() < MAX_CACHE_ENTRIES {
        return;
    }
    let ahora = now_secs_f64();
    let ttl_secs = ttl.as_secs_f64();
    let stale: Vec<String> = cache
        .iter()
        .filter(|(_, entry)| ahora - entry.timestamp > ttl_secs)
        .map(|(k, _)| k.clone())
        .collect();
    for clave in stale {
        cache.remove(&clave);
    }
}

/// Implementación de cachés en memoria/disco.
pub struct CacheManager {
    #[allow(dead_code)]
    pub(crate) deps: Arc<ServiceRegistry>,
    url_cache_file: PathBuf,
    cache_ttl: Duration,
    api_cache_ttl: Duration,
    state: Arc<Mutex<CacheState>>,
}

impl CacheManager {
    pub fn new(deps: Arc<ServiceRegistry>) -> Self {
        let url_cache_file = deps.config.url_cache_file.clone();
        let cache_ttl = deps.config.cache_ttl;
        let api_cache_ttl = deps.config.api_cache_ttl;
        let loaded = load_url_cache(&url_cache_file, cache_ttl);
        let state = CacheState {
            url_disk_cache: loaded.entries,
            disk_order: loaded.order,
            ..CacheState::default()
        };
        Self {
            deps,
            url_cache_file,
            cache_ttl,
            api_cache_ttl,
            state: Arc::new(Mutex::new(state)),
        }
    }

    fn schedule_save(&self) {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        state.url_dirty = true;
        if state.url_writer_active {
            return;
        }
        state.url_writer_active = true;
        drop(state);

        let state_arc = Arc::clone(&self.state);
        let path = self.url_cache_file.clone();
        let spawn = std::thread::Builder::new()
            .name("openwave-url-cache".to_string())
            .spawn(move || loop {
                let snapshot = {
                    let mut guard = state_arc
                        .lock()
                        .unwrap_or_else(|poison| poison.into_inner());
                    if !guard.url_dirty {
                        guard.url_writer_active = false;
                        break;
                    }
                    guard.url_dirty = false;
                    serialize_url_cache(&guard)
                };
                if let Err(err) = write_atomic(&path, &snapshot) {
                    tracing::warn!("No se pudo guardar url_cache.json: {err}");
                }
                std::thread::sleep(URL_CACHE_DEBOUNCE);
            });
        if spawn.is_err() {
            let mut guard = self
                .state
                .lock()
                .unwrap_or_else(|poison| poison.into_inner());
            guard.url_writer_active = false;
        }
    }
}

#[async_trait]
impl CacheService for CacheManager {
    async fn api_get(&self, key: &str, ttl: Option<Duration>) -> ApiResult<Option<Value>> {
        let ttl = ttl.unwrap_or(self.api_cache_ttl);
        let guard = self
            .state
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        let Some(entry) = guard.api_cache.get(key) else {
            return Ok(None);
        };
        if now_secs_f64() - entry.timestamp < ttl.as_secs_f64() {
            if entry.value.is_null() {
                return Ok(None);
            }
            return Ok(Some(entry.value.clone()));
        }
        Ok(None)
    }

    async fn api_set(&self, key: &str, value: Value, ttl: Option<Duration>) -> ApiResult<()> {
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        guard.api_cache.insert(
            key.to_string(),
            ApiEntry {
                value,
                timestamp: now_secs_f64(),
            },
        );
        let prune_ttl = match ttl {
            Some(d) if !d.is_zero() => d,
            _ => self.api_cache_ttl,
        };
        prune_api_cache(&mut guard.api_cache, prune_ttl);
        Ok(())
    }

    async fn api_delete(&self, key: &str) -> ApiResult<()> {
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        guard.api_cache.remove(key);
        Ok(())
    }

    async fn get_cached_url(&self, key: &str) -> ApiResult<Option<CachedUrl>> {
        let guard = self
            .state
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        let ahora = now_secs_f64();
        let ttl = self.cache_ttl.as_secs_f64();
        if let Some(entry) = guard.stream_cache.get(key) {
            if ahora - entry.timestamp < ttl {
                return Ok(Some(CachedUrl {
                    url: entry.url.clone(),
                    headers: entry.headers.clone(),
                }));
            }
        }
        if let Some(entry) = guard.url_disk_cache.get(key) {
            if ahora - entry.timestamp < ttl {
                return Ok(Some(CachedUrl {
                    url: entry.url.clone(),
                    headers: entry.headers.clone(),
                }));
            }
        }
        Ok(None)
    }

    async fn cache_url(
        &self,
        key: &str,
        url: &str,
        headers: BTreeMap<String, String>,
    ) -> ApiResult<()> {
        let entry = UrlEntry {
            url: url.to_string(),
            headers,
            timestamp: now_secs_f64(),
        };
        {
            let mut guard = self
                .state
                .lock()
                .unwrap_or_else(|poison| poison.into_inner());
            guard.stream_cache.insert(key.to_string(), entry.clone());
            insert_disk(&mut guard, key.to_string(), entry);
            prune_url_cache(&mut guard.stream_cache, self.cache_ttl, None);
            let CacheState {
                url_disk_cache,
                disk_order,
                ..
            } = &mut *guard;
            prune_url_cache(url_disk_cache, self.cache_ttl, Some(disk_order));
        }
        self.schedule_save();
        Ok(())
    }

    async fn invalidate_cached_url(&self, key: &str) -> ApiResult<()> {
        {
            let mut guard = self
                .state
                .lock()
                .unwrap_or_else(|poison| poison.into_inner());
            guard.stream_cache.remove(key);
            remove_disk(&mut guard, key);
        }
        self.schedule_save();
        Ok(())
    }

    async fn download_progress(&self, key: &str) -> ApiResult<Option<Progress>> {
        let guard = self
            .state
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        Ok(guard.download_progress.get(key).cloned())
    }

    async fn set_download_progress(&self, key: &str, progress: Progress) -> ApiResult<()> {
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        guard.download_progress.insert(key.to_string(), progress);
        Ok(())
    }

    async fn video_progress(&self, video_id: &str) -> ApiResult<Option<Progress>> {
        let guard = self
            .state
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        Ok(guard.video_progress.get(video_id).cloned())
    }

    async fn set_video_progress(&self, video_id: &str, progress: Progress) -> ApiResult<()> {
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        guard.video_progress.insert(video_id.to_string(), progress);
        Ok(())
    }

    async fn clear_video_progress(&self, video_id: Option<&str>) -> ApiResult<()> {
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        match video_id {
            Some(id) => {
                guard.video_progress.remove(id);
            }
            None => guard.video_progress.clear(),
        }
        Ok(())
    }

    async fn stats(&self) -> ApiResult<CacheStats> {
        let (stream, api, disk) = {
            let guard = self
                .state
                .lock()
                .unwrap_or_else(|poison| poison.into_inner());
            (
                guard.stream_cache.len(),
                guard.api_cache.len(),
                guard.url_disk_cache.len(),
            )
        };
        let bytes = fs::metadata(&self.url_cache_file)
            .map(|m| m.len())
            .unwrap_or(0);
        Ok(CacheStats {
            stream,
            api,
            disk,
            bytes,
        })
    }

    async fn clear_all(&self) -> ApiResult<CacheClearResult> {
        let snapshot = {
            let mut guard = self
                .state
                .lock()
                .unwrap_or_else(|poison| poison.into_inner());
            let total =
                guard.stream_cache.len() + guard.api_cache.len() + guard.url_disk_cache.len();
            guard.stream_cache.clear();
            guard.api_cache.clear();
            guard.url_disk_cache.clear();
            guard.disk_order.clear();
            guard.url_dirty = false;
            let snapshot = serialize_url_cache(&guard);
            (total, snapshot)
        };
        if let Err(err) = write_atomic(&self.url_cache_file, &snapshot.1) {
            tracing::warn!("No se pudo escribir url_cache.json: {err}");
        }
        tracing::info!("cache cleared: {} entries dropped", snapshot.0);
        Ok(CacheClearResult {
            ok: true,
            stream: 0,
            api: 0,
            disk: 0,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prune_elimina_solo_expiradas_y_respeta_umbral() {
        let mut cache: HashMap<String, UrlEntry> = HashMap::new();
        cache.insert(
            "k_old".to_string(),
            UrlEntry {
                url: "u".to_string(),
                headers: BTreeMap::new(),
                timestamp: 1.0,
            },
        );
        cache.insert(
            "k_fresh".to_string(),
            UrlEntry {
                url: "u".to_string(),
                headers: BTreeMap::new(),
                timestamp: now_secs_f64(),
            },
        );
        prune_url_cache(&mut cache, Duration::from_secs(10), None);
        assert!(cache.contains_key("k_old"));
        assert!(cache.contains_key("k_fresh"));

        let mut grande: HashMap<String, UrlEntry> = HashMap::new();
        great_for_test(&mut grande);
        prune_cache_test(&mut grande);
    }

    fn great_for_test(cache: &mut HashMap<String, UrlEntry>) {
        cache.insert(
            "k_old".to_string(),
            UrlEntry {
                url: "u".to_string(),
                headers: BTreeMap::new(),
                timestamp: 1.0,
            },
        );
        cache.insert(
            "k_fresh".to_string(),
            UrlEntry {
                url: "u".to_string(),
                headers: BTreeMap::new(),
                timestamp: now_secs_f64(),
            },
        );
    }

    fn prune_cache_test(cache: &mut HashMap<String, UrlEntry>) {
        for i in 0..MAX_CACHE_ENTRIES {
            cache.insert(
                format!("fresh_{i}"),
                UrlEntry {
                    url: "u".to_string(),
                    headers: BTreeMap::new(),
                    timestamp: now_secs_f64(),
                },
            );
        }
        prune_url_cache(cache, Duration::from_secs(10), None);
        assert!(!cache.contains_key("k_old"));
        assert!(cache.contains_key("k_fresh"));
    }

    #[test]
    fn prune_api_elimina_expiradas_al_superar_limite() {
        let mut cache: HashMap<String, ApiEntry> = HashMap::new();
        cache.insert(
            "old".to_string(),
            ApiEntry {
                value: Value::Null,
                timestamp: 0.0,
            },
        );
        for i in 0..MAX_CACHE_ENTRIES {
            cache.insert(
                format!("fresh_{i}"),
                ApiEntry {
                    value: Value::Bool(true),
                    timestamp: now_secs_f64(),
                },
            );
        }
        prune_api_cache(&mut cache, Duration::from_secs(600));
        assert!(!cache.contains_key("old"));
        assert!(cache.contains_key("fresh_0"));
    }

    #[test]
    fn serializacion_url_cache_formato_python() {
        let mut state = CacheState::default();
        let mut headers = BTreeMap::new();
        headers.insert("User-Agent".to_string(), "test".to_string());
        insert_disk(
            &mut state,
            "vid".to_string(),
            UrlEntry {
                url: "https://example.com/audio".to_string(),
                headers,
                timestamp: 1700000000.5,
            },
        );
        let texto = serialize_url_cache(&state);
        assert_eq!(
            texto,
            r#"{"vid": ["https://example.com/audio", {"User-Agent": "test"}, 1700000000.5]}"#
        );
        assert_eq!(serialize_url_cache(&CacheState::default()), "{}");
    }
}
