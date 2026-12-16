//! Tests de persistencia SQLite (db.rs): esquema, migraciones, historial,
//! playlists, feedback, descargas, videoclip oficial y compatibilidad 1.4.0.

mod common;

use std::time::Duration;

use common::TestApp;
use openwave_backend::contracts::{DownloadRecord, HistoryEntry, Thumbnail};
use rusqlite::Connection;
use serde_json::{json, Value};

fn history_entry(video_id: &str, title: &str) -> HistoryEntry {
    HistoryEntry {
        video_id: video_id.to_string(),
        title: title.to_string(),
        artist: "Artista".to_string(),
        thumbnail: format!("https://i.ytimg.com/vi/{video_id}/hqdefault.jpg"),
        thumbnails: vec![Thumbnail {
            url: format!("https://i.ytimg.com/vi/{video_id}/hqdefault.jpg"),
            width: 480,
            height: 360,
        }],
        duration: 200,
        album_browse_id: String::new(),
        artist_browse_id: String::new(),
        album_title: String::new(),
        album_type: String::new(),
    }
}

fn table_names(conn: &Connection) -> Vec<String> {
    let mut stmt = conn
        .prepare("SELECT name FROM sqlite_master WHERE type='table' ORDER BY name")
        .unwrap();
    let rows = stmt.query_map([], |row| row.get::<_, String>(0)).unwrap();
    rows.map(Result::unwrap).collect()
}

fn index_names(conn: &Connection) -> Vec<String> {
    let mut stmt = conn
        .prepare("SELECT name FROM sqlite_master WHERE type='index' AND name NOT LIKE 'sqlite_%'")
        .unwrap();
    let rows = stmt.query_map([], |row| row.get::<_, String>(0)).unwrap();
    rows.map(Result::unwrap).collect()
}

#[tokio::test]
async fn esquema_nuevo_tablas_indices_pragmas_y_version() {
    let app = TestApp::new();
    app.state.db().init().await.unwrap();
    let conn = Connection::open(&app.config.db_file).unwrap();

    let tablas = table_names(&conn);
    for esperada in [
        "history",
        "playlists",
        "playlist_songs",
        "downloads",
        "song_feedback",
        "play_events",
        "videoclip_oficial",
    ] {
        assert!(
            tablas.iter().any(|t| t == esperada),
            "falta tabla {esperada}: {tablas:?}"
        );
    }
    let indices = index_names(&conn);
    for esperado in [
        "idx_h_count",
        "idx_pl_songs",
        "idx_feedback_artist",
        "idx_feedback_action",
        "idx_feedback_video",
        "idx_play_events_time",
        "idx_play_events_video",
    ] {
        assert!(
            indices.iter().any(|i| i == esperado),
            "falta índice {esperado}: {indices:?}"
        );
    }

    let version: i64 = conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    assert_eq!(version, 3);
    let journal: String = conn
        .query_row("PRAGMA journal_mode", [], |row| row.get(0))
        .unwrap();
    assert_eq!(journal.to_lowercase(), "wal");

    for (tabla, columna) in [
        ("history", "thumbnails"),
        ("history", "play_count"),
        ("history", "last_played_at"),
        ("history", "album_browse_id"),
        ("playlists", "cover"),
        ("playlists", "color"),
        ("playlist_songs", "thumbnails"),
        ("downloads", "thumbnails"),
        ("downloads", "album_title"),
        ("videoclip_oficial", "desajuste"),
        ("videoclip_oficial", "desfase"),
    ] {
        let mut stmt = conn
            .prepare(&format!("PRAGMA table_info({tabla})"))
            .unwrap();
        let cols: Vec<String> = stmt
            .query_map([], |row| row.get::<_, String>(1))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert!(
            cols.iter().any(|c| c == columna),
            "{tabla}.{columna} ausente"
        );
    }
}

#[tokio::test]
async fn log_history_acumula_thumbnails_y_play_events() {
    let app = TestApp::new();
    let db = app.state.db();
    db.init().await.unwrap();
    db.log_history(history_entry("vid_a", "Canción A"))
        .await
        .unwrap();
    db.log_history(history_entry("vid_a", "Canción A"))
        .await
        .unwrap();

    let conn = Connection::open(&app.config.db_file).unwrap();
    let (count, last, thumbs): (i64, String, String) = conn
        .query_row(
            "SELECT play_count, last_played_at, thumbnails FROM history WHERE video_id='vid_a'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap();
    assert_eq!(count, 2);
    assert!(!last.is_empty());
    let parsed: Value = serde_json::from_str(&thumbs).unwrap();
    assert_eq!(parsed[0]["width"], 480);

    let eventos: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM play_events WHERE video_id='vid_a'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(eventos, 2);

    let items = db.get_history(10).await.unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].entry.video_id, "vid_a");
    assert_eq!(items[0].play_count, 2);
    assert_eq!(items[0].entry.thumbnails.len(), 1);
    assert_eq!(items[0].entry.thumbnails[0].height, 360);
}

