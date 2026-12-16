//! Backend Rust de OpenWave — esqueleto compilable con contratos estables.
//!
//! Incluye la infraestructura real (config, logging, seguridad, lifecycle,
//! `/health`, `/thumbnail-proxy`, `/music`) y stubs controlados para toda la
//! Ola B (DB, cachés, cookies, identidad, YouTube Music, yt-dlp, streaming,
//! descargas, letras y vídeo).

pub mod cache;
pub mod config;
pub mod contracts;
pub mod cookies;
pub mod db;
pub mod desfase;
pub mod downloads;
pub mod identity;
pub mod logging;
pub mod lyrics;
pub mod range;
pub mod routes;
pub mod security;
pub mod state;
pub mod streaming;
pub mod thumbnail;
pub mod utils;
pub mod video_background;
pub mod videoclip;
pub mod ytdlp;
pub mod ytmusic;

use std::io;
use std::net::SocketAddr;
use std::sync::atomic::Ordering;
use std::time::Duration;

use axum::extract::State;
use axum::routing::get;
use axum::{Json, Router};
use serde_json::{json, Value};
use tokio::net::{TcpListener, TcpSocket};
use tower_http::services::ServeDir;

use crate::security::{method_not_allowed_fallback, not_found_fallback};
use crate::state::AppState;

/// `GET /health` — 120 req/min (rate limit global por ruta).
///
/// Mantiene `status`/`service` que usa el wrapper Tauri y añade versión, PID
/// y datos de arranque para diagnosticar cierres/reaperturas.
pub async fn health(State(state): State<AppState>) -> Json<Value> {
    let primero = !state.health_first_logged.swap(true, Ordering::SeqCst);
    if primero {
        tracing::info!(
            "primer /health a los {} ms del arranque",
            state.started_at.elapsed().as_millis()
        );
    }
    let uptime_ms = state.started_at.elapsed().as_millis() as u64;
    Json(json!({
        "status": "ok",
        "service": "OpenWave",
        "version": state.version,
        "pid": std::process::id(),
        "started_at": state.started_at_epoch,
        "uptime_ms": uptime_ms,
    }))
}

fn system_router() -> Router<AppState> {
    Router::new()
        .route("/health", get(health))
        .route("/thumbnail-proxy", get(thumbnail::thumbnail_proxy))
}

/// Construir la aplicación Axum completa con middlewares en el orden correcto
/// y el montaje estático de `/music`.
pub fn build_router(state: AppState) -> Router {
    let music_dir = state.config.music_dir.clone();
    let router: Router<AppState> = routes::api_router()
        .merge(system_router())
        .nest_service("/music", ServeDir::new(music_dir))
        .fallback(not_found_fallback)
        .method_not_allowed_fallback(method_not_allowed_fallback);
    security::apply_layers(router, &state).with_state(state)
}

/// Enlazar el socket TCP del servidor (127.0.0.1 por defecto) con
/// `SO_REUSEADDR`, negándose si ya hay un listener activo en el puerto.
pub async fn bind_server_listener(host: &str, port: u16) -> io::Result<TcpListener> {
    if port != 0 {
        let destino = format!("{host}:{port}");
        if let Ok(Ok(_)) = tokio::time::timeout(
            Duration::from_millis(250),
            tokio::net::TcpStream::connect(&destino),
        )
        .await
        {
            return Err(io::Error::new(
                io::ErrorKind::AddrInUse,
                format!("El puerto {host}:{port} ya está ocupado por otro proceso"),
            ));
        }
    }

    let addr: SocketAddr = format!("{host}:{port}").parse().map_err(|e| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("dirección inválida: {e}"),
        )
    })?;
    let socket = if addr.is_ipv4() {
        TcpSocket::new_v4()?
    } else {
        TcpSocket::new_v6()?
    };
    socket.set_reuseaddr(true)?;
    socket.bind(addr)?;
    socket.listen(1024)
}

/// Espera el cierre ordenado: línea `shutdown` (sin distinguir mayúsculas) o
/// EOF/stdin roto si `OPENWAVE_LIFECYCLE_STDIN=1`. Si no está activo, nunca
/// resuelve (como `python main.py` a mano).
pub async fn wait_for_shutdown(lifecycle_stdin: bool) {
    if !lifecycle_stdin {
        std::future::pending::<()>().await;
        return;
    }
    use tokio::io::{AsyncBufReadExt, BufReader};
    let mut lineas = BufReader::new(tokio::io::stdin()).lines();
    loop {
        match lineas.next_line().await {
            Ok(Some(linea)) => {
                if linea.trim().eq_ignore_ascii_case("shutdown") {
                    tracing::info!("cierre ordenado solicitado por la app");
                    break;
                }
            }
            Ok(None) => {
                tracing::info!("cierre ordenado: EOF en stdin");
                break;
            }
            Err(_) => {
                tracing::info!("cierre ordenado: stdin cerrado o roto");
                break;
            }
        }
    }
}

/// Utilidad para tests: instante actual en segundos epoch.
pub fn now_epoch() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}
