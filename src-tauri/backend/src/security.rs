//! Seguridad HTTP e infraestructura de errores/middlewares.
//!
//! Incluye:
//! - `AppError` con el contrato de errores `detail` + `code` estable
//!   (`E-REQ-01..04`, `E-INT-00`, `E-SRV-01`);
//! - `LocalOnlyGuard` (Origin/Host locales, anti-CSRF/DNS-rebinding);
//! - CORS con los orígenes actuales de Tauri/Vite;
//! - rate limits por ruta equivalentes a slowapi;
//! - gzip para JSON/texto con exclusión de `/stream/*` y `/video/file/*`.

use std::any::Any;
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use axum::body::Body;
use axum::extract::{ConnectInfo, Request, State};
use axum::http::{header, HeaderMap, HeaderName, HeaderValue, StatusCode, Version};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::Router;
use serde_json::Value;
use tower_http::catch_panic::CatchPanicLayer;
use tower_http::compression::predicate::{NotForContentType, Predicate, SizeAbove};
use tower_http::compression::CompressionLayer;
use tower_http::cors::{AllowHeaders, AllowMethods, AllowOrigin, CorsLayer};

use crate::state::AppState;

/// Orígenes permitidos: webview de Tauri (Windows/Linux) + dev server Vite.
pub const ALLOWED_CORS_ORIGINS: &[&str] = &[
    "http://tauri.localhost",
    "https://tauri.localhost",
    "tauri://localhost",
    "http://localhost:1420",
    "http://127.0.0.1:1420",
];

/// Mapa de códigos de error por estado HTTP, igual que `main.py`.
pub fn error_code_for_status(status: u16) -> &'static str {
    match status {
        400 => "E-REQ-01",
        401 | 403 => "E-REQ-02",
        404 => "E-REQ-03",
        429 => "E-REQ-04",
        500 => "E-INT-00",
        502 | 503 => "E-SRV-01",
        s if s >= 500 => "E-SRV-01",
        _ => "E-REQ-01",
    }
}

/// Error de API con payload estable `{"detail": ..., "code": ...}`.
#[derive(Debug, Clone)]
pub struct AppError {
    pub status: StatusCode,
    pub detail: String,
    pub code: &'static str,
    /// Campo `error` adicional para compatibilidad con respuestas heredadas
    /// (LocalOnly, rate limit, thumbnail-proxy).
    pub legacy_error: Option<String>,
    headers: Vec<(HeaderName, HeaderValue)>,
}

pub type ApiResult<T> = Result<T, AppError>;

impl AppError {
    pub fn new(status: u16, detail: impl Into<String>) -> Self {
        let status_code = StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
        let code = error_code_for_status(status_code.as_u16());
        Self {
            status: status_code,
            detail: detail.into(),
            code,
            legacy_error: None,
            headers: Vec::new(),
        }
    }

    pub fn bad_request(detail: impl Into<String>) -> Self {
        Self::new(400, detail)
    }
    pub fn unauthorized(detail: impl Into<String>) -> Self {
        Self::new(401, detail)
    }
    pub fn forbidden(detail: impl Into<String>) -> Self {
        Self::new(403, detail)
    }
    pub fn not_found(detail: impl Into<String>) -> Self {
        Self::new(404, detail)
    }
    pub fn too_many_requests(detail: impl Into<String>) -> Self {
        Self::new(429, detail)
    }
    pub fn internal(detail: impl Into<String>) -> Self {
        Self::new(500, detail)
    }
    pub fn bad_gateway(detail: impl Into<String>) -> Self {
        Self::new(502, detail)
    }
    pub fn service_unavailable(detail: impl Into<String>) -> Self {
        Self::new(503, detail)
    }

    /// Error controlado de stub/módulo aún no implementado (nunca datos falsos).
    pub fn unimplemented(feature: impl AsRef<str>) -> Self {
        Self::new(501, format!("No implementado: {}", feature.as_ref()))
    }

    pub fn with_legacy_error(mut self, error: impl Into<String>) -> Self {
        self.legacy_error = Some(error.into());
        self
    }