#[tokio::test]
async fn log_history_conserva_metadatos_de_album_si_viene_vacio() {
    let app = TestApp::new();
    let db = app.state.db();
    let mut primera = history_entry("vid_album", "Tema");
    primera.album_browse_id = "MPREb_1".to_string();
    primera.artist_browse_id = "UC_1".to_string();
    primera.album_title = "Álbum".to_string();
    primera.album_type = "Album".to_string();
    db.log_history(primera).await.unwrap();
    db.log_history(history_entry("vid_album", "Tema"))
        .await
        .unwrap();

    let items = db.get_history(10).await.unwrap();
    let item = items
        .iter()
        .find(|i| i.entry.video_id == "vid_album")
        .unwrap();
    assert_eq!(item.entry.album_browse_id, "MPREb_1");
    assert_eq!(item.entry.album_title, "Álbum");
    assert_eq!(item.entry.album_type, "Album");
}

#[tokio::test]
async fn get_history_deduplica_titulos_normalizados() {
    let app = TestApp::new();
    let db = app.state.db();
    db.log_history(history_entry("orig1", "Song Title"))
        .await
        .unwrap();
    db.log_history(history_entry("orig2", "Song Title (feat. Someone)"))
        .await
        .unwrap();
    db.log_history(history_entry("orig3", "Song Title [Remix]"))
        .await
        .unwrap();

    let items = db.get_history(10).await.unwrap();
    assert_eq!(items.len(), 1);
}

#[tokio::test]
async fn import_history_fusiona_por_video_id_sin_perder_maximos() {
    let app = TestApp::new();
    let db = app.state.db();
    let entries = vec![
        json!({
            "videoId": "imp_v1",
            "title": "Importada 1",
            "artist": "Artista 1",
            "duration": 120,
            "playCount": 5,
            "lastPlayedAt": "2026-01-01T10:00:00",
            "thumbnails": [{"url": "u1", "width": 100, "height": 100}]
        }),
        json!({"videoId": "imp_v2", "title": "Importada 2"}),
        json!({"videoId": "", "title": "sin id"}),
        json!("no-dict"),
    ];
    assert_eq!(db.import_history(&entries).await.unwrap(), 2);

    let items = db.get_history(10).await.unwrap();
    let imp1 = items.iter().find(|i| i.entry.video_id == "imp_v1").unwrap();
    assert_eq!(imp1.entry.title, "Importada 1");
    assert_eq!(imp1.play_count, 5);
    assert_eq!(imp1.last_played_at, "2026-01-01T10:00:00");
    assert_eq!(imp1.entry.thumbnails[0].url, "u1");
    let imp2 = items.iter().find(|i| i.entry.video_id == "imp_v2").unwrap();
    assert!(imp2.play_count >= 1);
    assert!(!imp2.last_played_at.is_empty());

    db.log_history(history_entry("imp_merge", "Original"))
        .await
        .unwrap();
    db.import_history(&[json!({
        "videoId": "imp_merge",
        "title": "Nueva",
        "playCount": 7
    })])
    .await
    .unwrap();
    let items = db.get_history(10).await.unwrap();
    let item = items
        .iter()
        .find(|i| i.entry.video_id == "imp_merge")
        .unwrap();
    assert_eq!(item.play_count, 7);
    assert_eq!(item.entry.title, "Nueva");

    db.import_history(&[json!({
        "videoId": "imp_merge",
        "title": "Nueva",
        "playCount": 2
    })])
    .await
    .unwrap();
    let items = db.get_history(10).await.unwrap();
    let item = items
        .iter()
        .find(|i| i.entry.video_id == "imp_merge")
        .unwrap();
    assert_eq!(item.play_count, 7);
}

#[tokio::test]
async fn borrar_y_vaciar_historial_limpia_play_events() {
    let app = TestApp::new();
    let db = app.state.db();
    db.log_history(history_entry("del_1", "Uno")).await.unwrap();
    db.log_history(history_entry("del_2", "Dos")).await.unwrap();

    db.delete_history(&["del_1".to_string()]).await.unwrap();
    let conn = Connection::open(&app.config.db_file).unwrap();
    let hist1: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM history WHERE video_id='del_1'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let ev1: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM play_events WHERE video_id='del_1'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(hist1, 0);
    assert_eq!(ev1, 0);

    db.clear_history().await.unwrap();
    let hist: i64 = conn
        .query_row("SELECT COUNT(*) FROM history", [], |row| row.get(0))
        .unwrap();
    let ev: i64 = conn
        .query_row("SELECT COUNT(*) FROM play_events", [], |row| row.get(0))
        .unwrap();
    assert_eq!(hist, 0);
    assert_eq!(ev, 0);
}

