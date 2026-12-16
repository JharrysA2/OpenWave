//! Streaming de audio (Ola B). Stub compilable con error controlado.

use std::path::PathBuf;
use std::sync::Arc;

use async_trait::async_trait;

use crate::contracts::{ByteStream, ResolvedStream, StreamingService, UpstreamRange};
use crate::security::{ApiResult, AppError};
use crate::state::ServiceRegistry;

/// Extension del M4A re-codificado a ~64 kb/s.
pub const LOWQ_EXT: &str = ".64k.m4a";

/// Normaliza `quality` con whitelist (`low`/`standard`/`high`).
pub fn sanitize_quality(quality: &str) -> &str {
    match quality {
        "low" | "standard" | "high" => quality,
        _ => "standard",
    }
}

fn no_impl<T>(op: &str) -> ApiResult<T> {
    Err(AppError::unimplemented(format!("streaming.{op}")))
}

/// Servicio de streaming (de momento stub).
pub struct StreamingManager {
    #[allow(dead_code)]
    pub(crate) deps: Arc<ServiceRegistry>,
}

impl StreamingManager {
    pub fn new(deps: Arc<ServiceRegistry>) -> Self {
        Self { deps }
    }
}

#[async_trait]
impl StreamingService for StreamingManager {
    async fn get_audio_url(&self, _video_id: &str, _quality: &str) -> ApiResult<ResolvedStream> {
        no_impl("get_audio_url")
    }
    async fn upstream_range_stream(
        &self,
        _video_id: &str,
        _quality: &str,
        _range_header: Option<&str>,
    ) -> ApiResult<UpstreamRange> {
        no_impl("upstream_range_stream")
    }
    async fn stream_audio_generator(
        &self,
        _video_id: &str,
        _quality: &str,
    ) -> ApiResult<ByteStream> {
        no_impl("stream_audio_generator")
    }
    async fn prefetch(&self, _video_id: &str, _quality: &str) -> ApiResult<()> {
        no_impl("prefetch")
    }
    async fn ensure_low_quality(&self, _video_id: &str) -> ApiResult<PathBuf> {
        no_impl("ensure_low_quality")
    }
    async fn warm_low_quality(&self, _video_id: &str) -> ApiResult<()> {
        no_impl("warm_low_quality")
    }
    async fn low_quality_path(&self, _video_id: &str) -> ApiResult<PathBuf> {
        no_impl("low_quality_path")
    }
}
