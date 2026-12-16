//! Entrada del binario `openwave-backend`.

use std::net::SocketAddr;
use std::time::Duration;

use openwave_backend::config::AppConfig;
use openwave_backend::state::AppState;
use openwave_backend::{bind_server_listener, build_router, logging, wait_for_shutdown};
use tokio::sync::watch;

/// Tope del cierre ordenado cuando quedan conexiones abiertas (SSE, streaming
/// o una descarga en curso): mismo plazo que uvicorn en el backend Python.
pub const GRACEFUL_SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(2);

#[tokio::main]
async fn main() {
    let code = run().await;
    if code != 0 {
        std::process::exit(code);
    }
}

/// Esperar a que el canal marque `true` como cierre solicitado.
async fn wait_shutdown_signal(mut rx: watch::Receiver<bool>) {
    loop {
        if *rx.borrow() {
            return;
        }
        if rx.changed().await.is_err() {
            return;
        }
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
    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let aviso = shutdown_tx.clone();
    tokio::spawn(async move {
        wait_for_shutdown(config.lifecycle_stdin).await;
        let _ = aviso.send(true);
    });

    let apagado_rx = shutdown_rx.clone();
    let servicio = async move {
        axum::serve(
            listener,
            app.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .with_graceful_shutdown(wait_shutdown_signal(apagado_rx))
        .await
    };
    tokio::pin!(servicio);

    let forzar = async move {
        wait_shutdown_signal(shutdown_rx).await;
        tokio::time::sleep(GRACEFUL_SHUTDOWN_TIMEOUT).await;
    };

    tokio::select! {
        resultado = &mut servicio => match resultado {
            Ok(()) => {
                tracing::info!("backend detenido");
                0
            }
            Err(err) => {
                tracing::error!("El servidor se detuvo con error: {err}");
                1
            }
        },
        _ = forzar => {
            tracing::warn!(
                "cierre ordenado no completado en {} ms; se fuerza el cierre",
                GRACEFUL_SHUTDOWN_TIMEOUT.as_millis()
            );
            0
        }
    }
}