#[tokio::test]
async fn historial_reciente_popular_artistas_y_metadata() {
    let app = TestApp::new();
    let db = app.state.db();

    let mut a = history_entry("top_a", "Alpha");
    a.artist = "Artista A".to_string();
    let mut b = history_entry("top_b", "Beta");
    b.artist = "Artista B".to_string();
    let mut c = history_entry("top_c", "Gamma");
    c.artist = "".to_string();
    db.log_history(a).await.unwrap();
    db.log_history(b).await.unwrap();
    db.log_history(c).await.unwrap();
    let mut a2 = history_entry("top_a", "Alpha");
    a2.artist = "Artista A".to_string();
    db.log_history(a2).await.unwrap();

    let recientes = db.get_recent_history(10).await.unwrap();
    assert_eq!(recientes.len(), 3);
    assert!(recientes
        .iter()
        .any(|i| i.entry.video_id == "top_a" && i.play_count == 2));

    let top = db.get_top_history(1).await.unwrap();
    assert_eq!(top.len(), 1);
    assert_eq!(top[0].entry.video_id, "top_a");

    let artistas = db.get_top_artists(8).await.unwrap();
    assert!(artistas.contains(&"Artista A".to_string()));
    assert!(artistas.contains(&"Artista B".to_string()));
    assert!(!artistas.iter().any(|a| a.is_empty()));

    let recientes_lista = db.get_recent_history(10).await.unwrap();
    assert!(recientes_lista.iter().any(|i| i.entry.video_id == "top_a"));
}

#[tokio::test]
async fn get_recent_plays_cuenta_eventos_y_respeta_ventana() {
    let app = TestApp::new();
    let db = app.state.db();
    for _ in 0..3 {
        db.log_history(history_entry("anchor_a", "Ancla"))
            .await
            .unwrap();
    }
    db.log_history(history_entry("anchor_b", "Otra"))
        .await
        .unwrap();

    let recientes = db.get_recent_plays(72, 10).await.unwrap();
    assert_eq!(recientes.len(), 2);
    assert_eq!(recientes[0].video_id, "anchor_a");
    assert_eq!(recientes[0].plays, 3);
    assert_eq!(recientes[0].thumbnails.len(), 1);

    let conn = Connection::open(&app.config.db_file).unwrap();
    conn.execute(
        "UPDATE play_events SET played_at='2000-01-01 00:00:00' WHERE video_id='anchor_b'",
        [],
    )
    .unwrap();
    let recientes = db.get_recent_plays(72, 10).await.unwrap();
    assert_eq!(recientes.len(), 1);
    assert_eq!(recientes[0].video_id, "anchor_a");
}

#[tokio::test]
async fn long_term_ids_y_mapa_de_metadatos() {
    let app = TestApp::new();
    let db = app.state.db();
    db.log_history(history_entry("h1", "Uno")).await.unwrap();
    db.record_feedback("liked_vid", "like", "Artista", "Tema")
        .await
        .unwrap();
    let ids = db.get_long_term_video_ids().await.unwrap();
    assert!(ids.contains(&"h1".to_string()));
    assert!(ids.contains(&"liked_vid".to_string()));

    let mut download = DownloadRecord {
        video_id: "d1".to_string(),
        title: "Descarga".to_string(),
        artist: "Artista D".to_string(),
        ..DownloadRecord::default()
    };
    download.duration = 100;
    db.upsert_download(download).await.unwrap();
    let mut pl = db.create_playlist("Lista", None, None).await.unwrap();
    db.add_playlist_songs(
        pl.id,
        &["p1".to_string()],
        &[json!({"videoId": "p1", "title": "Playlist", "artist": "Artista P"})],
    )
    .await
    .unwrap();
    let _ = &mut pl;

    let mapa = db.get_song_metadata_map().await.unwrap();
    assert_eq!(
        mapa.get("h1"),
        Some(&("Uno".to_string(), "Artista".to_string()))
    );
    assert_eq!(
        mapa.get("d1"),
        Some(&("Descarga".to_string(), "Artista D".to_string()))
    );
    assert_eq!(
        mapa.get("p1"),
        Some(&("Playlist".to_string(), "Artista P".to_string()))
    );

    // Si está en history y downloads, gana history.
    let mut dup = DownloadRecord::default();
    dup.video_id = "h1".to_string();
    dup.title = "De descarga".to_string();
    dup.artist = "Otro".to_string();
    db.upsert_download(dup).await.unwrap();
    let mapa = db.get_song_metadata_map().await.unwrap();
    assert_eq!(
        mapa.get("h1"),
        Some(&("Uno".to_string(), "Artista".to_string()))
    );
}

