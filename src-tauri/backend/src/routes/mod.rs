//! Agregador estable de rutas de la API.
//!
//! Los agentes de la Ola B sustituyen su propio módulo de ruta, nunca este
//! archivo. Cada módulo expone `pub fn router() -> Router<AppState>` y puede
//! usar los helpers de este módulo para query/JSON.

pub mod cache;
pub mod cookies;
pub mod downloads;
pub mod history;
pub mod identity;
pub mod lyrics;
pub mod playlists;
pub mod search;
pub mod songs;
pub mod streaming;
pub mod video;

use axum::extract::RawQuery;
use axum::Json;
use serde::Serialize;
use serde_json::Value;

use crate::security::{ApiResult, AppError};
use crate::state::AppState;
use axum::Router;

/// Agregador de todas las rutas de negocio. No editar en la Ola B.
pub fn api_router() -> Router<AppState> {
    Router::new()
        .merge(search::router())
        .merge(songs::router())
        .merge(streaming::router())
        .merge(downloads::router())
        .merge(playlists::router())
        .merge(history::router())
        .merge(lyrics::router())
        .merge(cache::router())
        .merge(cookies::router())
        .merge(identity::router())
        .merge(video::router())
}

/// Leer un parámetro de query string (URL-decoded) sin rechazar la petición
/// si faltan otros parámetros.
pub fn query_param(raw: Option<&str>, key: &str) -> Option<String> {
    url::form_urlencoded::parse(raw.unwrap_or("").as_bytes())
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.into_owned())
}

/// Variante con extractor `RawQuery`.
pub fn raw_query_param(raw: &RawQuery, key: &str) -> Option<String> {
    query_param(raw.0.as_deref(), key)
}

/// Entero no negativo de query con default y rango [min, max].
pub fn query_usize(
    raw: Option<&str>,
    key: &str,
    default: usize,
    min: usize,
    max: Option<usize>,
) -> ApiResult<usize> {
    let Some(valor) = query_param(raw, key) else {
        return Ok(default);
    };
    let parsed: usize = valor
        .trim()
        .parse()
        .map_err(|_| AppError::bad_request(format!("Parámetro {key} inválido")))?;
    if parsed < min {
        return Err(AppError::bad_request(format!(
            "Parámetro {key} fuera de rango"
        )));
    }
    if let Some(max) = max {
        if parsed > max {
            return Err(AppError::bad_request(format!(
                "Parámetro {key} fuera de rango"
            )));
        }
    }
    Ok(parsed)
}

/// Entero opcional (p. ej. `max_alto`).
pub fn query_optional_usize(raw: Option<&str>, key: &str) -> ApiResult<Option<usize>> {
    match query_param(raw, key) {
        None => Ok(None),
        Some(valor) if valor.trim().is_empty() => Ok(None),
        Some(valor) => valor
            .trim()
            .parse::<usize>()
            .map(Some)
            .map_err(|_| AppError::bad_request(format!("Parámetro {key} inválido"))),
    }
}

/// Serializar cualquier valor a `Json<Value>` con error controlado.
pub fn ok_json<T: Serialize>(value: T) -> ApiResult<Json<Value>> {
    serde_json::to_value(value)
        .map(Json)
        .map_err(|e| AppError::internal(format!("Error al serializar respuesta: {e}")))
}
