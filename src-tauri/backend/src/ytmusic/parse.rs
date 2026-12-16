//! Parsers puros de respuestas de InnerTube (YouTube Music).
//!
//! Sin red, sin I/O y sin `unwrap` sobre campos opcionales: cualquier forma
//! desconocida o vacía degrada a resultado parcial/vacío, nunca a pánico.
//! Portado de la PoC F0 (`/tmp/opencode/ytmusic-poc`) y ampliado para aceptar
//! continuación antigua (query `ctoken`/`continuation`) y moderna (cuerpo
//! `{"continuation": token}` + `onResponseReceivedActions`).

use std::collections::HashMap;

use serde_json::{json, Value};

use super::models::{
    Album, AlbumRef, AlbumSummary, ArtistInfo, ArtistRef, ArtistSection, ChartArtist, Charts,
    FeedbackTokens, ListenAgainTokens, Lyrics, PlaylistRef, RelatedArtist, SongItem,
    SongPlayerMeta, Thumbnail, WatchPlaylist,
};

/// Navega un path tipo `a.b.0.c` sobre `serde_json::Value`.
pub fn at<'a>(root: &'a Value, path: &str) -> Option<&'a Value> {
    let mut cur = root;
    for seg in path.split('.') {
        if let Ok(idx) = seg.parse::<usize>() {
            cur = cur.get(idx)?;
        } else {
            cur = cur.get(seg)?;
        }
    }
    Some(cur)
}

pub fn at_str(root: &Value, path: &str) -> String {
    at(root, path)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

pub fn first_run_text(v: Option<&Value>) -> String {
    v.and_then(|runs| runs.get(0))
        .and_then(|r| r.get("text"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

/// Texto de un array de runs concatenando `text` (descripciones/títulos).
pub fn runs_text(v: Option<&Value>) -> String {
    let Some(Value::Array(runs)) = v else {
        return String::new();
    };
    runs.iter()
        .filter_map(|r| r.get("text").and_then(Value::as_str))
        .collect::<Vec<_>>()
        .join("")
}

/// Busca el primer valor con la clave `key` (recorrido en profundidad).
pub fn find_named_value<'a>(root: &'a Value, key: &str) -> Option<&'a Value> {
    match root {
        Value::Object(map) => {
            if let Some(v) = map.get(key) {
                return Some(v);
            }
            for v in map.values() {
                if let Some(found) = find_named_value(v, key) {
                    return Some(found);
                }
            }
            None
        }
        Value::Array(arr) => {
            for v in arr {
                if let Some(found) = find_named_value(v, key) {
                    return Some(found);
                }
            }
            None
        }
        _ => None,
    }
}

/// Thumbnails crudos a partir de un array `[{url,width,height}]`.
pub fn parse_thumbnails(value: Option<&Value>) -> Vec<Thumbnail> {
    let Some(Value::Array(items)) = value else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|t| {
            let url = t.get("url")?.as_str()?.to_string();
            if url.is_empty() {
                return None;
            }
            Some(Thumbnail {
                url,
                width: t.get("width").and_then(Value::as_u64).unwrap_or(0) as u32,
                height: t.get("height").and_then(Value::as_u64).unwrap_or(0) as u32,
            })
        })
        .collect()
}

/// Extrae thumbnails de las rutas habituales de InnerTube.
pub fn thumbnails_from_renderer(v: &Value) -> Vec<Thumbnail> {
    const PATHS: &[&str] = &[
        "thumbnail.musicThumbnailRenderer.thumbnail.thumbnails",
        "thumbnail.croppedSquareThumbnailRenderer.thumbnail.thumbnails",
        "thumbnailRenderer.musicThumbnailRenderer.thumbnail.thumbnails",
        "thumbnailRenderer.croppedSquareThumbnailRenderer.thumbnail.thumbnails",
        "thumbnail.thumbnails",
        "thumbnails",
        "thumbnail.musicThumbnailRenderer.thumbnailCrop.thumbnails",
    ];
    for p in PATHS {
        let t = parse_thumbnails(at(v, p));
        if !t.is_empty() {
            return t;
        }
    }
    Vec::new()
}

pub fn best_thumbnail_url(thumbnails: &[Thumbnail]) -> String {
    thumbnails
        .iter()
        .max_by_key(|t| (t.width as u64) * (t.height as u64))
        .map(|t| t.url.clone())
        .unwrap_or_default()
}

fn is_duration_text(text: &str) -> bool {
    let parts: Vec<&str> = text.split(':').collect();
    (parts.len() == 2 || parts.len() == 3)
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
}

pub fn parse_duration_seconds(text: &str) -> Option<u32> {
    if !is_duration_text(text) {
        return None;
    }
    let parts: Vec<u32> = text.split(':').filter_map(|p| p.parse().ok()).collect();
    match parts.as_slice() {
        [m, s] => Some(m * 60 + s),
        [h, m, s] => Some(h * 3600 + m * 60 + s),
        _ => None,
    }
}

pub(crate) fn looks_like_views(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.contains("views")
        || lower.contains("plays")
        || lower.contains("vistas")
        || lower.contains("reproducciones")
}

fn parse_views_text(text: &str) -> Option<String> {
    if !looks_like_views(text) {
        return None;
    }
    let token = text
        .split([' ', '\u{a0}'])
        .next()
        .unwrap_or_default()
        .trim();
    if token.is_empty() {
        None
    } else {
        Some(token.to_string())
    }
}

#[derive(Default, Debug, Clone)]
pub struct ParsedRuns {
    pub artists: Vec<ArtistRef>,
    pub album: Option<AlbumRef>,
    pub duration: Option<String>,
    pub duration_seconds: Option<u32>,
    pub year: Option<String>,
    pub views: Option<String>,
}

#[derive(Debug)]
enum ParsedRunKind {
    Album(AlbumRef),
    Artist(ArtistRef),
    Duration(String),
    Year(String),
    Views(String),
    Other,
}

/// Réplica de `ytmusicapi.parsers.songs.parse_song_runs`.
pub fn parse_song_runs(runs: &[Value], skip_type_spec: bool) -> ParsedRuns {
    let mut slice = runs;
    if skip_type_spec && slice.len() > 2 {
        let first = &slice[0];
        let second_is_dot = slice[1]
            .get("text")
            .and_then(Value::as_str)
            .map(|t| t == " • ")
            .unwrap_or(false);
        let first_unlinked = first.get("navigationEndpoint").is_none();
        let third = &slice[2];
        let third_kind = classify_song_run(third);
        if first_unlinked
            && second_is_dot
            && matches!(
                third_kind,
                ParsedRunKind::Artist(_)
                    | ParsedRunKind::Duration(_)
                    | ParsedRunKind::Views(_)
                    | ParsedRunKind::Year(_)
            )
        {
            slice = &slice[2..];
        }
    }

    let mut out = ParsedRuns::default();
    let mut i = 0usize;
    while i < slice.len() {
        let run = &slice[i];
        match classify_song_run(run) {
            ParsedRunKind::Album(album) => out.album = Some(album),
            ParsedRunKind::Artist(artist) => out.artists.push(artist),
            ParsedRunKind::Duration(text) => {
                out.duration_seconds = parse_duration_seconds(&text);
                out.duration = Some(text);
            }
            ParsedRunKind::Views(views) => out.views = Some(views),
            ParsedRunKind::Year(year) => out.year = Some(year),
            ParsedRunKind::Other => {}
        }
        i += 2;
    }
    out
}

fn classify_song_run(run: &Value) -> ParsedRunKind {
    let text = run
        .get("text")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    if text.is_empty() || text == " • " {
        return ParsedRunKind::Other;
    }
    if let Some(browse_id) =
        at(run, "navigationEndpoint.browseEndpoint.browseId").and_then(Value::as_str)
    {
        if browse_id.starts_with("MPRE") || browse_id.contains("release_detail") {
            return ParsedRunKind::Album(AlbumRef {
                name: text,
                id: Some(browse_id.to_string()),
            });
        }
        return ParsedRunKind::Artist(ArtistRef {
            name: text,
            id: Some(browse_id.to_string()),
        });
    }
    if is_duration_text(&text) {
        return ParsedRunKind::Duration(text);
    }
    if text.len() == 4 && text.chars().all(|c| c.is_ascii_digit()) {
        return ParsedRunKind::Year(text);
    }
    if let Some(views) = parse_views_text(&text) {
        return ParsedRunKind::Views(views);
    }
    ParsedRunKind::Artist(ArtistRef {
        name: text,
        id: None,
    })
}

fn parse_artists_runs(runs: &[Value]) -> Vec<ArtistRef> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < runs.len() {
        let run = &runs[i];
        let text = run
            .get("text")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim();
        if !text.is_empty() && text != " • " && text != "," && text != "&" && text != "&amp;" {
            let id = at(run, "navigationEndpoint.browseEndpoint.browseId")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned);
            out.push(ArtistRef {
                name: text.to_string(),
                id,
            });
        }
        i += 2;
    }
    out
}

