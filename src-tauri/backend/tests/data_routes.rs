//! Tests HTTP de playlists, historial y caché con los servicios reales de
//! datos (ports de backend/test_routes_playlists.py, history.py y caché).

mod common;

use std::collections::BTreeMap;
use std::time::Duration;

use axum::http::{Method, StatusCode};
use common::{json_body, TestApp};
use openwave_backend::contracts::{HistoryEntry, Thumbnail};
use rusqlite::Connection;
use serde_json::{json, Value};

#[tokio::test]
async fn playlists_listado_creacion_actualizacion_y_borrado() {
    let app = TestApp::new();
    let (status, _, body) = app.get("/playlists").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json_body(&body), json!([]));

    let (status, _, body) = app.send(Method::POST, "/playlists", &[], Some("{}")).await;
    assert_eq!(status, StatusCode::OK);
    let data = json_body(&body);
    assert_eq!(data["name"], "Nueva playlist");
    assert_eq!(data["id"], 1);
    assert_eq!(data["song_count"], 0);
    assert_eq!(data["color"], Value::Null);
    assert_eq!(data["cover"], Value::Null);

    let (_, _, body) = app
        .send(
            Method::POST,
            "/playlists",
            &[],
            Some(r##"{"name":"Mis Favoritas","color":"#fff","cover":"c.jpg"}"##),
        )
        .await;
    let segunda = json_body(&body);
    assert_eq!(segunda["name"], "Mis Favoritas");
    assert!(segunda["id"].as_i64().unwrap() > 1);

    let (status, _, body) = app
        .send(
            Method::PUT,
            "/playlists/1",
            &[],
            Some(r#"{"name":"Renombrada"}"#),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json_body(&body), json!({"ok": true}));

    let (status, _, body) = app
        .send(
            Method::PUT,
            "/playlists/1",
            &[],
            Some(r##"{"cover":"https://example.com/cover.jpg","color":"#000"}"##),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json_body(&body), json!({"ok": true}));

    let (status, _, _) = app
        .send(
            Method::PUT,
            "/playlists/999",
            &[],
            Some(r#"{"name":"Ghost"}"#),
        )
        .await;
    assert_eq!(status, StatusCode::OK);

    // Un null explícito limpia cover/color (paridad con el PUT de Python).
    let (status, _, _) = app
        .send(
            Method::PUT,
            "/playlists/1",
            &[],
            Some(r#"{"cover":null,"color":null}"#),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let lista = json_body(&app.get("/playlists").await.2);
    let limpia = lista
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == 1)
        .unwrap();
    assert_eq!(limpia["name"], "Renombrada");
    assert_eq!(limpia["cover"], Value::Null);
    assert_eq!(limpia["color"], Value::Null);

    // Restaurar para el resto de la prueba.
    let (status, _, _) = app
        .send(
            Method::PUT,
            "/playlists/1",
            &[],
            Some(r##"{"cover":"https://example.com/cover.jpg","color":"#000"}"##),
        )
        .await;
    assert_eq!(status, StatusCode::OK);

    let lista = json_body(&app.get("/playlists").await.2);
    let uno = lista
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == 1)
        .unwrap();
    assert_eq!(uno["name"], "Renombrada");
    assert_eq!(uno["cover"], "https://example.com/cover.jpg");
    assert_eq!(uno["color"], "#000");

    let (status, _, body) = app.send(Method::DELETE, "/playlists/1", &[], None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json_body(&body), json!({"ok": true}));
    let (status, _, _) = app.send(Method::DELETE, "/playlists/999", &[], None).await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn playlists_importacion_fusion_y_canciones() {
    let app = TestApp::new();
    let (_, _, body) = app
        .send(Method::POST, "/playlists/import", &[], Some("{}"))
        .await;
    assert_eq!(json_body(&body), json!({"ok": true, "restored": 0}));

    let (_, _, body) = app
        .send(
            Method::POST,
            "/playlists/import",
            &[],
            Some(r#"{"playlists":"nope"}"#),
        )
        .await;
    assert_eq!(json_body(&body)["restored"], 0);

    let playlists = json!({
        "playlists": [
            {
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
                    {"title": "sin videoId"}
                ]
            }
        ]
    });
    let (status, _, body) = app
        .send(
            Method::POST,
            "/playlists/import",
            &[],
            Some(&playlists.to_string()),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json_body(&body), json!({"ok": true, "restored": 1}));

    let lista = json_body(&app.get("/playlists").await.2);
    let target = lista
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == "Copia 2026")
        .unwrap();
    let pid = target["id"].as_i64().unwrap();
    assert_eq!(target["song_count"], 2);
    assert_eq!(target["color"], "#a78bfa");

    let (status, _, body) = app.get(&format!("/playlists/{pid}/songs")).await;
    assert_eq!(status, StatusCode::OK);
    let canciones = json_body(&body);
    let s1 = canciones
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["videoId"] == "imp_s1")
        .unwrap();
    assert_eq!(s1["title"], "Canción 1");
    assert_eq!(s1["duration"], 60);
    assert_eq!(s1["thumbnails"][0]["url"], "t1");

    // Re-importar fusiona por nombre sin duplicar.
    let reimport = json!({
        "playlists": [{
            "name": "Copia 2026",
            "songs": [
                {"videoId": "imp_s1", "title": "Uno"},
                {"videoId": "imp_s3", "title": "Tres"}
            ]
        }]
    });
    let (_, _, body) = app
        .send(
            Method::POST,
            "/playlists/import",
            &[],
            Some(&reimport.to_string()),
        )
        .await;
    assert_eq!(json_body(&body)["restored"], 1);
    let lista = json_body(&app.get("/playlists").await.2);
    let iguales: Vec<_> = lista
        .as_array()
        .unwrap()
        .iter()
        .filter(|p| p["name"] == "Copia 2026")
        .collect();
    assert_eq!(iguales.len(), 1);
    assert_eq!(iguales[0]["song_count"], 3);
}

#[tokio::test]
async fn playlists_canciones_metadatos_fallback_orden_y_flags_locales() {
    let app = TestApp::new();
    let (_, _, body) = app
        .send(
            Method::POST,
            "/playlists",
            &[],
            Some(r#"{"name":"My List"}"#),
        )
        .await;
    let pid = json_body(&body)["id"].as_i64().unwrap();
    let (status, _, body) = app.get(&format!("/playlists/{pid}/songs")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json_body(&body), json!([]));

    // Metadatos desde la petición.
    let (status, _, body) = app
        .send(
            Method::POST,
            &format!("/playlists/{pid}/songs"),
            &[],
            Some(
                &json!({
                    "videoIds": ["pl_v1"],
                    "songs": [{
                        "videoId": "pl_v1",
                        "title": "Tema",
                        "artist": "Artista",
                        "thumbnail": "t.jpg",
                        "duration": 100,
                        "thumbnails": [{"url": "t.jpg", "width": 100, "height": 100}]
                    }]
                })
                .to_string(),
            ),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json_body(&body), json!({"ok": true}));

    std::fs::write(app.config.music_dir.join("pl_v1.mp3"), b"mp3").unwrap();
    std::fs::write(app.config.covers_dir.join("pl_v1.jpg"), b"jpg").unwrap();
    let (status, _, body) = app.get(&format!("/playlists/{pid}/songs")).await;
    assert_eq!(status, StatusCode::OK);
    let canciones = json_body(&body);
    let song = &canciones.as_array().unwrap()[0];
    assert_eq!(song["videoId"], "pl_v1");
    assert_eq!(song["title"], "Tema");
    assert_eq!(song["downloaded"], true);
    assert_eq!(song["coverLocal"], "/music/covers/pl_v1.jpg");

    // Fallback a history.
    let (_, _, body) = app
        .send(
            Method::POST,
            "/history",
            &[],
            Some(r#"{"videoId":"pl_hist","title":"Desde historial","artist":"A"}"#),
        )
        .await;
    assert_eq!(json_body(&body)["ok"], true);
    app.send(
        Method::POST,
        &format!("/playlists/{pid}/songs"),
        &[],
        Some(r#"{"videoIds":["pl_hist"]}"#),
    )
    .await;
    let canciones = json_body(&app.get(&format!("/playlists/{pid}/songs")).await.2);
    let hist = canciones
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["videoId"] == "pl_hist")
        .unwrap();
    assert_eq!(hist["title"], "Desde historial");

    // Reordenar y eliminar.
    let (status, _, body) = app
        .send(
            Method::POST,
            &format!("/playlists/{pid}/reorder"),
            &[],
            Some(r#"{"videoIds":["pl_hist","pl_v1"]}"#),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json_body(&body), json!({"ok": true}));

    let (status, _, body) = app
        .send(
            Method::DELETE,
            &format!("/playlists/{pid}/songs/pl_v1"),
            &[],
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json_body(&body), json!({"ok": true}));
    let canciones = json_body(&app.get(&format!("/playlists/{pid}/songs")).await.2);
    assert!(!canciones
        .as_array()
        .unwrap()
        .iter()
        .any(|s| s["videoId"] == "pl_v1"));

    // Listar refleja song_count.
    let lista = json_body(&app.get("/playlists").await.2);
    let item = lista
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == pid)
        .unwrap();
    assert_eq!(item["song_count"], 1);

    // Video id inválido -> 400 con code.
    let (status, _, body) = app
        .send(
            Method::POST,
            &format!("/playlists/{pid}/songs"),
            &[],
            Some(r#"{"videoIds":["mal.id"]}"#),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(json_body(&body)["code"], "E-REQ-01");
}

#[tokio::test]
async fn history_post_get_delete_import_clear_y_eventos() {
    let app = TestApp::new();
    let (status, _, body) = app.get("/history").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json_body(&body), json!([]));

    let sample = HistoryEntry {
        video_id: "test123".to_string(),
        title: "Canción de prueba".to_string(),
        artist: "Artista Test".to_string(),
        thumbnail: "https://lh3.googleusercontent.com/test=h120".to_string(),
        thumbnails: vec![Thumbnail {
            url: "u1".to_string(),
            width: 100,
            height: 100,
        }],
        duration: 240,
        ..HistoryEntry::default()
    };
    let (status, _, body) = app
        .send(
            Method::POST,
            "/history",
            &[],
            Some(&serde_json::to_string(&sample).unwrap()),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json_body(&body), json!({"ok": true}));

    // Contrato serde del struct: playCount/lastPlayedAt en camelCase.
    let contrato = serde_json::to_value(openwave_backend::contracts::HistoryItem {
        entry: sample.clone(),
        play_count: 3,
        last_played_at: "2026-01-01T00:00:00".to_string(),
    })
    .unwrap();
    assert_eq!(contrato["playCount"], 3);
    assert_eq!(contrato["lastPlayedAt"], "2026-01-01T00:00:00");
    assert_eq!(contrato["videoId"], "test123");

    let (status, _, body) = app.get("/history").await;
    assert_eq!(status, StatusCode::OK);
    let hist = json_body(&body);
    let item = &hist.as_array().unwrap()[0];
    assert_eq!(item["videoId"], "test123");
    assert_eq!(item["playCount"], 1);
    assert!(item["lastPlayedAt"].is_string());
    assert_eq!(item["thumbnails"][0]["url"], "u1");
    assert_eq!(item["downloaded"], false);
    assert_eq!(item["coverLocal"], "");

    // Marca flags locales con MP3/cover.
    std::fs::write(app.config.music_dir.join("test123.mp3"), b"mp3").unwrap();
    std::fs::write(app.config.covers_dir.join("test123.jpg"), b"jpg").unwrap();
    let hist = json_body(&app.get("/history").await.2);
    let item = &hist.as_array().unwrap()[0];
    assert_eq!(item["downloaded"], true);
    assert_eq!(item["coverLocal"], "/music/covers/test123.jpg");

    // play_events se registra y la caché for-you se invalida.
    app.state
        .cache()
        .api_set("home:for-you", json!(["stale"]), None)
        .await
        .unwrap();
    app.send(
        Method::POST,
        "/history",
        &[],
        Some(r#"{"videoId":"test123","title":"Canción de prueba","artist":"Artista Test"}"#),
    )
    .await;
    assert!(app
        .state
        .cache()
        .api_get("home:for-you", None)
        .await
        .unwrap()
        .is_none());
    let conn = Connection::open(&app.config.db_file).unwrap();
    let eventos: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM play_events WHERE video_id='test123'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(eventos, 2);

    // DELETE con cuerpo elimina entrada y eventos.
    let (status, _, body) = app
        .send(
            Method::DELETE,
            "/history",
            &[],
            Some(r#"{"videoIds":["test123"]}"#),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json_body(&body)["ok"], true);
    let hist = json_body(&app.get("/history").await.2);
    assert_eq!(hist, json!([]));
    let eventos: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM play_events WHERE video_id='test123'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(eventos, 0);

    // DELETE sin cuerpo -> 400 controlado; lista vacía -> ok.
    let (status, _, body) = app.send(Method::DELETE, "/history", &[], None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(json_body(&body)["code"], "E-REQ-01");
    let (status, _, body) = app
        .send(Method::DELETE, "/history", &[], Some(r#"{"videoIds":[]}"#))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json_body(&body)["ok"], true);

    // Importar con playCount/lastPlayedAt y fusionar conservando máximo.
    let entries = json!({
        "entries": [
            {
                "videoId": "imp_v1",
                "title": "Importada 1",
                "artist": "Artista 1",
                "duration": 120,
                "playCount": 5,
                "lastPlayedAt": "2026-01-01T10:00:00",
                "thumbnails": [{"url": "u1", "width": 100, "height": 100}]
            },
            {"videoId": "imp_v2", "title": "Importada 2"},
            {"videoId": "", "title": "sin id"},
            "no-dict"
        ]
    });
    let (status, _, body) = app
        .send(
            Method::POST,
            "/history/import",
            &[],
            Some(&entries.to_string()),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json_body(&body), json!({"ok": true, "imported": 2}));
    let hist = json_body(&app.get("/history").await.2);
    let imp1 = hist
        .as_array()
        .unwrap()
        .iter()
        .find(|h| h["videoId"] == "imp_v1")
        .unwrap();
    assert_eq!(imp1["playCount"], 5);
    assert_eq!(imp1["lastPlayedAt"], "2026-01-01T10:00:00");
    assert_eq!(imp1["thumbnails"][0]["url"], "u1");

    app.send(
        Method::POST,
        "/history",
        &[],
        Some(r#"{"videoId":"imp_merge","title":"Original"}"#),
    )
    .await;
    app.send(
        Method::POST,
        "/history/import",
        &[],
        Some(r#"{"entries":[{"videoId":"imp_merge","title":"Nueva","playCount":7}]}"#),
    )
    .await;
    let hist = json_body(&app.get("/history").await.2);
    let merge = hist
        .as_array()
        .unwrap()
        .iter()
        .find(|h| h["videoId"] == "imp_merge")
        .unwrap();
    assert_eq!(merge["playCount"], 7);
    app.send(
        Method::POST,
        "/history/import",
        &[],
        Some(r#"{"entries":[{"videoId":"imp_merge","title":"Nueva","playCount":2}]}"#),
    )
    .await;
    let hist = json_body(&app.get("/history").await.2);
    let merge = hist
        .as_array()
        .unwrap()
        .iter()
        .find(|h| h["videoId"] == "imp_merge")
        .unwrap();
    assert_eq!(merge["playCount"], 7);

    // Limpiar todo elimina historia y eventos.
    let (status, _, body) = app.send(Method::DELETE, "/history/all", &[], None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json_body(&body)["ok"], true);
    assert_eq!(json_body(&app.get("/history").await.2), json!([]));
    let eventos: i64 = conn
        .query_row("SELECT COUNT(*) FROM play_events", [], |row| row.get(0))
        .unwrap();
    assert_eq!(eventos, 0);

    // Importación vacía/no-lista.
    let body = app
        .send(Method::POST, "/history/import", &[], Some("{}"))
        .await
        .2;
    assert_eq!(json_body(&body)["imported"], 0);
    let body = app
        .send(
            Method::POST,
            "/history/import",
            &[],
            Some(r#"{"entries":"nope"}"#),
        )
        .await
        .2;
    assert_eq!(json_body(&body)["imported"], 0);
}

#[tokio::test]
async fn cache_stats_y_clear_por_http() {
    let app = TestApp::new();
    let cache = app.state.cache();
    let (status, _, body) = app.get("/cache/stats").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        json_body(&body),
        json!({"stream": 0, "api": 0, "disk": 0, "bytes": 0})
    );

    cache.api_set("k", json!({"x": 1}), None).await.unwrap();
    let mut headers = BTreeMap::new();
    headers.insert("User-Agent".to_string(), "test".to_string());
    cache
        .cache_url("vid1", "https://stream.example.com/audio", headers)
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(250)).await;
    let stats = json_body(&app.get("/cache/stats").await.2);
    assert_eq!(stats["stream"], 1);
    assert_eq!(stats["api"], 1);
    assert_eq!(stats["disk"], 1);
    assert!(stats["bytes"].as_u64().unwrap() > 0);

    let (status, _, body) = app.send(Method::POST, "/cache/clear", &[], None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        json_body(&body),
        json!({"ok": true, "stream": 0, "api": 0, "disk": 0})
    );
    let stats = json_body(&app.get("/cache/stats").await.2);
    assert_eq!(stats["stream"], 0);
    assert_eq!(stats["api"], 0);
    assert_eq!(stats["disk"], 0);
    assert_eq!(stats["bytes"], 2);
    assert_eq!(
        std::fs::read_to_string(&app.config.url_cache_file).unwrap(),
        "{}"
    );
}
