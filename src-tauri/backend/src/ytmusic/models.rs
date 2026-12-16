//! Modelos de dominio del cliente InnerTube anónimo de YouTube Music.
//!
//! Replican los modelos de la PoC F0 (`/tmp/opencode/ytmusic-poc`) con
//! serialización camelCase para los consumidores del backend. Los adaptadores
//! de `frontend.rs` convierten estos modelos al JSON exacto que espera la app.

use serde::{Deserialize, Serialize};

pub use crate::contracts::Thumbnail;

/// Referencia a un artista (nombre + browseId opcional).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Default)]
pub struct ArtistRef {
    pub name: String,
    #[serde(default)]
    pub id: Option<String>,
}

/// Referencia a un álbum (nombre + browseId opcional).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Default)]
pub struct AlbumRef {
    pub name: String,
    #[serde(default)]
    pub id: Option<String>,
}

/// Tokens de feedback de biblioteca (añadir/quitar).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Default)]
pub struct FeedbackTokens {
    #[serde(default)]
    pub add: Option<String>,
    #[serde(default)]
    pub remove: Option<String>,
}

/// Tokens de «Escuchar de nuevo» (fijar/desfijar).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Default)]
pub struct ListenAgainTokens {
    #[serde(default)]
    pub pin: Option<String>,
    #[serde(default)]
    pub unpin: Option<String>,
}

/// Canción/vídeo/álbum/artista tal como lo devuelve la búsqueda normalizada.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SongItem {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub video_id: Option<String>,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub artists: Vec<ArtistRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub album: Option<AlbumRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_seconds: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub length: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub views: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub year: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub video_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track_number: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub playlist_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub browse_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shuffle_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub radio_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subscribers: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub monthly_listeners: Option<String>,
    #[serde(default, rename = "type", skip_serializing_if = "Option::is_none")]
    pub type_: Option<String>,
    #[serde(default)]
    pub thumbnails: Vec<Thumbnail>,
    #[serde(default = "default_true")]
    pub is_available: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_explicit: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub like_status: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub in_library: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pinned_to_listen_again: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feedback_tokens: Option<FeedbackTokens>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub listen_again_feedback_tokens: Option<ListenAgainTokens>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credit_browse_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub counterpart: Option<Box<SongItem>>,
}

fn default_true() -> bool {
    true
}

impl Default for SongItem {
    fn default() -> Self {
        Self {
            category: None,
            result_type: None,
            video_id: None,
            title: String::new(),
            artists: Vec::new(),
            album: None,
            duration: None,
            duration_seconds: None,
            length: None,
            views: None,
            year: None,
            video_type: None,
            track_number: None,
            playlist_id: None,
            browse_id: None,
            shuffle_id: None,
            radio_id: None,
            subscribers: None,
            monthly_listeners: None,
            type_: None,
            thumbnails: Vec::new(),
            is_available: true,
            is_explicit: None,
            like_status: None,
            in_library: None,
            pinned_to_listen_again: None,
            feedback_tokens: None,
            listen_again_feedback_tokens: None,
            credit_browse_id: None,
            counterpart: None,
        }
    }
}

/// Resumen de álbum/single en carruseles y discografía.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub struct AlbumSummary {
    pub title: String,
    pub browse_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub year: Option<String>,
    #[serde(default, rename = "type", skip_serializing_if = "Option::is_none")]
    pub type_: Option<String>,
    #[serde(default)]
    pub artists: Vec<ArtistRef>,
    #[serde(default)]
    pub thumbnails: Vec<Thumbnail>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_playlist_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_explicit: Option<bool>,
}

/// Álbum completo con pistas y secciones extra.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub struct Album {
    pub title: String,
    #[serde(rename = "type")]
    pub type_: String,
    pub thumbnails: Vec<Thumbnail>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_explicit: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub year: Option<String>,
    #[serde(default)]
    pub artists: Vec<ArtistRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track_count: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_seconds: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_playlist_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub like_status: Option<String>,
    #[serde(default)]
    pub tracks: Vec<SongItem>,
    #[serde(default)]
    pub other_versions: Vec<AlbumSummary>,
    #[serde(default)]
    pub related_recommendations: Vec<AlbumSummary>,
}