fn flex_runs(row: &Value) -> Vec<Vec<Value>> {
    row.get("flexColumns")
        .and_then(Value::as_array)
        .map(|cols| {
            cols.iter()
                .map(|c| {
                    at(c, "musicResponsiveListItemFlexColumnRenderer.text.runs")
                        .and_then(Value::as_array)
                        .cloned()
                        .unwrap_or_default()
                })
                .collect()
        })
        .unwrap_or_default()
}

fn combined_runs_after_title(row: &Value) -> Vec<Value> {
    let cols = flex_runs(row);
    let mut runs: Vec<Value> = Vec::new();
    for col in cols.into_iter().skip(1) {
        if col.is_empty() {
            continue;
        }
        if !runs.is_empty() {
            runs.push(json!({"text": " • "}));
        }
        runs.extend(col);
    }
    runs
}

fn play_endpoint(row: &Value) -> Option<&Value> {
    at(
        row,
        "overlay.musicItemThumbnailOverlayRenderer.content.musicPlayButtonRenderer.playNavigationEndpoint",
    )
}

fn row_video_id(row: &Value) -> Option<String> {
    at(
        row,
        "flexColumns.0.musicResponsiveListItemFlexColumnRenderer.text.runs.0.navigationEndpoint.watchEndpoint.videoId",
    )
    .or_else(|| {
        at(play_endpoint(row)?, "watchEndpoint.videoId")
    })
    .or_else(|| at(row, "playlistItemData.videoId"))
    .and_then(Value::as_str)
    .filter(|s| !s.is_empty())
    .map(ToOwned::to_owned)
}

fn row_video_type(row: &Value) -> Option<String> {
    at(
        row,
        "flexColumns.0.musicResponsiveListItemFlexColumnRenderer.text.runs.0.navigationEndpoint.watchEndpoint.watchEndpointMusicSupportedConfigs.watchEndpointMusicConfig.musicVideoType",
    )
    .or_else(|| {
        at(
            play_endpoint(row)?,
            "watchEndpoint.watchEndpointMusicSupportedConfigs.watchEndpointMusicConfig.musicVideoType",
        )
    })
    .and_then(Value::as_str)
    .map(ToOwned::to_owned)
}

fn parse_menu_data(
    row: &Value,
) -> (
    Option<bool>,
    Option<bool>,
    Option<FeedbackTokens>,
    Option<ListenAgainTokens>,
    Option<String>,
    Option<String>,
) {
    let mut in_library = None;
    let mut pinned = None;
    let mut feedback_tokens = None;
    let mut listen_again = None;
    let mut like_status = None;
    let mut credit_browse_id = None;

    let Some(items) = at(row, "menu.menuRenderer.items").and_then(Value::as_array) else {
        return (
            in_library,
            pinned,
            feedback_tokens,
            listen_again,
            like_status,
            credit_browse_id,
        );
    };

    for item in items {
        if let Some(toggle) = item.get("toggleMenuServiceItemRenderer") {
            in_library.get_or_insert(false);
            pinned.get_or_insert(false);
            let icon = at(toggle, "defaultIcon.iconType")
                .or_else(|| at(toggle, "icon.iconType"))
                .and_then(Value::as_str)
                .unwrap_or("");
            let is_toggled = toggle
                .get("isToggled")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let token = |endpoint: &str| -> Option<String> {
                at(
                    toggle,
                    &format!("{endpoint}.feedbackEndpoint.feedbackToken"),
                )
                .and_then(Value::as_str)
                .map(ToOwned::to_owned)
            };
            match icon {
                "KEEP" => {
                    pinned = Some(is_toggled);
                    listen_again = Some(ListenAgainTokens {
                        pin: token("defaultServiceEndpoint"),
                        unpin: token("toggledServiceEndpoint"),
                    });
                }
                "KEEP_OFF" => {
                    pinned = Some(true);
                    listen_again = Some(ListenAgainTokens {
                        pin: token("toggledServiceEndpoint"),
                        unpin: token("defaultServiceEndpoint"),
                    });
                }
                "BOOKMARK_BORDER" => {
                    in_library = Some(is_toggled);
                    feedback_tokens = Some(FeedbackTokens {
                        add: token("defaultServiceEndpoint"),
                        remove: token("toggledServiceEndpoint"),
                    });
                }
                "BOOKMARK" => {
                    in_library = Some(true);
                    feedback_tokens = Some(FeedbackTokens {
                        add: token("toggledServiceEndpoint"),
                        remove: token("defaultServiceEndpoint"),
                    });
                }
                _ => {}
            }
            if let Some(like) =
                at(toggle, "defaultServiceEndpoint.likeEndpoint.status").and_then(Value::as_str)
            {
                like_status = Some(map_like_status(like));
            }
        }
        if let Some(service) = item.get("menuServiceItemRenderer") {
            if let Some(like) =
                at(service, "serviceEndpoint.likeEndpoint.status").and_then(Value::as_str)
            {
                like_status = Some(map_like_status(like));
            }
            if let Some(like) =
                at(service, "defaultServiceEndpoint.likeEndpoint.status").and_then(Value::as_str)
            {
                like_status = Some(map_like_status(like));
            }
        }
        if let Some(mn) = item.get("menuNavigationItemRenderer") {
            if let Some(bid) =
                at(mn, "navigationEndpoint.browseEndpoint.browseId").and_then(Value::as_str)
            {
                if bid.starts_with("MPTC") {
                    credit_browse_id = Some(bid.to_string());
                }
            }
        }
    }
    (
        in_library,
        pinned,
        feedback_tokens,
        listen_again,
        like_status,
        credit_browse_id,
    )
}

/// Réplica de `parse_like_status`: el endpoint por defecto representa la acción
/// a ejecutar, por lo que el estado actual es el contrario.
fn map_like_status(action: &str) -> String {
    match action {
        "LIKE" => "INDIFFERENT".to_string(),
        "INDIFFERENT" => "LIKE".to_string(),
        "DISLIKE" => "LIKE".to_string(),
        other => other.to_string(),
    }
}

/// Extrae una fila de búsqueda normalizada según el filtro de ytmusicapi.
pub fn parse_search_row(row: &Value, filter: &str, category: Option<String>) -> Option<SongItem> {
    let cols = flex_runs(row);
    let title = cols
        .first()
        .and_then(|runs| runs.first())
        .and_then(|r| r.get("text"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let thumbnails = thumbnails_from_renderer(row);
    let video_id = row_video_id(row);
    let video_type = row_video_type(row);
    let is_available = row
        .get("musicItemRendererDisplayPolicy")
        .and_then(Value::as_str)
        .map(|s| s != "MUSIC_ITEM_RENDERER_DISPLAY_POLICY_GREY_OUT")
        .unwrap_or(true);
    let is_explicit = at(
        row,
        "badges.0.musicInlineBadgeRenderer.accessibilityData.accessibilityData.label",
    )
    .and_then(Value::as_str)
    .map(|s| s.eq_ignore_ascii_case("explicit"));

    let mut item = SongItem {
        category,
        title: title.clone(),
        thumbnails: thumbnails.clone(),
        is_available,
        is_explicit,
        ..Default::default()
    };

    match filter {
        "songs" | "videos" => {
            item.result_type = Some(if filter == "songs" {
                "song".into()
            } else {
                "video".into()
            });
            item.video_id = video_id;
            item.video_type = video_type;
            let runs = combined_runs_after_title(row);
            let parsed = parse_song_runs(&runs, true);
            item.artists = parsed.artists;
            item.album = parsed.album;
            item.duration = parsed.duration;
            item.duration_seconds = parsed.duration_seconds;
            item.year = parsed.year;
            item.views = parsed.views;
            let (in_lib, pinned, ft, lat, like, credit) = parse_menu_data(row);
            item.in_library = in_lib;
            item.pinned_to_listen_again = pinned;
            item.feedback_tokens = ft;
            item.listen_again_feedback_tokens = lat;
            item.like_status = like;
            item.credit_browse_id = credit;
            if item.video_id.is_none() {
                return None;
            }
        }
        "albums" => {
            item.result_type = Some("album".into());
            let runs = combined_runs_after_title(row);
            let parsed = parse_song_runs(&runs, true);
            item.artists = parsed.artists;
            item.year = parsed.year;
            let first_text = runs
                .first()
                .and_then(|r| r.get("text"))
                .and_then(Value::as_str)
                .unwrap_or("Album")
                .trim()
                .to_string();
            let album_type = match first_text.as_str() {
                "Album" | "Single" | "EP" | "Album •" => first_text.clone(),
                _ => "Album".to_string(),
            };
            item.type_ = Some(album_type);
            item.browse_id = at(row, "navigationEndpoint.browseEndpoint.browseId")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned)
                .or_else(|| {
                    at(
                        row,
                        "flexColumns.0.musicResponsiveListItemFlexColumnRenderer.text.runs.0.navigationEndpoint.browseEndpoint.browseId",
                    )
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned)
                });
            item.playlist_id = play_endpoint(row)
                .and_then(|p| {
                    at(p, "watchPlaylistEndpoint.playlistId")
                        .or_else(|| at(p, "watchEndpoint.playlistId"))
                })
                .and_then(Value::as_str)
                .map(ToOwned::to_owned);
            let (in_lib, pinned, ft, lat, like, _) = parse_menu_data(row);
            item.in_library = in_lib;
            item.pinned_to_listen_again = pinned;
            item.feedback_tokens = ft;
            item.listen_again_feedback_tokens = lat;
            item.like_status = like;
            if item.browse_id.is_none() {
                return None;
            }
        }
        "artists" => {
            item.result_type = Some("artist".into());
            item.browse_id = at(row, "navigationEndpoint.browseEndpoint.browseId")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned)
                .or_else(|| {
                    at(
                        row,
                        "flexColumns.0.musicResponsiveListItemFlexColumnRenderer.text.runs.0.navigationEndpoint.browseEndpoint.browseId",
                    )
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned)
                });
            let runs = combined_runs_after_title(row);
            for (idx, run) in runs.iter().enumerate() {
                if idx % 2 != 0 {
                    continue;
                }
                let text = run.get("text").and_then(Value::as_str).unwrap_or("");
                let lower = text.to_ascii_lowercase();
                if lower.contains("subscribers") {
                    item.subscribers = Some(
                        text.split_whitespace()
                            .next()
                            .unwrap_or_default()
                            .to_string(),
                    );
                } else if lower.contains("monthly audience") || lower.contains("monthly listeners")
                {
                    item.monthly_listeners = Some(
                        text.split_whitespace()
                            .next()
                            .unwrap_or_default()
                            .to_string(),
                    );
                }
            }
            if let Some(items) = at(row, "menu.menuRenderer.items").and_then(Value::as_array) {
                for menu in items {
                    if let Some(mn) = menu.get("menuNavigationItemRenderer") {
                        let icon = at(mn, "icon.iconType")
                            .and_then(Value::as_str)
                            .unwrap_or("");
                        let pid = at(mn, "navigationEndpoint.watchPlaylistEndpoint.playlistId")
                            .or_else(|| at(mn, "navigationEndpoint.watchEndpoint.playlistId"))
                            .and_then(Value::as_str)
                            .map(ToOwned::to_owned);
                        if icon == "MUSIC_SHUFFLE" {
                            item.shuffle_id = pid.clone();
                        }
                        if icon == "MIX" {
                            item.radio_id = pid;
                        }
                    }
                }
            }
            if item.browse_id.is_none() {
                return None;
            }
        }
        _ => {
            item.video_id = video_id;
            item.video_type = video_type.clone();
            let runs = combined_runs_after_title(row);
            let parsed = parse_song_runs(&runs, true);
            item.artists = parsed.artists;
            item.album = parsed.album;
            item.duration = parsed.duration;
            item.duration_seconds = parsed.duration_seconds;
            item.views = parsed.views;
            item.year = parsed.year;
            item.browse_id = at(row, "navigationEndpoint.browseEndpoint.browseId")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned);
            if let Some(bid) = &item.browse_id {
                if bid.starts_with("MPRE") {
                    item.result_type = Some("album".into());
                } else if bid.starts_with("UC") || bid.starts_with("MPLA") {
                    item.result_type = Some("artist".into());
                } else {
                    item.result_type = Some("playlist".into());
                }
            } else if item.video_id.is_some() {
                item.result_type = Some(match video_type.as_deref() {
                    Some("MUSIC_VIDEO_TYPE_ATV") => "song".into(),
                    _ => "video".into(),
                });
            }
        }
    }
    Some(item)
}

