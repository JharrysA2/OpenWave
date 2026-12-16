use std::path::Path;
use std::sync::Arc;

use async_trait::async_trait;
use openwave_backend::config::AppConfig;
use openwave_backend::contracts::DesfaseService;
use openwave_backend::desfase::{
    desfase_por_envolventes, envolvente, DesfaseMeasurer, PcmExtractor,
};
use openwave_backend::security::{ApiResult, AppError};
use openwave_backend::state::ServiceRegistry;

fn env_aleatoria(n: usize, semilla: u64) -> Vec<f64> {
    let mut estado = semilla
        .wrapping_mul(2862933555777941757)
        .wrapping_add(3037000493);
    (0..n)
        .map(|_| {
            estado = estado
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let r = ((estado >> 33) as f64) / (u32::MAX as f64);
            1.0 + r * 99.0
        })
        .collect()
}

fn pcm_de(envolvente: &[f64]) -> Vec<u8> {
    let mut out = Vec::with_capacity(envolvente.len() * 800 * 2);
    for &valor in envolvente {
        let muestra = valor.round() as i16;
        for _ in 0..800 {
            out.extend_from_slice(&muestra.to_le_bytes());
        }
    }
    out
}

struct ExtractorMock {
    video: Vec<u8>,
    cancion: Vec<u8>,
    error: Option<String>,
}

#[async_trait]
impl PcmExtractor for ExtractorMock {
    async fn extract(&self, path: &Path, _ffmpeg: &str) -> ApiResult<Vec<u8>> {
        if let Some(err) = &self.error {
            return Err(AppError::internal(err.clone()));
        }
        if path.to_string_lossy().contains("cancion") {
            Ok(self.cancion.clone())
        } else {
            Ok(self.video.clone())
        }
    }
}

fn registry() -> (tempfile::TempDir, Arc<ServiceRegistry>) {
    let dir = tempfile::tempdir().unwrap();
    let config = Arc::new(AppConfig::for_test_dir(dir.path().to_path_buf(), 8765));
    let http = reqwest::Client::new();
    let reg = Arc::new(ServiceRegistry::new(config, http.clone(), http));
    (dir, reg)
}

fn medidor(extractor: Arc<dyn PcmExtractor>) -> (tempfile::TempDir, DesfaseMeasurer) {
    let (dir, reg) = registry();
    (dir, DesfaseMeasurer::with_extractor(reg, extractor))
}

#[test]
fn envolvente_rms_y_tramo_incompleto() {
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
fn busca_la_intro_y_discrimina_ambiguedades() {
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
    assert_eq!(
        desfase_por_envolventes(&env_aleatoria(50, 1), &env_aleatoria(5, 2)),
        None
    );
    assert_eq!(
        desfase_por_envolventes(&vec![1.0; 100], &vec![5.0; 100]),
        None
    );

    // Patrón repetido con dos inicios casi idénticos: ambiguo -> None.
    let patron = env_aleatoria(20, 11);
    let base: Vec<f64> = (0..100).map(|i| patron[i % 20]).collect();
    let mut video = base[..20].iter().map(|v| v * 1.05).collect::<Vec<_>>();
    video.extend_from_slice(&base);
    assert_eq!(desfase_por_envolventes(&video, &base), None);
}

#[test]
fn master_distinto_da_desfase_no_ambiguo() {
    let mut estado: u64 = 3;
    let mut siguiente = || {
        estado = estado
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        1.0 + (((estado >> 33) as f64) / (u32::MAX as f64)) * 99.0
    };
    let bruto: Vec<f64> = (0..120).map(|_| siguiente()).collect();
    let cancion: Vec<f64> = (0..100)
        .map(|i| bruto[i..i + 20].iter().sum::<f64>() / 20.0)
        .collect();
    let mut video: Vec<f64> = vec![50.0; 25];
    video.extend(
        cancion
            .iter()
            .map(|&c| c * (0.9 + 0.2 * siguiente() / 100.0)),
    );
    let offset = desfase_por_envolventes(&video, &cancion).expect("desfase");
    assert!((offset - 2.5).abs() <= 0.6, "offset={offset}");
}

#[tokio::test]
async fn measure_decodifica_y_compara_con_extractor_falso() {
    let base: Vec<f64> = env_aleatoria(100, 7)
        .into_iter()
        .map(|v| v.round())
        .collect();
    let mut env_video = vec![0.0; 45];
    env_video.extend_from_slice(&base);
    let extractor = Arc::new(ExtractorMock {
        video: pcm_de(&env_video),
        cancion: pcm_de(&base),
        error: None,
    });
    let (_dir, medidor) = medidor(extractor);
    let offset = medidor
        .measure(Path::new("clip.mp4"), Path::new("cancion.m4a"), "ffmpeg")
        .await
        .unwrap();
    assert!((offset.unwrap() - 4.5).abs() < 1e-6);

    // El método puro del trait coincide.
    let offset_env = medidor.offset_from_envelopes(&env_video, &base).unwrap();
    assert!((offset_env.unwrap() - 4.5).abs() < 1e-6);
}

#[tokio::test]
async fn fallo_de_decodificacion_se_propaga() {
    let extractor = Arc::new(ExtractorMock {
        video: Vec::new(),
        cancion: Vec::new(),
        error: Some("ffmpeg reventado".to_string()),
    });
    let (_dir, medidor) = medidor(extractor);
    let resultado = medidor
        .measure(Path::new("clip.mp4"), Path::new("cancion.m4a"), "ffmpeg")
        .await;
    assert!(resultado.is_err());
}
