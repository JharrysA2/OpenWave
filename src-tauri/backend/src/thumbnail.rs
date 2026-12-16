//! Proxy de miniaturas (`GET /thumbnail-proxy`) con whitelist SSRF,
//! revalidación de redirects y caché en memoria de 10 minutos.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use axum::body::Body;
use axum::extract::{RawQuery, State};
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::Response;
use bytes::Bytes;
use regex::Regex;
use url::Url;

use crate::security::{ApiResult, AppError};
use crate::state::AppState;

pub const THUMB_CACHE_TTL: Duration = Duration::from_secs(600);
pub const THUMB_CACHE_MAX_ENTRIES: usize = 200;
const THUMB_CACHE_HEADER: &str = "public, max-age=604800, immutable";

#[derive(Clone)]
struct ThumbEntry {
    data: Bytes,
    mime: String,
    inserted: Instant,
}

/// Caché en memoria de miniaturas (TTL 10 min, tope 200 entradas).
pub struct ThumbnailCache {
    ttl: Duration,
    max_entries: usize,
    entries: Mutex<HashMap<String, ThumbEntry>>,
}

impl ThumbnailCache {
    pub fn new(ttl: Duration, max_entries: usize) -> Self {
        Self {
            ttl,
            max_entries: max_entries.max(1),
            entries: Mutex::new(HashMap::new()),
        }
    }

    pub fn get(&self, url: &str) -> Option<(Bytes, String)> {
        let mut guard = self
            .entries
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        let expirado = match guard.get(url) {
            Some(entry) => entry.inserted.elapsed() >= self.ttl,
            None => return None,
        };
        if expirado {
            guard.remove(url);
            return None;
        }
        guard
            .get(url)
            .map(|entry| (entry.data.clone(), entry.mime.clone()))
    }

    pub fn insert(&self, url: &str, mime: &str, data: Bytes) {
        let mut guard = self
            .entries
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        if guard.len() >= self.max_entries {
            let ahora = Instant::now();
            guard.retain(|_, e| ahora.duration_since(e.inserted) < self.ttl);
            if guard.len() >= self.max_entries {
                if let Some(oldest) = guard
                    .iter()
                    .min_by_key(|(_, e)| e.inserted)
                    .map(|(k, _)| k.clone())
                {
                    guard.remove(&oldest);
                }
            }
        }
        guard.insert(
            url.to_string(),
            ThumbEntry {
                data,
                mime: mime.to_string(),
                inserted: Instant::now(),
            },
        );
    }

    pub fn len(&self) -> usize {
        self.entries.lock().map(|g| g.len()).unwrap_or(0)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

fn allowed_patterns() -> &'static Vec<Regex> {
    static PATTERNS: OnceLock<Vec<Regex>> = OnceLock::new();
    PATTERNS.get_or_init(|| {
        [
            r"^https://i\.ytimg\.com/",
            r"^https://lh3\.googleusercontent\.com/",
            r"^https://yt3\.googleusercontent\.com/",
            r"^https://music[\w-]*\.apple\.com/",
            r"^https://is[\d]-ssl\.mzstatic\.com/",
        ]
        .into_iter()
        .map(|p| Regex::new(p).expect("regex de whitelist válida"))
        .collect()
    })
}

fn loopback_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^https?://(?:127\.0\.0\.1|localhost):(\d+)/").expect("regex"))
}

/// ¿Puede esta URL pasar por `/thumbnail-proxy`?
///
/// Loopback: solo en el puerto del backend y con path normalizado dentro de
/// `/music/covers/` (bloquea `..` crudo o codificado). Externo: whitelist de
/// CDNs de portadas. Se aplica a la URL inicial y a cada redirect.
pub fn thumbnail_url_allowed(url: &str, api_port: u16) -> bool {
    if let Some(caps) = loopback_re().captures(url) {
        if url.contains("..") || url.to_ascii_lowercase().contains("%2e") || url.contains('\\') {
            return false;
        }
        let port = caps
            .get(1)
            .and_then(|m| m.as_str().parse::<u16>().ok())
            .unwrap_or(0);
        if port != api_port {
            return false;
        }
        return match Url::parse(url) {
            Ok(parsed) => parsed.path().starts_with("/music/covers/"),
            Err(_) => false,
        };
    }
    allowed_patterns().iter().any(|re| re.is_match(url))
}