/// Parser de `musicTwoRowItemRenderer` de álbum/single.
pub fn parse_album_item(item: &Value) -> Option<AlbumSummary> {
    let title = first_run_text(at(item, "title.runs"));
    if title.is_empty() {
        return None;
    }
    let browse_id = at(
        item,
        "title.runs.0.navigationEndpoint.browseEndpoint.browseId",
    )
    .or_else(|| at(item, "navigationEndpoint.browseEndpoint.browseId"))
    .and_then(Value::as_str)
    .unwrap_or_default()
    .to_string();
    if browse_id.is_empty() {
        return None;
    }
    let subtitle_runs = at(item, "subtitle.runs")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut year = None;
    let mut type_ = None;
    let mut artists = Vec::new();
    let mut i = 0usize;
    while i < subtitle_runs.len() {
        let run = &subtitle_runs[i];
        let text = run
            .get("text")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        if !text.is_empty() && text != " • " {
            if text.len() == 4 && text.chars().all(|c| c.is_ascii_digit()) {
                year = Some(text);
            } else if run.get("navigationEndpoint").is_some() {
                let id = at(run, "navigationEndpoint.browseEndpoint.browseId")
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned);
                artists.push(ArtistRef { name: text, id });
            } else if type_.is_none() && !text.to_ascii_lowercase().contains("song") {
                type_ = Some(text);
            }
        }
        i += 2;
    }
    let thumbnails = thumbnails_from_renderer(item);
    let audio_playlist_id = at(
        item,
        "thumbnailOverlay.musicItemThumbnailOverlayRenderer.content.musicPlayButtonRenderer.playNavigationEndpoint.watchPlaylistEndpoint.playlistId",
    )
    .or_else(|| {
        at(
            item,
            "overlay.musicItemThumbnailOverlayRenderer.content.musicPlayButtonRenderer.playNavigationEndpoint.watchPlaylistEndpoint.playlistId",
        )
    })
    .and_then(Value::as_str)
    .map(ToOwned::to_owned);
    let is_explicit = at(
        item,
        "subtitleBadges.0.musicInlineBadgeRenderer.accessibilityData.accessibilityData.label",
    )
    .and_then(Value::as_str)
    .map(|s| s.eq_ignore_ascii_case("explicit"));
    Some(AlbumSummary {
        title,
        browse_id,
        year,
        type_,
        artists,
        thumbnails,
        audio_playlist_id,
        is_explicit,
    })
}

