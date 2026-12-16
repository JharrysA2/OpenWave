//! Entrada del binario `openwave-backend`.

use std::net::SocketAddr;

use openwave_backend::config::AppConfig;
use openwave_backend::state::AppState;
use openwave_backend::{bind_server_listener, build_router, logging, wait_for_shutdown};

#[tokio::main]
async fn main() {
    let code = run().await;
    if code != 0 {
        std::process::exit(code);
    }
}

async fn run() -> i32 {
    let config = match AppConfig::from_env() {
        Ok(config) => config,
        Err(err) => {
            eprintln!("[openwave] configuración inválida: {err}");
            return 1;
        }
    };

    if let Err(err) = logging::init_logging(&config) {
        eprintln!("[openwave] {err}");
    }

    for (dir, err) in config.ensure_directories() {
        tracing::warn!("No se pudo crear el directorio {}: {}", dir.display(), err);
    }

    let state = match AppState::new(config.clone()) {
        Ok(state) => state,
        Err(err) => {
            tracing::error!("No se pudo inicializar el estado: {err}");
            eprintln!("[openwave] No se pudo inicializar el estado: {err}");
            return 1;
        }
    };

    let listener = match bind_server_listener(&config.api_host, config.api_port).await {
        Ok(listener) => listener,
        Err(err) => {
            tracing::error!(
                "No se pudo abrir {}:{}: {err}",
                config.api_host,
                config.api_port
            );
            eprintln!(
                "[openwave] No se pudo abrir {}:{}: {err}",
                config.api_host, config.api_port
            );
            return 1;
        }
    };
    let direccion = listener
        .local_addr()
        .map(|a| a.to_string())
        .unwrap_or_else(|_| format!("{}:{}", config.api_host, config.api_port));

    tracing::info!(
        "OpenWave Backend {} — http://{}",
        config.app_version,
        direccion
    );

    let app = build_router(state);
    let servicio = axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(wait_for_shutdown(config.lifecycle_stdin));

    match servicio.await {
        Ok(()) => {
            tracing::info!("backend detenido");
            0
        }
        Err(err) => {
            tracing::error!("El servidor se detuvo con error: {err}");
            1
        }
    }
}
