mod common;

use std::time::Duration;

use axum::http::{header, Method, StatusCode};
use common::{encode_query_value, json_body};
use openwave_backend::build_router;
use openwave_backend::config::AppConfig;
use openwave_backend::state::AppState;
use openwave_backend::thumbnail::{thumbnail_url_allowed, ThumbnailCache};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn proxy_uri(base_url: &str) -> String {
    format!("/thumbnail-proxy?url={}", encode_query_value(base_url))
}

#[test]
fn whitelist_local_solo_portadas_del_backend() {
    assert!(thumbnail_url_allowed(
        "http://127.0.0.1:8765/music/covers/abc123.jpg",
        8765
    ));
    assert!(thumbnail_url_allowed(
        "http://localhost:8765/music/covers/x.jpg",
        8765
    ));
    assert!(thumbnail_url_allowed(
        "http://127.0.0.1:8765/music/covers/a.jpg?v=1",
        8765
    ));
    assert!(thumbnail_url_allowed(
        "https://i.ytimg.com/vi/x/mqdefault.jpg",
        8765
    ));
    assert!(thumbnail_url_allowed(
        "https://lh3.googleusercontent.com/test=h120",
        8765
    ));
    assert!(thumbnail_url_allowed(
        "https://yt3.googleusercontent.com/test",
        8765
    ));
    assert!(thumbnail_url_allowed("https://music.apple.com/x", 8765));
    assert!(thumbnail_url_allowed(
        "https://is1-ssl.mzstatic.com/image/thumb/x",
        8765
    ));

    let bloqueadas = [
        "https://evil.com/image.jpg",
        "http://i.ytimg.com/image.jpg",
        "http://127.0.0.1:8765/music/covers/../../history",
        "http://127.0.0.1:8765/music/covers/%2e%2e/%2e%2e/downloads",
        "http://localhost:8765/music/covers/../../../etc/passwd",
        "http://127.0.0.1:8765/stream/abc",
        "http://127.0.0.1:8765/admin",
        "http://127.0.0.1:8765/history",
        "http://127.0.0.1:9999/music/covers/x.jpg",
        "http://127.0.0.1/music/covers/x.jpg",
        "http://192.168.1.5/music/covers/x.jpg",
        "http://127.0.0.1.evil.com/music/covers/x.jpg",
        "http://localhost.evil.com:8765/music/covers/x.jpg",
        "https://i.ytimg.com.evil.com/vi/x/a.jpg",
    ];
    for url in bloqueadas {
        assert!(!thumbnail_url_allowed(url, 8765), "{url}");
    }
}

#[tokio::test]
async fn thumbnail_proxy_valida_parametro_y_whitelist() {
    let app = common::TestApp::new();
    let (status, _, body) = app.get("/thumbnail-proxy").await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(json_body(&body)["code"], "E-REQ-01");

    let (status, _, body) = app.get(&proxy_uri("https://evil.com/image.jpg")).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let data = json_body(&body);
    assert_eq!(data["code"], "E-REQ-02");
    assert_eq!(data["error"], "URL no permitida");

    let (status, _, _) = app.get(&proxy_uri("http://i.ytimg.com/image.jpg")).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let (status, _, _) = app
        .get(&proxy_uri(
            "http://127.0.0.1:8765/music/covers/../../history",
        ))
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _, _) = app.get(&proxy_uri("http://127.0.0.1:8765/history")).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _, _) = app
        .get(&proxy_uri("http://127.0.0.1:9999/music/covers/x.jpg"))
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

async fn app_with_upstream(port: u16) -> (tempfile::TempDir, axum::Router) {
    let dir = tempfile::tempdir().unwrap();
    let config = AppConfig::for_test_dir(dir.path().to_path_buf(), port);
    let state = AppState::for_tests(config);
    let router = build_router(state);
    (dir, router)
}