#[tokio::test]
async fn feedback_registra_acciones_y_calcula_skip_ratio() {
    let app = TestApp::new();
    let db = app.state.db();
    db.record_feedback("f1", "skip", "Artist A", "Song A")
        .await
        .unwrap();
    db.record_feedback("f2", "complete", "Artist A", "Song B")
        .await
        .unwrap();
    db.record_feedback("f3", "skip", "Always Skip", "S")
        .await
        .unwrap();
    db.record_feedback("f4", "complete", "Never Skip", "N")
        .await
        .unwrap();
    db.record_feedback("f5", "like", "Liked Artist", "L")
        .await
        .unwrap();
    db.record_feedback("f6", "skip", "Rock & Roll Band", "R")
        .await
        .unwrap();
    db.record_feedback("f7", "complete", "Rock & Roll Band", "R2")
        .await
        .unwrap();

    let vacio = db.get_artist_feedback_scores(&[]).await.unwrap();
    assert!(vacio.is_empty());

    let scores = db
        .get_artist_feedback_scores(&[
            "".to_string(),
            "Unknown Artist".to_string(),
            "Artist A".to_string(),
            "Always Skip".to_string(),
            "Never Skip".to_string(),
            "Liked Artist".to_string(),
            "Rock & Roll Band".to_string(),
        ])
        .await
        .unwrap();
    assert_eq!(scores[""], 0.5);
    assert_eq!(scores["Unknown Artist"], 0.5);
    assert!((scores["Artist A"] - 0.5).abs() < 1e-9);
    assert_eq!(scores["Always Skip"], 1.0);
    assert_eq!(scores["Never Skip"], 0.0);
    assert_eq!(scores["Liked Artist"], 0.5);
    assert!((scores["Rock & Roll Band"] - 0.5).abs() < 1e-9);
}

#[tokio::test]
async fn playlists_crud_y_canciones() {
    let app = TestApp::new();
    let db = app.state.db();
    assert!(db.list_playlists().await.unwrap().is_empty());

    let creada = db
        .create_playlist("Nueva playlist", None, None)
        .await
        .unwrap();
    assert_eq!(creada.id, 1);
    assert_eq!(creada.name, "Nueva playlist");
    assert_eq!(creada.song_count, 0);

    let otra = db
        .create_playlist("Favoritas", Some("#a78bfa"), Some("cover.jpg"))
        .await
        .unwrap();
    assert!(otra.id > creada.id);
    db.update_playlist(creada.id, Some("Renombrada"), None, Some("c.jpg"))
        .await
        .unwrap();
    db.update_playlist(999, Some("Fantasma"), None, None)
        .await
        .unwrap();

    let lista = db.list_playlists().await.unwrap();
    let renombrada = lista.iter().find(|p| p.id == creada.id).unwrap();
    assert_eq!(renombrada.name, "Renombrada");
    assert_eq!(renombrada.cover.as_deref(), Some("c.jpg"));
    assert_eq!(renombrada.song_count, 0);

    db.add_playlist_songs(
        creada.id,
        &["vid_p1".to_string(), "vid_p2".to_string()],
        &[
            json!({
                "videoId": "vid_p1",
                "title": "Canción 1",
                "artist": "Artista",
                "thumbnail": "t1",
                "duration": 60,
                "thumbnails": [{"url": "t1", "width": 100, "height": 100}]
            }),
            json!({"videoId": "vid_p2", "title": "Canción 2"}),
        ],
    )
    .await
    .unwrap();

    let canciones = db.get_playlist_songs(creada.id).await.unwrap();
    assert_eq!(canciones.len(), 2);
    let c1 = canciones.iter().find(|s| s.video_id == "vid_p1").unwrap();
    assert_eq!(c1.title, "Canción 1");
    assert_eq!(c1.duration, 60);
    assert_eq!(c1.thumbnails[0].url, "t1");

    let lista = db.list_playlists().await.unwrap();
    let item = lista.iter().find(|p| p.id == creada.id).unwrap();
    assert_eq!(item.song_count, 2);
    assert_eq!(item.first_cover.as_deref(), Some("t1"));

    db.remove_playlist_song(creada.id, "vid_p1").await.unwrap();
    let canciones = db.get_playlist_songs(creada.id).await.unwrap();
    assert_eq!(canciones.len(), 1);
    assert_eq!(canciones[0].video_id, "vid_p2");

    db.reorder_playlist(creada.id, &["vid_p2".to_string()])
        .await
        .unwrap();
    db.delete_playlist(creada.id).await.unwrap();
    db.delete_playlist(999).await.unwrap();
    let canciones = db.get_playlist_songs(creada.id).await.unwrap();
    assert!(canciones.is_empty());
}