/// Parser de pistas de playlist/álbum (`musicResponsiveListItemRenderer`).
pub fn parse_playlist_item(row: &Value, is_album: bool) -> Option<SongItem> {
    let cols = flex_runs(row);
    let mut title_index: Option<usize> = None;
    let mut artist_index: Option<usize> = None;
    let mut album_index: Option<usize> = None;
    let mut unrecognized: Option<usize> = None;

    for (idx, runs) in cols.iter().enumerate() {
        let Some(first) = runs.first() else { continue };
        if let Some(nav) = first.get("navigationEndpoint") {
            if at(nav, "watchEndpoint").is_some() {
                title_index.get_or_insert(idx);
            } else if let Some(bid) = at(nav, "browseEndpoint.browseId").and_then(Value::as_str) {
                let page_type = at(
                    nav,
                    "browseEndpoint.browseEndpointContextSupportedConfigs.browseEndpointContextMusicConfig.pageType",
                )
                .and_then(Value::as_str)
                .unwrap_or("");
                if page_type == "MUSIC_PAGE_TYPE_ARTIST" || page_type == "MUSIC_PAGE_TYPE_UNKNOWN" {
                    artist_index.get_or_insert(idx);
                } else if page_type == "MUSIC_PAGE_TYPE_ALBUM"
                    || page_type == "MUSIC_PAGE_TYPE_AUDIOBOOK"
                {
                    album_index.get_or_insert(idx);
                } else if page_type == "MUSIC_PAGE_TYPE_NON_MUSIC_AUDIO_TRACK_PAGE" {
                    title_index.get_or_insert(idx);
                } else if bid.starts_with("MPRE") {
                    album_index.get_or_insert(idx);
                } else if bid.starts_with("UC") || bid.starts_with("MPLA") {
                    artist_index.get_or_insert(idx);
                }
            }
        } else if let Some(text) = first.get("text").and_then(Value::as_str) {
            if is_duration_text(text) {
                // Duración en columna flexible: se busca más abajo.
            } else if unrecognized.is_none() && !text.is_empty() {
                unrecognized = Some(idx);
            }
        }
    }
    if is_album {
        title_index = Some(0);
        artist_index = Some(1);
        album_index = Some(2);
    } else {
        if artist_index.is_none() {
            artist_index = unrecognized;
        }
        title_index = title_index.or(Some(0));
        artist_index = artist_index.or(Some(1));
    }

    let title = title_index
        .and_then(|i| cols.get(i))
        .and_then(|r| r.first())
        .and_then(|r| r.get("text"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    if title.is_empty() || title == "Song deleted" {
        return None;
    }

    let artists = artist_index
        .and_then(|i| cols.get(i))
        .map(|runs| parse_artists_runs(runs))
        .unwrap_or_default();
    let album = album_index.and_then(|i| cols.get(i)).and_then(|runs| {
        let first = runs.first()?;
        let name = first.get("text")?.as_str()?.to_string();
        let id = at(first, "navigationEndpoint.browseEndpoint.browseId")
            .and_then(Value::as_str)
            .map(ToOwned::to_owned);
        Some(AlbumRef { name, id })
    });

    let mut duration = None;
    if let Some(fixed) = at(
        row,
        "fixedColumns.0.musicResponsiveListItemFixedColumnRenderer.text",
    ) {
        duration = fixed
            .get("simpleText")
            .and_then(Value::as_str)
            .map(ToOwned::to_owned)
            .or_else(|| {
                let t = first_run_text(fixed.get("runs"));
                if t.is_empty() {
                    None
                } else {
                    Some(t)
                }
            })
            .filter(|s| !s.is_empty());
    }
    if duration.is_none() {
        for (idx, runs) in cols.iter().enumerate() {
            if Some(idx) == title_index {
                continue;
            }
            if let Some(first) = runs.first() {
                if let Some(text) = first.get("text").and_then(Value::as_str) {
                    if is_duration_text(text) {
                        duration = Some(text.to_string());
                        break;
                    }
                }
            }
        }
    }

    let video_id = row_video_id(row).or_else(|| {
        if let Some(items) = at(row, "menu.menuRenderer.items").and_then(Value::as_array) {
            for item in items {
                if let Some(service) = item.get("menuServiceItemRenderer") {
                    if let Some(vid) = at(
                        service,
                        "serviceEndpoint.playlistEditEndpoint.actions.0.removedVideoId",
                    )
                    .and_then(Value::as_str)
                    {
                        return Some(vid.to_string());
                    }
                }
            }
        }
        None
    });

    let track_number = at(row, "index.runs.0.text")
        .and_then(Value::as_str)
        .and_then(|s| s.trim().parse::<u32>().ok());

    let (in_lib, pinned, ft, lat, like, credit) = parse_menu_data(row);
    let video_type = row_video_type(row).or_else(|| {
        at(
            row,
            "menu.menuRenderer.items.0.menuNavigationItemRenderer.navigationEndpoint.watchEndpoint.watchEndpointMusicSupportedConfigs.watchEndpointMusicConfig.musicVideoType",
        )
        .and_then(Value::as_str)
        .map(ToOwned::to_owned)
    });
    let duration_seconds = duration.as_deref().and_then(parse_duration_seconds);
    Some(SongItem {
        result_type: Some("song".into()),
        video_id,
        title,
        artists,
        album,
        duration,
        duration_seconds,
        video_type,
        track_number,
        thumbnails: thumbnails_from_renderer(row),
        is_available: row
            .get("musicItemRendererDisplayPolicy")
            .and_then(Value::as_str)
            .map(|s| s != "MUSIC_ITEM_RENDERER_DISPLAY_POLICY_GREY_OUT")
            .unwrap_or(true),
        is_explicit: at(
            row,
            "badges.0.musicInlineBadgeRenderer.accessibilityData.accessibilityData.label",
        )
        .and_then(Value::as_str)
        .map(|s| s.eq_ignore_ascii_case("explicit")),
        like_status: like,
        in_library: in_lib,
        pinned_to_listen_again: pinned,
        feedback_tokens: ft,
        listen_again_feedback_tokens: lat,
        credit_browse_id: credit,
        ..Default::default()
    })
}

/// Parser de pista de `playlistPanelRenderer` (watch playlist/cola/radio).
pub fn parse_watch_track(data: &Value) -> Option<SongItem> {
    if data.get("unplayableText").is_some() {
        return None;
    }
    let video_id = data.get("videoId")?.as_str()?.to_string();
    if video_id.is_empty() {
        return None;
    }
    let title = first_run_text(at(data, "title.runs"));
    let length = at(data, "lengthText.runs.0.text")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned);
    let thumbnails = parse_thumbnails(at(data, "thumbnail.thumbnails"));
    let video_type = at(
        data,
        "navigationEndpoint.watchEndpoint.watchEndpointMusicSupportedConfigs.watchEndpointMusicConfig.musicVideoType",
    )
    .and_then(Value::as_str)
    .map(ToOwned::to_owned);
    let byline = at(data, "longBylineText.runs")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let parsed = parse_song_runs(&byline, false);
    let (in_lib, pinned, ft, lat, like, credit) = parse_menu_data(data);
    Some(SongItem {
        result_type: Some("song".into()),
        video_id: Some(video_id),
        title,
        artists: parsed.artists,
        album: parsed.album,
        year: parsed.year,
        duration: length.clone(),
        duration_seconds: length.as_deref().and_then(parse_duration_seconds),
        length,
        video_type,
        thumbnails,
        is_available: true,
        like_status: like,
        in_library: in_lib,
        pinned_to_listen_again: pinned,
        feedback_tokens: ft,
        listen_again_feedback_tokens: lat,
        credit_browse_id: credit,
        ..Default::default()
    })
}

/// Extrae filas de búsqueda y el token de continuación de la respuesta.
pub fn extract_search_rows(response: &Value, filter: &str) -> (Vec<Value>, Option<String>) {
    let mut rows = Vec::new();
    let mut token = None;

    let sections: Vec<&Value> = if let Some(tabs) = at(
        response,
        "contents.tabbedSearchResultsRenderer.tabs.0.tabRenderer.content.sectionListRenderer.contents",
    )
    .and_then(Value::as_array)
    {
        tabs.iter().collect()
    } else if let Some(cont) = find_named_value(response, "musicShelfContinuation") {
        let mut out = Vec::new();
        if let Some(contents) = cont.get("contents").and_then(Value::as_array) {
            out.extend(contents);
        }
        token = continuation_token_from(cont);
        for row in out {
            if let Some(r) = row.get("musicResponsiveListItemRenderer") {
                rows.push(r.clone());
            } else if row.get("continuationItemRenderer").is_some() {
                if let Some(t) = extract_modern_continuation(&row) {
                    token = Some(t);
                }
            }
        }
        return (rows, token);
    } else if let Some(actions) = response
        .get("onResponseReceivedActions")
        .and_then(Value::as_array)
    {
        let mut out = Vec::new();
        for action in actions {
            if let Some(arr) = at(action, "appendContinuationItemsAction.continuationItems")
                .and_then(Value::as_array)
            {
                out.extend(arr.iter().cloned());
            }
        }
        for row in out {
            if let Some(r) = row.get("musicResponsiveListItemRenderer") {
                rows.push(r.clone());
            } else if row.get("continuationItemRenderer").is_some() {
                if let Some(t) = extract_modern_continuation(&row) {
                    token = Some(t);
                }
            }
        }
        return (rows, token);
    } else {
        Vec::new()
    };

    for section in sections {
        if let Some(shelf) = section.get("musicShelfRenderer") {
            token = token.or_else(|| continuation_token_from(shelf));
            if let Some(contents) = shelf.get("contents").and_then(Value::as_array) {
                for row in contents {
                    if let Some(r) = row.get("musicResponsiveListItemRenderer") {
                        rows.push(r.clone());
                    } else if row.get("continuationItemRenderer").is_some() {
                        if let Some(t) = extract_modern_continuation(row) {
                            token = Some(t);
                        }
                    }
                }
            }
        }
        if let Some(card) = section.get("musicCardShelfRenderer") {
            if let Some(contents) = card.get("contents").and_then(Value::as_array) {
                for row in contents {
                    if let Some(r) = row.get("musicResponsiveListItemRenderer") {
                        rows.push(r.clone());
                    }
                }
            }
            if let Some(t) = continuation_token_from(card) {
                token = token.or(Some(t));
            }
        }
    }
    let _ = filter;
    (rows, token)
}

fn continuation_token_from(node: &Value) -> Option<String> {
    node.get("continuations")
        .and_then(Value::as_array)
        .and_then(|a| a.first())
        .and_then(|c| {
            at(c, "nextContinuationData.continuation")
                .or_else(|| at(c, "nextRadioContinuationData.continuation"))
        })
        .and_then(Value::as_str)
        .map(ToOwned::to_owned)
}

/// Token de continuación moderno (`continuationItemRenderer`).
pub fn extract_modern_continuation(entry: &Value) -> Option<String> {
    let node = entry.get("continuationItemRenderer")?;
    if let Some(token) =
        at(node, "continuationEndpoint.continuationCommand.token").and_then(Value::as_str)
    {
        return Some(token.to_string());
    }
    let commands = at(node, "continuationEndpoint.commandExecutorCommand.commands")
        .and_then(Value::as_array)?;
    for cmd in commands {
        if let Some(request) = at(cmd, "continuationCommand.request").and_then(Value::as_str) {
            if request == "CONTINUATION_REQUEST_TYPE_BROWSE" {
                if let Some(token) = at(cmd, "continuationCommand.token").and_then(Value::as_str) {
                    return Some(token.to_string());
                }
            }
        }
        if let Some(token) = at(cmd, "continuationCommand.token").and_then(Value::as_str) {
            return Some(token.to_string());
        }
    }
    None
}

/// Parser de la respuesta de charts (`browse FEmusic_charts`).
pub fn parse_charts(response: &Value, requested_country: &str) -> Charts {
    let mut charts = Charts::default();
    let sections = at(
        response,
        "contents.singleColumnBrowseResultsRenderer.tabs.0.tabRenderer.content.sectionListRenderer.contents",
    )
    .and_then(Value::as_array);
    let Some(sections) = sections else {
        return charts;
    };
    if let Some(first) = sections.first() {
        if let Some(shelf) = first.get("musicShelfRenderer") {
            charts.selected_country = shelf
                .pointer("/subheaders/0/musicSideAlignedItemRenderer/startItems/0/musicSortFilterButtonRenderer/title/runs/0/text")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned);
            // Forma antigua: canciones inline en una estantería.
            if let Some(contents) = shelf.get("contents").and_then(Value::as_array) {
                for entry in contents {
                    if let Some(row) = entry.get("musicResponsiveListItemRenderer") {
                        if let Some(item) = parse_search_row(row, "songs", None) {
                            charts.legacy_songs.push(item);
                        }
                    }
                }
            }
        }
    }
    if let Some(mutations) =
        at(response, "frameworkUpdates.entityBatchUpdate.mutations").and_then(Value::as_array)
    {
        let mut countries = Vec::new();
        for mutation in mutations {
            if let Some(token) =
                at(mutation, "payload.musicFormBooleanChoice.opaqueToken").and_then(Value::as_str)
            {
                if !token.is_empty() && !countries.contains(&token.to_string()) {
                    countries.push(token.to_string());
                }
            }
        }
        charts.countries = countries;
    }

    let mut playlist_carousels: Vec<Vec<PlaylistRef>> = Vec::new();
    let mut artist_carousels: Vec<Vec<ChartArtist>> = Vec::new();
    for section in sections.iter().skip(1) {
        if let Some(shelf) = section.get("musicShelfRenderer") {
            if let Some(contents) = shelf.get("contents").and_then(Value::as_array) {
                for entry in contents {
                    if let Some(row) = entry.get("musicResponsiveListItemRenderer") {
                        if let Some(item) = parse_search_row(row, "songs", None) {
                            charts.legacy_songs.push(item);
                        }
                    }
                }
            }
            continue;
        }
        let Some(carousel) = section.get("musicCarouselShelfRenderer") else {
            continue;
        };
        let contents = carousel
            .get("contents")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let Some(first) = contents.first() else {
            continue;
        };
        if let Some(two_row) = first.get("musicTwoRowItemRenderer") {
            let bid = at(
                two_row,
                "title.runs.0.navigationEndpoint.browseEndpoint.browseId",
            )
            .and_then(Value::as_str)
            .unwrap_or("");
            if bid.starts_with("VL") {
                let list = contents
                    .iter()
                    .filter_map(|item| {
                        let r = item.get("musicTwoRowItemRenderer")?;
                        let title = first_run_text(at(r, "title.runs"));
                        let browse_id =
                            at(r, "title.runs.0.navigationEndpoint.browseEndpoint.browseId")
                                .or_else(|| at(r, "navigationEndpoint.browseEndpoint.browseId"))
                                .and_then(Value::as_str)
                                .unwrap_or("");
                        let playlist_id = browse_id.strip_prefix("VL").unwrap_or(browse_id);
                        if title.is_empty() || playlist_id.is_empty() {
                            return None;
                        }
                        Some(PlaylistRef {
                            title,
                            playlist_id: playlist_id.to_string(),
                            thumbnails: thumbnails_from_renderer(r),
                        })
                    })
                    .collect();
                playlist_carousels.push(list);
            }
        } else if first.get("musicResponsiveListItemRenderer").is_some() {
            let list = contents
                .iter()
                .filter_map(|item| {
                    let r = item.get("musicResponsiveListItemRenderer")?;
                    let title = first_run_text(at(
                        r,
                        "flexColumns.0.musicResponsiveListItemFlexColumnRenderer.text.runs",
                    ));
                    let browse_id = at(r, "navigationEndpoint.browseEndpoint.browseId")
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    if title.is_empty() || browse_id.is_empty() {
                        return None;
                    }
                    let subs_text = first_run_text(at(
                        r,
                        "flexColumns.1.musicResponsiveListItemFlexColumnRenderer.text.runs",
                    ));
                    let subscribers = subs_text.split_whitespace().next().map(ToOwned::to_owned);
                    let rank = at(
                        r,
                        "customIndexColumn.musicCustomIndexColumnRenderer.text.runs.0.text",
                    )
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned);
                    let trend_icon = at(
                        r,
                        "customIndexColumn.musicCustomIndexColumnRenderer.icon.iconType",
                    )
                    .and_then(Value::as_str)
                    .unwrap_or("");
                    let trend = match trend_icon {
                        "ARROW_DROP_UP" => Some("up".to_string()),
                        "ARROW_DROP_DOWN" => Some("down".to_string()),
                        "ARROW_CHART_NEUTRAL" => Some("neutral".to_string()),
                        _ => None,
                    };
                    Some(ChartArtist {
                        title,
                        browse_id: browse_id.to_string(),
                        subscribers,
                        rank,
                        trend,
                        thumbnails: thumbnails_from_renderer(r),
                    })
                })
                .collect();
            artist_carousels.push(list);
        }
    }

    let mut playlist_names: Vec<&str> = vec!["videos"];
    if requested_country == "US" {
        playlist_names.push("genres");
    } else if requested_country == "IN" {
        playlist_names.push("languages");
    }
    if playlist_carousels.len() > playlist_names.len() {
        let mut premium = vec!["daily", "weekly"];
        premium.extend_from_slice(&playlist_names[1..]);
        playlist_names = premium;
    }
    for (name, contents) in playlist_names
        .into_iter()
        .zip(playlist_carousels.into_iter())
    {
        match name {
            "videos" => charts.videos = contents,
            "genres" => charts.genres = contents,
            "daily" => charts.daily = contents,
            "weekly" => charts.weekly = contents,
            _ => {}
        }
    }
    if let Some(artists) = artist_carousels.into_iter().next() {
        charts.artists = artists;
    }
    charts
}

