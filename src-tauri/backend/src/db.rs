//! Almacenamiento SQLite (Ola B). Stub compilable: todas las operaciones
//! devuelven error controlado hasta que se implemente el módulo real.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use serde_json::Value;

use crate::contracts::{
    DatabaseService, DownloadRecord, HistoryEntry, HistoryItem, PlaylistCreated, PlaylistSong,
    PlaylistSummary, RecentPlay,
};
use crate::security::{ApiResult, AppError};
use crate::state::ServiceRegistry;

fn no_impl<T>(op: &str) -> ApiResult<T> {
    Err(AppError::unimplemented(format!("db.{op}")))
}

/// Implementación SQLite (de momento stub).
pub struct SqliteDatabase {
    #[allow(dead_code)]
    pub(crate) deps: Arc<ServiceRegistry>,
}

impl SqliteDatabase {
    pub fn new(deps: Arc<ServiceRegistry>) -> Self {
        Self { deps }
    }

    /// Versión de SQLite enlazada (útil para diagnóstico/health interno).
    pub fn sqlite_version() -> &'static str {
        rusqlite::version()
    }
}

#[async_trait]
impl DatabaseService for SqliteDatabase {
    async fn init(&self) -> ApiResult<()> {
        no_impl("init")
    }

    async fn log_history(&self, _entry: HistoryEntry) -> ApiResult<()> {
        no_impl("log_history")
    }
    async fn get_history(&self, _limit: usize) -> ApiResult<Vec<HistoryItem>> {
        no_impl("get_history")
    }
    async fn get_recent_history(&self, _limit: usize) -> ApiResult<Vec<HistoryItem>> {
        no_impl("get_recent_history")
    }
    async fn get_top_history(&self, _limit: usize) -> ApiResult<Vec<HistoryItem>> {
        no_impl("get_top_history")
    }
    async fn get_top_artists(&self, _limit: usize) -> ApiResult<Vec<String>> {
        no_impl("get_top_artists")
    }
    async fn delete_history(&self, _video_ids: &[String]) -> ApiResult<()> {
        no_impl("delete_history")
    }
    async fn clear_history(&self) -> ApiResult<()> {
        no_impl("clear_history")
    }
    async fn import_history(&self, _entries: &[Value]) -> ApiResult<usize> {
        no_impl("import_history")
    }
    async fn get_recent_plays(&self, _hours: i64, _limit: usize) -> ApiResult<Vec<RecentPlay>> {
        no_impl("get_recent_plays")
    }
    async fn get_long_term_video_ids(&self) -> ApiResult<Vec<String>> {
        no_impl("get_long_term_video_ids")
    }
    async fn get_song_metadata_map(&self) -> ApiResult<HashMap<String, (String, String)>> {
        no_impl("get_song_metadata_map")
    }

    async fn record_feedback(
        &self,
        _video_id: &str,
        _action: &str,
        _artist: &str,
        _title: &str,
    ) -> ApiResult<()> {
        no_impl("record_feedback")
    }
    async fn get_artist_feedback_scores(
        &self,
        _artist_names: &[String],
    ) -> ApiResult<HashMap<String, f64>> {
        no_impl("get_artist_feedback_scores")
    }

    async fn list_playlists(&self) -> ApiResult<Vec<PlaylistSummary>> {
        no_impl("list_playlists")
    }
    async fn create_playlist(
        &self,
        _name: &str,
        _color: Option<&str>,
        _cover: Option<&str>,
    ) -> ApiResult<PlaylistCreated> {
        no_impl("create_playlist")
    }
    async fn update_playlist(
        &self,
        _id: i64,
        _name: Option<&str>,
        _color: Option<&str>,
        _cover: Option<&str>,
    ) -> ApiResult<()> {
        no_impl("update_playlist")
    }
    async fn delete_playlist(&self, _id: i64) -> ApiResult<()> {
        no_impl("delete_playlist")
    }
    async fn get_playlist_songs(&self, _id: i64) -> ApiResult<Vec<PlaylistSong>> {
        no_impl("get_playlist_songs")
    }
    async fn add_playlist_songs(
        &self,
        _id: i64,
        _video_ids: &[String],
        _songs_meta: &[Value],
    ) -> ApiResult<()> {
        no_impl("add_playlist_songs")
    }
    async fn remove_playlist_song(&self, _id: i64, _video_id: &str) -> ApiResult<()> {
        no_impl("remove_playlist_song")
    }
    async fn reorder_playlist(&self, _id: i64, _video_ids: &[String]) -> ApiResult<()> {
        no_impl("reorder_playlist")
    }
    async fn import_playlists(&self, _playlists: &[Value]) -> ApiResult<usize> {
        no_impl("import_playlists")
    }

    async fn upsert_download(&self, _record: DownloadRecord) -> ApiResult<()> {
        no_impl("upsert_download")
    }
    async fn list_downloads(&self) -> ApiResult<Vec<DownloadRecord>> {
        no_impl("list_downloads")
    }
    async fn get_download(&self, _video_id: &str) -> ApiResult<Option<DownloadRecord>> {
        no_impl("get_download")
    }
    async fn delete_download(&self, _video_id: &str) -> ApiResult<()> {
        no_impl("delete_download")
    }
    async fn delete_downloads(&self, _video_ids: &[String]) -> ApiResult<()> {
        no_impl("delete_downloads")
    }
    async fn clear_downloads(&self) -> ApiResult<()> {
        no_impl("clear_downloads")
    }

    async fn get_videoclip_oficial(
        &self,
        _video_id: &str,
        _vigencia: Option<Duration>,
    ) -> ApiResult<(bool, Option<String>)> {
        no_impl("get_videoclip_oficial")
    }
    async fn set_videoclip_oficial(
        &self,
        _video_id: &str,
        _official_id: Option<&str>,
        _desajuste: Option<i64>,
        _desfase: Option<f64>,
    ) -> ApiResult<()> {
        no_impl("set_videoclip_oficial")
    }
    async fn get_desfase_videoclip(
        &self,
        _video_id: &str,
    ) -> ApiResult<(Option<i64>, Option<f64>)> {
        no_impl("get_desfase_videoclip")
    }
    async fn set_desfase_videoclip(&self, _video_id: &str, _desfase: Option<f64>) -> ApiResult<()> {
        no_impl("set_desfase_videoclip")
    }
    async fn delete_videoclip_oficial(&self, _video_id: &str) -> ApiResult<()> {
        no_impl("delete_videoclip_oficial")
    }
    async fn delete_all_videoclip_oficial(&self) -> ApiResult<()> {
        no_impl("delete_all_videoclip_oficial")
    }
}
