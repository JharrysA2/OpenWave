//! Logging de la aplicación: consola + fichero rotativo (1 MB, 3 backups).
//!
//! El fichero vive en `OPENWAVE_LOG_FILE` o, por defecto, en
//! `<DATA_DIR>/openwave.log`. La rotación replica
//! `logging.handlers.RotatingFileHandler(maxBytes=1_000_000, backupCount=3)`.

use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use tracing_subscriber::fmt::MakeWriter;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::EnvFilter;

use crate::config::AppConfig;

pub const LOG_MAX_BYTES: u64 = 1_000_000;
pub const LOG_BACKUPS: usize = 3;

fn backup_path(path: &Path, index: usize) -> PathBuf {
    let mut os: OsString = path.as_os_str().to_os_string();
    os.push(format!(".{index}"));
    PathBuf::from(os)
}

/// Escritor síncrono con rotación por tamaño.
///
/// Se usa directamente en tests y detrás de `tracing-subscriber` en la app.
pub struct RotatingFile {
    path: PathBuf,
    max_bytes: u64,
    backups: usize,
    file: Option<File>,
    size: u64,
}

impl RotatingFile {
    pub fn new(path: &Path, max_bytes: u64, backups: usize) -> io::Result<Self> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }
        let file = OpenOptions::new().create(true).append(true).open(path)?;
        let size = file.metadata().map(|m| m.len()).unwrap_or(0);
        Ok(Self {
            path: path.to_path_buf(),
            max_bytes: max_bytes.max(1),
            backups,
            file: Some(file),
            size,
        })
    }

    fn rotate(&mut self) -> io::Result<()> {
        // Cerrar el descriptor actual antes de renombrar (obligatorio en Windows).
        drop(self.file.take());

        if self.backups == 0 {
            let _ = fs::remove_file(&self.path);
        } else {
            let oldest = backup_path(&self.path, self.backups);
            let _ = fs::remove_file(&oldest);
            for i in (1..self.backups).rev() {
                let from = backup_path(&self.path, i);
                let to = backup_path(&self.path, i + 1);
                if from.exists() {
                    let _ = fs::remove_file(&to);
                    let _ = fs::rename(&from, &to);
                }
            }
            let first = backup_path(&self.path, 1);
            if self.path.exists() {
                let _ = fs::remove_file(&first);
                let _ = fs::rename(&self.path, &first);
            }
        }

        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)?;
        self.file = Some(file);
        self.size = 0;
        Ok(())
    }

    fn write_bytes(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        // Si el mensaje nuevo haría superar el tope, rota ANTES de escribirlo.
        if self.size >= self.max_bytes || self.size + buf.len() as u64 > self.max_bytes {
            if self.size > 0 {
                self.rotate()?;
            }
        }
        let file = self
            .file
            .as_mut()
            .ok_or_else(|| io::Error::new(io::ErrorKind::Other, "log cerrado"))?;
        file.write_all(buf)?;
        self.size = self.size.saturating_add(buf.len() as u64);
        Ok(buf.len())
    }
}

impl Write for RotatingFile {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.write_bytes(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        match self.file.as_mut() {
            Some(file) => file.flush(),
            None => Ok(()),
        }
    }
}

/// Clon ligero del fichero rotativo para `tracing_subscriber::MakeWriter`.
#[derive(Clone)]
pub struct RotatingWriter {
    inner: Arc<Mutex<RotatingFile>>,
}

impl RotatingWriter {
    pub fn new(writer: RotatingFile) -> Self {
        Self {
            inner: Arc::new(Mutex::new(writer)),
        }
    }

    /// Ruta del fichero que escribe este writer.
    pub fn path(&self) -> PathBuf {
        self.inner
            .lock()
            .map(|w| w.path.clone())
            .unwrap_or_default()
    }
}

impl Write for RotatingWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let mut guard = self
            .inner
            .lock()
            .map_err(|_| io::Error::new(io::ErrorKind::Other, "log envenenado"))?;
        guard.write_bytes(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        let mut guard = self
            .inner
            .lock()
            .map_err(|_| io::Error::new(io::ErrorKind::Other, "log envenenado"))?;
        guard.flush()
    }
}

impl<'a> MakeWriter<'a> for RotatingWriter {
    type Writer = RotatingWriter;

    fn make_writer(&'a self) -> Self::Writer {
        self.clone()
    }
}

/// Instalar el subscriber global (consola + fichero rotativo).
///
/// Si ya hay un subscriber global (tests que llaman varias veces), se
/// devuelve `Ok(())` sin error: el logging es diagnóstico, nunca debe tumbar
/// el arranque.
pub fn init_logging(config: &AppConfig) -> Result<PathBuf, String> {
    let rotating = RotatingFile::new(&config.log_file, LOG_MAX_BYTES, LOG_BACKUPS)
        .map_err(|e| format!("no se pudo abrir el log {}: {e}", config.log_file.display()))?;
    let writer = RotatingWriter::new(rotating);
    let log_path = writer.path();

    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    let consola = tracing_subscriber::fmt::layer()
        .with_writer(io::stdout)
        .with_ansi(false)
        .with_target(true);
    let fichero = tracing_subscriber::fmt::layer()
        .with_writer(writer)
        .with_ansi(false)
        .with_target(true);

    let resultado = tracing_subscriber::registry()
        .with(filter)
        .with(consola)
        .with(fichero)
        .try_init();
    if let Err(err) = resultado {
        // Un subscriber ya instalado (p. ej. tests) no es un fallo real.
        let texto = err.to_string().to_lowercase();
        if !texto.contains("subscriber") && !texto.contains("global") {
            return Err(format!("no se pudo inicializar el logging: {err}"));
        }
    }
    Ok(log_path)
}
