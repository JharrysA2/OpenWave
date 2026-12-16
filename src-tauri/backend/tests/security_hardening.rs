//! Endurecimiento de seguridad HTTP: LocalOnlyGuard, CORS/CSRF, path
//! traversal en todas las rutas con `video_id`, rate limits por endpoint
//! (incluido que un 403 previo no consuma cupo) y whitelist SSRF de
//! miniaturas.

mod common;

use axum::http::{header, Method, StatusCode};
use common::{json_body, TestApp};
use openwave_backend::security::{allowed_host, allowed_origin, rate_limit_rule_for};
use openwave_backend::thumbnail::thumbnail_url_allowed;
use serde_json::json;

#[test]
fn local_only_host_y_origin_variantes() {
    for host in [
        "127.0.0.1",
        "127.0.0.1:8765",
        "localhost",
        "LOCALHOST:9999",
        "LocalHost:1420",
        "testserver",
    ] {
        assert!(allowed_host(host), "host permitido: {host}");
    }
    for host in [
        "0.0.0.0:8765",
        "::1",
        "[::1]:8765",
        "127.0.0.1.evil.example",
        "localhost.evil.example:8765",
        "127.0.0.1:abc",
        "127.0.0.1:",
        "localhost:8765:1",
        "evil.example",
        "127.0.0.2:8765",
    ] {
        assert!(!allowed_host(host), "host bloqueado: {host}");
    }

    for origin in [
        "http://tauri.localhost",
        "https://tauri.localhost",
        "tauri://localhost",
        "http://localhost:1420",
        "http://127.0.0.1:1420",
    ] {
        assert!(allowed_origin(origin), "origen permitido: {origin}");
    }
    for origin in [
        "null",
        "http://127.0.0.1:8765",
        "http://localhost:1420.evil.example",
        "http://tauri.localhost.evil.example",
        "file://",
        "",
    ] {
        assert!(!allowed_origin(origin), "origen bloqueado: {origin}");
    }
}

#[tokio::test]
async fn local_only_bloquea_host_y_origen_desconocidos_en_get_y_post() {
    let app = TestApp::new();

    // Host no local en GET y POST (DNS rebinding / acceso desde LAN).
    for method in [Method::GET, Method::POST] {
        let (status, _, body) = app
            .send(method, "/history", &[("Host", "evil.example")], None)
            .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        let data = json_body(&body);
        assert_eq!(data["code"], "E-REQ-02");
        assert_eq!(data["detail"], "Host no permitido");
        assert_eq!(data["error"], "Host no permitido");
    }

    // Origin desconocido/null en GET, POST y preflight OPTIONS.
    for (method, origin) in [
        (Method::GET, "http://evil.example"),
        (Method::POST, "http://127.0.0.1:8765"),
        (Method::POST, "null"),
        (Method::OPTIONS, "http://evil.example"),
    ] {
        let (status, headers, body) = app
            .send(
                method,
                "/history",
                &[
                    ("Origin", origin),
                    ("Access-Control-Request-Method", "POST"),
                ],
                Some("{}"),
            )
            .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "origen {origin}");
        let data = json_body(&body);
        assert_eq!(data["code"], "E-REQ-02");
        assert_eq!(data["detail"], "Origen no permitido");
        assert!(headers.get(header::ACCESS_CONTROL_ALLOW_ORIGIN).is_none());
    }

    // Cliente nativo sin Origin sigue permitido (curl/backend).
    let (status, _, _) = app
        .send(Method::GET, "/health", &[("Host", "localhost:8765")], None)
        .await;
    assert_eq!(status, StatusCode::OK);

    // Un 403 de LocalOnly no pasa por CORS ni por el rate limit.
    let (status, headers, _) = app
        .send(
            Method::POST,
            "/settings/identity/repair",
            &[("Origin", "http://evil.example")],
            None,
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert!(headers.get(header::ACCESS_CONTROL_ALLOW_ORIGIN).is_none());
}