#[tokio::test]
async fn add_playlist_songs_usa_fallback_de_history_y_downloads() {
    let app = TestApp::new();
    let db = app.state.db();
    db.log_history(history_entry("pl_hist", "Desde historial"))
        .await
        .unwrap();
    let mut dl = DownloadRecord::default();
    dl.video_id = "pl_dl".to_string();
    dl.title = "Desde descarga".to_string();
    dl.artist = "Artista D".to_string();
    dl.duration = 77;
    dl.thumbnails = vec![Thumbnail {
        url: "https://example.com/dl.jpg".to_string(),
        width: 200,
        height: 200,
    }];
    db.upsert_download(dl).await.unwrap();
    let pl = db.create_playlist("Lista", None, None).await.unwrap();
    db.add_playlist_songs(pl.id, &["pl_hist".to_string(), "pl_dl".to_string()], &[])
        .await
        .unwrap();
    let canciones = db.get_playlist_songs(pl.id).await.unwrap();
    let hist = canciones.iter().find(|s| s.video_id == "pl_hist").unwrap();
    assert_eq!(hist.title, "Desde historial");
    let dl_song = canciones.iter().find(|s| s.video_id == "pl_dl").unwrap();
    assert_eq!(dl_song.title, "Desde descarga");
    assert_eq!(dl_song.duration, 77);
    assert_eq!(dl_song.thumbnails[0].url, "https://example.com/dl.jpg");
}

#[tokio::test]
async fn import_playlists_crea_fusiona_idempotente_y_omite_invalidas() {
    let app = TestApp::new();
    let db = app.state.db();
    let playlists = vec![json!({
        "name": "Copia 2026",
        "color": "#a78bfa",
        "cover": "cover.jpg",
        "songs": [
            {
                "videoId": "imp_s1",
                "title": "Canción 1",
                "artist": "Artista",
                "duration": 60,
                "thumbnail": "t1",
                "thumbnails": [{"url": "t1", "width": 100, "height": 100}]
            },
            {"videoId": "imp_s2", "title": "Canción 2", "artist": "Artista"},
            {"title": "sin videoId"},
        ]
    })];
    assert_eq!(db.import_playlists(&playlists).await.unwrap(), 1);
    let lista = db.list_playlists().await.unwrap();
    let pl = lista.iter().find(|p| p.name == "Copia 2026").unwrap();
    assert_eq!(pl.color.as_deref(), Some("#a78bfa"));
    assert_eq!(pl.cover.as_deref(), Some("cover.jpg"));
    assert_eq!(pl.song_count, 2);
    let canciones = db.get_playlist_songs(pl.id).await.unwrap();
    let s1 = canciones.iter().find(|s| s.video_id == "imp_s1").unwrap();
    assert_eq!(s1.title, "Canción 1");
    assert_eq!(s1.duration, 60);
    assert_eq!(s1.thumbnails[0].url, "t1");

    let segunda = vec![json!({
        "name": "Copia 2026",
        "songs": [
            {"videoId": "imp_s1", "title": "Uno"},
            {"videoId": "imp_s3", "title": "Tres"}
        ]
    })];
    assert_eq!(db.import_playlists(&segunda).await.unwrap(), 1);
    let lista = db.list_playlists().await.unwrap();
    let repetidas: Vec<_> = lista.iter().filter(|p| p.name == "Copia 2026").collect();
    assert_eq!(repetidas.len(), 1);
    assert_eq!(repetidas[0].song_count, 3);

    let sin_nombre = vec![json!({"songs": []})];
    db.import_playlists(&sin_nombre).await.unwrap();
    let lista = db.list_playlists().await.unwrap();
    assert!(lista.iter().any(|p| p.name == "Nueva playlist"));
}

