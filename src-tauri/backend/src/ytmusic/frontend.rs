//! Adaptadores de los modelos de dominio al JSON exacto que consume el
//! frontend de OpenWave (paridad con `backend/routes/search.py`,
//! `backend/routes/songs.py` y `backend/utils.py`).

use serde_json::{json, Value};

use crate::config::AppConfig;
use crate::contracts::Thumbnail;
use crate::utils::{
    best_thumb, best_thumb_raw, clean_artist_name, enrich_local_flags, fmt_song, fmt_thumbs,
    parse_duration, upgrade_goog_url,
};

use super::models::{Album, AlbumSummary, ArtistInfo, RelatedArtist, SongItem};

fn raw_thumbs(thumbs: &[Thumbnail]) -> Value {
    serde_json::to_value(thumbs).unwrap_or(Value::Null)
}

fn thumbs_to_values(thumbs: Vec<Thumbnail>) -> Vec<Value> {
    thumbs
        .into_iter()
        .map(|t| json!({"url": t.url, "width": t.width, "height": t.height}))
        .collect()
}

/// Igual que el patrón de artistas del backend Python: mejor miniatura por
/// área y, si es googleusercontent, forzada a `w576-h576`.
pub fn best_thumb_576(thumbs: &[Thumbnail]) -> String {
    let Some(best) = thumbs
        .iter()
        .max_by_key(|t| (t.width as u64) * (t.height as u64))
    else {
        return String::new();
    };
    if best.url.contains("googleusercontent.com") {
        upgrade_goog_url(&best.url, 576)
    } else {
        best.url.clone()
    }
}

/// Canción normalizada `fmt_song` del backend Python (incluye flags locales).
pub fn frontend_song(item: &SongItem, config: &AppConfig) -> Value {
    let raw = serde_json::to_value(item).unwrap_or(Value::Null);
    let song = fmt_song(&raw, config);
    serde_json::to_value(song).unwrap_or(Value::Null)
}

/// Envoltorio de `/search`: `{results, artists, albums}`.
pub fn frontend_search_results(
    songs: &[SongItem],
    artists: &[SongItem],
    albums: &[SongItem],
    config: &AppConfig,
) -> Value {
    let results: Vec<Value> = songs
        .iter()
        .filter(|r| {
            r.result_type.as_deref() == Some("song")
                && r.video_id
                    .as_deref()
                    .map(|v| !v.is_empty())
                    .unwrap_or(false)
        })
        .map(|r| frontend_song(r, config))
        .collect();

    let artists_out: Vec<Value> = artists
        .iter()
        .filter(|r| r.result_type.as_deref() == Some("artist"))
        .map(|r| {
            let thumb = best_thumb_576(&r.thumbnails);
            let thumbnails = if thumb.is_empty() {
                Vec::new()
            } else {
                vec![json!({"url": thumb, "width": 576, "height": 576})]
            };
            json!({
                "browseId": r.browse_id.clone().unwrap_or_default(),
                "name": r.title,
                "subscribers": r.subscribers.clone().unwrap_or_default(),
                "thumbnail": thumb,
                "thumbnails": thumbnails,
            })
        })
        .collect();

    let albums_out: Vec<Value> = albums
        .iter()
        .filter(|r| r.result_type.as_deref() == Some("album"))
        .map(|r| {
            let thumbs = raw_thumbs(&r.thumbnails);
            let thumb = best_thumb_raw(&thumbs);
            let thumbnails = thumbs_to_values(fmt_thumbs(&thumbs));
            let artist = r
                .artists
                .iter()
                .filter(|a| !a.name.is_empty())
                .map(|a| a.name.clone())
                .collect::<Vec<_>>()
                .join(", ");
            let album_type = r
                .type_
                .clone()
                .filter(|t| !t.is_empty())
                .unwrap_or_else(|| "Album".to_string());
            json!({
                "browseId": r.browse_id.clone().unwrap_or_default(),
                "title": r.title,
                "artist": artist,
                "year": r.year.clone().unwrap_or_default(),
                "type": album_type,
                "thumbnail": thumb,
                "thumbnails": thumbnails,
            })
        })
        .collect();

    json!({
        "results": results,
        "artists": artists_out,
        "albums": albums_out,
    })
}

