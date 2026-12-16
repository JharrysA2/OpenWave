use std::net::TcpListener;
use std::process::{Command, Stdio};
use std::time::Duration;

fn puerto_libre() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.local_addr().unwrap().port()
}

fn spawn_backend(port: u16, data_dir: &std::path::Path) -> std::process::Child {
    let bin = env!("CARGO_BIN_EXE_openwave-backend");
    let mut cmd = Command::new(bin);
    cmd.env("OPENWAVE_DATA_DIR", data_dir)
        .env("OPENWAVE_API_PORT", port.to_string())
        .env("OPENWAVE_LIFECYCLE_STDIN", "1")
        .env("OPENWAVE_APP_VERSION", "test")
        .env("RUST_LOG", "warn")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    cmd.spawn().expect("spawn openwave-backend")
}

async fn esperar_health(client: &reqwest::Client, port: u16) {
    let url = format!("http://127.0.0.1:{port}/health");
    let mut ultimo = String::new();
    for _ in 0..120 {
        match client.get(&url).send().await {
            Ok(resp) if resp.status().is_success() => return,
            Ok(resp) => ultimo = format!("HTTP {}", resp.status()),
            Err(err) => ultimo = err.to_string(),
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("el backend no respondió a /health: {ultimo}");
}

async fn esperar_salida(mut child: std::process::Child) -> std::process::ExitStatus {
    let espera = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let Some(status) = child.try_wait().expect("try_wait") {
                return status;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await;
    match espera {
        Ok(status) => status,
        Err(_) => {
            let _ = child.kill();
            panic!("el backend no terminó a tiempo tras el cierre ordenado");
        }
    }
}

#[tokio::test]
async fn cierre_ordenado_por_linea_shutdown() {
    let dir = tempfile::tempdir().unwrap();
    let port = puerto_libre();
    let mut child = spawn_backend(port, dir.path());
    let client = reqwest::Client::builder()
        .timeout(Duration::from_millis(500))
        .build()
        .unwrap();
    esperar_health(&client, port).await;
    // El subproceso debe respetar OPENWAVE_DATA_DIR y crear la estructura.
    assert!(dir.path().join("openwave.log").is_file());
    assert!(dir.path().join("downloads").is_dir());
    assert!(dir.path().join("downloads").join("covers").is_dir());
    assert!(dir.path().join("lyrics").is_dir());

    {
        use std::io::Write;
        let mut stdin = child.stdin.take().expect("stdin del hijo");
        stdin.write_all(b"shutdown\n").unwrap();
        stdin.flush().unwrap();
    }
    let status = esperar_salida(child).await;
    assert!(status.success(), "código de salida: {status}");
}

#[tokio::test]
async fn cierre_ordenado_por_eof_en_stdin() {
    let dir = tempfile::tempdir().unwrap();
    let port = puerto_libre();
    let mut child = spawn_backend(port, dir.path());
    let client = reqwest::Client::builder()
        .timeout(Duration::from_millis(500))
        .build()
        .unwrap();
    esperar_health(&client, port).await;

    // Cerrar stdin simula la muerte de la app Tauri: EOF => cierre ordenado.
    drop(child.stdin.take());
    let status = esperar_salida(child).await;
    assert!(status.success(), "código de salida: {status}");
}

#[test]
fn bind_detecta_puerto_ocupado_y_reutiliza_direccion() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        let listener = openwave_backend::bind_server_listener("127.0.0.1", 0)
            .await
            .unwrap();
        let port = listener.local_addr().unwrap().port();
        assert!(port > 0);
        let err = openwave_backend::bind_server_listener("127.0.0.1", port)
            .await
            .expect_err("el puerto ocupado debe rechazarse");
        assert_eq!(err.kind(), std::io::ErrorKind::AddrInUse);
        drop(listener);
        // Tras cerrar, reabrir inmediatamente debe funcionar (SO_REUSEADDR).
        let listener2 = openwave_backend::bind_server_listener("127.0.0.1", port)
            .await
            .unwrap();
        assert_eq!(listener2.local_addr().unwrap().port(), port);
    });
}