#[tokio::test]
async fn downloads_crud_upsert_y_borrado() {
    let app = TestApp::new();
    let db = app.state.db();
    assert!(db.list_downloads().await.unwrap().is_empty());
    assert!(db.get_download("no").await.unwrap().is_none());

    let mut record = DownloadRecord {
        video_id: "dl_1".to_string(),
        title: "Descarga 1".to_string(),
        artist: "Artista".to_string(),
        thumbnail: "t.jpg".to_string(),
        thumbnails: vec![Thumbnail {
            url: "t.jpg".to_string(),
            width: 100,
            height: 100,
        }],
        duration: 180,
        file_path: "/tmp/dl_1.mp3".to_string(),
        downloaded_at: String::new(),
        album_title: "Álbum".to_string(),
        album_type: "Album".to_string(),
        album_browse_id: "MPREb_1".to_string(),
        artist_browse_id: "UC_1".to_string(),
    };
    db.upsert_download(record.clone()).await.unwrap();
    let guardada = db.get_download("dl_1").await.unwrap().unwrap();
    assert_eq!(guardada.title, "Descarga 1");
    assert_eq!(guardada.duration, 180);
    assert_eq!(guardada.album_title, "Álbum");
    assert_eq!(guardada.thumbnails[0].url, "t.jpg");
    assert!(!guardada.downloaded_at.is_empty());

    // Al chocar actualiza metadatos de álbum y thumbnails, pero conserva los
    // que llegan vacíos.
    record.video_id = "dl_1".to_string();
    record.album_title = String::new();
    record.album_type = "Single".to_string();
    record.thumbnails = vec![Thumbnail {
        url: "nueva.jpg".to_string(),
        width: 200,
        height: 200,
    }];
    db.upsert_download(record).await.unwrap();
    let guardada = db.get_download("dl_1").await.unwrap().unwrap();
    assert_eq!(guardada.album_title, "Álbum");
    assert_eq!(guardada.album_type, "Single");
    assert_eq!(guardada.thumbnails[0].url, "nueva.jpg");

    let lista = db.list_downloads().await.unwrap();
    assert_eq!(lista.len(), 1);

    db.delete_download("dl_1").await.unwrap();
    assert!(db.get_download("dl_1").await.unwrap().is_none());

    let mut otro = DownloadRecord::default();
    otro.video_id = "dl_2".to_string();
    db.upsert_download(otro).await.unwrap();
    db.delete_downloads(&[]).await.unwrap();
    db.delete_downloads(&["dl_2".to_string()]).await.unwrap();
    assert!(db.list_downloads().await.unwrap().is_empty());

    let mut tercero = DownloadRecord::default();
    tercero.video_id = "dl_3".to_string();
    db.upsert_download(tercero).await.unwrap();
    db.clear_downloads().await.unwrap();
    assert!(db.list_downloads().await.unwrap().is_empty());
}

#[tokio::test]
async fn videoclip_oficial_vigencia_desfase_y_migracion() {
    let app = TestApp::new();
    let db = app.state.db();
    assert_eq!(
        db.get_videoclip_oficial("vc_nuevo", None).await.unwrap(),
        (false, None)
    );

    db.set_videoclip_oficial("vc_sin", None, Some(13), None)
        .await
        .unwrap();
    assert_eq!(
        db.get_videoclip_oficial("vc_sin", None).await.unwrap(),
        (true, None)
    );
    assert_eq!(
        db.get_videoclip_oficial("vc_sin", Some(Duration::from_secs(3600)))
            .await
            .unwrap(),
        (true, None)
    );
    assert_eq!(
        db.get_desfase_videoclip("vc_sin").await.unwrap(),
        (Some(13), None)
    );

    db.set_videoclip_oficial("vc_con", Some("clip_1"), None, Some(2.5))
        .await
        .unwrap();
    assert_eq!(
        db.get_videoclip_oficial("vc_con", None).await.unwrap(),
        (true, Some("clip_1".to_string()))
    );
    assert_eq!(
        db.get_desfase_videoclip("vc_con").await.unwrap(),
        (None, Some(2.5))
    );

    // Un «no tiene» caducado vuelve a consultarse; un acierto no caduca.
    let conn = Connection::open(&app.config.db_file).unwrap();
    conn.execute(
        "UPDATE videoclip_oficial SET resuelto_at='2000-01-01T00:00:00' WHERE video_id IN ('vc_sin','vc_con')",
        [],
    )
    .unwrap();
    assert_eq!(
        db.get_videoclip_oficial("vc_sin", Some(Duration::from_secs(3600)))
            .await
            .unwrap(),
        (false, None)
    );
    assert_eq!(
        db.get_videoclip_oficial("vc_con", Some(Duration::from_secs(1)))
            .await
            .unwrap(),
        (true, Some("clip_1".to_string()))
    );

    // set con None conserva desajuste/desfase existentes por COALESCE.
    db.set_videoclip_oficial("vc_sin", Some("clip_2"), None, None)
        .await
        .unwrap();
    assert_eq!(
        db.get_desfase_videoclip("vc_sin").await.unwrap(),
        (Some(13), None)
    );

    db.set_desfase_videoclip("vc_sin", Some(1.25))
        .await
        .unwrap();
    assert_eq!(
        db.get_desfase_videoclip("vc_sin").await.unwrap(),
        (Some(13), Some(1.25))
    );
    db.set_desfase_videoclip("vc_sin", None).await.unwrap();
    assert_eq!(
        db.get_desfase_videoclip("vc_sin").await.unwrap(),
        (Some(13), None)
    );

    db.set_desfase_videoclip("no_existe", Some(9.0))
        .await
        .unwrap();
    assert_eq!(
        db.get_videoclip_oficial("no_existe", None).await.unwrap(),
        (false, None)
    );
    db.delete_videoclip_oficial("vc_sin").await.unwrap();
    assert_eq!(
        db.get_videoclip_oficial("vc_sin", None).await.unwrap(),
        (false, None)
    );
    db.delete_all_videoclip_oficial().await.unwrap();
    assert_eq!(
        db.get_videoclip_oficial("vc_con", None).await.unwrap(),
        (false, None)
    );

    // Migración de user_version: los «sin videoclip» se olvidan y los
    // aciertos se conservan.
    db.set_videoclip_oficial("mig_sin", None, None, None)
        .await
        .unwrap();
    db.set_videoclip_oficial("mig_ok", Some("clip_mig"), None, None)
        .await
        .unwrap();
    conn.execute("PRAGMA user_version = 2", []).unwrap();
    db.init().await.unwrap();
    assert_eq!(
        db.get_videoclip_oficial("mig_sin", None).await.unwrap(),
        (false, None)
    );
    assert_eq!(
        db.get_videoclip_oficial("mig_ok", None).await.unwrap(),
        (true, Some("clip_mig".to_string()))
    );
    let version: i64 = conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    assert_eq!(version, 3);
}