/// Reproduce `_pick_chart_playlist`: `trending → daily → top → primera`.
pub fn pick_chart_playlist(charts: &Charts) -> Option<String> {
    for section in [&charts.videos, &charts.genres] {
        let entries: Vec<&PlaylistRef> = section
            .iter()
            .filter(|e| !e.playlist_id.is_empty())
            .collect();
        if entries.is_empty() {
            continue;
        }
        for pref in ["trending", "daily", "top"] {
            if let Some(entry) = entries
                .iter()
                .find(|e| e.title.to_ascii_lowercase().contains(pref))
            {
                return Some(entry.playlist_id.clone());
            }
        }
        return Some(entries[0].playlist_id.clone());
    }
    None
}

/// Parser de letras nativas (`browse MPLYt…`).
pub fn parse_lyrics(response: &Value) -> Lyrics {
    let shelf = at(
        response,
        "contents.sectionListRenderer.contents.0.musicDescriptionShelfRenderer",
    );
    let lyrics = shelf
        .map(|s| runs_text(at(s, "description.runs")))
        .unwrap_or_default();
    if lyrics.is_empty() {
        if let Some(shelf) = find_named_value(response, "musicDescriptionShelfRenderer") {
            let text = runs_text(at(shelf, "description.runs"));
            let source = first_run_text(at(shelf, "footer.runs"));
            return Lyrics {
                lyrics: text,
                source: if source.is_empty() {
                    None
                } else {
                    Some(source)
                },
                has_timestamps: false,
            };
        }
    }
    let source = shelf
        .map(|s| first_run_text(at(s, "footer.runs")))
        .filter(|s| !s.is_empty());
    Lyrics {
        lyrics,
        source,
        has_timestamps: false,
    }
}

/// Parser de metadatos de `player`.
pub fn parse_song_player(response: &Value) -> SongPlayerMeta {
    let vd = response.get("videoDetails").cloned().unwrap_or(Value::Null);
    let md = at(response, "microformat.microformatDataRenderer");
    let video_id = vd
        .get("videoId")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let title = vd
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let author = vd
        .get("author")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let length_seconds = vd
        .get("lengthSeconds")
        .and_then(|v| {
            v.as_str()
                .and_then(|s| s.parse::<u32>().ok())
                .or_else(|| v.as_u64().map(|n| n as u32))
        })
        .unwrap_or(0);
    let view_count = vd.get("viewCount").and_then(|v| {
        v.as_str()
            .map(ToOwned::to_owned)
            .or_else(|| v.as_u64().map(|n| n.to_string()))
    });
    let music_video_type = vd
        .get("musicVideoType")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned);
    let genre = md
        .and_then(|m| m.get("genre"))
        .and_then(Value::as_str)
        .map(ToOwned::to_owned);
    let category = md
        .and_then(|m| m.get("category"))
        .and_then(Value::as_str)
        .map(ToOwned::to_owned);
    let available = at(response, "playabilityStatus.status")
        .and_then(Value::as_str)
        .map(|s| s == "OK")
        .unwrap_or(false);
    SongPlayerMeta {
        video_id,
        title,
        author,
        length_seconds,
        view_count,
        music_video_type,
        genre,
        category,
        playlist_track_count: 0,
        available,
    }
}

