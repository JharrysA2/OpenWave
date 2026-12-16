//! Utilidades puras compartidas: validación de `video_id`, thumbnails,
//! duraciones y normalización de canciones.
//!
//! Las funciones de validación y construcción de rutas son infraestructura de
//! seguridad y ya están implementadas; las de formato replican `utils.py`.

use std::path::PathBuf;
use std::sync::OnceLock;

use regex::Regex;
use serde_json::Value;

use crate::config::AppConfig;
use crate::contracts::{Song, Thumbnail};
use crate::security::{ApiResult, AppError};

/// Marca de tiempo ISO-8601 local (para estados de cookies/identidad).
pub fn iso_now() -> String {
    chrono::Local::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

/// Barajar una lista en sitio (cola de reproducción, mixes).
pub fn shuffle<T>(items: &mut [T]) {
    use rand::seq::SliceRandom;
    let mut rng = rand::thread_rng();
    items.shuffle(&mut rng);
}

/// Crear un directorio temporal con prefijo (descargas/mediciones de vídeo).
pub fn temp_dir(prefix: &str) -> std::io::Result<tempfile::TempDir> {
    tempfile::Builder::new().prefix(prefix).tempdir()
}

/// video_id de YouTube: allowlist estricta (sin separadores ni `.`/`:`).
pub fn is_valid_video_id(video_id: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"^[a-zA-Z0-9_-]{1,80}$").expect("regex válida"));
    re.is_match(video_id)
}

/// Rechaza video_id inválidos con 400 + E-REQ-01.
pub fn require_valid_video_id(video_id: &str) -> ApiResult<()> {
    if is_valid_video_id(video_id) {
        Ok(())
    } else {
        Err(AppError::bad_request("video_id inválido"))
    }
}

/// Fuerza googleusercontent a HD agregando `=wN-hN-l90-rj`.
pub fn upgrade_goog_url(url: &str, px: u32) -> String {
    if url.is_empty() || !url.contains("googleusercontent.com") {
        return url.to_string();
    }
    let base = url.split('=').next().unwrap_or(url);
    format!("{base}=w{px}-h{px}-l90-rj")
}

fn thumbnails_array(thumbnails: &Value) -> Vec<&Value> {
    match thumbnails {
        Value::Array(items) => items.iter().collect(),
        Value::Object(map) => match map.get("thumbnails") {
            Some(Value::Array(items)) => items.iter().collect(),
            Some(other) => vec![other],
            None => vec![thumbnails],
        },
        _ => Vec::new(),
    }
}

fn thumb_url(item: &Value) -> &str {
    item.get("url").and_then(Value::as_str).unwrap_or("")
}

fn thumb_area(item: &Value) -> u64 {
    let w = item.get("width").and_then(Value::as_u64).unwrap_or(0);
    let h = item.get("height").and_then(Value::as_u64).unwrap_or(0);
    w * h
}

fn pick_best_thumb(thumbnails: &Value) -> String {
    let items = thumbnails_array(thumbnails);
    if items.is_empty() {
        return String::new();
    }
    let google: Vec<&Value> = items
        .iter()
        .copied()
        .filter(|t| thumb_url(t).contains("googleusercontent.com"))
        .collect();
    let pool = if google.is_empty() { items } else { google };
    let mut mejor = pool[0];
    for item in pool.iter().skip(1) {
        if thumb_area(item) > thumb_area(mejor) {
            mejor = item;
        }
    }
    upgrade_goog_url(thumb_url(mejor), 1200)
}

/// Elegir el thumbnail de mayor resolución (forzando HD en googleusercontent).
pub fn best_thumb(thumbnails: &Value) -> String {
    pick_best_thumb(thumbnails)
}

/// Igual que [`best_thumb`] para portadas de álbum (ya suelen venir HQ).
pub fn best_thumb_raw(thumbnails: &Value) -> String {
    pick_best_thumb(thumbnails)
}

