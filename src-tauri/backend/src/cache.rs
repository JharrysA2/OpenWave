//! Cachés en memoria y disco (Ola B). Stub compilable con error controlado.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use serde_json::Value;

use crate::contracts::{CacheClearResult, CacheService, CacheStats, CachedUrl, Progress};
use crate::security::{ApiResult, AppError};
use crate::state::ServiceRegistry;

fn no_impl<T>(op: &str) -> ApiResult<T> {
    Err(AppError::unimplemented(format!("cache.{op}")))
}

/// Implementación de cachés (de momento stub).
pub struct CacheManager {
    #[allow(dead_code)]
    pub(crate) deps: Arc<ServiceRegistry>,
}

impl CacheManager {
    pub fn new(deps: Arc<ServiceRegistry>) -> Self {
        Self { deps }
    }
}

#[async_trait]
impl CacheService for CacheManager {
    async fn api_get(&self, _key: &str, _ttl: Option<Duration>) -> ApiResult<Option<Value>> {
        no_impl("api_get")
    }
    async fn api_set(&self, _key: &str, _value: Value, _ttl: Option<Duration>) -> ApiResult<()> {
        no_impl("api_set")
    }
    async fn api_delete(&self, _key: &str) -> ApiResult<()> {
        no_impl("api_delete")
    }

    async fn get_cached_url(&self, _key: &str) -> ApiResult<Option<CachedUrl>> {
        no_impl("get_cached_url")
    }
    async fn cache_url(
        &self,
        _key: &str,
        _url: &str,
        _headers: BTreeMap<String, String>,
    ) -> ApiResult<()> {
        no_impl("cache_url")
    }
    async fn invalidate_cached_url(&self, _key: &str) -> ApiResult<()> {
        no_impl("invalidate_cached_url")
    }

    async fn download_progress(&self, _key: &str) -> ApiResult<Option<Progress>> {
        no_impl("download_progress")
    }
    async fn set_download_progress(&self, _key: &str, _progress: Progress) -> ApiResult<()> {
        no_impl("set_download_progress")
    }
    async fn video_progress(&self, _video_id: &str) -> ApiResult<Option<Progress>> {
        no_impl("video_progress")
    }
    async fn set_video_progress(&self, _video_id: &str, _progress: Progress) -> ApiResult<()> {
        no_impl("set_video_progress")
    }
    async fn clear_video_progress(&self, _video_id: Option<&str>) -> ApiResult<()> {
        no_impl("clear_video_progress")
    }

    async fn stats(&self) -> ApiResult<CacheStats> {
        no_impl("stats")
    }
    async fn clear_all(&self) -> ApiResult<CacheClearResult> {
        no_impl("clear_all")
    }
}