#[tokio::test]
async fn migracion_history_antigua_sin_play_count_y_columnas_nuevas() {
    let dir = tempfile::tempdir().unwrap();
    let config = openwave_backend::config::AppConfig::for_test_dir(dir.path().to_path_buf(), 8765);
    {
        let conn = Connection::open(&config.db_file).unwrap();
        conn.execute_batch(
            "CREATE TABLE history (
                video_id TEXT, title TEXT, artist TEXT,
                thumbnail TEXT, duration INTEGER DEFAULT 0,
                played_at TEXT DEFAULT (strftime('%Y-%m-%dT%H:%M:%S','now'))
            );
            INSERT INTO history(video_id,title,artist,thumbnail,duration,played_at)
                VALUES('old_v','Vieja','A','t',100,'2020-01-01T00:00:00');
            INSERT INTO history(video_id,title,artist,thumbnail,duration,played_at)
                VALUES('old_v','Vieja','A','t',100,'2020-01-02T00:00:00');",
        )
        .unwrap();
    }
    let state = openwave_backend::state::AppState::for_tests(config.clone());
    let db = state.db();
    let items = db.get_history(10).await.unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].entry.video_id, "old_v");
    assert_eq!(items[0].play_count, 2);

    let conn = Connection::open(&config.db_file).unwrap();
    let mut stmt = conn.prepare("PRAGMA table_info(history)").unwrap();
    let cols: Vec<String> = stmt
        .query_map([], |row| row.get::<_, String>(1))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    for col in ["play_count", "last_played_at", "thumbnails", "album_title"] {
        assert!(cols.iter().any(|c| c == col), "falta {col}: {cols:?}");
    }
}