/// Parser de álbum (`browse MPREb_*`, header 2024 + secondaryContents).
pub fn parse_album(response: &Value) -> Album {
    let mut album = Album::default();
    let header = at(
        response,
        "contents.twoColumnBrowseResultsRenderer.tabs.0.tabRenderer.content.sectionListRenderer.contents.0.musicResponsiveHeaderRenderer",
    )
    .or_else(|| find_named_value(response, "musicResponsiveHeaderRenderer"));
    let Some(header) = header else {
        return album;
    };
    album.title = runs_text(at(header, "title.runs"));
    album.type_ = first_run_text(at(header, "subtitle.runs"));
    if album.type_.is_empty() {
        album.type_ = "Album".to_string();
    }
    let subtitle_runs = at(header, "subtitle.runs")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let parsed_sub = parse_song_runs(&subtitle_runs[subtitle_runs.len().min(2)..], false);
    album.year = parsed_sub.year;
    let strapline_runs = at(header, "straplineTextOne.runs")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    album.artists = parse_artists_runs(&strapline_runs);
    if let Some(desc_shelf) = find_named_value(header, "musicDescriptionShelfRenderer") {
        let desc = runs_text(at(desc_shelf, "description.runs"));
        if !desc.is_empty() {
            album.description = Some(desc);
        }
    }
    album.thumbnails = thumbnails_from_renderer(header);
    album.is_explicit = at(
        header,
        "subtitleBadges.0.musicInlineBadgeRenderer.accessibilityData.accessibilityData.label",
    )
    .and_then(Value::as_str)
    .map(|s| s.eq_ignore_ascii_case("explicit"));
    let second_runs = at(header, "secondSubtitle.runs")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if let Some(first) = second_runs.first() {
        let text = first.get("text").and_then(Value::as_str).unwrap_or("");
        album.track_count = text
            .split_whitespace()
            .next()
            .and_then(|n| n.parse::<u32>().ok());
    }
    if second_runs.len() > 2 {
        album.duration = second_runs[2]
            .get("text")
            .and_then(Value::as_str)
            .map(ToOwned::to_owned);
    } else if let Some(first) = second_runs.first() {
        album.duration = first
            .get("text")
            .and_then(Value::as_str)
            .map(ToOwned::to_owned);
    }
    if let Some(buttons) = header.get("buttons").and_then(Value::as_array) {
        for b in buttons {
            if let Some(play) = b.get("musicPlayButtonRenderer") {
                album.audio_playlist_id = at(
                    play,
                    "playNavigationEndpoint.watchPlaylistEndpoint.playlistId",
                )
                .or_else(|| at(play, "playNavigationEndpoint.watchEndpoint.playlistId"))
                .and_then(Value::as_str)
                .map(ToOwned::to_owned);
            }
            if let Some(toggle) = b.get("toggleButtonRenderer") {
                if let Some(status) =
                    at(toggle, "defaultServiceEndpoint.likeEndpoint.status").and_then(Value::as_str)
                {
                    album.like_status = Some(map_like_status(status));
                }
            }
        }
    }
    if let Some(section_list) = at(
        response,
        "contents.twoColumnBrowseResultsRenderer.secondaryContents.sectionListRenderer.contents",
    )
    .and_then(Value::as_array)
    {
        for section in section_list {
            if let Some(shelf) = section.get("musicShelfRenderer") {
                if let Some(contents) = shelf.get("contents").and_then(Value::as_array) {
                    for entry in contents {
                        if let Some(row) = entry.get("musicResponsiveListItemRenderer") {
                            if let Some(mut track) = parse_playlist_item(row, true) {
                                if track.artists.is_empty() {
                                    track.artists = album.artists.clone();
                                }
                                track.album = Some(AlbumRef {
                                    name: album.title.clone(),
                                    id: None,
                                });
                                album.tracks.push(track);
                            }
                        }
                    }
                    break;
                }
            }
            if let Some(carousel) = section.get("musicCarouselShelfRenderer") {
                if let Some(contents) = carousel.get("contents").and_then(Value::as_array) {
                    let list: Vec<AlbumSummary> = contents
                        .iter()
                        .filter_map(|i| i.get("musicTwoRowItemRenderer"))
                        .filter_map(parse_album_item)
                        .collect();
                    let item_size = carousel
                        .get("itemSize")
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    if item_size == "COLLECTION_STYLE_ITEM_SIZE_MEDIUM" {
                        album.other_versions = list;
                    } else if item_size == "COLLECTION_STYLE_ITEM_SIZE_SMALL" {
                        album.related_recommendations = list;
                    }
                }
            }
        }
    }
    if !album.tracks.is_empty() {
        album.duration_seconds = Some(
            album
                .tracks
                .iter()
                .filter_map(|t| t.duration_seconds)
                .sum::<u32>(),
        );
    }
    album
}

/// Parser de ficha de artista (`browse UC*`).
pub fn parse_artist(response: &Value) -> ArtistInfo {
    let mut info = ArtistInfo::default();
    let Some(header) = response
        .get("header")
        .and_then(|h| h.get("musicImmersiveHeaderRenderer"))
    else {
        return info;
    };
    info.name = runs_text(at(header, "title.runs"));
    info.thumbnails = thumbnails_from_renderer(header);
    info.channel_id = at(
        header,
        "subscriptionButton.subscribeButtonRenderer.channelId",
    )
    .and_then(Value::as_str)
    .map(ToOwned::to_owned);
    info.subscribers = at(
        header,
        "subscriptionButton.subscribeButtonRenderer.subscriberCountText.runs.0.text",
    )
    .and_then(Value::as_str)
    .map(ToOwned::to_owned);
    info.monthly_listeners = at(header, "monthlyListenerCount.runs.0.text")
        .and_then(Value::as_str)
        .map(|s| {
            s.replace(" monthly audience", "")
                .replace(" monthly listeners", "")
        });
    info.shuffle_id = at(
        header,
        "playButton.buttonRenderer.navigationEndpoint.watchPlaylistEndpoint.playlistId",
    )
    .or_else(|| {
        at(
            header,
            "playButton.buttonRenderer.navigationEndpoint.watchEndpoint.playlistId",
        )
    })
    .and_then(Value::as_str)
    .map(ToOwned::to_owned);
    info.radio_id = at(
        header,
        "startRadioButton.buttonRenderer.navigationEndpoint.watchPlaylistEndpoint.playlistId",
    )
    .or_else(|| {
        at(
            header,
            "startRadioButton.buttonRenderer.navigationEndpoint.watchEndpoint.playlistId",
        )
    })
    .and_then(Value::as_str)
    .map(ToOwned::to_owned);

    let header_desc = runs_text(at(header, "description.runs"));
    if !header_desc.is_empty() {
        info.description = Some(header_desc);
    }

    let sections = at(
        response,
        "contents.singleColumnBrowseResultsRenderer.tabs.0.tabRenderer.content.sectionListRenderer.contents",
    )
    .and_then(Value::as_array)
    .cloned()
    .unwrap_or_default();

    for section in &sections {
        if let Some(shelf) = section.get("musicShelfRenderer") {
            let title_run = at(shelf, "title.runs.0");
            let browse_id = title_run
                .and_then(|r| at(r, "navigationEndpoint.browseEndpoint.browseId"))
                .and_then(Value::as_str)
                .map(ToOwned::to_owned);
            let results: Vec<SongItem> = shelf
                .get("contents")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|entry| entry.get("musicResponsiveListItemRenderer"))
                        .filter_map(|row| parse_playlist_item(row, false))
                        .collect()
                })
                .unwrap_or_default();
            if !results.is_empty() || info.songs.results.is_empty() {
                info.songs = ArtistSection {
                    browse_id,
                    params: None,
                    results,
                };
            }
        }
        if let Some(shelf) = section.get("musicDescriptionShelfRenderer") {
            let desc = runs_text(at(shelf, "description.runs"));
            if !desc.is_empty() {
                info.description = Some(desc);
            }
            if let Some(views) = at(shelf, "subheader.runs.0.text").and_then(Value::as_str) {
                info.views = Some(views.to_string());
            }
        }
        let Some(carousel) = section.get("musicCarouselShelfRenderer") else {
            continue;
        };
        let title_run = at(
            carousel,
            "header.musicCarouselShelfBasicHeaderRenderer.title.runs.0",
        );
        let title = title_run
            .and_then(|r| r.get("text"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_ascii_lowercase();
        let browse_id = title_run
            .and_then(|r| at(r, "navigationEndpoint.browseEndpoint.browseId"))
            .and_then(Value::as_str)
            .map(ToOwned::to_owned);
        let params = title_run
            .and_then(|r| at(r, "navigationEndpoint.browseEndpoint.params"))
            .and_then(Value::as_str)
            .map(ToOwned::to_owned);
        let contents = carousel
            .get("contents")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        if title == "albums" {
            info.albums = ArtistSection {
                browse_id,
                params,
                results: contents
                    .iter()
                    .filter_map(|i| i.get("musicTwoRowItemRenderer"))
                    .filter_map(parse_album_item)
                    .collect(),
            };
        } else if title.contains("singles") {
            info.singles = ArtistSection {
                browse_id,
                params,
                results: contents
                    .iter()
                    .filter_map(|i| i.get("musicTwoRowItemRenderer"))
                    .filter_map(parse_album_item)
                    .collect(),
            };
        } else if title == "videos" {
            info.videos = ArtistSection {
                browse_id,
                params,
                results: contents
                    .iter()
                    .filter_map(|i| i.get("musicTwoRowItemRenderer"))
                    .filter_map(parse_video_two_row)
                    .collect(),
            };
        } else if title.contains("fans might also like") || title.contains("related") {
            info.related = ArtistSection {
                browse_id: None,
                params: None,
                results: contents
                    .iter()
                    .filter_map(|i| i.get("musicTwoRowItemRenderer"))
                    .filter_map(parse_related_artist)
                    .collect(),
            };
        }
    }
    info
}

