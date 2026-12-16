//! Vídeo de fondo de la pantalla de letras (Ola B). Stub compilable.

use std::path::PathBuf;
use std::sync::Arc;

use async_trait::async_trait;

use crate::contracts::{CachedVideo, VideoBackgroundService, VideoClearResult};
use crate::security::{ApiResult, AppError};
use crate::state::ServiceRegistry;

fn no_impl<T>(op: &str) -> ApiResult<T> {
    Err(AppError::unimplemented(format!("video_background.{op}")))
}

/// Gestor del vídeo de fondo (de momento stub).
pub struct VideoBackgroundManager {
    #[allow(dead_code)]
    pub(crate) deps: Arc<ServiceRegistry>,
}

impl VideoBackgroundManager {
    pub fn new(deps: Arc<ServiceRegistry>) -> Self {
        Self { deps }
    }
}

#[async_trait]
impl VideoBackgroundService for VideoBackgroundManager {
    async fn prepare_video(
        &self,
        _video_id: &str,
        _use_official: bool,
        _max_height: Option<u32>,
    ) -> ApiResult<()> {
        no_impl("prepare_video")
    }
    async fn quality_sufficient(
        &self,
        _video_id: &str,
        _max_height: Option<u32>,
    ) -> ApiResult<bool> {
        no_impl("quality_sufficient")
    }
    async fn is_prepared(&self, _video_id: &str) -> ApiResult<bool> {
        no_impl("is_prepared")
    }
    async fn output_path(&self, _video_id: &str) -> ApiResult<Option<PathBuf>> {
        no_impl("output_path")
    }
    async fn sin_videoclip(&self, _video_id: &str) -> ApiResult<bool> {
        no_impl("sin_videoclip")
    }
    async fn saved_desfase(&self, _video_id: &str) -> ApiResult<f64> {
        no_impl("saved_desfase")
    }
    async fn list_cached_videos(&self) -> ApiResult<Vec<CachedVideo>> {
        no_impl("list_cached_videos")
    }
    async fn cache_size(&self) -> ApiResult<u64> {
        no_impl("cache_size")
    }
    async fn evict_if_needed(&self) -> ApiResult<usize> {
        no_impl("evict_if_needed")
    }
    async fn delete_video(&self, _video_id: &str) -> ApiResult<bool> {
        no_impl("delete_video")
    }
    async fn delete_all_videos(&self) -> ApiResult<VideoClearResult> {
        no_impl("delete_all_videos")
    }
}
