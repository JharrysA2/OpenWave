//! Contrato de utilidades puras (port de backend/test_utils.py y
//! backend/test_security.py): duraciones, artistas, números, thumbnails,
//! normalización de canciones y flags locales.

use openwave_backend::config::AppConfig;
use openwave_backend::utils::{
    best_thumb, best_thumb_raw, clean_artist_name, cover_local_url, enrich_local_flags, fmt_num,
    fmt_song, fmt_thumbs, is_valid_video_id, parse_duration, upgrade_goog_url,
};
use serde_json::{json, Value};

#[test]
fn parse_duration_acepta_segundos_y_texto() {
    assert_eq!(parse_duration(&Value::Null), 0);
    assert_eq!(parse_duration(&json!("")), 0);
    assert_eq!(parse_duration(&json!(180)), 180);
    assert_eq!(parse_duration(&json!("3:45")), 225);
    assert_eq!(parse_duration(&json!("1:15:30")), 4530);
    assert_eq!(parse_duration(&json!("abc")), 0);
}

#[test]
fn clean_artist_name_filtra_contadores_de_reproducciones() {
    assert!(!clean_artist_name(""));
    assert!(clean_artist_name("Muse"));
    assert!(clean_artist_name("Gustavo Cerati"));
    assert!(!clean_artist_name("1.2M plays"));
    assert!(!clean_artist_name("500K reproducciones"));
    assert!(!clean_artist_name("12345"));
    assert!(!clean_artist_name("12.5K"));
}

#[test]
fn fmt_num_formatea_miles_millones_y_mil_millones() {
    assert_eq!(fmt_num(&Value::Null), "");
    assert_eq!(fmt_num(&json!("")), "");
    assert_eq!(fmt_num(&json!("1500")), "1.5K");
    assert_eq!(fmt_num(&json!("2500000")), "2.5M");
    assert_eq!(fmt_num(&json!("1500000000")), "1.5B");
    assert_eq!(fmt_num(&json!("42")), "42");
    assert_eq!(fmt_num(&json!("1,234,567")), "1.2M");
}

#[test]
fn upgrade_goog_url_fuerza_hd_solo_en_googleusercontent() {
    let normal = "https://example.com/image.jpg";
    assert_eq!(upgrade_goog_url(normal, 1200), normal);
    assert_eq!(upgrade_goog_url("", 1200), "");
    let up = upgrade_goog_url("https://lh3.googleusercontent.com/abc=h120", 576);
    assert_eq!(up, "https://lh3.googleusercontent.com/abc=w576-h576-l90-rj");
    let defecto = upgrade_goog_url("https://lh3.googleusercontent.com/abc=h120", 1200);
    assert!(defecto.ends_with("=w1200-h1200-l90-rj"));
    assert!(!defecto.contains("h120-h120"));
}

#[test]
fn best_thumb_elige_mayor_y_prefiere_google() {
    assert_eq!(best_thumb(&json!([])), "");
    assert_eq!(best_thumb(&json!(null)), "");
    let simple = json!([
        {"url": "https://example.com/small.jpg", "width": 100, "height": 100},
        {"url": "https://example.com/large.jpg", "width": 500, "height": 500}
    ]);
    assert_eq!(best_thumb(&simple), "https://example.com/large.jpg");
    let mixto = json!([
        {"url": "https://example.com/other.jpg", "width": 500, "height": 500},
        {"url": "https://lh3.googleusercontent.com/abc=h120", "width": 200, "height": 200}
    ]);
    let elegido = best_thumb(&mixto);
    assert!(elegido.contains("googleusercontent"));
    assert!(elegido.contains("w1200-h1200"));
    assert_eq!(best_thumb_raw(&mixto), best_thumb(&mixto));
}

#[test]
fn fmt_thumbs_genera_google_ytimg_y_omite_desconocidos() {
    assert!(fmt_thumbs(&json!([])).is_empty());
    assert!(fmt_thumbs(&json!(null)).is_empty());

    let google = fmt_thumbs(&json!([
        {"url": "https://lh3.googleusercontent.com/abc=h120", "width": 120, "height": 120}
    ]));
    assert_eq!(google.len(), 5);
    assert_eq!(google[0].width, 120);
    assert_eq!(google[4].width, 2048);
    assert!(google[4].url.contains("w2048-h2048-l90-rj"));

    let ytimg = fmt_thumbs(&json!([
        {"url": "https://i.ytimg.com/vi/test123/hqdefault.jpg", "width": 480, "height": 360}
    ]));
    assert_eq!(ytimg.len(), 4);
    assert_eq!(ytimg[0].width, 1280);
    assert!(ytimg[0].url.contains("maxresdefault"));
    assert!(ytimg[0].url.contains("test123"));
    assert_eq!(ytimg[3].width, 320);
    assert!(ytimg[3].url.contains("mqdefault"));

    let sin_vid = fmt_thumbs(&json!([
        {"url": "https://i.ytimg.com/test/mqdefault.jpg", "width": 320, "height": 180}
    ]));
    assert_eq!(sin_vid.len(), 1);
    assert_eq!(sin_vid[0].width, 320);

    let duplicados = fmt_thumbs(&json!([
        {"url": "https://i.ytimg.com/vi/test/mqdefault.jpg", "width": 320, "height": 180},
        {"url": "https://i.ytimg.com/vi/test/mqdefault.jpg", "width": 320, "height": 180}
    ]));
    assert_eq!(duplicados.len(), 4);

    assert!(fmt_thumbs(&json!([
        {"url": "https://example.com/img.jpg", "width": 100, "height": 100}
    ]))
    .is_empty());
}