/// Vídeo para `/search/videos` (misma forma que el adaptador yt-dlp actual).
pub fn frontend_search_video(item: &SongItem, _config: &AppConfig) -> Value {
    let artist = item
        .artists
        .iter()
        .map(|a| a.name.trim())
        .find(|n| !n.is_empty() && clean_artist_name(n))
        .unwrap_or("")
        .to_string();
    let thumbs = raw_thumbs(&item.thumbnails);
    let thumbnails = fmt_thumbs(&thumbs);
    let thumbnail = thumbnails
        .last()
        .map(|t| t.url.clone())
        .filter(|u| !u.is_empty())
        .unwrap_or_else(|| best_thumb(&thumbs));
    json!({
        "videoId": item.video_id.clone().unwrap_or_default(),
        "title": item.title,
        "artist": artist,
        "duration": item.duration_seconds.unwrap_or(0),
        "thumbnail": thumbnail,
        "thumbnails": thumbs_to_values(thumbnails),
        "views": item.views.clone().unwrap_or_default(),
        "isVideo": true,
        "videoType": item.video_type,
    })
}

/// Ítem de tendencias/charts (`{videoId,title,artist,thumbnail,duration}`).
pub fn frontend_trending_song(item: &SongItem) -> Value {
    let artist = item
        .artists
        .iter()
        .map(|a| a.name.trim())
        .filter(|n| !n.is_empty())
        .collect::<Vec<_>>()
        .join(", ");
    let thumbs = raw_thumbs(&item.thumbnails);
    let thumbnail = best_thumb(&thumbs);
    json!({
        "videoId": item.video_id.clone().unwrap_or_default(),
        "title": item.title,
        "artist": artist,
        "thumbnail": thumbnail,
        "duration": item.duration_seconds.unwrap_or(0),
    })
}

fn join_artist_names(names: &[String]) -> String {
    names
        .iter()
        .map(|n| n.trim())
        .filter(|n| !n.is_empty())
        .collect::<Vec<_>>()
        .join(", ")
}

/// Álbum/EP/single de carrusel de artista o discografía.
pub fn frontend_artist_album(summary: &AlbumSummary, default_type: &str) -> Value {
    let thumbs = raw_thumbs(&summary.thumbnails);
    let thumbnails = thumbs_to_values(fmt_thumbs(&thumbs));
    json!({
        "browseId": summary.browse_id,
        "title": summary.title,
        "year": summary.year.clone().unwrap_or_default(),
        "type": summary
            .type_
            .clone()
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| default_type.to_string()),
        "thumbnail": best_thumb_raw(&thumbs),
        "thumbnails": thumbnails,
    })
}

/// Ordena álbumes/singles del más reciente al más antiguo (sin año al final,
/// conservando el orden relativo). Igual que `_sort_newest_first` de Python.
pub fn sort_album_summaries_newest(items: &mut [AlbumSummary]) {
    items.sort_by_key(|a| {
        std::cmp::Reverse(
            a.year
                .as_deref()
                .filter(|y| !y.is_empty() && y.chars().all(|c| c.is_ascii_digit()))
                .and_then(|y| y.parse::<i64>().ok())
                .unwrap_or(-1),
        )
    });
}