#[tokio::test]
async fn cors_preflight_refleja_metodo_y_cabeceras_solo_para_origenes_permitidos() {
    let app = TestApp::new();
    let (status, headers, _) = app
        .send(
            Method::OPTIONS,
            "/playlists",
            &[
                ("Origin", "http://tauri.localhost"),
                ("Access-Control-Request-Method", "PUT"),
                ("Access-Control-Request-Headers", "content-type,x-custom"),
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
    assert_eq!(
        headers
            .get(header::ACCESS_CONTROL_ALLOW_CREDENTIALS)
            .unwrap()
            .to_str()
            .unwrap(),
        "true"
    );
    let methods = headers
        .get(header::ACCESS_CONTROL_ALLOW_METHODS)
        .unwrap()
        .to_str()
        .unwrap()
        .to_ascii_uppercase();
    assert!(methods.contains("PUT"), "metodos: {methods}");
    let allow_headers = headers
        .get(header::ACCESS_CONTROL_ALLOW_HEADERS)
        .unwrap()
        .to_str()
        .unwrap()
        .to_ascii_lowercase();
    assert!(allow_headers.contains("content-type"));
    assert!(allow_headers.contains("x-custom"));
}

#[tokio::test]
async fn traversal_rechazado_en_todas_las_rutas_con_video_id() {
    let app = TestApp::new();
    let payloads = [
        "..%5C..%5Cevil",
        "..%2Fevil",
        "evil%5C..%5Cx",
        "a.b",
        "a%20b",
        &"a".repeat(81),
    ];

    let get_routes = [
        "/stream/{v}",
        "/stream/play/{v}",
        "/stream-url/{v}",
        "/stream/prefetch/{v}",
        "/stream/quality/{v}",
        "/stream/exists/{v}",
        "/download/progress/{v}",
        "/lyrics/{v}",
        "/lyrics/local/{v}",
        "/song/details/{v}",
        "/song/album/{v}",
        "/queue/{v}",
        "/video/status/{v}",
        "/video/file/{v}",
    ];
    let post_routes = ["/download/{v}", "/video/prepare/{v}"];
    let delete_routes = ["/downloads/{v}", "/video/{v}", "/playlists/1/songs/{v}"];

    for payload in payloads {
        for route in get_routes {
            let uri = route.replace("{v}", payload);
            let (status, _, body) = app.get(&uri).await;
            assert_eq!(
                status,
                StatusCode::BAD_REQUEST,
                "GET {uri}: {}",
                String::from_utf8_lossy(&body)
            );
            assert_eq!(json_body(&body)["code"], "E-REQ-01", "GET {uri}");
        }
        for route in post_routes {
            let uri = route.replace("{v}", payload);
            let (status, _, body) = app
                .send(
                    Method::POST,
                    &uri,
                    &[("Content-Type", "application/json")],
                    Some("{}"),
                )
                .await;
            assert_eq!(
                status,
                StatusCode::BAD_REQUEST,
                "POST {uri}: {}",
                String::from_utf8_lossy(&body)
            );
            assert_eq!(json_body(&body)["code"], "E-REQ-01", "POST {uri}");
        }
        for route in delete_routes {
            let uri = route.replace("{v}", payload);
            let (status, _, body) = app.send(Method::DELETE, &uri, &[], None).await;
            assert_eq!(
                status,
                StatusCode::BAD_REQUEST,
                "DELETE {uri}: {}",
                String::from_utf8_lossy(&body)
            );
            assert_eq!(json_body(&body)["code"], "E-REQ-01", "DELETE {uri}");
        }
    }

    // Body con lista de ids: el primer id inválido corta toda la petición.
    let (status, _, body) = app
        .send(
            Method::POST,
            "/downloads/delete",
            &[("Content-Type", "application/json")],
            Some(r#"{"videoIds":["valido12345","../evil"]}"#),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(json_body(&body)["code"], "E-REQ-01");

    let (status, _, body) = app
        .send(
            Method::POST,
            "/playlists/1/songs",
            &[("Content-Type", "application/json")],
            Some(r#"{"videoIds":["../evil"]}"#),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(json_body(&body)["code"], "E-REQ-01");
}

#[tokio::test]
async fn estaticos_music_no_permiten_escapes_con_punto_punto_codificado() {
    let app = TestApp::new();
    std::fs::write(app.config.db_file.clone(), b"SECRETO-DB").unwrap();

    for uri in [
        "/music/%2e%2e/openwave.db",
        "/music/covers/%2e%2e/%2e%2e/openwave.db",
        "/music/covers/..%2f..%2fopenwave.db",
    ] {
        let (status, _, body) = app.get(uri).await;
        assert_ne!(status, StatusCode::OK, "{uri}");
        assert!(
            !String::from_utf8_lossy(&body).contains("SECRETO-DB"),
            "fuga en {uri}"
        );
    }
}

#[test]
fn rate_limit_cubre_todas_las_rutas_limitadas_de_python() {
    for (method, path, limite) in [
        ("GET", "/health", 120),
        ("GET", "/thumbnail-proxy", 300),
        ("POST", "/cache/clear", 10),
        ("PUT", "/settings/cookies", 10),
        ("POST", "/settings/cookies/check", 10),
        ("POST", "/settings/identity/repair", 3),
        ("GET", "/search", 20),
        ("GET", "/search/videos", 15),
        ("GET", "/trending", 20),
        ("GET", "/home/quick-picks", 20),
        ("GET", "/home/for-you", 20),
        ("GET", "/home/albums", 20),
        ("GET", "/home/trending-fixed", 20),
        ("POST", "/queue/feedback", 60),
        ("GET", "/queue/abc", 30),
        ("GET", "/lyrics/search", 15),
        ("GET", "/lyrics/abc", 30),
        ("POST", "/download/abc", 30),
        ("POST", "/downloads/album", 5),
        ("POST", "/downloads/delete", 10),
        ("DELETE", "/downloads/all", 10),
        ("DELETE", "/downloads/abc", 10),
        ("DELETE", "/videos", 10),
        ("POST", "/video/prepare/abc", 30),
        ("DELETE", "/video/abc", 10),
    ] {
        let regla = rate_limit_rule_for(method, path)
            .unwrap_or_else(|| panic!("sin regla para {method} {path}"));
        assert_eq!(regla.limit, limite, "{method} {path}");
        assert_eq!(regla.window_secs, 60, "{method} {path}");
    }

    // Rutas no limitadas en Python no deben inventarse cupo.
    for (method, path) in [
        ("GET", "/history"),
        ("POST", "/history"),
        ("GET", "/downloads"),
        ("GET", "/playlists"),
        ("GET", "/video/file/abc"),
        ("GET", "/lyrics/local/abc"),
        ("DELETE", "/settings/cookies"),
    ] {
        assert!(
            rate_limit_rule_for(method, path).is_none(),
            "regla inesperada para {method} {path}"
        );
    }
}

#[tokio::test]
async fn rate_limit_por_endpoint_aisla_cubos_y_devuelve_contrato() {
    let app = TestApp::new();
    let origin = ("Origin", "http://tauri.localhost");

    // Identidad: 3/min. Los 4 intentos no deben consumir el cupo de otro endpoint.
    for i in 0..3 {
        let (status, _, _) = app
            .send(Method::POST, "/settings/identity/repair", &[origin], None)
            .await;
        assert_eq!(status, StatusCode::OK, "intento {i}");
    }
    let (status, headers, body) = app
        .send(Method::POST, "/settings/identity/repair", &[origin], None)
        .await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    let data = json_body(&body);
    assert_eq!(data["code"], "E-REQ-04");
    assert!(data["detail"]
        .as_str()
        .unwrap()
        .contains("Rate limit exceeded"));
    assert_eq!(data["error"], data["detail"]);
    let retry: u64 = headers
        .get(header::RETRY_AFTER)
        .unwrap()
        .to_str()
        .unwrap()
        .parse()
        .unwrap();
    assert!((1..=60).contains(&retry));
    assert_eq!(
        headers
            .get(header::ACCESS_CONTROL_ALLOW_ORIGIN)
            .unwrap()
            .to_str()
            .unwrap(),
        "http://tauri.localhost"
    );

    // Otro endpoint (mismo cliente "local") sigue disponible.
    let (status, _, _) = app.get("/cache/stats").await;
    assert_eq!(status, StatusCode::OK);

    // Cookies: 10/min aunque el handler responda 200 ok=false por formato inválido.
    for i in 0..10 {
        let (status, _, _) = app
            .send(
                Method::PUT,
                "/settings/cookies",
                &[("Content-Type", "application/json")],
                Some("{}"),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "cookies intento {i}");
    }
    let (status, _, body) = app
        .send(
            Method::PUT,
            "/settings/cookies",
            &[("Content-Type", "application/json")],
            Some("{}"),
        )
        .await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(json_body(&body)["code"], "E-REQ-04");
}

#[tokio::test]
async fn peticiones_rechazadas_por_origen_no_consumen_rate_limit() {
    let app = TestApp::new();
    for _ in 0..12 {
        let (status, _, body) = app
            .send(
                Method::PUT,
                "/settings/cookies",
                &[
                    ("Origin", "http://evil.example"),
                    ("Content-Type", "application/json"),
                ],
                Some("{}"),
            )
            .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(json_body(&body)["code"], "E-REQ-02");
    }
    // El cupo de 10/min del endpoint sigue intacto para el origen legítimo.
    let (status, _, body) = app
        .send(
            Method::PUT,
            "/settings/cookies",
            &[
                ("Origin", "http://tauri.localhost"),
                ("Content-Type", "application/json"),
            ],
            Some("{}"),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json_body(&body)["ok"], false);
}

#[test]
fn whitelist_thumbnails_bloquea_variantes_ssrf() {
    let permitidas = [
        "http://127.0.0.1:8765/music/covers/abc123.jpg",
        "http://localhost:8765/music/covers/a.jpg?v=1",
        "https://i.ytimg.com/vi/x/mqdefault.jpg",
        "https://lh3.googleusercontent.com/test=h120",
        "https://yt3.googleusercontent.com/test",
        "https://music.apple.com/x",
        "https://is2-ssl.mzstatic.com/image/thumb/x",
    ];
    for url in permitidas {
        assert!(thumbnail_url_allowed(url, 8765), "permitida: {url}");
    }

    let bloqueadas = [
        "https://evil.example/image.jpg",
        "http://i.ytimg.com/image.jpg",
        "https://i.ytimg.com:8443/vi/x/a.jpg",
        "https://i.ytimg.com@evil.example/x",
        "https://i.ytimg.com.evil.example/x",
        "https://music.youtube.com/x",
        "https://evil.example/?u=https://i.ytimg.com/x",
        "http://127.0.0.1:8765/music/covers/../../history",
        "http://127.0.0.1:8765/music/covers/%2e%2e/history",
        "http://127.0.0.1:8765/music/covers/..%2fhistory",
        "http://127.0.0.1:8765/music/covers/x\\..\\history",
        "http://127.0.0.1:8765/music/covers/%5c..%5chistory",
        "http://127.0.0.1:8765/music/covers",
        "http://127.0.0.1:8765/music/covers-otra/x.jpg",
        "http://127.0.0.1:8766/music/covers/x.jpg",
        "http://[::1]:8765/music/covers/x.jpg",
        "http://127.0.0.1.evil.example:8765/music/covers/x.jpg",
    ];
    for url in bloqueadas {
        assert!(!thumbnail_url_allowed(url, 8765), "bloqueada: {url}");
    }
}

#[tokio::test]
async fn errores_http_no_filtran_detalles_internos() {
    let app = TestApp::new();
    let (status, headers, body) = app
        .send(Method::POST, "/history", &[], Some("{no-json"))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let data = json_body(&body);
    assert_eq!(data["code"], "E-REQ-01");
    assert!(data["detail"].as_str().unwrap().contains("JSON"));
    assert_eq!(
        headers.get(header::CONTENT_TYPE).unwrap().to_str().unwrap(),
        "application/json"
    );

    // El contrato de error también aplica a 404 y 405.
    let (status, _, body) = app.get("/ruta-que-no-existe").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(
        json_body(&body),
        json!({"detail": "Not Found", "code": "E-REQ-03"})
    );
    let (status, _, body) = app.send(Method::POST, "/health", &[], None).await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(json_body(&body)["code"], "E-REQ-01");
}