fn parse_video_two_row(item: &Value) -> Option<SongItem> {
    let title = first_run_text(at(item, "title.runs"));
    let video_id = at(item, "navigationEndpoint.watchEndpoint.videoId")
        .or_else(|| {
            at(
                item,
                "title.runs.0.navigationEndpoint.watchEndpoint.videoId",
            )
        })
        .and_then(Value::as_str)?
        .to_string();
    let subtitle_runs = at(item, "subtitle.runs")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let artists = parse_artists_runs(&subtitle_runs);
    let views = subtitle_runs
        .last()
        .and_then(|r| r.get("text"))
        .and_then(Value::as_str)
        .and_then(|t| t.split_whitespace().next())
        .map(ToOwned::to_owned);
    let playlist_id = at(
        item,
        "thumbnailOverlay.musicItemThumbnailOverlayRenderer.content.musicPlayButtonRenderer.playNavigationEndpoint.watchEndpoint.playlistId",
    )
    .or_else(|| at(item, "navigationEndpoint.watchEndpoint.playlistId"))
    .and_then(Value::as_str)
    .map(ToOwned::to_owned);
    Some(SongItem {
        result_type: Some("video".into()),
        video_id: Some(video_id),
        title,
        artists,
        views,
        playlist_id,
        thumbnails: thumbnails_from_renderer(item),
        ..Default::default()
    })
}

fn parse_related_artist(item: &Value) -> Option<RelatedArtist> {
    let title = first_run_text(at(item, "title.runs"));
    let browse_id = at(
        item,
        "title.runs.0.navigationEndpoint.browseEndpoint.browseId",
    )
    .or_else(|| at(item, "navigationEndpoint.browseEndpoint.browseId"))
    .and_then(Value::as_str)
    .unwrap_or_default()
    .to_string();
    if title.is_empty() || browse_id.is_empty() {
        return None;
    }
    let subscribers = at(item, "subtitle.runs.0.text")
        .and_then(Value::as_str)
        .and_then(|t| t.split_whitespace().next())
        .map(ToOwned::to_owned);
    Some(RelatedArtist {
        title,
        browse_id,
        subscribers,
        thumbnails: thumbnails_from_renderer(item),
    })
}

pub fn parse_watch_tabs(response: &Value) -> (HashMap<String, String>, bool) {
    let mut map = HashMap::new();
    let mut has_queue = false;
    let tabs = at(
        response,
        "contents.singleColumnMusicWatchNextResultsRenderer.tabbedRenderer.watchNextTabbedResultsRenderer.tabs",
    )
    .and_then(Value::as_array);
    let Some(tabs) = tabs else {
        return (map, has_queue);
    };
    for tab in tabs {
        let Some(tr) = tab.get("tabRenderer") else {
            continue;
        };
        if tr.get("unselectable").is_some() {
            continue;
        }
        if at(tr, "content.musicQueueRenderer").is_some() {
            has_queue = true;
        }
        let page_type = at(
            tr,
            "endpoint.browseEndpoint.browseEndpointContextSupportedConfigs.browseEndpointContextMusicConfig.pageType",
        )
        .and_then(Value::as_str);
        let browse_id = at(tr, "endpoint.browseEndpoint.browseId").and_then(Value::as_str);
        if let (Some(pt), Some(bid)) = (page_type, browse_id) {
            if !bid.is_empty() {
                map.insert(pt.to_string(), bid.to_string());
            }
        }
    }
    (map, has_queue)
}