/// Sección de la página de artista (con continuación paginable).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ArtistSection<T> {
    #[serde(default)]
    pub browse_id: Option<String>,
    #[serde(default)]
    pub params: Option<String>,
    #[serde(default)]
    pub results: Vec<T>,
}

impl<T> Default for ArtistSection<T> {
    fn default() -> Self {
        Self {
            browse_id: None,
            params: None,
            results: Vec::new(),
        }
    }
}

/// Artista relacionado (carrusel «Fans might also like»).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub struct RelatedArtist {
    pub title: String,
    pub browse_id: String,
    #[serde(default)]
    pub subscribers: Option<String>,
    pub thumbnails: Vec<Thumbnail>,
}

/// Ficha de artista normalizada (incluye canciones, álbumes, singles y afines).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub struct ArtistInfo {
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub views: Option<String>,
    #[serde(default)]
    pub subscribers: Option<String>,
    #[serde(default)]
    pub monthly_listeners: Option<String>,
    #[serde(default)]
    pub channel_id: Option<String>,
    #[serde(default)]
    pub shuffle_id: Option<String>,
    #[serde(default)]
    pub radio_id: Option<String>,
    #[serde(default)]
    pub thumbnails: Vec<Thumbnail>,
    #[serde(default)]
    pub songs: ArtistSection<SongItem>,
    #[serde(default)]
    pub albums: ArtistSection<AlbumSummary>,
    #[serde(default)]
    pub singles: ArtistSection<AlbumSummary>,
    #[serde(default)]
    pub videos: ArtistSection<SongItem>,
    #[serde(default)]
    pub related: ArtistSection<RelatedArtist>,
}

/// Playlist de gráfico (charts >= 1.12).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistRef {
    pub title: String,
    pub playlist_id: String,
    pub thumbnails: Vec<Thumbnail>,
}

/// Artista de los charts con ranking/tendencia.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub struct ChartArtist {
    pub title: String,
    pub browse_id: String,
    #[serde(default)]
    pub subscribers: Option<String>,
    #[serde(default)]
    pub rank: Option<String>,
    #[serde(default)]
    pub trend: Option<String>,
    pub thumbnails: Vec<Thumbnail>,
}

/// Respuesta de charts/tendencias.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub struct Charts {
    #[serde(default)]
    pub countries: Vec<String>,
    #[serde(default)]
    pub selected_country: Option<String>,
    #[serde(default)]
    pub videos: Vec<PlaylistRef>,
    #[serde(default)]
    pub genres: Vec<PlaylistRef>,
    #[serde(default)]
    pub daily: Vec<PlaylistRef>,
    #[serde(default)]
    pub weekly: Vec<PlaylistRef>,
    #[serde(default)]
    pub artists: Vec<ChartArtist>,
    /// Canciones inline de la forma antigua de charts (no se serializa).
    #[serde(skip)]
    pub legacy_songs: Vec<SongItem>,
}

/// Watch playlist / radio / cola.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub struct WatchPlaylist {
    pub tracks: Vec<SongItem>,
    #[serde(default)]
    pub playlist_id: Option<String>,
    #[serde(default)]
    pub lyrics: Option<String>,
    #[serde(default)]
    pub related: Option<String>,
}

/// Letras nativas de YTMusic (texto plano).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub struct Lyrics {
    pub lyrics: String,
    #[serde(default)]
    pub source: Option<String>,
    pub has_timestamps: bool,
}

/// Metadatos del endpoint `player` (sin URLs de streaming).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub struct SongPlayerMeta {
    pub video_id: String,
    pub title: String,
    pub author: String,
    pub length_seconds: u32,
    #[serde(default)]
    pub view_count: Option<String>,
    #[serde(default)]
    pub music_video_type: Option<String>,
    #[serde(default)]
    pub genre: Option<String>,
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default)]
    pub playlist_track_count: usize,
    #[serde(default)]
    pub available: bool,
}
