mod common;

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use axum::body::Body;
use axum::http::{header, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Router;
use common::{json_body, TestApp};
use openwave_backend::config::AppConfig;
use openwave_backend::contracts::IdentityService;
use openwave_backend::security::{apply_layers, error_code_for_status, AppError, RateLimiter};
use openwave_backend::state::AppState;
use serde_json::{json, Value};

#[tokio::test]
async fn health_devuelve_contrato_y_diagnostico() {
    let app = TestApp::new();
    let (status, headers, body) = app.get("/health").await;
    assert_eq!(status, StatusCode::OK);
    assert!(headers
        .get(header::CONTENT_TYPE)
        .unwrap()
        .to_str()
        .unwrap()
        .starts_with("application/json"));
    let data = json_body(&body);
    assert_eq!(data["status"], "ok");
    assert_eq!(data["service"], "OpenWave");
    assert_eq!(data["version"], "dev");
    assert!(data["pid"].as_u64().unwrap() > 0);
    assert!(data["started_at"].as_i64().unwrap() > 0);
    assert!(data["uptime_ms"].as_u64().is_some());
}

#[tokio::test]
async fn version_configurable_en_estado() {
    let dir = tempfile::tempdir().unwrap();
    let config = AppConfig::for_test_dir(dir.path().to_path_buf(), 8765);
    let state = AppState::builder(config)
        .with_version("1.2.3")
        .build()
        .unwrap();
    let app = openwave_backend::build_router(state);
    let (status, _, body) = common::send(&app, Method::GET, "/health", &[], None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json_body(&body)["version"], "1.2.3");
}

#[test]
fn mapa_de_codigos_de_error_estable() {
    assert_eq!(error_code_for_status(400), "E-REQ-01");
    assert_eq!(error_code_for_status(401), "E-REQ-02");
    assert_eq!(error_code_for_status(403), "E-REQ-02");
    assert_eq!(error_code_for_status(404), "E-REQ-03");
    assert_eq!(error_code_for_status(429), "E-REQ-04");
    assert_eq!(error_code_for_status(500), "E-INT-00");
    assert_eq!(error_code_for_status(502), "E-SRV-01");
    assert_eq!(error_code_for_status(503), "E-SRV-01");
    assert_eq!(error_code_for_status(422), "E-REQ-01");
    assert_eq!(error_code_for_status(504), "E-SRV-01");
    assert_eq!(error_code_for_status(501), "E-SRV-01");
}

#[tokio::test]
async fn metodo_no_permitido_lleva_detail_code_y_cors() {
    let app = TestApp::new();
    let (status, headers, body) = app
        .send(
            Method::POST,
            "/health",
            &[("Origin", "http://tauri.localhost")],
            None,
        )
        .await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
    let data = json_body(&body);
    assert!(data["detail"].is_string());
    assert_eq!(data["code"], "E-REQ-01");
    assert_eq!(
        headers
            .get(header::ACCESS_CONTROL_ALLOW_ORIGIN)
            .unwrap()
            .to_str()
            .unwrap(),
        "http://tauri.localhost"
    );
}

#[tokio::test]
async fn ruta_desconocida_devuelve_404_con_code() {
    let app = TestApp::new();
    let (status, _, body) = app.get("/no-existe").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let data = json_body(&body);
    assert!(data["detail"].is_string());
    assert_eq!(data["code"], "E-REQ-03");
}

#[tokio::test]
async fn video_id_invalido_devuelve_400_code() {
    let app = TestApp::new();
    for uri in [
        "/stream/archivo.txt",
        "/stream-url/mal.id",
        "/song/details/mal.id",
        "/queue/mal.id",
        "/lyrics/local/mal.id",
    ] {
        let (status, _, body) = app.get(uri).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{uri}");
        let data = json_body(&body);
        assert!(data["detail"].is_string());
        assert_eq!(data["code"], "E-REQ-01");
    }
}

#[tokio::test]
async fn rutas_reales_responden_sin_501() {
    let app = TestApp::new();
    let (status, _, body) = app.get("/cache/stats").await;
    assert_eq!(status, StatusCode::OK);
    let data = json_body(&body);
    assert!(data["stream"].is_u64());
    assert!(data["disk"].is_u64());
    assert_eq!(data["code"], Value::Null);

    let (status, _, body) = app
        .send(
            Method::POST,
            "/history",
            &[("Content-Type", "application/json")],
            Some(r#"{"videoId":"abc","title":"t"}"#),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json_body(&body), json!({"ok": true}));
}

#[tokio::test]
async fn error_json_invalido_devuelve_400_con_code() {
    let app = TestApp::new();
    let (status, _, body) = app
        .send(
            Method::POST,
            "/history",
            &[("Content-Type", "application/json")],
            Some("{no-json"),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(json_body(&body)["code"], "E-REQ-01");
}

#[tokio::test]
async fn cors_permite_origenes_de_la_app_y_rechaza_desconocidos() {
    let app = TestApp::new();
    for origin in [
        "http://tauri.localhost",
        "https://tauri.localhost",
        "tauri://localhost",
        "http://localhost:1420",
        "http://127.0.0.1:1420",
    ] {
        let (status, headers, _) = app
            .send(Method::GET, "/health", &[("Origin", origin)], None)
            .await;
        assert_eq!(status, StatusCode::OK, "{origin}");
        assert_eq!(
            headers
                .get(header::ACCESS_CONTROL_ALLOW_ORIGIN)
                .unwrap()
                .to_str()
                .unwrap(),
            origin
        );
        assert_eq!(
            headers
                .get(header::ACCESS_CONTROL_ALLOW_CREDENTIALS)
                .unwrap()
                .to_str()
                .unwrap(),
            "true"
        );
    }

    let (status, headers, body) = app
        .send(
            Method::GET,
            "/health",
            &[("Origin", "http://evil.example")],
            None,
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let data = json_body(&body);
    assert_eq!(data["code"], "E-REQ-02");
    assert_eq!(data["error"], "Origen no permitido");
    assert!(headers.get(header::ACCESS_CONTROL_ALLOW_ORIGIN).is_none());

    let (status, headers, _) = app
        .send(
            Method::OPTIONS,
            "/health",
            &[
                ("Origin", "http://tauri.localhost"),
                ("Access-Control-Request-Method", "GET"),
            ],
            None,
        )
        .await;
    assert!(status.is_success(), "preflight: {status}");
    assert_eq!(
        headers
            .get(header::ACCESS_CONTROL_ALLOW_ORIGIN)
            .unwrap()
            .to_str()
            .unwrap(),
        "http://tauri.localhost"
    );
}

#[tokio::test]
async fn local_only_rechaza_host_no_local_y_post_csrf() {
    let app = TestApp::new();
    let (status, _, body) = app
        .send(Method::GET, "/health", &[("Host", "evil.example")], None)
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(json_body(&body)["code"], "E-REQ-02");
    assert_eq!(json_body(&body)["error"], "Host no permitido");

    let (status, _, body) = app
        .send(
            Method::POST,
            "/history",
            &[("Origin", "http://evil.example")],
            Some(r#"{"videoId":"csrf"}"#),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(json_body(&body)["code"], "E-REQ-02");

    let (status, _, _) = app
        .send(Method::GET, "/health", &[("Host", "testserver")], None)
        .await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn gzip_comprime_json_grande_pero_excluye_medios() {
    let dir = tempfile::tempdir().unwrap();
    let config = AppConfig::for_test_dir(dir.path().to_path_buf(), 8765);
    let state = AppState::for_tests(config);

    async fn grande() -> &'static str {
        // 2000 bytes > umbral de 800
        concat!(
            "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
            "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc",
            "dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd",
            "eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee",
            "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff",
            "gggggggggggggggggggggggggggggggggggggggggggggggggggggggggggggggggggggggggggggggggggggggggggggggggggggggg",
            "hhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhh",
            "iiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiii",
            "jjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjj",
            "kkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkk",
            "llllllllllllllllllllllllllllllllllllllllllllllllllllllllllllllllllllllllllllllllllllllllllllllllllllllll",
            "mmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmm",
            "nnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnn",
            "oooooooooooooooooooooooooooooooooooooooooooooooooooooooooooooooooooooooooooooooooooooooooooooooooooo",
            "pppppppppppppppppppppppppppppppppppppppppppppppppppppppppppppppppppppppppppppppppppppppppppppppppppppp",
            "qqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqq",
            "rrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrr",
            "ssssssssssssssssssssssssssssssssssssssssssssssssssssssssssssssssssssssssssssssssssssssssssssssssssssss",
            "tttttttttttttttttttttttttttttttttttttttttttttttttttttttttttttttttttttttttttttttttttttttttttttttttttttt"
        )
    }
    async fn pequena() -> &'static str {
        "ok"
    }
    async fn boom() -> &'static str {
        panic!("fallo simulado")
    }

    let router: Router<AppState> = Router::new()
        .route("/big", get(grande))
        .route("/small", get(pequena))
        .route("/stream/test", get(grande))
        .route("/video/file/test", get(grande))
        .route("/boom", get(boom));
    let app = apply_layers(router, &state).with_state(state.clone());

    let (status, headers, body) = common::send(
        &app,
        Method::GET,
        "/big",
        &[("Accept-Encoding", "gzip")],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        headers
            .get(header::CONTENT_ENCODING)
            .unwrap()
            .to_str()
            .unwrap(),
        "gzip"
    );
    assert!(body.len() < 2000);

    let (_, headers, _) = common::send(
        &app,
        Method::GET,
        "/small",
        &[("Accept-Encoding", "gzip")],
        None,
    )
    .await;
    assert!(headers.get(header::CONTENT_ENCODING).is_none());

    let esperado_largo = grande().await.len();
    for uri in ["/stream/test", "/video/file/test"] {
        let (status, headers, body) =
            common::send(&app, Method::GET, uri, &[("Accept-Encoding", "gzip")], None).await;
        assert_eq!(status, StatusCode::OK);
        assert!(headers.get(header::CONTENT_ENCODING).is_none(), "{uri}");
        assert_eq!(body.len(), esperado_largo, "{uri}");
    }

    // Excepción no controlada → 500 E-INT-00 con CORS (la app no filtra stack).
    let (status, headers, body) = common::send(
        &app,
        Method::GET,
        "/boom",
        &[("Origin", "http://tauri.localhost")],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    let data = json_body(&body);
    assert_eq!(data["code"], "E-INT-00");
    assert_eq!(data["detail"], "Error interno del servidor");
    assert_eq!(
        headers
            .get(header::ACCESS_CONTROL_ALLOW_ORIGIN)
            .unwrap()
            .to_str()
            .unwrap(),
        "http://tauri.localhost"
    );
}

#[tokio::test]
async fn rate_limit_429_lleva_code_y_retry_after() {
    let app = TestApp::new();
    for i in 0..10 {
        let (status, _, body) = app
            .send(
                Method::POST,
                "/cache/clear",
                &[("Origin", "http://tauri.localhost")],
                None,
            )
            .await;
        assert_eq!(status, StatusCode::OK, "petición {i}");
        assert_eq!(json_body(&body)["ok"], true);
    }
    let (status, headers, body) = app
        .send(
            Method::POST,
            "/cache/clear",
            &[("Origin", "http://tauri.localhost")],
            None,
        )
        .await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    let data = json_body(&body);
    assert_eq!(data["code"], "E-REQ-04");
    assert!(data["error"]
        .as_str()
        .unwrap()
        .contains("Rate limit exceeded"));
    assert!(data["detail"].is_string());
    assert!(headers.get(header::RETRY_AFTER).is_some());
    assert_eq!(
        headers
            .get(header::ACCESS_CONTROL_ALLOW_ORIGIN)
            .unwrap()
            .to_str()
            .unwrap(),
        "http://tauri.localhost"
    );
}

#[test]
fn rate_limit_rules_cubren_rutas_actuales() {
    use openwave_backend::security::rate_limit_rule_for;
    assert_eq!(rate_limit_rule_for("GET", "/health").unwrap().limit, 120);
    assert_eq!(
        rate_limit_rule_for("GET", "/thumbnail-proxy")
            .unwrap()
            .limit,
        300
    );
    assert_eq!(rate_limit_rule_for("GET", "/search").unwrap().limit, 20);
    assert_eq!(
        rate_limit_rule_for("GET", "/search/videos").unwrap().limit,
        15
    );
    assert_eq!(rate_limit_rule_for("GET", "/lyrics/abc").unwrap().limit, 30);
    assert_eq!(
        rate_limit_rule_for("GET", "/lyrics/search").unwrap().limit,
        15
    );
    assert_eq!(
        rate_limit_rule_for("POST", "/download/abc").unwrap().limit,
        30
    );
    assert_eq!(
        rate_limit_rule_for("POST", "/downloads/album")
            .unwrap()
            .limit,
        5
    );
    assert_eq!(
        rate_limit_rule_for("POST", "/settings/identity/repair")
            .unwrap()
            .limit,
        3
    );
    assert!(rate_limit_rule_for("GET", "/history").is_none());
}

#[test]
fn rate_limiter_ventana_y_reset() {
    use openwave_backend::security::RateLimitRule;
    let limiter = RateLimiter::new();
    let rule = RateLimitRule {
        name: "prueba",
        limit: 2,
        window_secs: 60,
    };
    assert!(limiter.check("k", rule).is_ok());
    assert!(limiter.check("k", rule).is_ok());
    let retry = limiter.check("k", rule).unwrap_err();
    assert!(retry >= 1);
    limiter.reset();
    assert!(limiter.check("k", rule).is_ok());
    // Otra clave no comparte cubo.
    assert!(limiter.check("otra", rule).is_ok());
}

#[tokio::test]
async fn music_sirve_ficheros_estaticos() {
    let app = TestApp::new();
    std::fs::write(app.config.music_dir.join("hola.txt"), b"hola-musica").unwrap();
    let (status, _, body) = app.get("/music/hola.txt").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(&body[..], b"hola-musica");
}

struct MockIdentity;

#[async_trait]
impl IdentityService for MockIdentity {
    async fn status(&self, _force: bool) -> openwave_backend::security::ApiResult<Value> {
        Ok(json!({"soportado": true, "registrada": true, "paquete": "Mock_123"}))
    }
    async fn repair(&self) -> openwave_backend::security::ApiResult<Value> {
        Ok(json!({"ok": true}))
    }
}

#[tokio::test]
async fn appstate_permite_inyectar_mocks_en_tests() {
    let dir = tempfile::tempdir().unwrap();
    let config = AppConfig::for_test_dir(dir.path().to_path_buf(), 8765);
    let state = AppState::builder(config)
        .with_identity(Arc::new(MockIdentity))
        .with_rate_limiter(Arc::new(RateLimiter::new()))
        .build()
        .unwrap();
    let app = openwave_backend::build_router(state);
    let (status, _, body) = common::send(&app, Method::GET, "/settings/identity", &[], None).await;
    assert_eq!(status, StatusCode::OK);
    let data = json_body(&body);
    assert_eq!(data["registrada"], true);
    assert_eq!(data["paquete"], "Mock_123");
}

#[tokio::test]
async fn todas_las_rutas_estan_registradas() {
    use axum::body::Body;
    use axum::http::Request;
    use tower::ServiceExt;

    let app = TestApp::new();

    // Las rutas SSE de progreso no se pueden consumir hasta el final: se
    // comprueba que responden sin que el fallback de 404 las capture.
    async fn solo_estado(router: &Router, method: Method, uri: &str) -> StatusCode {
        let request = Request::builder()
            .method(method)
            .uri(uri)
            .body(Body::empty())
            .expect("request válido");
        router.clone().oneshot(request).await.unwrap().status()
    }
    for uri in [
        "/download/progress/album/MPREb",
        "/download/progress/abc",
        "/video/progress/abc",
    ] {
        assert_eq!(
            solo_estado(&app.router, Method::GET, uri).await,
            StatusCode::OK,
            "{uri}"
        );
    }

    let gets = [
        "/cache/stats",
        "/search?q=x",
        "/search/videos?q=x",
        "/trending",
        "/home/quick-picks",
        "/home/for-you",
        "/home/albums",
        "/home/trending-fixed",
        "/song/album/mal.id",
        "/album/MPREb_x",
        "/artist/UC123",
        "/artist/UC123/albums",
        "/artist/UC123/songs",
        "/song/details/mal.id",
        "/artist/related/UC123",
        "/queue/mal.id",
        "/stream-url/mal.id",
        "/stream/quality/mal.id",
        "/stream/exists/mal.id",
        "/stream/play/mal.id",
        "/stream/mal.id",
        "/stream/prefetch/mal.id",
        "/downloads",
        "/playlists",
        "/playlists/1/songs",
        "/history",
        "/lyrics/local/abc",
        "/lyrics/search?title=x&artist=y&source=musixmatch",
        "/lyrics/mal.id",
        "/settings/cookies",
        "/settings/identity",
        "/video/status/mal.id",
        "/video/file/mal.id",
        "/videos",
    ];
    for uri in gets {
        let (status, _, body) = app.get(uri).await;
        assert_ne!(status, StatusCode::NOT_FOUND, "GET {uri}");
        assert_ne!(status, StatusCode::METHOD_NOT_ALLOWED, "GET {uri}");
        assert_ne!(status, StatusCode::NOT_IMPLEMENTED, "GET {uri}");
        if status == StatusCode::NOT_FOUND {
            let data = json_body(&body);
            let detalle = data["detail"].as_str().unwrap_or("");
            assert_ne!(detalle, "Not Found", "GET {uri} cayó en el fallback 404");
        }
    }

    let bodies: &[(Method, &str, &str)] = &[
        (Method::POST, "/cache/clear", ""),
        (
            Method::POST,
            "/queue/feedback",
            r#"{"videoId":"abc","action":"skip"}"#,
        ),
        (Method::POST, "/download/mal.id", "{}"),
        (Method::POST, "/downloads/album", r#"{"tracks":[]}"#),
        (Method::POST, "/downloads/delete", r#"{"videoIds":["abc"]}"#),
        (Method::POST, "/playlists", r#"{"name":"x"}"#),
        (Method::POST, "/playlists/import", r#"{"playlists":[]}"#),
        (
            Method::POST,
            "/playlists/1/songs",
            r#"{"videoIds":["abc"]}"#,
        ),
        (
            Method::POST,
            "/playlists/1/reorder",
            r#"{"videoIds":["abc"]}"#,
        ),
        (Method::POST, "/history", r#"{"videoId":"abc","title":"t"}"#),
        (Method::POST, "/history/import", r#"{"entries":[]}"#),
        (Method::POST, "/settings/cookies/check", ""),
        (Method::POST, "/settings/identity/repair", ""),
        (Method::POST, "/video/prepare/mal.id", ""),
    ];
    for (method, uri, body) in bodies {
        let (status, _, response) = app
            .send(
                method.clone(),
                uri,
                &[("Content-Type", "application/json")],
                if body.is_empty() { None } else { Some(body) },
            )
            .await;
        assert_ne!(status, StatusCode::NOT_FOUND, "{method} {uri}");
        assert_ne!(status, StatusCode::METHOD_NOT_ALLOWED, "{method} {uri}");
        assert_ne!(status, StatusCode::NOT_IMPLEMENTED, "{method} {uri}");
        if status == StatusCode::NOT_FOUND {
            let data = json_body(&response);
            let detalle = data["detail"].as_str().unwrap_or("");
            assert_ne!(
                detalle, "Not Found",
                "{method} {uri} cayó en el fallback 404"
            );
        }
    }

    let (status, _, body) = app
        .send(
            Method::PUT,
            "/settings/cookies",
            &[],
            Some(r#"{"content":""}"#),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json_body(&body)["ok"], false);
    let (status, _, body) = app
        .send(Method::PUT, "/playlists/1", &[], Some(r#"{"name":"n"}"#))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json_body(&body), json!({"ok": true}));

    for uri in [
        "/playlists/1",
        "/playlists/1/songs/abc",
        "/history/all",
        "/settings/cookies",
        "/downloads/all",
        "/downloads/abc",
        "/video/abc",
        "/videos",
    ] {
        let (status, _, _) = app.send(Method::DELETE, uri, &[], None).await;
        assert_ne!(status, StatusCode::NOT_FOUND, "DELETE {uri}");
        assert_ne!(status, StatusCode::METHOD_NOT_ALLOWED, "DELETE {uri}");
        assert_ne!(status, StatusCode::NOT_IMPLEMENTED, "DELETE {uri}");
    }
    let (status, _, body) = app
        .send(
            Method::DELETE,
            "/history",
            &[],
            Some(r#"{"videoIds":["abc"]}"#),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json_body(&body), json!({"ok": true}));
}

#[tokio::test]
async fn error_interno_controlado_respeta_contrato() {
    let response: Response = AppError::internal("Error interno del servidor").into_response();
    assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
    let bytes = http_body_util::BodyExt::collect(response.into_body())
        .await
        .unwrap()
        .to_bytes();
    let data = json_body(&bytes);
    assert_eq!(data["code"], "E-INT-00");
    assert_eq!(data["detail"], "Error interno del servidor");
    // Evitar warnings de imports usados solo en helpers de test.
    let _ = Body::empty();
    let _ = Duration::from_secs(1);
}
