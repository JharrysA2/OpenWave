//! Soporte HTTP Range para audio/vídeo local.
//!
//! Implementación real y pura: 200 sin Range, 206 con Content-Range, 416 si
//! el rango es inválido. El middleware de gzip excluye `/stream/` y
//! `/video/file/` para no romper la duración en WebKitGTK.

use std::path::Path;

use axum::body::Body;
use axum::http::{header, StatusCode};
use axum::response::Response;
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use tokio_util::io::ReaderStream;

use crate::security::{ApiResult, AppError};

const CHUNK: usize = 64 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RangeParse {
    /// Sin cabecera (o multi-rango, no soportado): responder 200.
    None,
    /// Sintaxis correcta pero fuera de rango: responder 416.
    Invalid,
    /// Rango inclusivo `start..=end`.
    Range { start: u64, end: u64 },
}

/// Interpreta una cabecera Range de un solo rango.
pub fn parse_range(header_value: Option<&str>, total: u64) -> RangeParse {
    let Some(raw) = header_value else {
        return RangeParse::None;
    };
    let raw = raw.trim();
    if raw.is_empty() {
        return RangeParse::None;
    }
    if !raw.to_ascii_lowercase().starts_with("bytes=") {
        return RangeParse::None;
    }
    let spec = &raw[6..];
    if spec.contains(',') {
        return RangeParse::None;
    }
    let Some((first, last)) = spec.split_once('-') else {
        return RangeParse::Invalid;
    };
    let first = first.trim();
    let last = last.trim();
    let (start, end) = if first.is_empty() {
        let Ok(n) = last.parse::<i64>() else {
            return RangeParse::Invalid;
        };
        if n <= 0 {
            return RangeParse::Invalid;
        }
        let n = n as u64;
        if total == 0 {
            return RangeParse::Invalid;
        }
        (total.saturating_sub(n), total - 1)
    } else {
        let Ok(start) = first.parse::<i64>() else {
            return RangeParse::Invalid;
        };
        if start < 0 {
            return RangeParse::Invalid;
        }
        let start = start as u64;
        let end = if last.is_empty() {
            if total == 0 {
                return RangeParse::Invalid;
            }
            total - 1
        } else {
            let Ok(end) = last.parse::<i64>() else {
                return RangeParse::Invalid;
            };
            if end < 0 {
                return RangeParse::Invalid;
            }
            (end as u64).min(total.saturating_sub(1))
        };
        if start >= total || start > end {
            return RangeParse::Invalid;
        }
        (start, end)
    };
    if total == 0 || start > end || start >= total {
        return RangeParse::Invalid;
    }
    RangeParse::Range {
        start,
        end: end.min(total - 1),
    }
}

/// Servir un fichero local honrando la cabecera `Range`.
pub async fn range_file_response(
    path: &Path,
    media_type: &str,
    range_header: Option<&str>,
) -> ApiResult<Response> {
    if !path.is_file() {
        return Err(AppError::not_found("Archivo no encontrado"));
    }
    let total = tokio::fs::metadata(path)
        .await
        .map_err(|e| AppError::internal(format!("No se pudo leer el archivo: {e}")))?
        .len();

    match parse_range(range_header, total) {
        RangeParse::Invalid => {
            let mut response = Response::new(Body::empty());
            *response.status_mut() = StatusCode::RANGE_NOT_SATISFIABLE;
            response
                .headers_mut()
                .insert(header::ACCEPT_RANGES, "bytes".parse().unwrap());
            response.headers_mut().insert(
                header::CONTENT_RANGE,
                format!("bytes */{total}").parse().unwrap(),
            );
            return Ok(response);
        }
        rango => {
            let (status, start, length) = match rango {
                RangeParse::Range { start, end } => {
                    (StatusCode::PARTIAL_CONTENT, start, end - start + 1)
                }
                _ => (StatusCode::OK, 0, total),
            };
            let mut file = tokio::fs::File::open(path)
                .await
                .map_err(|e| AppError::internal(format!("No se pudo abrir el archivo: {e}")))?;
            if start > 0 {
                file.seek(std::io::SeekFrom::Start(start))
                    .await
                    .map_err(|e| AppError::internal(format!("No se pudo posicionar: {e}")))?;
            }
            let limited = file.take(length);
            let stream = ReaderStream::with_capacity(limited, CHUNK);
            let body = Body::from_stream(stream);
            let mut response = Response::new(body);
            *response.status_mut() = status;
            response
                .headers_mut()
                .insert(header::CONTENT_TYPE, media_type.parse().unwrap());
            response
                .headers_mut()
                .insert(header::ACCEPT_RANGES, "bytes".parse().unwrap());
            response
                .headers_mut()
                .insert(header::CONTENT_LENGTH, length.to_string().parse().unwrap());
            if let RangeParse::Range { start, end } = rango {
                response.headers_mut().insert(
                    header::CONTENT_RANGE,
                    format!("bytes {start}-{end}/{total}").parse().unwrap(),
                );
            }
            Ok(response)
        }
    }
}
