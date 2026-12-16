//! Integración de bajo nivel con yt-dlp (Ola B). Stub compilable.

use std::sync::Arc;

use async_trait::async_trait;
use serde_json::Value;

use crate::contracts::{ResolvedStream, YtdlpService};
use crate::security::{ApiResult, AppError};
use crate::state::ServiceRegistry;

fn no_impl<T>(op: &str) -> ApiResult<T> {
    Err(AppError::unimplemented(format!("ytdlp.{op}")))
}

/// Cliente yt-dlp (de momento stub).
pub struct YtdlpClient {
    #[allow(dead_code)]
    pub(crate) deps: Arc<ServiceRegistry>,
}

impl YtdlpClient {
    pub fn new(deps: Arc<ServiceRegistry>) -> Self {
        Self { deps }
    }
}

#[async_trait]
impl YtdlpService for YtdlpClient {
    async fn resolve_audio_url(
        &self,
        _video_id: &str,
        _quality: &str,
        _force_refresh: bool,
    ) -> ApiResult<ResolvedStream> {
        no_impl("resolve_audio_url")
    }
    async fn extract_info(&self, _url: &str) -> ApiResult<Value> {
        no_impl("extract_info")
    }
}
