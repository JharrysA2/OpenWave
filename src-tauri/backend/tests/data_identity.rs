//! Tests de identidad (identity.rs y routes/identity.rs): no soportado en
//! Linux, PowerShell simulado en Windows, caché 30 s, timeout y reparación.

mod common;

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use axum::http::StatusCode;
use common::{json_body, TestApp};
use openwave_backend::config::AppConfig;
use openwave_backend::contracts::IdentityService;
use openwave_backend::identity::{CommandOutput, IdentityManager, PowerShellRunner, RunnerError};
use openwave_backend::state::{AppState, ServiceRegistry};
use serde_json::{json, Value};

#[derive(Clone, Debug)]
struct Call {
    program: String,
    args: Vec<String>,
    timeout: Duration,
}

struct MockRunner {
    responses: Mutex<VecDeque<Result<CommandOutput, RunnerError>>>,
    calls: Mutex<Vec<Call>>,
}

impl MockRunner {
    fn new(responses: Vec<Result<CommandOutput, RunnerError>>) -> Arc<Self> {
        Arc::new(Self {
            responses: Mutex::new(responses.into()),
            calls: Mutex::new(Vec::new()),
        })
    }

    fn calls(&self) -> Vec<Call> {
        self.calls.lock().unwrap().clone()
    }
}

#[async_trait]
impl PowerShellRunner for MockRunner {
    async fn run(
        &self,
        program: &str,
        args: &[String],
        timeout: Duration,
    ) -> Result<CommandOutput, RunnerError> {
        self.calls.lock().unwrap().push(Call {
            program: program.to_string(),
            args: args.to_vec(),
            timeout,
        });
        let respuesta = self.responses.lock().unwrap().pop_front();
        match respuesta {
            Some(respuesta) => respuesta,
            None => Err(RunnerError::Spawn("sin respuesta simulada".to_string())),
        }
    }
}

fn ok_proc(stdout: &str) -> Result<CommandOutput, RunnerError> {
    Ok(CommandOutput {
        returncode: 0,
        stdout: stdout.to_string(),
        stderr: String::new(),
    })
}

fn build_manager(
    dir: &tempfile::TempDir,
    supported: bool,
    runner: Arc<MockRunner>,
    script: Option<Option<PathBuf>>,
    ttl: Option<Duration>,
) -> IdentityManager {
    let config = AppConfig::for_test_dir(dir.path().to_path_buf(), 8765);
    let config_arc = Arc::new(config);
    let client = reqwest::Client::new();
    let registry = Arc::new(ServiceRegistry::new(config_arc, client.clone(), client));
    let mut manager = IdentityManager::new(registry)
        .with_platform(supported)
        .with_runner(runner);
    if let Some(ttl) = ttl {
        manager = manager.with_ttl(ttl);
    }
    if let Some(script) = script {
        manager = manager.with_script_path(script);
    }
    manager
}

