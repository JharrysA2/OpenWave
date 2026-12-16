//! Medición de desfase entre el videoclip y la canción.
//!
//! Muchos videoclips oficiales llevan una intro (o un outro) que la versión
//! publicada de la canción no tiene: el vídeo dura más y, si se pone «a la par»
//! del audio de la app, se ve desfasado respecto a lo que suena. Ese desfase se
//! mide aquí comparando las DOS pistas por su sonoridad: la canción se busca
//! dentro del vídeo y la posición en la que encaja es el desfase.
//!
//! La comparación de envolventes es pura (no toca disco ni red), así que se
//! puede probar sin audio real; decodificar (ffmpeg) y descargar (yt-dlp) viven
//! fuera.
//!
//! ## Integración
//!
//! El constructor concreto es [`DesfaseMeasurer::new`] y la operación pública
//! principal es [`DesfaseService::measure`]. Para pruebas sin procesos se puede
//! inyectar un [`PcmExtractor`] con [`DesfaseMeasurer::with_extractor`].

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use tokio::process::Command;

use crate::contracts::DesfaseService;
use crate::security::{ApiResult, AppError};
use crate::state::ServiceRegistry;

/// Resolución de la envolvente de sonoridad (s): 100 ms alinea de sobra un
/// fondo; más fino multiplica el coste de la búsqueda sin mejorar lo que se ve.
pub const FRAME: f64 = 0.1;
/// Muestras por segundo del PCM intermedio (mono).
pub const HZ: u32 = 8000;
/// Correlación mínima para dar el desfase por válido (global).
pub const CORR_MINIMA: f64 = 0.75;
/// Separación mínima (s) entre el pico principal y el segundo pico para
/// descartar ambigüedad (repeticiones/estrofas). 2 s es razonable.
pub const MARGEN_PICOS: f64 = 2.0;
/// Cuánto puede bajar la correlación del segundo pico respecto al mejor para
/// seguir considerándolo un empate.
pub const MARGEN_CORR: f64 = 0.05;
/// Búsqueda de desfase entre -120 s y +120 s (tope de seguridad).
pub const BUSQUEDA_MAX_S: f64 = 120.0;

/// Extractora de PCM s16le mono a 8 kHz a partir de un fichero de audio/vídeo.
#[async_trait]
pub trait PcmExtractor: Send + Sync {
    async fn extract(&self, path: &Path, ffmpeg: &str) -> ApiResult<Vec<u8>>;
}

/// Extractora real: invoca `ffmpeg` como subproceso (sin shell).
pub struct FfmpegPcmExtractor;

#[async_trait]
impl PcmExtractor for FfmpegPcmExtractor {
    async fn extract(&self, path: &Path, ffmpeg: &str) -> ApiResult<Vec<u8>> {
        let mut cmd = Command::new(ffmpeg);
        cmd.arg("-v")
            .arg("error")
            .arg("-i")
            .arg(path)
            .arg("-vn")
            .arg("-ac")
            .arg("1")
            .arg("-ar")
            .arg(HZ.to_string())
            .arg("-f")
            .arg("s16le")
            .arg("-")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true);
        let child = cmd.spawn().map_err(|e| {
            tracing::warn!("desfase: no se pudo ejecutar ffmpeg: {e}");
            AppError::internal(format!("No se pudo ejecutar ffmpeg: {e}"))
        })?;
        let salida = tokio::time::timeout(Duration::from_secs(180), child.wait_with_output())
            .await
            .map_err(|_| {
                tracing::warn!("desfase: ffmpeg agotó el tiempo de espera");
                AppError::internal("ffmpeg agotó el tiempo de espera al extraer el audio")
            })?
            .map_err(|e| AppError::internal(format!("No se pudo leer la salida de ffmpeg: {e}")))?;
        if !salida.status.success() {
            let stderr = String::from_utf8_lossy(&salida.stderr);
            let resumen: String = stderr
                .lines()
                .rev()
                .take(3)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect::<Vec<_>>()
                .join(" ");
            return Err(AppError::internal(format!(
                "No se pudo decodificar el audio con ffmpeg: {}",
                resumen.trim()
            )));
        }
        Ok(salida.stdout)
    }
}