/// Álbum completo con pistas (`/album/{browse_id}`).
pub fn frontend_album(album: &Album, config: &AppConfig) -> Value {
    let album_thumbs = raw_thumbs(&album.thumbnails);
    let thumbnails = thumbs_to_values(fmt_thumbs(&album_thumbs));
    let thumbnail = best_thumb_raw(&album_thumbs);
    let album_artist = join_artist_names(
        &album
            .artists
            .iter()
            .map(|a| a.name.clone())
            .collect::<Vec<_>>(),
    );
    let artist_browse = album
        .artists
        .first()
        .and_then(|a| a.id.clone())
        .unwrap_or_default();

    let mut tracks: Vec<Value> = Vec::new();
    for t in &album.tracks {
        let Some(vid) = t.video_id.as_deref().filter(|v| !v.is_empty()) else {
            continue;
        };
        let mut art = t
            .artists
            .iter()
            .filter(|a| clean_artist_name(&a.name))
            .map(|a| a.name.clone())
            .collect::<Vec<_>>();
        if art.is_empty() {
            art = album
                .artists
                .iter()
                .filter(|a| !a.name.is_empty())
                .map(|a| a.name.clone())
                .collect();
        }
        let artist = join_artist_names(&art);
        let duration = t.duration_seconds.filter(|d| *d > 0).unwrap_or_else(|| {
            t.duration
                .as_deref()
                .map(|d| parse_duration(&Value::String(d.to_string())) as u32)
                .unwrap_or(0)
        });
        tracks.push(json!({
            "videoId": vid,
            "title": t.title,
            "artist": artist,
            "thumbnail": thumbnail,
            "thumbnails": thumbnails,
            "duration": duration,
            "trackNumber": t.track_number.unwrap_or(0),
        }));
    }
    enrich_local_flags(&mut tracks, config);

    json!({
        "title": album.title,
        "artist": album_artist,
        "artistBrowseId": artist_browse,
        "year": album.year.clone().unwrap_or_default(),
        "type": if album.type_.is_empty() { "Album".to_string() } else { album.type_.clone() },
        "thumbnail": thumbnail,
        "thumbnails": thumbnails,
        "tracks": tracks,
    })
}

/// Resumen de álbum exacto para `/song/album/{video_id}`.
pub fn frontend_song_album(browse_id: &str, album: &Album, fallback_title: &str) -> Value {
    let thumbs = raw_thumbs(&album.thumbnails);
    let thumbnails = thumbs_to_values(fmt_thumbs(&thumbs));
    let title = if album.title.is_empty() {
        fallback_title.to_string()
    } else {
        album.title.clone()
    };
    let artist = join_artist_names(
        &album
            .artists
            .iter()
            .map(|a| a.name.clone())
            .collect::<Vec<_>>(),
    );
    let artist_browse = album
        .artists
        .first()
        .and_then(|a| a.id.clone())
        .unwrap_or_default();
    json!({
        "browseId": browse_id,
        "title": title,
        "artist": artist,
        "artistBrowseId": artist_browse,
        "year": album.year.clone().unwrap_or_default(),
        "type": if album.type_.is_empty() { "Album".to_string() } else { album.type_.clone() },
        "thumbnail": best_thumb_raw(&thumbs),
        "thumbnails": thumbnails,
    })
}

/// Ficha de artista (`/artist/{browse_id}`).
pub fn frontend_artist(info: &ArtistInfo, browse_id: &str, config: &AppConfig) -> Value {
    let thumb = best_thumb_576(&info.thumbnails);
    let thumbnails = if thumb.is_empty() {
        Vec::new()
    } else {
        vec![json!({"url": thumb, "width": 576, "height": 576})]
    };
    let songs: Vec<Value> = info
        .songs
        .results
        .iter()
        .filter(|s| {
            s.video_id
                .as_deref()
                .map(|v| !v.is_empty())
                .unwrap_or(false)
        })
        .take(10)
        .map(|s| frontend_song(s, config))
        .collect();
    let mut album_summaries = info.albums.results.clone();
    sort_album_summaries_newest(&mut album_summaries);
    let albums: Vec<Value> = album_summaries
        .iter()
        .map(|a| frontend_artist_album(a, "Album"))
        .collect();
    let mut single_summaries = info.singles.results.clone();
    sort_album_summaries_newest(&mut single_summaries);
    let singles: Vec<Value> = single_summaries
        .iter()
        .map(|a| frontend_artist_album(a, "Single"))
        .collect();
    json!({
        "browseId": browse_id,
        "name": info.name,
        "subscribers": info.subscribers.clone().unwrap_or_default(),
        "views": info.views.clone().unwrap_or_default(),
        "description": info.description.clone().unwrap_or_default(),
        "thumbnail": thumb,
        "thumbnails": thumbnails,
        "songs": songs,
        "albums": albums,
        "singles": singles,
    })
}