#[tokio::test]
async fn compatible_con_base_de_datos_1_4_0() {
    let dir = tempfile::tempdir().unwrap();
    let config = openwave_backend::config::AppConfig::for_test_dir(dir.path().to_path_buf(), 8765);
    {
        let conn = Connection::open(&config.db_file).unwrap();
        // Estructura exacta que deja OpenWave 1.4.0 (esquema final, versión 3).
        conn.execute_batch(
            "PRAGMA journal_mode=WAL;
             CREATE TABLE history (
                video_id TEXT PRIMARY KEY, title TEXT, artist TEXT,
                thumbnail TEXT, duration INTEGER DEFAULT 0,
                play_count INTEGER DEFAULT 1,
                last_played_at TEXT DEFAULT (strftime('%Y-%m-%dT%H:%M:%S','now')),
                album_browse_id TEXT DEFAULT '',
                artist_browse_id TEXT DEFAULT '',
                album_title TEXT DEFAULT '',
                album_type TEXT DEFAULT '',
                thumbnails TEXT DEFAULT '[]'
             );
             CREATE INDEX idx_h_count ON history(play_count DESC);
             CREATE TABLE playlists (
                id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL,
                created_at TEXT DEFAULT (strftime('%Y-%m-%dT%H:%M:%S','now')),
                cover TEXT, color TEXT
             );
             CREATE TABLE playlist_songs (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                playlist_id INTEGER NOT NULL REFERENCES playlists(id) ON DELETE CASCADE,
                video_id TEXT NOT NULL, title TEXT, artist TEXT,
                thumbnail TEXT, duration INTEGER DEFAULT 0,
                added_at TEXT DEFAULT (strftime('%Y-%m-%dT%H:%M:%S','now')),
                thumbnails TEXT DEFAULT '[]'
             );
             CREATE INDEX idx_pl_songs ON playlist_songs(playlist_id);
             CREATE TABLE downloads (
                video_id TEXT PRIMARY KEY, title TEXT, artist TEXT,
                thumbnail TEXT, duration INTEGER DEFAULT 0, file_path TEXT,
                downloaded_at TEXT DEFAULT (strftime('%Y-%m-%dT%H:%M:%S','now')),
                album_title TEXT DEFAULT '', album_type TEXT DEFAULT '',
                album_browse_id TEXT DEFAULT '', artist_browse_id TEXT DEFAULT '',
                thumbnails TEXT DEFAULT '[]'
             );
             CREATE TABLE song_feedback (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                video_id TEXT NOT NULL, action TEXT NOT NULL,
                artist TEXT DEFAULT '', track_title TEXT DEFAULT '',
                created_at TEXT DEFAULT (strftime('%Y-%m-%dT%H:%M:%S','now'))
             );
             CREATE INDEX idx_feedback_artist ON song_feedback(artist);
             CREATE INDEX idx_feedback_action ON song_feedback(action);
             CREATE INDEX idx_feedback_video ON song_feedback(video_id);
             CREATE TABLE play_events (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                video_id TEXT NOT NULL,
                played_at TEXT DEFAULT (datetime('now'))
             );
             CREATE INDEX idx_play_events_time ON play_events(played_at);
             CREATE INDEX idx_play_events_video ON play_events(video_id);
             CREATE TABLE videoclip_oficial (
                video_id TEXT PRIMARY KEY, oficial_id TEXT DEFAULT '',
                desajuste INTEGER, desfase REAL,
                resuelto_at TEXT DEFAULT (strftime('%Y-%m-%dT%H:%M:%S','now'))
             );
             PRAGMA user_version = 3;
             INSERT INTO history(video_id,title,artist,thumbnail,duration,play_count,last_played_at,thumbnails)
                VALUES('legacy_h','Canción vieja','Artista viejo','t.jpg',210,4,'2026-01-01T00:00:00',
                       '[{\"url\":\"https://example.com/t.jpg\",\"width\":480,\"height\":360}]');
             INSERT INTO playlists(id,name,cover,color) VALUES(7,'Playlist 1.4','c.jpg','#fff');
             INSERT INTO playlist_songs(playlist_id,video_id,title,artist,thumbnail,duration,thumbnails)
                VALUES(7,'legacy_s','Tema','Artista','t.jpg',180,'[]');
             INSERT INTO downloads(video_id,title,artist,duration,file_path,album_title,thumbnails)
                VALUES('legacy_d','Descarga','Artista',200,'/tmp/x.mp3','Álbum','[]');
             INSERT INTO videoclip_oficial(video_id,oficial_id,desajuste,desfase)
                VALUES('legacy_h','clip_legacy',12,1.5);",
        )
        .unwrap();
    }

    let state = openwave_backend::state::AppState::for_tests(config.clone());
    let db = state.db();
    assert_eq!(
        db.get_history(10).await.unwrap()[0].entry.video_id,
        "legacy_h"
    );
    let lista = db.list_playlists().await.unwrap();
    assert_eq!(lista[0].id, 7);
    assert_eq!(lista[0].song_count, 1);
    let songs = db.get_playlist_songs(7).await.unwrap();
    assert_eq!(songs[0].video_id, "legacy_s");
    let dl = db.get_download("legacy_d").await.unwrap().unwrap();
    assert_eq!(dl.album_title, "Álbum");
    assert_eq!(
        db.get_videoclip_oficial("legacy_h", None).await.unwrap(),
        (true, Some("clip_legacy".to_string()))
    );
    assert_eq!(
        db.get_desfase_videoclip("legacy_h").await.unwrap(),
        (Some(12), Some(1.5))
    );

    // Escrituras nuevas sobre la base existente sin romper migraciones.
    db.log_history(history_entry("nuevo_h", "Nuevo"))
        .await
        .unwrap();
    let imported = db
        .import_playlists(&[json!({
            "name": "Playlist 1.4",
            "songs": [{"videoId": "nuevo_s", "title": "Nuevo"}]
        })])
        .await
        .unwrap();
    assert_eq!(imported, 1);
    let songs = db.get_playlist_songs(7).await.unwrap();
    assert_eq!(songs.len(), 2);

    let conn = Connection::open(&config.db_file).unwrap();
    let version: i64 = conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    assert_eq!(version, 3);
    let legacy_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM history WHERE video_id='legacy_h'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(legacy_count, 1);
}
