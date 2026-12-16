//! Transporte HTTP del cliente InnerTube anónimo de YouTube Music.
//!
//! Solo depende de `reqwest` y de la configuración; no conoce el contrato del
//! frontend ni los parsers. Añade cabeceras anónimas (`SOCS=CAI`, sin cookies
//! de usuario), contexto WEB_REMIX con `clientVersion` basado en la fecha UTC
//! actual, `X-Goog-Visitor-Id` cacheado, timeout y reintentos acotados para
//! errores transitorios (red, 429 y 5xx).

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use chrono::Utc;
use reqwest::header::{ACCEPT, CONTENT_TYPE, ORIGIN, USER_AGENT as USER_AGENT_HEADER};
use reqwest::Client;
use serde_json::{json, Map, Value};

pub const YTM_DOMAIN: &str = "https://music.youtube.com";
pub const YTM_BASE_API: &str = "https://music.youtube.com/youtubei/v1/";
pub const USER_AGENT: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:88.0) Gecko/20100101 Firefox/88.0";

pub const FILTER_SONGS: &str = "EgWKAQIIAWoMEA4QChADEAQQCRAF";
pub const FILTER_VIDEOS: &str = "EgWKAQIQAWoMEA4QChADEAQQCRAF";
pub const FILTER_ALBUMS: &str = "EgWKAQIYAWoMEA4QChADEAQQCRAF";
pub const FILTER_ARTISTS: &str = "EgWKAQIgAWoMEA4QChADEAQQCRAF";

/// Error tipado del cliente InnerTube.
#[derive(Debug)]
pub enum YtError {
    Http(String),
    Json(String),
    Api { status: u16, message: String },
    Parse(String),
    Invalid(String),
}

impl std::fmt::Display for YtError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            YtError::Http(e) => write!(f, "HTTP: {e}"),
            YtError::Json(e) => write!(f, "JSON: {e}"),
            YtError::Api { status, message } => write!(f, "HTTP {status}: {message}"),
            YtError::Parse(e) => write!(f, "Parse: {e}"),
            YtError::Invalid(e) => write!(f, "Invalid: {e}"),
        }
    }
}

impl std::error::Error for YtError {}

impl From<YtError> for crate::security::AppError {
    fn from(err: YtError) -> Self {
        use crate::security::AppError;
        match err {
            YtError::Invalid(msg) => AppError::bad_request(msg),
            YtError::Api { status, message } => {
                let detail = format!("YouTube Music: {message}");
                match status {
                    400..=599 => AppError::new(status, detail),
                    _ => AppError::bad_gateway(detail),
                }
            }
            YtError::Http(msg) => {
                AppError::bad_gateway(format!("YouTube Music no disponible: {msg}"))
            }
            YtError::Json(msg) => {
                AppError::bad_gateway(format!("Respuesta de YouTube Music inválida: {msg}"))
            }
            YtError::Parse(msg) => {
                AppError::bad_gateway(format!("Respuesta de YouTube Music inesperada: {msg}"))
            }
        }
    }
}

/// Configuración del transporte InnerTube. `Default` usa la producción;
/// `YtMusicClient::with_config` permite apuntar a un servidor de replay/tests.
#[derive(Clone, Debug)]
pub struct YtMusicConfig {
    pub base_api: String,
    pub domain: String,
    pub user_agent: String,
    /// Idioma `hl` del contexto (los parsers de artista asumen `en`).
    pub language: String,
    /// País opcional `gl` del contexto.
    pub country: Option<String>,
    /// Timeout por petición HTTP.
    pub timeout: Duration,
    /// Reintentos para errores transitorios (red, 429 y 5xx).
    pub max_retries: u32,
    /// Espera base entre reintentos.
    pub retry_delay: Duration,
    /// Intentar obtener `X-Goog-Visitor-Id` de la portada.
    pub fetch_visitor_id: bool,
    pub max_search_pages: usize,
    pub max_playlist_pages: usize,
    pub max_playlist_tracks: usize,
    pub max_watch_pages: usize,
    pub max_artist_album_pages: usize,
}

impl Default for YtMusicConfig {
    fn default() -> Self {
        Self {
            base_api: YTM_BASE_API.trim_end_matches('/').to_string(),
            domain: YTM_DOMAIN.to_string(),
            user_agent: USER_AGENT.to_string(),
            language: "en".to_string(),
            country: None,
            timeout: Duration::from_secs(12),
            max_retries: 1,
            retry_delay: Duration::from_millis(250),
            fetch_visitor_id: true,
            max_search_pages: 50,
            max_playlist_pages: 50,
            max_playlist_tracks: 1000,
            max_watch_pages: 20,
            max_artist_album_pages: 50,
        }
    }
}

/// Cliente HTTP InnerTube de bajo nivel (compartido por `Arc`).
pub struct InnerTubeClient {
    http: Client,
    config: YtMusicConfig,
    visitor_id: tokio::sync::Mutex<Option<String>>,
    visitor_attempted: AtomicBool,
}

impl InnerTubeClient {
    pub fn new(http: Client, config: YtMusicConfig) -> Self {
        Self {
            http: http.clone(),
            config,
            visitor_id: tokio::sync::Mutex::new(None),
            visitor_attempted: AtomicBool::new(false),
        }
    }

    pub fn config(&self) -> &YtMusicConfig {
        &self.config
    }

    /// Contexto común WEB_REMIX con la fecha UTC actual en `clientVersion`.
    pub(crate) fn context(&self) -> Value {
        let mut client = Map::new();
        client.insert("clientName".into(), json!("WEB_REMIX"));
        let version = format!("1.{}.01.00", Utc::now().format("%Y%m%d"));
        client.insert("clientVersion".into(), json!(version));
        client.insert("hl".into(), json!(self.config.language));
        if let Some(country) = self
            .config
            .country
            .as_deref()
            .filter(|c| !c.trim().is_empty())
        {
            client.insert("gl".into(), json!(country));
        }
        json!({
            "client": Value::Object(client),
            "user": {},
        })
    }