/// Artistas relacionados (`/artist/related/{browse_id}`).
pub fn frontend_related(info: &ArtistInfo) -> Value {
    let results: Vec<Value> = info
        .related
        .results
        .iter()
        .map(|r: &RelatedArtist| {
            json!({
                "browseId": r.browse_id,
                "name": r.title,
                "subscribers": r.subscribers.clone().unwrap_or_default(),
                "thumbnail": best_thumb_576(&r.thumbnails),
            })
        })
        .collect();
    json!({"results": results})
}

/// Sección `/artist/{browse_id}/songs`.
pub fn frontend_artist_songs(name: &str, tracks: &[SongItem], config: &AppConfig) -> Value {
    let songs: Vec<Value> = tracks
        .iter()
        .filter(|t| {
            t.video_id
                .as_deref()
                .map(|v| !v.is_empty())
                .unwrap_or(false)
        })
        .map(|t| frontend_song(t, config))
        .collect();
    json!({"name": name, "songs": songs})
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ytmusic::models::{
        AlbumRef, ArtistRef, ArtistSection, SongItem, Thumbnail as ModelThumbnail,
    };

    fn config_tmp() -> (AppConfig, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let config = AppConfig::for_test_dir(dir.path().to_path_buf(), 8765);
        (config, dir)
    }

    #[test]
    fn frontend_song_shape_and_local_flags() {
        let (config, _dir) = config_tmp();
        std::fs::write(config.music_dir.join("vid1.mp3"), b"mp3").unwrap();
        std::fs::write(config.covers_dir.join("vid1.jpg"), b"jpg").unwrap();
        let item = SongItem {
            video_id: Some("vid1".into()),
            title: "Song".into(),
            artists: vec![ArtistRef {
                name: "Artist".into(),
                id: Some("UC1".into()),
            }],
            album: Some(AlbumRef {
                name: "Album".into(),
                id: Some("MPREb_1".into()),
            }),
            duration_seconds: Some(200),
            thumbnails: vec![ModelThumbnail {
                url: "https://lh3.googleusercontent.com/abc=h100".into(),
                width: 100,
                height: 100,
            }],
            ..Default::default()
        };
        let mapped = frontend_song(&item, &config);
        assert_eq!(mapped["videoId"], "vid1");
        assert_eq!(mapped["artist"], "Artist");
        assert_eq!(mapped["album"], "Album");
        assert_eq!(mapped["albumBrowseId"], "MPREb_1");
        assert_eq!(mapped["artistBrowseId"], "UC1");
        assert_eq!(mapped["duration"], 200);
        assert_eq!(mapped["downloaded"], true);
        assert_eq!(mapped["coverLocal"], "/music/covers/vid1.jpg");
        assert!(mapped["thumbnail"]
            .as_str()
            .unwrap_or("")
            .contains("=w2048-h2048-l90-rj"));
        assert_eq!(mapped["thumbnails"].as_array().unwrap().len(), 5);
    }

    #[test]
    fn frontend_search_results_artist_and_album_shapes() {
        let (config, _dir) = config_tmp();
        let artist = SongItem {
            result_type: Some("artist".into()),
            title: "Daft Punk".into(),
            browse_id: Some("UC1".into()),
            thumbnails: vec![ModelThumbnail {
                url: "https://lh3.googleusercontent.com/a=h100".into(),
                width: 100,
                height: 100,
            }],
            ..Default::default()
        };
        let album = SongItem {
            result_type: Some("album".into()),
            title: "Single".into(),
            browse_id: Some("MPREb_1".into()),
            artists: vec![ArtistRef {
                name: "Artist".into(),
                id: None,
            }],
            year: Some("2024".into()),
            type_: Some("Single".into()),
            ..Default::default()
        };
        let mapped = frontend_search_results(&[], &[artist], &[album], &config);
        assert_eq!(mapped["artists"][0]["name"], "Daft Punk");
        assert_eq!(
            mapped["artists"][0]["thumbnail"],
            "https://lh3.googleusercontent.com/a=w576-h576-l90-rj"
        );
        assert_eq!(mapped["artists"][0]["thumbnails"][0]["width"], 576);
        assert_eq!(mapped["albums"][0]["artist"], "Artist");
        assert_eq!(mapped["albums"][0]["type"], "Single");
    }

    #[test]
    fn frontend_album_artist_related_and_sort() {
        let (config, _dir) = config_tmp();
        let album = Album {
            title: "Album".into(),
            type_: "Album".into(),
            year: Some("2024".into()),
            artists: vec![ArtistRef {
                name: "Artist".into(),
                id: Some("UC1".into()),
            }],
            thumbnails: vec![ModelThumbnail {
                url: "https://lh3.googleusercontent.com/a=h100".into(),
                width: 100,
                height: 100,
            }],
            tracks: vec![
                SongItem {
                    video_id: Some("t1".into()),
                    title: "Track 1".into(),
                    duration_seconds: Some(180),
                    track_number: Some(1),
                    ..Default::default()
                },
                SongItem {
                    video_id: Some("".into()),
                    title: "Skip".into(),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let mapped = frontend_album(&album, &config);
        assert_eq!(mapped["tracks"].as_array().unwrap().len(), 1);
        assert_eq!(mapped["tracks"][0]["artist"], "Artist");
        assert_eq!(mapped["tracks"][0]["duration"], 180);
        assert_eq!(mapped["tracks"][0]["trackNumber"], 1);
        assert_eq!(mapped["tracks"][0]["downloaded"], false);

        let info = ArtistInfo {
            name: "Artist".into(),
            thumbnails: vec![ModelThumbnail {
                url: "https://lh3.googleusercontent.com/a=h100".into(),
                width: 100,
                height: 100,
            }],
            albums: ArtistSection {
                results: vec![
                    AlbumSummary {
                        browse_id: "old".into(),
                        title: "Old".into(),
                        year: Some("2015".into()),
                        ..Default::default()
                    },
                    AlbumSummary {
                        browse_id: "na".into(),
                        title: "NoYear".into(),
                        year: Some("".into()),
                        ..Default::default()
                    },
                    AlbumSummary {
                        browse_id: "new".into(),
                        title: "New".into(),
                        year: Some("2024".into()),
                        ..Default::default()
                    },
                ],
                ..Default::default()
            },
            related: ArtistSection {
                results: vec![RelatedArtist {
                    title: "Miho Hatori".into(),
                    browse_id: "UC2".into(),
                    subscribers: Some("4.17K".into()),
                    thumbnails: vec![ModelThumbnail {
                        url: "https://yt3.ggpht.com/x".into(),
                        width: 200,
                        height: 200,
                    }],
                }],
                ..Default::default()
            },
            ..Default::default()
        };
        let mapped_artist = frontend_artist(&info, "UC1", &config);
        let ids: Vec<&str> = mapped_artist["albums"]
            .as_array()
            .unwrap()
            .iter()
            .map(|a| a["browseId"].as_str().unwrap())
            .collect();
        assert_eq!(ids, vec!["new", "old", "na"]);
        let related = frontend_related(&info);
        assert_eq!(related["results"][0]["name"], "Miho Hatori");
        assert_eq!(
            related["results"][0]["thumbnail"],
            "https://yt3.ggpht.com/x"
        );
    }
}