/// Medidor de desfase.
pub struct DesfaseMeasurer {
    #[allow(dead_code)]
    pub(crate) deps: Arc<ServiceRegistry>,
    extractor: Arc<dyn PcmExtractor>,
}

impl DesfaseMeasurer {
    /// Constructor concreto usado por `state.rs`.
    pub fn new(deps: Arc<ServiceRegistry>) -> Self {
        Self {
            deps,
            extractor: Arc::new(FfmpegPcmExtractor),
        }
    }

    /// Variante para pruebas: sustituye la extracción con ffmpeg por un mock.
    pub fn with_extractor(deps: Arc<ServiceRegistry>, extractor: Arc<dyn PcmExtractor>) -> Self {
        Self { deps, extractor }
    }
}

#[async_trait]
impl DesfaseService for DesfaseMeasurer {
    async fn measure(
        &self,
        video_path: &Path,
        song_path: &Path,
        ffmpeg: &str,
    ) -> ApiResult<Option<f64>> {
        let pcm_video = self.extractor.extract(video_path, ffmpeg).await?;
        let pcm_cancion = self.extractor.extract(song_path, ffmpeg).await?;
        let env_video = envolvente(&pcm_video);
        let env_cancion = envolvente(&pcm_cancion);
        Ok(desfase_por_envolventes(&env_video, &env_cancion))
    }

    fn offset_from_envelopes(&self, video: &[f64], song: &[f64]) -> ApiResult<Option<f64>> {
        Ok(desfase_por_envolventes(video, song))
    }
}

/// Sonoridad (RMS) por tramos de `FRAME` s de un PCM s16le mono.
pub fn envolvente(pcm: &[u8]) -> Vec<f64> {
    let mut muestras = Vec::with_capacity(pcm.len() / 2);
    let completo = pcm.len() - (pcm.len() % 2);
    for par in pcm[..completo].chunks_exact(2) {
        muestras.push(i16::from_le_bytes([par[0], par[1]]));
    }
    let paso = (HZ as f64 * FRAME) as usize;
    if paso == 0 {
        return Vec::new();
    }
    let mut env = Vec::new();
    let mut i = 0;
    while i + paso <= muestras.len() {
        let mut suma = 0.0f64;
        for &v in &muestras[i..i + paso] {
            let v = v as f64;
            suma += v * v;
        }
        env.push((suma / paso as f64).sqrt());
        i += paso;
    }
    env
}