    async fn fetch_visitor_id(&self) -> Option<String> {
        let url = format!("{}/", self.config.domain.trim_end_matches('/'));
        let response = self
            .http
            .get(url)
            .timeout(self.config.timeout)
            .header(USER_AGENT_HEADER, &self.config.user_agent)
            .header(ACCEPT, "*/*")
            .header(ORIGIN, &self.config.domain)
            .send()
            .await
            .ok()?;
        if !response.status().is_success() {
            return None;
        }
        let html = response.text().await.ok()?;
        extract_visitor_id(&html)
    }

    async fn visitor_id(&self) -> Option<String> {
        if !self.config.fetch_visitor_id {
            return None;
        }
        let mut guard = self.visitor_id.lock().await;
        if let Some(v) = guard.as_ref() {
            return Some(v.clone());
        }
        if self.visitor_attempted.swap(true, Ordering::SeqCst) {
            return None;
        }
        if let Some(v) = self.fetch_visitor_id().await {
            *guard = Some(v.clone());
            Some(v)
        } else {
            None
        }
    }

    /// POST JSON a `{base_api}/{endpoint}?alt=json{extra_query}` con contexto,
    /// cabeceras anónimas y reintentos acotados.
    pub(crate) async fn post_json(
        &self,
        endpoint: &str,
        body: &Value,
        extra_query: Option<&str>,
    ) -> Result<Value, YtError> {
        let visitor = self.visitor_id().await;
        let mut payload = body.clone();
        if !payload.is_object() {
            payload = json!({});
        }
        if let Value::Object(map) = &mut payload {
            map.insert("context".into(), self.context());
        }
        let query = match extra_query {
            Some(q) if !q.is_empty() => {
                if q.starts_with('&') {
                    format!("?alt=json{q}")
                } else {
                    format!("?alt=json&{q}")
                }
            }
            _ => "?alt=json".to_string(),
        };
        let base = self.config.base_api.trim_end_matches('/');
        let endpoint = endpoint.trim_start_matches('/');
        let url = format!("{base}/{endpoint}{query}");

        let mut last_error = YtError::Http("sin intentos".to_string());
        let attempts = self.config.max_retries.saturating_add(1);
        for attempt in 0..attempts {
            let mut req = self
                .http
                .post(&url)
                .timeout(self.config.timeout)
                .header(USER_AGENT_HEADER, &self.config.user_agent)
                .header(ACCEPT, "*/*")
                .header(CONTENT_TYPE, "application/json")
                .header(ORIGIN, &self.config.domain)
                .header("Cookie", "SOCS=CAI")
                .json(&payload);
            if let Some(vid) = &visitor {
                req = req.header("X-Goog-Visitor-Id", vid);
            }
            match req.send().await {
                Ok(resp) => {
                    let status = resp.status();
                    if status.is_success() {
                        let text = match resp.text().await {
                            Ok(t) => t,
                            Err(e) => {
                                last_error = YtError::Http(e.to_string());
                                if attempt + 1 < attempts {
                                    self.sleep_before_retry(attempt).await;
                                    continue;
                                }
                                return Err(last_error);
                            }
                        };
                        if text.trim().is_empty() {
                            return Ok(json!({}));
                        }
                        return match serde_json::from_str::<Value>(&text) {
                            Ok(value) => Ok(value),
                            Err(e) => Err(YtError::Json(e.to_string())),
                        };
                    }
                    let text = resp.text().await.unwrap_or_default();
                    let message = serde_json::from_str::<Value>(&text)
                        .ok()
                        .and_then(|v| {
                            v.pointer("/error/message")
                                .and_then(Value::as_str)
                                .map(ToOwned::to_owned)
                        })
                        .unwrap_or_else(|| text.chars().take(300).collect());
                    let status_code = status.as_u16();
                    let transient = status_code == 429 || status.is_server_error();
                    last_error = YtError::Api {
                        status: status_code,
                        message,
                    };
                    if transient && attempt + 1 < attempts {
                        self.sleep_before_retry(attempt).await;
                        continue;
                    }
                    return Err(last_error);
                }
                Err(e) => {
                    last_error = YtError::Http(e.to_string());
                    if attempt + 1 < attempts {
                        self.sleep_before_retry(attempt).await;
                        continue;
                    }
                    return Err(last_error);
                }
            }
        }
        Err(last_error)
    }

    async fn sleep_before_retry(&self, attempt: u32) {
        if !self.config.retry_delay.is_zero() {
            let factor = (attempt + 1) as u32;
            tokio::time::sleep(self.config.retry_delay * factor).await;
        }
    }
}

/// Extrae `"VISITOR_DATA":"…"` del HTML de la portada de YouTube Music.
pub fn extract_visitor_id(html: &str) -> Option<String> {
    let marker = "\"VISITOR_DATA\":";
    let idx = html.find(marker)?;
    let rest = &html[idx + marker.len()..];
    let start = rest.find('"')?;
    let bytes = rest.as_bytes();
    let mut escaped = false;
    let mut end = None;
    for (i, &b) in bytes.iter().enumerate().skip(start + 1) {
        if escaped {
            escaped = false;
            continue;
        }
        if b == b'\\' {
            escaped = true;
        } else if b == b'"' {
            end = Some(i);
            break;
        }
    }
    let end = end?;
    let parsed = serde_json::from_str::<String>(&rest[start..=end]).ok()?;
    if parsed.is_empty() {
        None
    } else {
        Some(parsed)
    }
}
