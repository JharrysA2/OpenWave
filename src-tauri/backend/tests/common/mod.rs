#![allow(dead_code)]

use axum::body::Body;
use axum::http::{HeaderMap, Method, Request, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use openwave_backend::build_router;
use openwave_backend::config::AppConfig;
use openwave_backend::state::AppState;
use tempfile::TempDir;
use tower::ServiceExt;

pub struct TestApp {
    pub dir: TempDir,
    pub config: AppConfig,
    pub state: AppState,
    pub router: Router,
}

impl TestApp {
    pub fn new() -> Self {
        Self::with_port(8765)
    }

    pub fn with_port(port: u16) -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let config = AppConfig::for_test_dir(dir.path().to_path_buf(), port);
        let state = AppState::for_tests(config.clone());
        let router = build_router(state.clone());
        Self {
            dir,
            config,
            state,
            router,
        }
    }

    pub async fn send(
        &self,
        method: Method,
        uri: &str,
        headers: &[(&str, &str)],
        body: Option<&str>,
    ) -> (StatusCode, HeaderMap, bytes::Bytes) {
        send(&self.router, method, uri, headers, body).await
    }

    pub async fn get(&self, uri: &str) -> (StatusCode, HeaderMap, bytes::Bytes) {
        self.send(Method::GET, uri, &[], None).await
    }
}

pub async fn send(
    router: &Router,
    method: Method,
    uri: &str,
    headers: &[(&str, &str)],
    body: Option<&str>,
) -> (StatusCode, HeaderMap, bytes::Bytes) {
    let mut builder = Request::builder().method(method).uri(uri);
    for (name, value) in headers {
        builder = builder.header(*name, *value);
    }
    let request = builder
        .body(
            body.map(|b| Body::from(b.to_string()))
                .unwrap_or_else(Body::empty),
        )
        .expect("request válido");
    let response = router
        .clone()
        .oneshot(request)
        .await
        .expect("el router es infalible");
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = response
        .into_body()
        .collect()
        .await
        .expect("body legible")
        .to_bytes();
    (status, headers, bytes)
}

pub fn json_body(bytes: &[u8]) -> serde_json::Value {
    serde_json::from_slice(bytes).expect("JSON válido")
}

pub fn encode_query_value(value: &str) -> String {
    url::form_urlencoded::byte_serialize(value.as_bytes()).collect()
}
