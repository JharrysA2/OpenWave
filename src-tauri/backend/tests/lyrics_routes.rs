mod common;

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use axum::http::{Method, StatusCode};
use axum::Router;
use serde_json::{json, Value};
use tempfile::TempDir;

use openwave_backend::build_router;
use openwave_backend::config::AppConfig;
use openwave_backend::contracts::LyricsService;
use openwave_backend::security::ApiResult;
use openwave_backend::state::AppState;

#[derive(Debug, Clone, PartialEq, Eq)]
enum LyricsCall {
    Local(String),
    Search {
        title: String,
        artist: String,
        source: String,
    },
    Multi {
        title: String,
        artist: String,
        sources: String,
    },
    Get {
        video_id: String,
        title: String,
        artist: String,
    },
}

struct MockLyricsService {
    calls: Mutex<Vec<LyricsCall>>,
}

impl Default for MockLyricsService {
    fn default() -> Self {
        Self {
            calls: Mutex::new(Vec::new()),
        }
    }
}

impl MockLyricsService {
    fn calls(&self) -> Vec<LyricsCall> {
        self.calls.lock().unwrap().clone()
    }
}

#[async_trait]
impl LyricsService for MockLyricsService {
    async fn get_local_lyrics(&self, video_id: &str) -> ApiResult<Value> {
        self.calls
            .lock()
            .unwrap()
            .push(LyricsCall::Local(video_id.to_string()));
        Ok(json!({"lyrics": ["local"]}))
    }

    async fn search_lyrics(&self, title: &str, artist: &str, source: &str) -> ApiResult<Value> {
        self.calls.lock().unwrap().push(LyricsCall::Search {
            title: title.to_string(),
            artist: artist.to_string(),
            source: source.to_string(),
        });
        Ok(json!({"results": ["search"], "source": "lrclib"}))
    }

    async fn search_lyrics_multi(
        &self,
        title: &str,
        artist: &str,
        sources: &str,
    ) -> ApiResult<Value> {
        self.calls.lock().unwrap().push(LyricsCall::Multi {
            title: title.to_string(),
            artist: artist.to_string(),
            sources: sources.to_string(),
        });
        Ok(json!({"results": ["multi"], "source": "lrclib"}))
    }

    async fn get_lyrics(&self, video_id: &str, title: &str, artist: &str) -> ApiResult<Value> {
        self.calls.lock().unwrap().push(LyricsCall::Get {
            video_id: video_id.to_string(),
            title: title.to_string(),
            artist: artist.to_string(),
        });
        Ok(json!({"lyrics": ["get"], "source": "local"}))
    }
}

fn app_with_mock(service: Arc<MockLyricsService>) -> (TempDir, Router) {
    let dir = tempfile::tempdir().unwrap();
    let config = AppConfig::for_test_dir(dir.path().to_path_buf(), 8765);
    let state = AppState::builder(config)
        .with_lyrics(service)
        .build()
        .unwrap();
    (dir, build_router(state))
}

async fn get(router: &Router, uri: &str) -> (StatusCode, Value) {
    let (status, _, body) = common::send(router, Method::GET, uri, &[], None).await;
    (status, common::json_body(&body))
}

#[tokio::test]
async fn ruta_local_valida_video_id_y_devuelve_respuesta() {
    let service = Arc::new(MockLyricsService::default());
    let (_dir, app) = app_with_mock(service.clone());

    let (status, body) = get(&app, "/lyrics/local/abc_123-XYZ").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, json!({"lyrics": ["local"]}));
    assert_eq!(
        service.calls(),
        vec![LyricsCall::Local("abc_123-XYZ".to_string())]
    );
}

#[tokio::test]
async fn ruta_search_usa_source_por_defecto_y_decodifica_parametros() {
    let service = Arc::new(MockLyricsService::default());
    let (_dir, app) = app_with_mock(service.clone());

    let (status, body) = get(
        &app,
        "/lyrics/search?title=Canci%C3%B3n+A&artist=Artista%20X",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, json!({"results": ["search"], "source": "lrclib"}));
    assert_eq!(
        service.calls(),
        vec![LyricsCall::Search {
            title: "Canción A".to_string(),
            artist: "Artista X".to_string(),
            source: "lrclib".to_string(),
        }]
    );
}

#[tokio::test]
async fn ruta_search_pasa_source_explicito_y_sources_a_multi() {
    let service = Arc::new(MockLyricsService::default());
    let (_dir, app) = app_with_mock(service.clone());

    let (status, _) = get(&app, "/lyrics/search?title=Song&artist=Art&source=genius").await;
    assert_eq!(status, StatusCode::OK);
    let (status, body) = get(
        &app,
        "/lyrics/search?title=Song&artist=Art&source=genius&sources=lrclib,genius",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, json!({"results": ["multi"], "source": "lrclib"}));

    // `sources` vacío se comporta como búsqueda de una fuente.
    let (status, body) = get(&app, "/lyrics/search?title=Song&sources=").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, json!({"results": ["search"], "source": "lrclib"}));

    let calls = service.calls();
    assert_eq!(calls.len(), 3);
    assert_eq!(
        calls[0],
        LyricsCall::Search {
            title: "Song".to_string(),
            artist: "Art".to_string(),
            source: "genius".to_string(),
        }
    );
    assert_eq!(
        calls[1],
        LyricsCall::Multi {
            title: "Song".to_string(),
            artist: "Art".to_string(),
            sources: "lrclib,genius".to_string(),
        }
    );
    assert_eq!(
        calls[2],
        LyricsCall::Search {
            title: "Song".to_string(),
            artist: String::new(),
            source: "lrclib".to_string(),
        }
    );
}

#[tokio::test]
async fn ruta_get_lee_video_id_title_y_artist() {
    let service = Arc::new(MockLyricsService::default());
    let (_dir, app) = app_with_mock(service.clone());

    let (status, body) = get(&app, "/lyrics/vid-1?title=Hello+World&artist=Daft%20Punk").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, json!({"lyrics": ["get"], "source": "local"}));

    let (status, _) = get(&app, "/lyrics/vid-2").await;
    assert_eq!(status, StatusCode::OK);

    assert_eq!(
        service.calls(),
        vec![
            LyricsCall::Get {
                video_id: "vid-1".to_string(),
                title: "Hello World".to_string(),
                artist: "Daft Punk".to_string(),
            },
            LyricsCall::Get {
                video_id: "vid-2".to_string(),
                title: String::new(),
                artist: String::new(),
            },
        ]
    );
}

#[tokio::test]
async fn rutas_rechazan_video_id_invalido_con_400_y_code() {
    let service = Arc::new(MockLyricsService::default());
    let (_dir, app) = app_with_mock(service.clone());

    for uri in ["/lyrics/local/mal.id", "/lyrics/mal.id"] {
        let (status, body) = get(&app, uri).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{uri}");
        assert_eq!(body["code"], "E-REQ-01");
        assert_eq!(body["detail"], "video_id inválido");
    }
    assert!(service.calls().is_empty());
}