/// Construir el array `thumbnails[]` con variantes estándar para `srcset`.
pub fn fmt_thumbs(thumbnails: &Value) -> Vec<Thumbnail> {
    let items = thumbnails_array(thumbnails);
    if items.is_empty() {
        return Vec::new();
    }
    let google: Vec<&Value> = items
        .iter()
        .copied()
        .filter(|t| thumb_url(t).contains("googleusercontent.com"))
        .collect();
    let ytimg: Vec<&Value> = items
        .iter()
        .copied()
        .filter(|t| thumb_url(t).contains("ytimg.com"))
        .collect();

    if let Some(ultimo) = google.last() {
        let base = thumb_url(ultimo).split('=').next().unwrap_or("");
        if !base.is_empty() {
            return [120u32, 226, 576, 1200, 2048]
                .into_iter()
                .map(|px| Thumbnail {
                    url: format!("{base}=w{px}-h{px}-l90-rj"),
                    width: px,
                    height: px,
                })
                .collect();
        }
    }

    if !ytimg.is_empty() {
        static VID_RE: OnceLock<Regex> = OnceLock::new();
        let re = VID_RE.get_or_init(|| Regex::new(r"/vi/([a-zA-Z0-9_-]+)/").expect("regex"));
        let vid = ytimg.iter().find_map(|t| {
            re.captures(thumb_url(t))
                .and_then(|c| c.get(1).map(|m| m.as_str().to_string()))
        });
        if let Some(vid) = vid {
            let defs = [
                ("maxresdefault.jpg", 1280u32, 720u32),
                ("sddefault.jpg", 640, 480),
                ("hqdefault.jpg", 480, 360),
                ("mqdefault.jpg", 320, 180),
            ];
            return defs
                .into_iter()
                .map(|(name, width, height)| Thumbnail {
                    url: format!("https://i.ytimg.com/vi/{vid}/{name}"),
                    width,
                    height,
                })
                .collect();
        }
        let mut ordered = ytimg;
        ordered.sort_by_key(|t| t.get("width").and_then(Value::as_u64).unwrap_or(0));
        let mut out = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for t in ordered {
            let url = thumb_url(t);
            if !url.is_empty() && seen.insert(url.to_string()) {
                out.push(Thumbnail {
                    url: url.to_string(),
                    width: t.get("width").and_then(Value::as_u64).unwrap_or(0) as u32,
                    height: t.get("height").and_then(Value::as_u64).unwrap_or(0) as u32,
                });
            }
        }
        return out;
    }

    Vec::new()
}

/// Convertir duración (segundos o `mm:ss`/`hh:mm:ss`) a segundos.
pub fn parse_duration(value: &Value) -> u64 {
    if value.is_null() {
        return 0;
    }
    if let Some(n) = value.as_u64() {
        return n;
    }
    if let Some(n) = value.as_f64() {
        if n >= 0.0 {
            return n as u64;
        }
    }
    let Some(texto) = value.as_str() else {
        return 0;
    };
    let partes: Vec<&str> = texto.split(':').collect();
    match partes.as_slice() {
        [m, s] => {
            let m: u64 = m.parse().ok().unwrap_or(u64::MAX);
            let s: u64 = s.parse().ok().unwrap_or(u64::MAX);
            if m == u64::MAX || s == u64::MAX {
                0
            } else {
                m * 60 + s
            }
        }
        [h, m, s] => {
            let h: u64 = h.parse().ok().unwrap_or(u64::MAX);
            let m: u64 = m.parse().ok().unwrap_or(u64::MAX);
            let s: u64 = s.parse().ok().unwrap_or(u64::MAX);
            if h == u64::MAX || m == u64::MAX || s == u64::MAX {
                0
            } else {
                h * 3600 + m * 60 + s
            }
        }
        _ => 0,
    }
}

/// ¿Es un nombre de artista real (no un contador de reproducciones)?
pub fn clean_artist_name(name: &str) -> bool {
    if name.is_empty() {
        return false;
    }
    static PLAY_RE: OnceLock<Regex> = OnceLock::new();
    let re = PLAY_RE.get_or_init(|| {
        Regex::new(r"(?i)\d+[KMB]?\s*(plays|vistas|reproducciones)").expect("regex")
    });
    if re.is_match(name) {
        return false;
    }
    static NUM_RE: OnceLock<Regex> = OnceLock::new();
    let num_re = NUM_RE.get_or_init(|| Regex::new(r"^[\d.,]+[KMB]?$").expect("regex"));
    !num_re.is_match(name.trim())
}

/// Ruta al MP3 descargado validando el video_id.
pub fn get_mp3_path(video_id: &str, config: &AppConfig) -> ApiResult<PathBuf> {
    require_valid_video_id(video_id)?;
    Ok(config.music_dir.join(format!("{video_id}.mp3")))
}

/// Ruta a la portada descargada validando el video_id.
pub fn get_cover_path(video_id: &str, config: &AppConfig) -> ApiResult<PathBuf> {
    require_valid_video_id(video_id)?;
    Ok(config.covers_dir.join(format!("{video_id}.jpg")))
}

/// URL local `/music/covers/{id}.jpg` si la portada existe en disco.
pub fn cover_local_url(video_id: &str, config: &AppConfig) -> String {
    if !is_valid_video_id(video_id) {
        return String::new();
    }
    let path = config.covers_dir.join(format!("{video_id}.jpg"));
    if path.exists() {
        format!("/music/covers/{video_id}.jpg")
    } else {
        String::new()
    }
}

/// Marcar `downloaded` y `coverLocal` en items ya normalizados (in-place).
pub fn enrich_local_flags(items: &mut [Value], config: &AppConfig) {
    for item in items {
        let Some(vid) = item
            .get("videoId")
            .and_then(Value::as_str)
            .filter(|v| is_valid_video_id(v))
            .map(str::to_string)
        else {
            continue;
        };
        let downloaded = config.music_dir.join(format!("{vid}.mp3")).exists();
        if let Some(obj) = item.as_object_mut() {
            obj.insert("downloaded".to_string(), Value::Bool(downloaded));
            obj.insert(
                "coverLocal".to_string(),
                Value::String(cover_local_url(&vid, config)),
            );
        }
    }
}