/// Desfase (s) de la canción dentro del vídeo, o `None` si no se puede.
///
/// Positivo = el vídeo lleva contenido de más ANTES de la canción (una intro),
/// así que el vídeo hay que arrancarlo ese tiempo por delante del audio.
///
/// Un vídeo más corto que la canción no puede llevar la canción entera dentro
/// (no hay dónde buscarla), pero sí empieza con ella: se usa alineado por el
/// principio (desfase 0) en vez de descartarlo.
pub fn desfase_por_envolventes(video: &[f64], cancion: &[f64]) -> Option<f64> {
    let lv = video.len();
    let lc = cancion.len();
    if lc < 10 {
        return None;
    }
    if lv < lc {
        tracing::info!(
            "desfase: vídeo más corto que la canción ({:.0}s < {:.0}s): se usa alineado",
            lv as f64 * FRAME,
            lc as f64 * FRAME
        );
        return Some(0.0);
    }
    let mut pref1 = vec![0.0f64; lv + 1];
    let mut pref2 = vec![0.0f64; lv + 1];
    for (i, &x) in video.iter().enumerate() {
        pref1[i + 1] = pref1[i] + x;
        pref2[i + 1] = pref2[i] + x * x;
    }
    let suma_c: f64 = cancion.iter().sum();
    let media_c = suma_c / lc as f64;
    let var_c: f64 = cancion.iter().map(|x| (x - media_c) * (x - media_c)).sum();
    if var_c <= 0.0 {
        return None;
    }
    let mut mejor_pos: i64 = -10_000;
    let mut mejor_corr = -10.0f64;
    let mut segundo_pos: i64 = -10_000;
    let mut segundo_corr = -10.0f64;
    let margen = (MARGEN_PICOS / FRAME) as i64;
    let max_pasos = (BUSQUEDA_MAX_S / FRAME) as i64;
    for pos in -max_pasos..=max_pasos {
        if pos < 0 {
            continue;
        }
        if pos > (lv - lc) as i64 {
            break;
        }
        let pos_usize = pos as usize;
        let sb = pref1[pos_usize + lc] - pref1[pos_usize];
        let sb2 = pref2[pos_usize + lc] - pref2[pos_usize];
        let media_v = sb / lc as f64;
        let var_v = sb2 - lc as f64 * media_v * media_v;
        if var_v <= 0.0 {
            continue;
        }
        let mut num = 0.0f64;
        for (i, c_i) in cancion.iter().enumerate() {
            let v_i = video[pos_usize + i];
            num += (c_i - media_c) * (v_i - media_v);
        }
        let corr = num / (var_c * var_v).sqrt();
        if corr > mejor_corr {
            segundo_pos = mejor_pos;
            segundo_corr = mejor_corr;
            mejor_pos = pos;
            mejor_corr = corr;
        } else if corr > segundo_corr && (pos - mejor_pos).abs() > margen {
            segundo_pos = pos;
            segundo_corr = corr;
        }
    }
    if mejor_pos < 0 || mejor_corr < CORR_MINIMA {
        return None;
    }
    if segundo_pos >= 0 && segundo_corr >= mejor_corr - MARGEN_CORR {
        tracing::warn!(
            "desfase: pico ambiguo ({:.2} s corr {:.2} / {:.2} s corr {:.2})",
            mejor_pos as f64 * FRAME,
            mejor_corr,
            segundo_pos as f64 * FRAME,
            segundo_corr
        );
        return None;
    }
    let offset = ((mejor_pos as f64 * FRAME) * 100.0).round() / 100.0;
    tracing::info!(
        "desfase: detectado {:.2} s (correlación {:.2})",
        offset,
        mejor_corr
    );
    Some(offset)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env_aleatoria(n: usize, semilla: u64) -> Vec<f64> {
        let mut estado = semilla;
        (0..n)
            .map(|_| {
                estado = estado.wrapping_mul(6364136223846793005).wrapping_add(1);
                let r = ((estado >> 33) as f64) / (u32::MAX as f64);
                1.0 + r * 99.0
            })
            .collect()
    }

    #[test]
    fn rms_de_un_tramo_ignora_el_incompleto() {
        let mut pcm = Vec::new();
        for _ in 0..800 {
            pcm.extend_from_slice(&1000i16.to_le_bytes());
        }
        let env = envolvente(&pcm);
        assert_eq!(env.len(), 1);
        assert!((env[0] - 1000.0).abs() < 1e-9);

        let mut pcm = Vec::new();
        for _ in 0..1200 {
            pcm.extend_from_slice(&500i16.to_le_bytes());
        }
        let env = envolvente(&pcm);
        assert_eq!(env.len(), 1);
        assert!((env[0] - 500.0).abs() < 1e-9);
    }

    #[test]
    fn encuentra_la_intro_y_el_video_corto() {
        let cancion = env_aleatoria(100, 7);
        let mut video = vec![0.5; 45];
        video.extend_from_slice(&cancion);
        let offset = desfase_por_envolventes(&video, &cancion).unwrap();
        assert!((offset - 4.5).abs() < 1e-6);

        assert_eq!(desfase_por_envolventes(&cancion, &cancion), Some(0.0));
        assert_eq!(desfase_por_envolventes(&cancion[..60], &cancion), Some(0.0));
        assert_eq!(
            desfase_por_envolventes(&env_aleatoria(100, 1), &env_aleatoria(100, 2)),
            None
        );
    }
}