fn forbidden() -> AppError {
    AppError::forbidden("URL no permitida").with_legacy_error("URL no permitida")
}

fn bad_gateway(detail: &str) -> AppError {
    AppError::bad_gateway(detail).with_header_str("Cache-Control", "no-store")
}

fn image_response(mime: &str, data: Bytes) -> Response {
    let mut builder = Response::builder()
        .status(StatusCode::OK)
        .header(header::CACHE_CONTROL, THUMB_CACHE_HEADER)
        .header("X-Content-Type-Options", "nosniff");
    let content_type =
        HeaderValue::from_str(mime).unwrap_or_else(|_| HeaderValue::from_static("image/jpeg"));
    builder = builder.header(header::CONTENT_TYPE, content_type);
    builder
        .body(Body::from(data))
        .unwrap_or_else(|_| Response::new(Body::empty()))
}

/// `GET /thumbnail-proxy?url=...`
pub async fn thumbnail_proxy(
    State(state): State<AppState>,
    RawQuery(query): RawQuery,
) -> ApiResult<Response> {
    let url = url::form_urlencoded::parse(query.as_deref().unwrap_or("").as_bytes())
        .find(|(k, _)| k == "url")
        .map(|(_, v)| v.into_owned())
        .ok_or_else(|| AppError::new(422, "Falta el parámetro url"))?;

    if !thumbnail_url_allowed(&url, state.config.api_port) {
        return Err(forbidden());
    }

    if let Some((data, mime)) = state.thumbnail_cache.get(&url) {
        return Ok(image_response(&mime, data));
    }

    let mut current = url.clone();
    let mut redirects = 0usize;
    loop {
        if !thumbnail_url_allowed(&current, state.config.api_port) {
            return Err(forbidden());
        }
        if !matches!(Url::parse(&current), Ok(ref parsed) if parsed.scheme() == "https" || parsed.scheme() == "http")
        {
            return Err(forbidden());
        }

        let respuesta = state
            .http_no_redirect
            .get(&current)
            .header(
                header::USER_AGENT,
                "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36",
            )
            .header(
                header::ACCEPT,
                "image/avif,image/webp,image/apng,image/*,*/*;q=0.8",
            )
            .header(header::REFERER, "https://music.youtube.com/")
            .send()
            .await
            .map_err(|_| bad_gateway("No se pudo obtener la miniatura"))?;

        let status = respuesta.status();
        if status.is_redirection() {
            if redirects >= 8 {
                return Err(bad_gateway("Demasiadas redirecciones"));
            }
            let location = respuesta
                .headers()
                .get(header::LOCATION)
                .and_then(|v| v.to_str().ok())
                .ok_or_else(|| bad_gateway("Redirección sin Location"))?;
            let siguiente = Url::parse(&current)
                .and_then(|base| base.join(location))
                .map_err(|_| bad_gateway("Redirección inválida"))?;
            let siguiente = siguiente.to_string();
            if !thumbnail_url_allowed(&siguiente, state.config.api_port) {
                return Err(forbidden());
            }
            current = siguiente;
            redirects += 1;
            continue;
        }

        // Revalidar la URL final (misma regla que la inicial).
        if !thumbnail_url_allowed(&current, state.config.api_port) {
            return Err(forbidden());
        }

        let content_type = respuesta
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("image/jpeg")
            .to_string();
        let mime_base = content_type
            .split(';')
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        if status != StatusCode::OK || !mime_base.starts_with("image/") {
            return Err(bad_gateway(
                "La respuesta del upstream no es una imagen válida",
            ));
        }

        let data = respuesta
            .bytes()
            .await
            .map_err(|_| bad_gateway("No se pudo leer la miniatura"))?;
        state
            .thumbnail_cache
            .insert(&url, &content_type, data.clone());
        return Ok(image_response(&content_type, data));
    }
}