#[test]
fn fmt_song_normaliza_shape_y_artistas() {
    let dir = tempfile::tempdir().unwrap();
    let config = AppConfig::for_test_dir(dir.path().to_path_buf(), 8765);

    let minimo = fmt_song(&json!({"videoId": "abc123", "title": "Test"}), &config);
    assert_eq!(minimo.video_id, "abc123");
    assert_eq!(minimo.title, "Test");
    assert_eq!(minimo.artist, "Desconocido");
    assert_eq!(minimo.duration, 0);
    assert!(!minimo.downloaded);

    let completo = fmt_song(
        &json!({
            "videoId": "xyz789",
            "title": "Mi Canción",
            "artists": [{"name": "Mi Artista", "id": "artist_001"}],
            "duration_seconds": 200,
            "album": {"name": "Mi Álbum", "id": "album_001"}
        }),
        &config,
    );
    assert_eq!(completo.title, "Mi Canción");
    assert_eq!(completo.artist, "Mi Artista");
    assert_eq!(completo.artist_browse_id, "artist_001");
    assert_eq!(completo.album, "Mi Álbum");
    assert_eq!(completo.album_browse_id, "album_001");
    assert_eq!(completo.duration, 200);

    let cadena = fmt_song(
        &json!({"videoId": "1", "title": "T", "artists": "Solo Artist"}),
        &config,
    );
    assert_eq!(cadena.artist, "Solo Artist");

    let contador = fmt_song(
        &json!({"videoId": "1", "title": "T", "artists": "1.2M plays"}),
        &config,
    );
    assert_eq!(contador.artist, "Desconocido");

    let con_duracion_texto = fmt_song(
        &json!({"videoId": "1", "title": "T", "duration": "3:45"}),
        &config,
    );
    assert_eq!(con_duracion_texto.duration, 225);
}

#[test]
fn assets_locales_marcan_descarga_y_portada() {
    let dir = tempfile::tempdir().unwrap();
    let config = AppConfig::for_test_dir(dir.path().to_path_buf(), 8765);
    std::fs::write(config.music_dir.join("vid_assets_c1.mp3"), b"mp3").unwrap();
    std::fs::write(config.covers_dir.join("vid_assets_c1.jpg"), b"jpg").unwrap();

    assert_eq!(
        cover_local_url("vid_assets_c1", &config),
        "/music/covers/vid_assets_c1.jpg"
    );
    assert_eq!(cover_local_url("vid_assets_missing", &config), "");
    assert_eq!(cover_local_url("../evil", &config), "");

    let mut items = vec![
        json!({"videoId": "vid_assets_c1"}),
        json!({"videoId": "vid_assets_missing"}),
        json!({"title": "sin id"}),
    ];
    enrich_local_flags(&mut items, &config);
    assert_eq!(items[0]["downloaded"], true);
    assert_eq!(items[0]["coverLocal"], "/music/covers/vid_assets_c1.jpg");
    assert_eq!(items[1]["downloaded"], false);
    assert_eq!(items[1]["coverLocal"], "");
    assert!(items[2].get("downloaded").is_none());

    let song = fmt_song(
        &json!({"videoId": "vid_assets_c1", "title": "T", "artists": [{"name": "A"}]}),
        &config,
    );
    assert!(song.downloaded);
    assert_eq!(song.cover_local, "/music/covers/vid_assets_c1.jpg");

    let sin_assets = fmt_song(
        &json!({"videoId": "vid_assets_none", "title": "T", "artists": [{"name": "A"}]}),
        &config,
    );
    assert!(!sin_assets.downloaded);
    assert_eq!(sin_assets.cover_local, "");
}

#[test]
fn validacion_de_video_id_estricta() {
    for valido in ["dQw4w9WgXcQ", "abcdefghijk", "AAAAAAAAAAA", "abc-ABC_123"] {
        assert!(is_valid_video_id(valido), "{valido}");
    }
    for invalido in [
        r"..\..\evil",
        "../evil",
        "a/b",
        "a.b",
        "i d",
        ":",
        "",
        &"a".repeat(81),
    ] {
        assert!(!is_valid_video_id(invalido), "{invalido:?}");
    }
    let dir = tempfile::tempdir().unwrap();
    let config = AppConfig::for_test_dir(dir.path().to_path_buf(), 8765);
    assert!(config.mp3_path("..\\evil").is_none());
    assert!(config.cover_path("a/b").is_none());
    assert_eq!(
        config.mp3_path("dQw4w9WgXcQ").unwrap(),
        config.music_dir.join("dQw4w9WgXcQ.mp3")
    );
}