    pub fn with_header(mut self, name: HeaderName, value: HeaderValue) -> Self {
        self.headers.push((name, value));
        self
    }

    pub fn with_header_str(mut self, name: &str, value: &str) -> Self {
        if let (Ok(n), Ok(v)) = (
            HeaderName::from_bytes(name.as_bytes()),
            HeaderValue::from_str(value),
        ) {
            self.headers.push((n, v));
        }
        self
    }

    pub fn rate_limited(limit: u32, window_secs: u64, retry_after: u64) -> Self {
        let ventana = if window_secs % 60 == 0 {
            let minutos = window_secs / 60;
            if minutos == 1 {
                "1 minute".to_string()
            } else {
                format!("{minutos} minutes")
            }
        } else {
            format!("{window_secs} seconds")
        };
        let mensaje = format!("Rate limit exceeded: {limit} per {ventana}");
        Self::too_many_requests(mensaje.clone())
            .with_legacy_error(mensaje)
            .with_header_str("Retry-After", &retry_after.to_string())
    }
}

impl std::fmt::Display for AppError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} ({})", self.detail, self.code)
    }
}

impl std::error::Error for AppError {}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let mut payload = serde_json::Map::new();
        payload.insert("detail".to_string(), Value::String(self.detail.clone()));
        if let Some(error) = self.legacy_error {
            payload.insert("error".to_string(), Value::String(error));
        }
        payload.insert("code".to_string(), Value::String(self.code.to_string()));

        let body = serde_json::to_vec(&Value::Object(payload)).unwrap_or_else(|_| {
            b"{\"detail\":\"Error interno del servidor\",\"code\":\"E-INT-00\"}".to_vec()
        });

        let mut response = Response::builder()
            .status(self.status)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body))
            .unwrap_or_else(|_| Response::new(Body::empty()));
        for (name, value) in self.headers {
            response.headers_mut().insert(name, value);
        }
        response
    }
}

/// Parsear JSON de cuerpo manualmente para devolver siempre `detail` + `code`.
pub fn parse_json_body(bytes: &[u8]) -> ApiResult<Value> {
    if bytes.is_empty() {
        return Err(AppError::bad_request("Cuerpo JSON vacío o malformado"));
    }
    serde_json::from_slice(bytes).map_err(|e| AppError::bad_request(format!("JSON inválido: {e}")))
}

/// ¿El Origin es uno de los de la app/desarrollo?
pub fn allowed_origin(origin: &str) -> bool {
    ALLOWED_CORS_ORIGINS.contains(&origin)
}

/// ¿El Host es local (`127.0.0.1`/`localhost` con puerto opcional)?
pub fn allowed_host(host: &str) -> bool {
    let host = host.trim().to_ascii_lowercase();
    if host == "testserver" {
        return true;
    }
    let rest = if let Some(r) = host.strip_prefix("127.0.0.1") {
        r
    } else if let Some(r) = host.strip_prefix("localhost") {
        r
    } else {
        return false;
    };
    if rest.is_empty() {
        return true;
    }
    match rest.strip_prefix(':') {
        Some(port) => !port.is_empty() && port.chars().all(|c| c.is_ascii_digit()),
        None => false,
    }
}

fn error_origen() -> Response {
    AppError::forbidden("Origen no permitido")
        .with_legacy_error("Origen no permitido")
        .into_response()
}

fn error_host() -> Response {
    AppError::forbidden("Host no permitido")
        .with_legacy_error("Host no permitido")
        .into_response()
}

/// Middleware ASGI equivalente a `LocalOnlyGuard` de `main.py`: rechaza
/// Origin desconocido y Host no local antes de CORS/rate-limit/rutas.
pub async fn local_only_guard(req: Request, next: Next) -> Response {
    if let Some(origin) = req.headers().get(header::ORIGIN) {
        match origin.to_str() {
            Ok(valor) if allowed_origin(valor) => {}
            _ => return error_origen(),
        }
    }
    if let Some(host) = req.headers().get(header::HOST) {
        match host.to_str() {
            Ok(valor) if allowed_host(valor) => {}
            _ => return error_host(),
        }
    }
    next.run(req).await
}

