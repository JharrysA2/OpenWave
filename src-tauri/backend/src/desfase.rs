//! Medición de desfase entre videoclip y canción (Ola B). Stub compilable.

use std::path::Path;
use std::sync::Arc;

use async_trait::async_trait;

use crate::contracts::DesfaseService;
use crate::security::{ApiResult, AppError};
use crate::state::ServiceRegistry;

fn no_impl<T>(op: &str) -> ApiResult<T> {
    Err(AppError::unimplemented(format!("desfase.{op}")))
}

/// Medidor de desfase (de momento stub).
pub struct DesfaseMeasurer {
    #[allow(dead_code)]
    pub(crate) deps: Arc<ServiceRegistry>,
}

impl DesfaseMeasurer {
    pub fn new(deps: Arc<ServiceRegistry>) -> Self {
        Self { deps }
    }
}

#[async_trait]
impl DesfaseService for DesfaseMeasurer {
    async fn measure(
        &self,
        _video_path: &Path,
        _song_path: &Path,
        _ffmpeg: &str,
    ) -> ApiResult<Option<f64>> {
        no_impl("measure")
    }

    fn offset_from_envelopes(&self, _video: &[f64], _song: &[f64]) -> ApiResult<Option<f64>> {
        no_impl("offset_from_envelopes")
    }
}