#[tokio::test]
async fn en_linux_no_soporta_y_ruta_responde() {
    let app = TestApp::new();
    let (status, _, body) = app.get("/settings/identity").await;
    assert_eq!(status, StatusCode::OK);
    let data = json_body(&body);
    assert_eq!(
        data,
        json!({"soportado": false, "registrada": null, "paquete": null})
    );

    let (status, _, body) = app
        .send(
            axum::http::Method::POST,
            "/settings/identity/repair",
            &[],
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let data = json_body(&body);
    assert_eq!(data["ok"], false);
    assert!(data["error"].as_str().unwrap().contains("Windows"));
}

#[tokio::test]
async fn estado_windows_registrado_ausente_y_fallo_powershell() {
    let dir = tempfile::tempdir().unwrap();
    let runner = MockRunner::new(vec![ok_proc("OpenWave_pr6hx30mntjwm\n")]);
    let manager = build_manager(&dir, true, runner.clone(), None, None);
    let datos = manager.status(false).await.unwrap();
    assert_eq!(datos["soportado"], true);
    assert_eq!(datos["registrada"], true);
    assert_eq!(datos["paquete"], "OpenWave_pr6hx30mntjwm");
    let calls = runner.calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].program, "powershell.exe");
    assert_eq!(calls[0].timeout, Duration::from_secs(10));
    assert!(calls[0]
        .args
        .iter()
        .any(|a| a.contains("Get-AppxPackage -Name OpenWave")));
    assert!(calls[0].args.iter().any(|a| a == "-NoProfile"));
    assert!(calls[0].args.iter().any(|a| a == "-NonInteractive"));

    let dir2 = tempfile::tempdir().unwrap();
    let runner2 = MockRunner::new(vec![ok_proc("\n")]);
    let manager2 = build_manager(&dir2, true, runner2, None, None);
    let datos = manager2.status(false).await.unwrap();
    assert_eq!(datos["registrada"], false);
    assert_eq!(datos["paquete"], Value::Null);

    let dir3 = tempfile::tempdir().unwrap();
    let fallo = Ok(CommandOutput {
        returncode: 1,
        stdout: String::new(),
        stderr: "Access denied\n".to_string(),
    });
    let runner3 = MockRunner::new(vec![fallo]);
    let manager3 = build_manager(&dir3, true, runner3, None, None);
    let datos = manager3.status(false).await.unwrap();
    assert_eq!(datos["registrada"], Value::Null);
    assert_eq!(datos["paquete"], Value::Null);
    assert!(datos["error"].as_str().unwrap().contains("Access denied"));

    let dir4 = tempfile::tempdir().unwrap();
    let runner4 = MockRunner::new(vec![Err(RunnerError::Timeout)]);
    let manager4 = build_manager(&dir4, true, runner4, None, None);
    let datos = manager4.status(false).await.unwrap();
    assert_eq!(datos["registrada"], Value::Null);
    assert_eq!(
        datos["error"],
        "No se pudo consultar la identidad de Windows."
    );
}

#[tokio::test]
async fn cache_evita_repetir_powershell_y_force_la_salta() {
    let dir = tempfile::tempdir().unwrap();
    let runner = MockRunner::new(vec![
        ok_proc("OpenWave_primero\n"),
        ok_proc("OpenWave_segundo\n"),
    ]);
    let manager = build_manager(&dir, true, runner.clone(), None, None);
    let uno = manager.status(false).await.unwrap();
    let dos = manager.status(false).await.unwrap();
    assert_eq!(uno, dos);
    assert_eq!(runner.calls().len(), 1);
    let tres = manager.status(true).await.unwrap();
    assert_eq!(tres["paquete"], "OpenWave_segundo");
    assert_eq!(runner.calls().len(), 2);

    let dir2 = tempfile::tempdir().unwrap();
    let runner2 = MockRunner::new(vec![ok_proc("OpenWave_uno\n"), ok_proc("OpenWave_dos\n")]);
    let manager2 = build_manager(&dir2, true, runner2.clone(), None, Some(Duration::ZERO));
    assert_eq!(
        manager2.status(false).await.unwrap()["paquete"],
        "OpenWave_uno"
    );
    assert_eq!(
        manager2.status(false).await.unwrap()["paquete"],
        "OpenWave_dos"
    );
    assert_eq!(runner2.calls().len(), 2);
}

#[tokio::test]
async fn reparar_en_linux_y_sin_script_no_ejecuta_nada() {
    let dir = tempfile::tempdir().unwrap();
    let runner = MockRunner::new(vec![]);
    let manager = build_manager(&dir, false, runner.clone(), None, None);
    let res = manager.repair().await.unwrap();
    assert_eq!(res["ok"], false);
    assert!(res["error"].as_str().unwrap().contains("Windows"));
    assert!(runner.calls().is_empty());

    let dir2 = tempfile::tempdir().unwrap();
    let runner2 = MockRunner::new(vec![]);
    let manager2 = build_manager(&dir2, true, runner2.clone(), Some(None), None);
    let res = manager2.repair().await.unwrap();
    assert_eq!(res["ok"], false);
    assert!(res["error"]
        .as_str()
        .unwrap()
        .contains("openwave-identity-ca.ps1"));
    assert!(runner2.calls().is_empty());
}

