//! Descargas de canciones/álbumes (Ola B). Stub compilable.

use std::path::PathBuf;
use std::sync::Arc;

use async_trait::async_trait;
use serde_json::Value;

use crate::contracts::{DownloadRequest, DownloadsService};
use crate::security::{ApiResult, AppError};
use crate::state::ServiceRegistry;

fn no_impl<T>(op: &str) -> ApiResult<T> {
    Err(AppError::unimplemented(format!("downloads.{op}")))
}

/// Gestor de descargas (de momento stub).
pub struct DownloadsManager {
    #[allow(dead_code)]
    pub(crate) deps: Arc<ServiceRegistry>,
}

impl DownloadsManager {
    pub fn new(deps: Arc<ServiceRegistry>) -> Self {
        Self { deps }
    }
}

#[async_trait]
impl DownloadsService for DownloadsManager {
    async fn start_download(&self, _request: DownloadRequest) -> ApiResult<Value> {
        no_impl("start_download")
    }
    async fn start_album_download(&self, _request: Value) -> ApiResult<Value> {
        no_impl("start_album_download")
    }
    async fn list_downloads(&self) -> ApiResult<Vec<Value>> {
        no_impl("list_downloads")
    }
    async fn delete_download(&self, _video_id: &str) -> ApiResult<()> {
        no_impl("delete_download")
    }
    async fn delete_downloads(&self, _video_ids: &[String]) -> ApiResult<()> {
        no_impl("delete_downloads")
    }
    async fn delete_all_downloads(&self) -> ApiResult<()> {
        no_impl("delete_all_downloads")
    }
    async fn is_downloaded(&self, _video_id: &str) -> ApiResult<bool> {
        no_impl("is_downloaded")
    }
    async fn mp3_path(&self, _video_id: &str) -> ApiResult<PathBuf> {
        no_impl("mp3_path")
    }
}
