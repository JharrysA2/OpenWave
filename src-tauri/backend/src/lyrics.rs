//! Letras (Ola B). Stub compilable con error controlado.

use std::sync::Arc;

use async_trait::async_trait;
use serde_json::Value;

use crate::contracts::LyricsService;
use crate::security::{ApiResult, AppError};
use crate::state::ServiceRegistry;

fn no_impl<T>(op: &str) -> ApiResult<T> {
    Err(AppError::unimplemented(format!("lyrics.{op}")))
}

/// Cliente de letras (de momento stub).
pub struct LyricsManager {
    #[allow(dead_code)]
    pub(crate) deps: Arc<ServiceRegistry>,
}

impl LyricsManager {
    pub fn new(deps: Arc<ServiceRegistry>) -> Self {
        Self { deps }
    }
}

#[async_trait]
impl LyricsService for LyricsManager {
    async fn get_local_lyrics(&self, _video_id: &str) -> ApiResult<Value> {
        no_impl("get_local_lyrics")
    }
    async fn search_lyrics(&self, _title: &str, _artist: &str, _source: &str) -> ApiResult<Value> {
        no_impl("search_lyrics")
    }
    async fn search_lyrics_multi(
        &self,
        _title: &str,
        _artist: &str,
        _sources: &str,
    ) -> ApiResult<Value> {
        no_impl("search_lyrics_multi")
    }
    async fn get_lyrics(&self, _video_id: &str, _title: &str, _artist: &str) -> ApiResult<Value> {
        no_impl("get_lyrics")
    }
}
