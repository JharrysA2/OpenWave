//! YouTube Music (Ola B). Stub compilable con error controlado para todas las
//! operaciones del contrato `YtMusicService`.

use std::sync::Arc;

use async_trait::async_trait;
use serde_json::Value;

use crate::contracts::YtMusicService;
use crate::security::{ApiResult, AppError};
use crate::state::ServiceRegistry;

fn no_impl<T>(op: &str) -> ApiResult<T> {
    Err(AppError::unimplemented(format!("ytmusic.{op}")))
}

/// Cliente YouTube Music (de momento stub).
pub struct YtMusicClient {
    #[allow(dead_code)]
    pub(crate) deps: Arc<ServiceRegistry>,
}

impl YtMusicClient {
    pub fn new(deps: Arc<ServiceRegistry>) -> Self {
        Self { deps }
    }
}

#[async_trait]
impl YtMusicService for YtMusicClient {
    async fn search(&self, _query: &str, _limit: usize) -> ApiResult<Value> {
        no_impl("search")
    }
    async fn search_videos(&self, _query: &str, _limit: usize) -> ApiResult<Value> {
        no_impl("search_videos")
    }
    async fn search_raw(
        &self,
        _query: &str,
        _filter: &str,
        _limit: usize,
    ) -> ApiResult<Vec<Value>> {
        no_impl("search_raw")
    }
    async fn get_charts(&self, _country: Option<&str>) -> ApiResult<Value> {
        no_impl("get_charts")
    }
    async fn get_chart_songs(
        &self,
        _country: Option<&str>,
        _limit: usize,
    ) -> ApiResult<Vec<Value>> {
        no_impl("get_chart_songs")
    }
    async fn get_album(&self, _browse_id: &str) -> ApiResult<Value> {
        no_impl("get_album")
    }
    async fn get_song(&self, _video_id: &str) -> ApiResult<Value> {
        no_impl("get_song")
    }
    async fn get_song_album(&self, _video_id: &str) -> ApiResult<Value> {
        no_impl("get_song_album")
    }
    async fn get_song_details(&self, _video_id: &str) -> ApiResult<Value> {
        no_impl("get_song_details")
    }
    async fn get_artist(&self, _browse_id: &str) -> ApiResult<Value> {
        no_impl("get_artist")
    }
    async fn get_artist_albums(&self, _browse_id: &str) -> ApiResult<Value> {
        no_impl("get_artist_albums")
    }
    async fn get_artist_songs(&self, _browse_id: &str) -> ApiResult<Value> {
        no_impl("get_artist_songs")
    }
    async fn get_related_artists(&self, _browse_id: &str) -> ApiResult<Value> {
        no_impl("get_related_artists")
    }
    async fn get_watch_playlist(
        &self,
        _video_id: &str,
        _limit: usize,
        _radio: bool,
    ) -> ApiResult<Value> {
        no_impl("get_watch_playlist")
    }
    async fn get_playlist(&self, _playlist_id: &str, _limit: Option<usize>) -> ApiResult<Value> {
        no_impl("get_playlist")
    }
    async fn get_lyrics_by_id(&self, _lyrics_id: &str) -> ApiResult<Value> {
        no_impl("get_lyrics_by_id")
    }
    async fn get_queue(
        &self,
        _video_id: &str,
        _limit: usize,
        _artist: Option<&str>,
    ) -> ApiResult<Value> {
        no_impl("get_queue")
    }
    async fn rate_song(&self, _video_id: &str, _rating: &str) -> ApiResult<()> {
        no_impl("rate_song")
    }
}