/// CORS actual de la app (webview Tauri + Vite dev), con credenciales.
pub fn cors_layer() -> CorsLayer {
    let origins: Vec<HeaderValue> = ALLOWED_CORS_ORIGINS
        .iter()
        .filter_map(|o| HeaderValue::from_str(o).ok())
        .collect();
    CorsLayer::new()
        .allow_origin(AllowOrigin::list(origins))
        .allow_methods(AllowMethods::mirror_request())
        .allow_headers(AllowHeaders::mirror_request())
        .expose_headers([
            header::CONTENT_RANGE,
            header::ACCEPT_RANGES,
            header::CONTENT_LENGTH,
        ])
        .allow_credentials(true)
}

/// Regla de rate limit aplicable a una ruta.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RateLimitRule {
    pub name: &'static str,
    pub limit: u32,
    pub window_secs: u64,
}

#[derive(Debug)]
struct RateWindow {
    started: Instant,
    count: u32,
}

/// Rate limiter en memoria por clave (endpoint + cliente local).
#[derive(Debug, Default)]
pub struct RateLimiter {
    inner: Mutex<HashMap<String, RateWindow>>,
}

impl RateLimiter {
    pub fn new() -> Self {
        Self::default()
    }

    /// Devuelve `Ok(())` si permite la petición; si no, segundos de espera.
    pub fn check(&self, key: &str, rule: RateLimitRule) -> Result<(), u64> {
        let window = Duration::from_secs(rule.window_secs.max(1));
        let now = Instant::now();
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        let entrada = guard.entry(key.to_string()).or_insert(RateWindow {
            started: now,
            count: 0,
        });
        if now.duration_since(entrada.started) >= window {
            entrada.started = now;
            entrada.count = 0;
        }
        if entrada.count >= rule.limit {
            let transcurrido = now.duration_since(entrada.started);
            let restante = window.saturating_sub(transcurrido);
            let retry = restante.as_secs_f64().ceil().max(1.0) as u64;
            return Err(retry);
        }
        entrada.count = entrada.count.saturating_add(1);
        Ok(())
    }

    pub fn reset(&self) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.clear();
        }
    }
}

fn single_segment_after(path: &str, prefix: &str) -> bool {
    match path.strip_prefix(prefix) {
        Some(rest) => !rest.is_empty() && !rest.contains('/'),
        None => false,
    }
}

/// Mapa de límites de la app (equivalente a los `@limiter.limit` de Python).
pub fn rate_limit_rule_for(method: &str, path: &str) -> Option<RateLimitRule> {
    let rule = |name, limit| RateLimitRule {
        name,
        limit,
        window_secs: 60,
    };
    match (method, path) {
        ("GET", "/health") => Some(rule("health", 120)),
        ("GET", "/thumbnail-proxy") => Some(rule("thumbnail_proxy", 300)),
        ("POST", "/cache/clear") => Some(rule("cache_clear", 10)),
        ("PUT", "/settings/cookies") => Some(rule("cookies_save", 10)),
        ("POST", "/settings/cookies/check") => Some(rule("cookies_check", 10)),
        ("POST", "/settings/identity/repair") => Some(rule("identity_repair", 3)),
        ("GET", "/search") => Some(rule("search", 20)),
        ("GET", "/search/videos") => Some(rule("search_videos", 15)),
        ("GET", "/trending") => Some(rule("trending", 20)),
        ("GET", "/home/quick-picks") => Some(rule("home_quick_picks", 20)),
        ("GET", "/home/for-you") => Some(rule("home_for_you", 20)),
        ("GET", "/home/albums") => Some(rule("home_albums", 20)),
        ("GET", "/home/trending-fixed") => Some(rule("home_trending_fixed", 20)),
        ("POST", "/queue/feedback") => Some(rule("queue_feedback", 60)),
        ("GET", "/lyrics/search") => Some(rule("lyrics_search", 15)),
        ("POST", "/downloads/album") => Some(rule("downloads_album", 5)),
        ("POST", "/downloads/delete") => Some(rule("downloads_delete_selected", 10)),
        ("DELETE", "/downloads/all") => Some(rule("downloads_delete_all", 10)),
        ("DELETE", "/videos") => Some(rule("videos_clear", 10)),
        _ => {
            if method == "GET" && single_segment_after(path, "/lyrics/") && path != "/lyrics/search"
            {
                return Some(rule("lyrics_get", 30));
            }
            if method == "GET" && single_segment_after(path, "/queue/") {
                return Some(rule("queue_get", 30));
            }
            if method == "POST" && single_segment_after(path, "/download/") {
                return Some(rule("download_start", 30));
            }
            if method == "DELETE" && single_segment_after(path, "/downloads/") {
                return Some(rule("downloads_delete", 10));
            }
            if method == "POST" && single_segment_after(path, "/video/prepare/") {
                return Some(rule("video_prepare", 30));
            }
            if method == "DELETE" && single_segment_after(path, "/video/") {
                return Some(rule("video_delete", 10));
            }
            None
        }
    }
}

