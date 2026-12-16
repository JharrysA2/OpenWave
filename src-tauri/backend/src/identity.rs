//! Identidad de paquete sparse de Windows.
//!
//! El MSI registra un paquete sparse (`OpenWave`) para que el Administrador de
//! tareas agrupe la app y sus procesos WebView2. La consulta usa PowerShell
//! (`Get-AppxPackage`), con caché de 30 s, timeout y sin consola visible. En
//! Linux/macOS se declara «no soportado» y no ejecuta nada.

use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Arc;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use serde_json::{json, Value};

use crate::contracts::IdentityService;
use crate::security::ApiResult;
use crate::state::ServiceRegistry;

/// TTL de la caché del estado de identidad.
pub const CACHE_TTL: Duration = Duration::from_secs(30);
/// Timeout de la consulta de estado.
pub const STATUS_TIMEOUT: Duration = Duration::from_secs(10);
/// Timeout de la reparación (incluye la ventana de UAC).
pub const REPAIR_TIMEOUT: Duration = Duration::from_secs(180);

/// Comando mínimo: el nombre del paquete es el mismo que usa el script del MSI.
const PS_ESTADO: &str = "$p = Get-AppxPackage -Name OpenWave -ErrorAction SilentlyContinue | \
Select-Object -First 1; \
if ($p) { $p.PackageFamilyName }";

/// Resultado de ejecutar PowerShell.
#[derive(Clone, Debug, Default)]
pub struct CommandOutput {
    pub returncode: i32,
    pub stdout: String,
    pub stderr: String,
}

/// Error al lanzar/esperar el proceso.
#[derive(Clone, Debug)]
pub enum RunnerError {
    Timeout,
    Spawn(String),
}

impl std::fmt::Display for RunnerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RunnerError::Timeout => f.write_str("tiempo de espera agotado"),
            RunnerError::Spawn(msg) => f.write_str(msg),
        }
    }
}

/// Hook inyectable para ejecutar PowerShell (mock en tests).
#[async_trait]
pub trait PowerShellRunner: Send + Sync {
    async fn run(
        &self,
        program: &str,
        args: &[String],
        timeout: Duration,
    ) -> Result<CommandOutput, RunnerError>;
}

/// Ejecutor real con `tokio::process::Command`, sin ventana de consola.
#[derive(Default)]
pub struct TokioPowerShellRunner;

#[async_trait]
impl PowerShellRunner for TokioPowerShellRunner {
    async fn run(
        &self,
        program: &str,
        args: &[String],
        timeout: Duration,
    ) -> Result<CommandOutput, RunnerError> {
        let mut cmd = tokio::process::Command::new(program);
        cmd.args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        #[cfg(windows)]
        {
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        let child = cmd
            .spawn()
            .map_err(|err| RunnerError::Spawn(err.to_string()))?;
        match tokio::time::timeout(timeout, child.wait_with_output()).await {
            Ok(Ok(output)) => Ok(CommandOutput {
                returncode: output.status.code().unwrap_or(-1),
                stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
                stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
            }),
            Ok(Err(err)) => Err(RunnerError::Spawn(err.to_string())),
            Err(_) => Err(RunnerError::Timeout),
        }
    }
}

enum ScriptMode {
    Auto,
    Fixed(Option<PathBuf>),
}

/// Gestor de identidad del paquete sparse.
pub struct IdentityManager {
    #[allow(dead_code)]
    pub(crate) deps: Arc<ServiceRegistry>,
    supported: bool,
    runner: Arc<dyn PowerShellRunner>,
    ttl: Duration,
    cache: tokio::sync::Mutex<Option<(Instant, Value)>>,
    script_mode: ScriptMode,
}

impl IdentityManager {
    pub fn new(deps: Arc<ServiceRegistry>) -> Self {
        Self {
            deps,
            supported: cfg!(target_os = "windows"),
            runner: Arc::new(TokioPowerShellRunner),
            ttl: CACHE_TTL,
            cache: tokio::sync::Mutex::new(None),
            script_mode: ScriptMode::Auto,
        }
    }

    /// Forzar si el entorno se considera Windows (útil en tests).
    pub fn with_platform(mut self, supported: bool) -> Self {
        self.supported = supported;
        self
    }

    /// Inyectar un ejecutor de PowerShell (mock en tests).
    pub fn with_runner(mut self, runner: Arc<dyn PowerShellRunner>) -> Self {
        self.runner = runner;
        self
    }

    /// Cambiar el TTL de la caché de estado.
    pub fn with_ttl(mut self, ttl: Duration) -> Self {
        self.ttl = ttl;
        self
    }

    /// Fijar la ruta del script de reparación (`None` simula ausencia).
    pub fn with_script_path(mut self, script: Option<PathBuf>) -> Self {
        self.script_mode = ScriptMode::Fixed(script);
        self
    }

    fn resolve_script(&self) -> Option<PathBuf> {
        match &self.script_mode {
            ScriptMode::Fixed(script) => script.clone(),
            ScriptMode::Auto => {
                let base = &self.deps.config.base_dir;
                let mut candidatos = vec![
                    base.join("openwave-identity-ca.ps1"),
                    base.join("packaging")
                        .join("appx")
                        .join("openwave-identity-ca.ps1"),
                ];
                if let Some(parent) = base.parent() {
                    candidatos.push(parent.join("openwave-identity-ca.ps1"));
                    candidatos.push(
                        parent
                            .join("packaging")
                            .join("appx")
                            .join("openwave-identity-ca.ps1"),
                    );
                }
                if let Ok(cwd) = std::env::current_dir() {
                    candidatos.push(cwd.join("openwave-identity-ca.ps1"));
                    candidatos.push(
                        cwd.join("packaging")
                            .join("appx")
                            .join("openwave-identity-ca.ps1"),
                    );
                    candidatos.push(
                        cwd.join("..")
                            .join("..")
                            .join("packaging")
                            .join("appx")
                            .join("openwave-identity-ca.ps1"),
                    );
                }
                candidatos.into_iter().find(|p| p.is_file())
            }
        }
    }