#[tokio::test]
async fn thumbnail_proxy_cachea_exito_y_cabeceras() {
    let server = MockServer::start().await;
    let port = server.address().port();
    Mock::given(method("GET"))
        .and(path("/music/covers/x.jpg"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "image/jpeg")
                .set_body_bytes(b"IMGDATA".to_vec()),
        )
        .mount(&server)
        .await;

    let (_dir, app) = app_with_upstream(port).await;
    let target = format!("http://127.0.0.1:{port}/music/covers/x.jpg");
    let uri = proxy_uri(&target);

    let (status, headers, body) = common::send(&app, Method::GET, &uri, &[], None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(&body[..], b"IMGDATA");
    assert_eq!(
        headers.get(header::CONTENT_TYPE).unwrap().to_str().unwrap(),
        "image/jpeg"
    );
    assert_eq!(
        headers
            .get(header::CACHE_CONTROL)
            .unwrap()
            .to_str()
            .unwrap(),
        "public, max-age=604800, immutable"
    );
    assert_eq!(
        headers
            .get("x-content-type-options")
            .unwrap()
            .to_str()
            .unwrap(),
        "nosniff"
    );
    assert!(headers.get(header::ACCESS_CONTROL_ALLOW_ORIGIN).is_none());

    let requests_before = server.received_requests().await.unwrap().len();
    assert_eq!(requests_before, 1);
    let (status, headers, body) = common::send(&app, Method::GET, &uri, &[], None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(&body[..], b"IMGDATA");
    assert_eq!(
        headers
            .get(header::CACHE_CONTROL)
            .unwrap()
            .to_str()
            .unwrap(),
        "public, max-age=604800, immutable"
    );
    let requests_after = server.received_requests().await.unwrap().len();
    assert_eq!(requests_after, 1, "la segunda petición debe salir de caché");
}

#[tokio::test]
async fn thumbnail_proxy_no_cachea_errores_y_devuelve_502() {
    let server = MockServer::start().await;
    let port = server.address().port();
    Mock::given(method("GET"))
        .and(path("/music/covers/error.jpg"))
        .respond_with(
            ResponseTemplate::new(404)
                .insert_header("content-type", "text/html")
                .set_body_string("<html>no</html>"),
        )
        .mount(&server)
        .await;

    let (_dir, app) = app_with_upstream(port).await;
    let uri = proxy_uri(&format!("http://127.0.0.1:{port}/music/covers/error.jpg"));
    let (status, headers, body) = common::send(&app, Method::GET, &uri, &[], None).await;
    assert_eq!(status, StatusCode::BAD_GATEWAY);
    assert_eq!(json_body(&body)["code"], "E-SRV-01");
    assert_eq!(
        headers
            .get(header::CACHE_CONTROL)
            .unwrap()
            .to_str()
            .unwrap(),
        "no-store"
    );
    assert_eq!(server.received_requests().await.unwrap().len(), 1);

    let (status, _, _) = common::send(&app, Method::GET, &uri, &[], None).await;
    assert_eq!(status, StatusCode::BAD_GATEWAY);
    assert_eq!(server.received_requests().await.unwrap().len(), 2);
}

#[tokio::test]
async fn thumbnail_proxy_revalida_redirects() {
    let server = MockServer::start().await;
    let port = server.address().port();
    Mock::given(method("GET"))
        .and(path("/music/covers/redir-malo.jpg"))
        .respond_with(
            ResponseTemplate::new(302)
                .insert_header("location", "/history")
                .set_body_bytes(Vec::new()),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/history"))
        .respond_with(ResponseTemplate::new(200).set_body_string("SECRETO"))
        .mount(&server)
        .await;

    let (_dir, app) = app_with_upstream(port).await;
    let uri = proxy_uri(&format!(
        "http://127.0.0.1:{port}/music/covers/redir-malo.jpg"
    ));
    let (status, _, body) = common::send(&app, Method::GET, &uri, &[], None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(json_body(&body)["code"], "E-REQ-02");
    let requests = server.received_requests().await.unwrap();
    assert_eq!(requests.len(), 1, "el redirect a /history no debe seguirse");
}

#[tokio::test]
async fn thumbnail_proxy_sigue_redirect_permitido() {
    let server = MockServer::start().await;
    let port = server.address().port();
    Mock::given(method("GET"))
        .and(path("/music/covers/redir-bueno.jpg"))
        .respond_with(
            ResponseTemplate::new(302)
                .insert_header(
                    "location",
                    format!("http://127.0.0.1:{port}/music/covers/final.jpg"),
                )
                .set_body_bytes(Vec::new()),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/music/covers/final.jpg"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "image/png")
                .set_body_bytes(b"PNGDATA".to_vec()),
        )
        .mount(&server)
        .await;
    let (_dir, app) = app_with_upstream(port).await;
    let uri = proxy_uri(&format!(
        "http://127.0.0.1:{port}/music/covers/redir-bueno.jpg"
    ));
    let (status, headers, body) = common::send(&app, Method::GET, &uri, &[], None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(&body[..], b"PNGDATA");
    assert_eq!(
        headers.get(header::CONTENT_TYPE).unwrap().to_str().unwrap(),
        "image/png"
    );
    assert_eq!(server.received_requests().await.unwrap().len(), 2);
}

#[tokio::test]
async fn thumbnail_proxy_corta_bucle_de_redirecciones() {
    let server = MockServer::start().await;
    let port = server.address().port();
    Mock::given(method("GET"))
        .and(path("/music/covers/loop.jpg"))
        .respond_with(
            ResponseTemplate::new(302)
                .insert_header(
                    "location",
                    format!("http://127.0.0.1:{port}/music/covers/loop.jpg"),
                )
                .set_body_bytes(Vec::new()),
        )
        .mount(&server)
        .await;
    let (_dir, app) = app_with_upstream(port).await;
    let uri = proxy_uri(&format!("http://127.0.0.1:{port}/music/covers/loop.jpg"));
    let (status, headers, body) = common::send(&app, Method::GET, &uri, &[], None).await;
    assert_eq!(status, StatusCode::BAD_GATEWAY);
    let data = json_body(&body);
    assert_eq!(data["code"], "E-SRV-01");
    assert!(data["detail"].as_str().unwrap().contains("redirecciones"));
    assert_eq!(
        headers
            .get(header::CACHE_CONTROL)
            .unwrap()
            .to_str()
            .unwrap(),
        "no-store"
    );
    let peticiones = server.received_requests().await.unwrap().len();
    assert_eq!(peticiones, 9, "1 petición + 8 redirecciones como máximo");
}

#[tokio::test]
async fn thumbnail_proxy_rechaza_redirect_a_otro_puerto_loopback() {
    let server = MockServer::start().await;
    let port = server.address().port();
    Mock::given(method("GET"))
        .and(path("/music/covers/redir-puerto.jpg"))
        .respond_with(
            ResponseTemplate::new(302)
                .insert_header("location", "http://127.0.0.1:9999/music/covers/x.jpg")
                .set_body_bytes(Vec::new()),
        )
        .mount(&server)
        .await;
    let (_dir, app) = app_with_upstream(port).await;
    let uri = proxy_uri(&format!(
        "http://127.0.0.1:{port}/music/covers/redir-puerto.jpg"
    ));
    let (status, _, body) = common::send(&app, Method::GET, &uri, &[], None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(json_body(&body)["code"], "E-REQ-02");
    assert_eq!(server.received_requests().await.unwrap().len(), 1);
}

#[tokio::test]
async fn thumbnail_proxy_rechaza_200_que_no_es_imagen_y_no_cachea() {
    let server = MockServer::start().await;
    let port = server.address().port();
    Mock::given(method("GET"))
        .and(path("/music/covers/html.jpg"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "text/html; charset=utf-8")
                .set_body_string("<html>no soy una imagen</html>"),
        )
        .mount(&server)
        .await;
    let (_dir, app) = app_with_upstream(port).await;
    let uri = proxy_uri(&format!("http://127.0.0.1:{port}/music/covers/html.jpg"));
    for _ in 0..2 {
        let (status, headers, body) = common::send(&app, Method::GET, &uri, &[], None).await;
        assert_eq!(status, StatusCode::BAD_GATEWAY);
        assert_eq!(json_body(&body)["code"], "E-SRV-01");
        assert_eq!(
            headers
                .get(header::CACHE_CONTROL)
                .unwrap()
                .to_str()
                .unwrap(),
            "no-store"
        );
    }
    assert_eq!(
        server.received_requests().await.unwrap().len(),
        2,
        "los errores no se cachean"
    );
}

#[tokio::test]
async fn thumbnail_cache_ttl_expira() {
    let cache = ThumbnailCache::new(Duration::from_millis(15), 2);
    cache.insert("a", "image/jpeg", bytes::Bytes::from_static(b"1"));
    assert!(cache.get("a").is_some());
    tokio::time::sleep(Duration::from_millis(30)).await;
    assert!(cache.get("a").is_none());
    cache.insert("b", "image/jpeg", bytes::Bytes::from_static(b"2"));
    cache.insert("c", "image/jpeg", bytes::Bytes::from_static(b"3"));
    cache.insert("d", "image/jpeg", bytes::Bytes::from_static(b"4"));
    assert!(cache.len() <= 2);
}