#[tokio::test]
async fn reparar_eleva_uac_y_confirma_estado() {
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("openwave-identity-ca.ps1");
    std::fs::write(&script, "# fake").unwrap();
    let runner = MockRunner::new(vec![ok_proc(""), ok_proc("OpenWave_pkg\n")]);
    let manager = build_manager(&dir, true, runner.clone(), Some(Some(script.clone())), None);
    let res = manager.repair().await.unwrap();
    assert_eq!(res["ok"], true);
    assert_eq!(res["estado"]["paquete"], "OpenWave_pkg");
    let calls = runner.calls();
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0].timeout, Duration::from_secs(180));
    let comando = &calls[0].args[calls[0].args.len() - 1];
    assert!(comando.contains("-Verb RunAs"));
    assert!(comando.contains("-Mode Register"));
    assert!(comando.contains(&script.to_string_lossy().to_string()));
    assert_eq!(calls[1].timeout, Duration::from_secs(10));
}

#[tokio::test]
async fn reparar_casos_de_error_uac_timeout_y_termina_sin_registrar() {
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("openwave-identity-ca.ps1");
    std::fs::write(&script, "# fake").unwrap();

    let cancelado = Ok(CommandOutput {
        returncode: 1,
        stdout: String::new(),
        stderr: "The operation was canceled by the user.".to_string(),
    });
    let runner = MockRunner::new(vec![cancelado]);
    let manager = build_manager(&dir, true, runner, Some(Some(script.clone())), None);
    let res = manager.repair().await.unwrap();
    assert_eq!(res["ok"], false);
    assert!(res["error"].as_str().unwrap().contains("cancelada"));

    let runner2 = MockRunner::new(vec![Err(RunnerError::Timeout)]);
    let manager2 = build_manager(&dir, true, runner2, Some(Some(script.clone())), None);
    let res = manager2.repair().await.unwrap();
    assert_eq!(res["ok"], false);
    assert!(res["error"].as_str().unwrap().contains("tardó demasiado"));

    let runner3 = MockRunner::new(vec![Err(RunnerError::Spawn("sin binario".to_string()))]);
    let manager3 = build_manager(&dir, true, runner3, Some(Some(script.clone())), None);
    let res = manager3.repair().await.unwrap();
    assert_eq!(res["ok"], false);
    assert!(res["error"]
        .as_str()
        .unwrap()
        .contains("No se pudo ejecutar la reparación"));

    let fallo = Ok(CommandOutput {
        returncode: 1,
        stdout: String::new(),
        stderr: "otro error".to_string(),
    });
    let runner4 = MockRunner::new(vec![fallo]);
    let manager4 = build_manager(&dir, true, runner4, Some(Some(script.clone())), None);
    let res = manager4.repair().await.unwrap();
    assert_eq!(res["ok"], false);
    assert!(res["error"]
        .as_str()
        .unwrap()
        .contains("openwave-identity.log"));

    let runner5 = MockRunner::new(vec![ok_proc(""), ok_proc("")]);
    let manager5 = build_manager(&dir, true, runner5, Some(Some(script)), None);
    let res = manager5.repair().await.unwrap();
    assert_eq!(res["ok"], false);
    assert!(res["error"]
        .as_str()
        .unwrap()
        .contains("sigue sin registrarse"));
    assert_eq!(res["estado"]["registrada"], false);
}

#[tokio::test]
async fn ruta_identidad_usa_el_servicio_inyectado() {
    let dir = tempfile::tempdir().unwrap();
    let runner = MockRunner::new(vec![ok_proc("OpenWave_ruta\n")]);
    let manager = Arc::new(build_manager(&dir, true, runner, None, None));
    let config = AppConfig::for_test_dir(dir.path().to_path_buf(), 8765);
    let state = AppState::builder(config)
        .with_identity(manager)
        .build()
        .unwrap();
    let router = openwave_backend::build_router(state);
    let (status, _, body) = common::send(
        &router,
        axum::http::Method::GET,
        "/settings/identity",
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let data = json_body(&body);
    assert_eq!(data["soportado"], true);
    assert_eq!(data["registrada"], true);
    assert_eq!(data["paquete"], "OpenWave_ruta");
}