/// Parser puro de una respuesta `next` (expuesto para tests offline).
pub fn parse_watch_response(response: &Value, limit: usize) -> WatchPlaylist {
    let (mut tab_ids, _) = parse_watch_tabs(response);
    let lyrics = tab_ids.remove("MUSIC_PAGE_TYPE_TRACK_LYRICS");
    let related = tab_ids.remove("MUSIC_PAGE_TYPE_TRACK_RELATED");
    let mut tracks = Vec::new();
    let mut playlist_id = None;
    if let Some(panel) = find_named_value(response, "playlistPanelRenderer") {
        if let Some(arr) = panel.get("contents").and_then(Value::as_array) {
            for entry in arr {
                if let Some(renderer) = entry.get("playlistPanelVideoRenderer") {
                    if let Some(track) = parse_watch_track(renderer) {
                        tracks.push(track);
                    }
                } else if entry.get("playlistPanelVideoWrapperRenderer").is_some() {
                    if let Some(renderer) =
                        at(entry, "playlistPanelVideoWrapperRenderer.primaryRenderer")
                    {
                        if let Some(mut track) = parse_watch_track(renderer) {
                            if let Some(cp) = at(
                                entry,
                                "playlistPanelVideoWrapperRenderer.counterpart.0.counterpartRenderer",
                            ) {
                                if let Some(cp) = parse_watch_track(cp) {
                                    track.counterpart = Some(Box::new(cp));
                                }
                            }
                            tracks.push(track);
                        }
                    }
                }
            }
        }
        playlist_id = panel
            .get("contents")
            .and_then(Value::as_array)
            .and_then(|arr| {
                arr.iter().find_map(|x| {
                    at(
                        x,
                        "playlistPanelVideoRenderer.navigationEndpoint.watchEndpoint.playlistId",
                    )
                    .or_else(|| {
                        at(
                            x,
                            "playlistPanelVideoWrapperRenderer.primaryRenderer.playlistPanelVideoRenderer.navigationEndpoint.watchEndpoint.playlistId",
                        )
                    })
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned)
                })
            })
            .or_else(|| {
                panel
                    .get("playlistId")
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned)
            });
    }
    if limit > 0 {
        tracks.truncate(limit);
    }
    WatchPlaylist {
        tracks,
        playlist_id,
        lyrics,
        related,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> Value {
        let raw = match name {
            "search_songs.json" => include_str!("fixtures/search_songs.json"),
            "search_albums.json" => include_str!("fixtures/search_albums.json"),
            "search_artists.json" => include_str!("fixtures/search_artists.json"),
            "search_videos.json" => include_str!("fixtures/search_videos.json"),
            "charts_us.json" => include_str!("fixtures/charts_us.json"),
            "playlist_chart.json" => include_str!("fixtures/playlist_chart.json"),
            "playlist_ola.json" => include_str!("fixtures/playlist_ola.json"),
            "playlist_ola_cont.json" => include_str!("fixtures/playlist_ola_cont.json"),
            "player_song.json" => include_str!("fixtures/player_song.json"),
            "next_watch.json" => include_str!("fixtures/next_watch.json"),
            "next_radio.json" => include_str!("fixtures/next_radio.json"),
            "lyrics.json" => include_str!("fixtures/lyrics.json"),
            "album.json" => include_str!("fixtures/album.json"),
            "artist.json" => include_str!("fixtures/artist.json"),
            "artist_albums.json" => include_str!("fixtures/artist_albums.json"),
            _ => panic!("fixture desconocida: {name}"),
        };
        let wrapper: Value = serde_json::from_str(raw).expect("fixture JSON válido");
        wrapper.get("response").cloned().unwrap_or(wrapper)
    }

    fn playlist_tracks(response: &Value) -> Vec<SongItem> {
        let shelf = find_named_value(response, "musicPlaylistShelfRenderer").unwrap();
        shelf
            .get("contents")
            .and_then(Value::as_array)
            .unwrap()
            .iter()
            .filter_map(|e| e.get("musicResponsiveListItemRenderer"))
            .filter_map(|row| parse_playlist_item(row, false))
            .filter(|s| s.video_id.is_some())
            .collect()
    }

    #[test]
    fn test_search_songs_fixture() {
        let response = fixture("search_songs.json");
        let (rows, token) = extract_search_rows(&response, "songs");
        let first = parse_search_row(&rows[0], "songs", None).unwrap();
        assert_eq!(first.result_type.as_deref(), Some("song"));
        assert_eq!(first.video_id.as_deref(), Some("4D7u5KF7SP8"));
        assert_eq!(
            first.title,
            "Get Lucky (feat. Pharrell Williams and Nile Rodgers)"
        );
        assert_eq!(first.artists.len(), 3);
        assert_eq!(first.artists[0].name, "Daft Punk");
        assert_eq!(
            first.album.as_ref().unwrap().id.as_deref(),
            Some("MPREb_K8qWMWVqXGi")
        );
        assert_eq!(first.duration_seconds, Some(370));
        assert_eq!(first.views.as_deref(), Some("1.9B"));
        assert!(token.is_some());
        assert_eq!(rows.len(), 20);
    }

    #[test]
    fn test_search_albums_artists_videos_fixtures() {
        let albums = fixture("search_albums.json");
        let (rows, _) = extract_search_rows(&albums, "albums");
        let album = parse_search_row(&rows[0], "albums", None).unwrap();
        assert_eq!(album.browse_id.as_deref(), Some("MPREb_vbojUXJfN6o"));
        assert_eq!(album.type_.as_deref(), Some("Single"));
        assert_eq!(album.year.as_deref(), Some("2014"));
        assert_eq!(album.artists[0].name, "Mega Tracks Karaoke Band");

        let artists = fixture("search_artists.json");
        let (rows, _) = extract_search_rows(&artists, "artists");
        let artist = parse_search_row(&rows[0], "artists", None).unwrap();
        assert_eq!(artist.result_type.as_deref(), Some("artist"));
        assert_eq!(artist.title, "Daft Punk");
        assert_eq!(
            artist.browse_id.as_deref(),
            Some("UCRr1xG_2WIDs18a6cIiCxeA")
        );

        let videos = fixture("search_videos.json");
        let (rows, _) = extract_search_rows(&videos, "videos");
        let video = parse_search_row(&rows[0], "videos", None).unwrap();
        assert_eq!(video.result_type.as_deref(), Some("video"));
        assert_eq!(video.video_id.as_deref(), Some("5NV6Rdv1a3I"));
        assert_eq!(video.video_type.as_deref(), Some("MUSIC_VIDEO_TYPE_OMV"));
        assert_eq!(video.views.as_deref(), Some("889M"));
        assert_eq!(video.duration_seconds, Some(249));
    }

    #[test]
    fn test_charts_and_playlist_fixtures() {
        let charts = parse_charts(&fixture("charts_us.json"), "US");
        assert_eq!(charts.selected_country.as_deref(), Some("United States"));
        assert!(charts.countries.contains(&"US".to_string()));
        assert!(charts
            .videos
            .iter()
            .any(|p| p.title.contains("Trending 20")));
        assert!(!charts.genres.is_empty());
        assert!(!charts.artists.is_empty());
        assert_eq!(charts.artists[0].title, "Fuerza Regida");
        let chosen = pick_chart_playlist(&charts).unwrap();
        assert!(chosen.starts_with("OLAK5uy_") || chosen.starts_with("PL"));

        let tracks = playlist_tracks(&fixture("playlist_chart.json"));
        assert_eq!(tracks.len(), 20);
        assert_eq!(tracks[0].video_id.as_deref(), Some("cIXnslm1D9Y"));
        assert_eq!(tracks[0].title, "Suzuki");
        assert_eq!(tracks[0].artists[0].name, "Fuerza Regida");
    }

    #[test]
    fn test_playlist_ola_continuations() {
        let first = fixture("playlist_ola.json");
        let shelf = find_named_value(&first, "musicPlaylistShelfRenderer").unwrap();
        let contents = shelf.get("contents").and_then(Value::as_array).unwrap();
        let rows: Vec<SongItem> = contents
            .iter()
            .filter_map(|e| e.get("musicResponsiveListItemRenderer"))
            .filter_map(|r| parse_playlist_item(r, false))
            .collect();
        assert_eq!(rows.len(), 100);
        let last = contents.last().unwrap();
        let token = extract_modern_continuation(last).unwrap();
        assert!(!token.is_empty());

        let cont = fixture("playlist_ola_cont.json");
        let items = at(
            &cont,
            "onResponseReceivedActions.0.appendContinuationItemsAction.continuationItems",
        )
        .and_then(Value::as_array)
        .unwrap();
        let more: Vec<SongItem> = items
            .iter()
            .filter_map(|e| e.get("musicResponsiveListItemRenderer"))
            .filter_map(|r| parse_playlist_item(r, false))
            .filter(|s| s.video_id.is_some())
            .collect();
        assert_eq!(more.len(), 47);
    }

    #[test]
    fn test_player_and_watch_fixtures() {
        let player = parse_song_player(&fixture("player_song.json"));
        assert_eq!(player.video_id, "4D7u5KF7SP8");
        assert_eq!(
            player.title,
            "Get Lucky (feat. Pharrell Williams and Nile Rodgers)"
        );
        assert_eq!(player.length_seconds, 370);
        assert_eq!(player.view_count.as_deref(), Some("362733332"));
        assert_eq!(player.genre, None);
        assert_eq!(player.category.as_deref(), Some("Music"));
        assert!(player.available);

        for name in ["next_watch.json", "next_radio.json"] {
            let watch = parse_watch_response(&fixture(name), 50);
            assert_eq!(watch.tracks.len(), 50);
            assert_eq!(watch.playlist_id.as_deref(), Some("RDAMVM4D7u5KF7SP8"));
            assert_eq!(watch.lyrics.as_deref(), Some("MPLYt_K8qWMWVqXGi-8"));
            assert_eq!(watch.related.as_deref(), Some("MPTRt_K8qWMWVqXGi-8"));
            let t = &watch.tracks[0];
            assert_eq!(t.video_id.as_deref(), Some("4D7u5KF7SP8"));
            assert_eq!(t.artists.len(), 3);
            assert_eq!(t.album.as_ref().unwrap().name, "Random Access Memories");
            assert_eq!(t.year.as_deref(), Some("2013"));
            assert_eq!(t.video_type.as_deref(), Some("MUSIC_VIDEO_TYPE_ATV"));
            assert_eq!(t.duration_seconds, Some(370));
        }
        let raw = fixture("next_watch.json");
        let panel = find_named_value(&raw, "playlistPanelRenderer").unwrap();
        assert_eq!(
            at(
                panel,
                "continuations.0.nextRadioContinuationData.continuation"
            )
            .and_then(Value::as_str),
            Some("REDACTED_TOKEN")
        );
    }

    #[test]
    fn test_lyrics_album_artist_albums_fixtures() {
        let lyrics = parse_lyrics(&fixture("lyrics.json"));
        assert!(lyrics.lyrics.starts_with("Like the legend of the phoenix"));
        assert!(lyrics.lyrics.contains("We're up all night to get lucky"));
        assert_eq!(lyrics.source.as_deref(), Some("Source: Musixmatch"));

        let album = parse_album(&fixture("album.json"));
        assert_eq!(
            album.title,
            "Get Lucky (Originally Performed by Daft Punk & Pharrell Williams) [Karaoke Version]"
        );
        assert_eq!(album.type_, "Single");
        assert_eq!(album.year.as_deref(), Some("2014"));
        assert_eq!(album.artists[0].name, "Mega Tracks Karaoke Band");
        assert_eq!(album.tracks.len(), 3);
        assert_eq!(album.tracks[0].video_id.as_deref(), Some("-32VNj3BVwM"));
        assert_eq!(album.tracks[0].track_number, Some(1));
        assert_eq!(album.tracks[0].duration_seconds, Some(257));

        let artist = parse_artist(&fixture("artist.json"));
        assert_eq!(artist.name, "Daft Punk");
        assert_eq!(artist.subscribers.as_deref(), Some("7.24M"));
        assert_eq!(artist.monthly_listeners.as_deref(), Some("74.8M"));
        assert_eq!(artist.views.as_deref(), Some("6,128,496,727 views"));
        assert!(artist
            .description
            .as_deref()
            .unwrap_or("")
            .starts_with("Daft Punk were"));
        assert_eq!(artist.songs.results.len(), 5);
        assert_eq!(
            artist.songs.browse_id.as_deref(),
            Some("VLOLAK5uy_lNVBcjNtiCwq-n95uoxJ-Gd4vsfMkyZNs")
        );
        assert_eq!(artist.albums.results.len(), 10);
        assert!(artist.albums.params.is_some());
        assert_eq!(
            artist.albums.browse_id.as_deref(),
            Some("MPADUCRr1xG_2WIDs18a6cIiCxeA")
        );
        assert_eq!(artist.singles.results.len(), 10);
        assert_eq!(artist.related.results.len(), 10);
        assert_eq!(artist.related.results[0].title, "Miho Hatori");
        assert_eq!(
            artist.related.results[0].subscribers.as_deref(),
            Some("4.17K")
        );

        let albums_resp = fixture("artist_albums.json");
        let grid = find_named_value(&albums_resp, "gridRenderer").unwrap();
        let items = grid.get("items").and_then(Value::as_array).unwrap();
        let summaries: Vec<AlbumSummary> = items
            .iter()
            .filter_map(|i| i.get("musicTwoRowItemRenderer"))
            .filter_map(parse_album_item)
            .collect();
        assert_eq!(summaries.len(), 11);
        assert_eq!(summaries[0].browse_id, "MPREb_OgeEnoHTsCm");
        assert_eq!(summaries[0].year.as_deref(), Some("2023"));
    }

    #[test]
    fn test_edge_cases_no_panic() {
        let empty = json!({});
        assert_eq!(parse_charts(&empty, "US").videos.len(), 0);
        assert_eq!(parse_lyrics(&empty).lyrics, "");
        assert_eq!(parse_album(&empty).tracks.len(), 0);
        assert_eq!(parse_artist(&empty).name, "");
        assert_eq!(parse_watch_response(&empty, 10).tracks.len(), 0);
        assert_eq!(parse_song_player(&empty).length_seconds, 0);
        assert!(!parse_song_player(&empty).available);
        assert!(parse_search_row(&empty, "songs", None).is_none());
        assert!(parse_album_item(&empty).is_none());
        assert!(parse_playlist_item(&empty, false).is_none());
        assert!(parse_watch_track(&empty).is_none());
        let (rows, token) = extract_search_rows(&empty, "songs");
        assert!(rows.is_empty() && token.is_none());
    }
}