/// Middleware de rate limit por ruta, con E-REQ-04 y Retry-After.
pub async fn rate_limit_middleware(
    State(state): State<AppState>,
    req: Request,
    next: Next,
) -> Response {
    let method = req.method().as_str().to_string();
    let path = req.uri().path().to_string();
    if let Some(rule) = rate_limit_rule_for(&method, &path) {
        // Solo hay clientes locales (LocalOnlyGuard); el ConnectInfo se usa
        // cuando el servidor se levanta con `into_make_service_with_connect_info`.
        let client = req
            .extensions()
            .get::<ConnectInfo<SocketAddr>>()
            .map(|c| c.0.ip().to_string())
            .unwrap_or_else(|| "local".to_string());
        let key = format!("{}:{client}", rule.name);
        if let Err(retry_after) = state.rate_limiter.check(&key, rule) {
            return AppError::rate_limited(rule.limit, rule.window_secs, retry_after)
                .into_response();
        }
    }
    next.run(req).await
}

/// Marca de extensión para que el predicado de gzip ignore medios.
#[derive(Clone, Copy, Debug)]
pub struct SkipGzip;

/// Insertado por dentro de la capa de compresión para excluir /stream/ y
/// /video/file/ sin que WebKitGTK pierda la duración del audio.
pub async fn mark_skip_gzip(req: Request, next: Next) -> Response {
    let path = req.uri().path();
    let excluido = path.starts_with("/stream/") || path.starts_with("/video/file/");
    let mut response = next.run(req).await;
    if excluido {
        response.extensions_mut().insert(SkipGzip);
    }
    response
}

fn handle_panic(_err: Box<dyn Any + Send + 'static>) -> Response<Body> {
    tracing::error!("Pánico no controlado en una petición");
    AppError::internal("Error interno del servidor").into_response()
}

/// Aplica toda la pila de middlewares de la app en el orden correcto:
/// LocalOnly (externo) -> CORS -> rate limit -> catch-panic -> gzip -> rutas.
pub fn apply_layers(router: Router<AppState>, state: &AppState) -> Router<AppState> {
    let gzip_predicate = SizeAbove::new(800).and(NotForContentType::SSE).and(
        |_status: StatusCode,
         _version: Version,
         _headers: &HeaderMap,
         extensions: &axum::http::Extensions| { extensions.get::<SkipGzip>().is_none() },
    );

    router
        .layer(axum::middleware::from_fn(mark_skip_gzip))
        .layer(
            CompressionLayer::new()
                .gzip(true)
                .compress_when(gzip_predicate),
        )
        .layer(CatchPanicLayer::custom(handle_panic))
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            rate_limit_middleware,
        ))
        .layer(cors_layer())
        .layer(axum::middleware::from_fn(local_only_guard))
}

/// Fallback JSON para rutas desconocidas (E-REQ-03).
pub async fn not_found_fallback() -> Response {
    AppError::not_found("Not Found").into_response()
}

/// Fallback JSON para método no permitido (405 → E-REQ-01).
pub async fn method_not_allowed_fallback() -> Response {
    AppError::new(405, "Method Not Allowed").into_response()
}