    async fn consultar(&self) -> Value {
        let args = vec![
            "-NoProfile".to_string(),
            "-NonInteractive".to_string(),
            "-ExecutionPolicy".to_string(),
            "Bypass".to_string(),
            "-Command".to_string(),
            PS_ESTADO.to_string(),
        ];
        let proc = match self
            .runner
            .run("powershell.exe", &args, STATUS_TIMEOUT)
            .await
        {
            Ok(proc) => proc,
            Err(err) => {
                tracing::warn!("identidad: no se pudo consultar: {err}");
                return json!({
                    "soportado": true,
                    "registrada": null,
                    "paquete": null,
                    "error": "No se pudo consultar la identidad de Windows.",
                });
            }
        };

        let familia = proc
            .stdout
            .trim()
            .lines()
            .next()
            .unwrap_or("")
            .trim()
            .to_string();
        if proc.returncode != 0 {
            let detalle: String = proc
                .stderr
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .chars()
                .take(200)
                .collect();
            tracing::warn!("identidad: PowerShell fallo: {detalle}");
            let error = if detalle.is_empty() {
                "No se pudo consultar la identidad.".to_string()
            } else {
                detalle
            };
            json!({
                "soportado": true,
                "registrada": null,
                "paquete": null,
                "error": error,
            })
        } else {
            let registrada = !familia.is_empty();
            json!({
                "soportado": true,
                "registrada": registrada,
                "paquete": if familia.is_empty() { Value::Null } else { Value::String(familia) },
            })
        }
    }
}

#[async_trait]
impl IdentityService for IdentityManager {
    async fn status(&self, force: bool) -> ApiResult<Value> {
        if !self.supported {
            return Ok(json!({
                "soportado": false,
                "registrada": null,
                "paquete": null,
            }));
        }
        let mut guard = self.cache.lock().await;
        if !force {
            if let Some((creado, datos)) = guard.as_ref() {
                if creado.elapsed() < self.ttl {
                    return Ok(datos.clone());
                }
            }
        }
        let datos = self.consultar().await;
        *guard = Some((Instant::now(), datos.clone()));
        Ok(datos)
    }

    async fn repair(&self) -> ApiResult<Value> {
        if !self.supported {
            return Ok(json!({
                "ok": false,
                "error": "Solo disponible en Windows.",
            }));
        }
        let Some(script) = self.resolve_script() else {
            return Ok(json!({
                "ok": false,
                "error": "No se encontró openwave-identity-ca.ps1 en la instalación.",
            }));
        };
        let ruta = script.to_string_lossy().replace('\'', "''");
        let comando = format!(
            "$ErrorActionPreference = 'Stop'; $script = '{ruta}'; \
             $argList = '-NoProfile -ExecutionPolicy Bypass -NonInteractive \
             -File \"' + $script + '\" -Mode Register'; \
             $p = Start-Process -FilePath 'powershell.exe' -Verb RunAs -PassThru \
             -Wait -ArgumentList $argList; exit $p.ExitCode"
        );
        let args = vec![
            "-NoProfile".to_string(),
            "-NonInteractive".to_string(),
            "-ExecutionPolicy".to_string(),
            "Bypass".to_string(),
            "-Command".to_string(),
            comando,
        ];
        let proc = match self
            .runner
            .run("powershell.exe", &args, REPAIR_TIMEOUT)
            .await
        {
            Ok(proc) => proc,
            Err(RunnerError::Timeout) => {
                return Ok(json!({
                    "ok": false,
                    "error": "La reparación tardó demasiado. Revisa si quedó una ventana de UAC abierta.",
                }));
            }
            Err(err) => {
                tracing::warn!("identidad: no se pudo reparar: {err}");
                return Ok(json!({
                    "ok": false,
                    "error": format!("No se pudo ejecutar la reparación: {err}"),
                }));
            }
        };
        if proc.returncode != 0 {
            let detalle: String = format!("{} {}", proc.stderr, proc.stdout)
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            if detalle.to_lowercase().contains("cancel") {
                return Ok(json!({
                    "ok": false,
                    "error": "Reparación cancelada en la ventana de UAC.",
                }));
            }
            tracing::warn!(
                "identidad: reparación fallo ({}): {detalle}",
                proc.returncode
            );
            return Ok(json!({
                "ok": false,
                "error": "La reparación falló. Revisa openwave-identity.log en ProgramData.",
            }));
        }
        let estado = self.status(true).await?;
        if estado.get("registrada").and_then(Value::as_bool) == Some(true) {
            tracing::info!(
                "identidad: reparada ({})",
                estado.get("paquete").and_then(|v| v.as_str()).unwrap_or("")
            );
            Ok(json!({ "ok": true, "estado": estado }))
        } else {
            Ok(json!({
                "ok": false,
                "error": "El script terminó pero el paquete sigue sin registrarse. \
                          Revisa openwave-identity.log en ProgramData.",
                "estado": estado,
            }))
        }
    }
}