/// Formatear número grande (`1.5M`, `2.3K`).
pub fn fmt_num(value: &Value) -> String {
    let Some(raw) = value.as_str().map(str::to_string).or_else(|| {
        value
            .as_u64()
            .map(|n| n.to_string())
            .or_else(|| value.as_f64().map(|n| n.to_string()))
    }) else {
        return String::new();
    };
    if raw.is_empty() {
        return String::new();
    }
    let limpio: String = raw.chars().filter(|c| *c != ',' && *c != '.').collect();
    let Ok(n) = limpio.parse::<i64>() else {
        return raw;
    };
    if n >= 1_000_000_000 {
        format!("{:.1}B", n as f64 / 1_000_000_000.0)
    } else if n >= 1_000_000 {
        format!("{:.1}M", n as f64 / 1_000_000.0)
    } else if n >= 1_000 {
        format!("{:.1}K", n as f64 / 1_000.0)
    } else {
        n.to_string()
    }
}

/// Normalizar una canción cruda de YouTube Music al contrato del frontend.
pub fn fmt_song(raw: &Value, config: &AppConfig) -> Song {
    let video_id = raw
        .get("videoId")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();

    let mut artist_browse_id = String::new();
    let artist = match raw.get("artists") {
        Some(Value::Array(list)) => {
            if let Some(first) = list.first() {
                artist_browse_id = first
                    .get("id")
                    .or_else(|| first.get("browseId"))
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
            }
            let mut nombres = Vec::new();
            for a in list {
                if let Some(name) = a.get("name").and_then(Value::as_str) {
                    if clean_artist_name(name) {
                        nombres.push(name.to_string());
                    }
                }
            }
            nombres.join(", ")
        }
        Some(Value::String(s)) if clean_artist_name(s) => s.clone(),
        _ => String::new(),
    };

    let album = raw.get("album");
    let album_name = album
        .and_then(|a| a.get("name"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let album_browse_id = album
        .and_then(|a| a.get("id").or_else(|| a.get("browseId")))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();

    let raw_thumbs = raw
        .get("thumbnails")
        .or_else(|| raw.get("thumbnail"))
        .cloned()
        .unwrap_or(Value::Null);
    let thumbnails = fmt_thumbs(&raw_thumbs);
    let thumbnail = thumbnails
        .last()
        .map(|t| t.url.clone())
        .filter(|u| !u.is_empty())
        .unwrap_or_else(|| best_thumb(&raw_thumbs));

    let duration = raw
        .get("duration_seconds")
        .filter(|v| !v.is_null())
        .and_then(Value::as_u64)
        .or_else(|| {
            raw.get("durationSeconds")
                .filter(|v| !v.is_null())
                .and_then(Value::as_u64)
        })
        .or_else(|| raw.get("duration").map(parse_duration))
        .unwrap_or(0);

    let downloaded = is_valid_video_id(&video_id)
        && config
            .mp3_path(&video_id)
            .map(|p| p.exists())
            .unwrap_or(false);
    let cover_local = if downloaded {
        cover_local_url(&video_id, config)
    } else {
        String::new()
    };

    Song {
        video_id,
        title: raw
            .get("title")
            .and_then(Value::as_str)
            .unwrap_or("Sin título")
            .to_string(),
        artist: if artist.is_empty() {
            "Desconocido".to_string()
        } else {
            artist
        },
        album: album_name,
        album_browse_id,
        artist_browse_id,
        thumbnail,
        thumbnails,
        duration,
        downloaded,
        cover_local,
    }
}

/// Semántica `if cached:` de Python para valores JSON.
pub fn json_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().map(|v| v != 0.0).unwrap_or(true),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(m) => !m.is_empty(),
    }
}

/// Dedupe de peticiones concurrentes con la misma clave (estilo single-flight).
///
/// Ejecuta `f` bajo un candado por clave; el llamador debe volver a consultar
/// la caché dentro de `f` para que los que esperaban reutilicen el resultado.
/// El mapa se limpia cuando no quedan esperadores para no acumular claves.
pub async fn singleflight<T, F, Fut>(key: &str, f: F) -> T
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<Output = T>,
{
    static LOCKS: OnceLock<
        tokio::sync::Mutex<
            std::collections::HashMap<String, std::sync::Arc<tokio::sync::Mutex<()>>>,
        >,
    > = OnceLock::new();
    let map = LOCKS.get_or_init(|| tokio::sync::Mutex::new(std::collections::HashMap::new()));
    let gate = {
        let mut guard = map.lock().await;
        guard
            .entry(key.to_string())
            .or_insert_with(|| std::sync::Arc::new(tokio::sync::Mutex::new(())))
            .clone()
    };
    let lock = gate.lock().await;
    let result = f().await;
    drop(lock);
    let mut guard = map.lock().await;
    let remove = match guard.get(key) {
        Some(existing) => {
            std::sync::Arc::ptr_eq(existing, &gate) && std::sync::Arc::strong_count(&gate) == 2
        }
        None => false,
    };
    if remove {
        guard.remove(key);
    }
    result
}
