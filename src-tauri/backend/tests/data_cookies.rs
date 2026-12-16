//! Tests de cookies (cookies.rs y routes/cookies.rs): validación Netscape,
//! guardado atómico/permisos, estado sin secretos, verificación con mock,
//! auth_variants y rutas HTTP.

mod common;

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use axum::http::{Method, StatusCode};
use common::{json_body, send, TestApp};
use openwave_backend::config::AppConfig;
use openwave_backend::contracts::CookiesService;
use openwave_backend::cookies::{analyze_cookies, CookiesManager, SessionVerifier, MAX_BYTES};
use openwave_backend::state::{AppState, ServiceRegistry};
use serde_json::{json, Value};

const COOKIES_OK: &str = "# Netscape HTTP Cookie File\n\
.youtube.com\tTRUE\t/\tTRUE\t4102444800\tSID\tabc123\n\
.youtube.com\tTRUE\t/\tTRUE\t4102444800\tHSID\tdef456\n";

struct Controller {
    result: Mutex<Value>,
    calls: AtomicUsize,
    seen_exists: AtomicBool,
    last_path: Mutex<Option<std::path::PathBuf>>,
}

struct MockVerifier(Arc<Controller>);

#[async_trait]
impl SessionVerifier for MockVerifier {
    async fn verify(&self, cookie_file: &std::path::Path) -> Value {
        self.0.calls.fetch_add(1, Ordering::SeqCst);
        self.0
            .seen_exists
            .store(cookie_file.is_file(), Ordering::SeqCst);
        *self.0.last_path.lock().unwrap() = Some(cookie_file.to_path_buf());
        self.0.result.lock().unwrap().clone()
    }
}

fn build_with_mock(
    dir: &tempfile::TempDir,
) -> (AppConfig, Arc<Controller>, Arc<CookiesManager>, AppState) {
    let config = AppConfig::for_test_dir(dir.path().to_path_buf(), 8765);
    let controller = Arc::new(Controller {
        result: Mutex::new(json!({"ok": true, "metodo": "Watch Later"})),
        calls: AtomicUsize::new(0),
        seen_exists: AtomicBool::new(false),
        last_path: Mutex::new(None),
    });
    let config_arc = Arc::new(config.clone());
    let client = reqwest::Client::new();
    let registry = Arc::new(ServiceRegistry::new(config_arc, client.clone(), client));
    let manager = Arc::new(CookiesManager::with_verifier(
        registry,
        Arc::new(MockVerifier(controller.clone())),
    ));
    let cookies_service: Arc<dyn CookiesService> = manager.clone();
    let state = AppState::builder(config.clone())
        .with_cookies(cookies_service)
        .build()
        .unwrap();
    (config, controller, manager, state)
}

#[test]
fn analizar_cookies_valida_formato_netscape() {
    let datos = analyze_cookies(COOKIES_OK);
    assert_eq!(datos["ok"], true);
    assert_eq!(datos["cookies"], 2);
    assert_eq!(datos["auth"], 2);

    let con_bom = format!("\u{feff}{COOKIES_OK}");
    assert_eq!(analyze_cookies(&con_bom)["ok"], true);

    let httponly = "# Netscape HTTP Cookie File\n\
#HttpOnly_.youtube.com\tTRUE\t/\tTRUE\t4102444800\tSID\tabc\n";
    assert_eq!(analyze_cookies(httponly)["ok"], true);

    let sesion = ".youtube.com\tTRUE\t/\tTRUE\t0\tSID\tabc\n";
    assert_eq!(analyze_cookies(sesion)["ok"], true);

    let crlf = COOKIES_OK.replace('\n', "\r\n");
    assert_eq!(analyze_cookies(&crlf)["ok"], true);
}

#[test]
fn analizar_cookies_rechaza_invalidos() {
    for texto in ["", "   \n"] {
        let datos = analyze_cookies(texto);
        assert_eq!(datos["ok"], false);
        assert!(datos["error"].as_str().unwrap().contains("cookies.txt"));
    }

    let solo_comentarios = analyze_cookies("# Netscape HTTP Cookie File\n");
    assert_eq!(solo_comentarios["ok"], false);
    assert!(solo_comentarios["error"]
        .as_str()
        .unwrap()
        .contains("ninguna cookie"));

    let sin_youtube = analyze_cookies(".example.com\tTRUE\t/\tTRUE\t4102444800\tSID\tabc\n");
    assert_eq!(sin_youtube["ok"], false);
    assert!(sin_youtube["error"]
        .as_str()
        .unwrap()
        .contains("youtube.com"));

    let sin_sesion = analyze_cookies(".youtube.com\tTRUE\t/\tTRUE\t4102444800\tPREF\tabc\n");
    assert_eq!(sin_sesion["ok"], false);
    assert!(sin_sesion["error"].as_str().unwrap().contains("sesión"));

    let caducadas = analyze_cookies(".youtube.com\tTRUE\t/\tTRUE\t1\tSID\tabc\n");
    assert_eq!(caducadas["ok"], false);
    assert!(caducadas["error"].as_str().unwrap().contains("caducadas"));

    let campos = analyze_cookies(".youtube.com\tTRUE\t/\tSID\tabc\n");
    assert_eq!(campos["ok"], false);
    assert!(campos["error"].as_str().unwrap().contains("7 campos"));

    let fecha = analyze_cookies(".youtube.com\tTRUE\t/\tTRUE\tmañana\tSID\tabc\n");
    assert_eq!(fecha["ok"], false);
    assert!(fecha["error"].as_str().unwrap().contains("caducidad"));

    let grande = analyze_cookies(&"x".repeat(MAX_BYTES + 1));
    assert_eq!(grande["ok"], false);
    assert!(grande["error"].as_str().unwrap().contains("máximo"));
}

#[tokio::test]
async fn estado_inicial_y_rutas_cookies_sin_fichero() {
    let app = TestApp::new();
    let (status, _, body) = app.get("/settings/cookies").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json_body(&body), json!({"configurado": false}));

    let (status, _, body) = app
        .send(Method::POST, "/settings/cookies/check", &[], None)
        .await;
    assert_eq!(status, StatusCode::OK);
    let data = json_body(&body);
    assert_eq!(data["ok"], false);
    assert!(data["error"].as_str().unwrap().contains("No hay cookies"));

    let (status, _, body) = app
        .send(Method::DELETE, "/settings/cookies", &[], None)
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json_body(&body), json!({"ok": true}));
}

#[tokio::test]
async fn guardar_valido_escribe_atomico_permisos_y_no_expone_contenido() {
    let dir = tempfile::tempdir().unwrap();
    let (config, controller, manager, state) = build_with_mock(&dir);
    let router = openwave_backend::build_router(state);

    let (status, _, body) = send(
        &router,
        Method::PUT,
        "/settings/cookies",
        &[("Content-Type", "application/json")],
        Some(&json!({"content": COOKIES_OK}).to_string()),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let data = json_body(&body);
    assert_eq!(data["ok"], true);
    assert_eq!(data["metodo"], "Watch Later");
    assert_eq!(data["cookies"], 2);
    assert!(data["validado_en"].is_string());
    assert_eq!(controller.calls.load(Ordering::SeqCst), 1);
    assert!(controller.seen_exists.load(Ordering::SeqCst));
    assert_eq!(
        std::fs::read_to_string(&config.cookies_file).unwrap(),
        COOKIES_OK
    );

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&config.cookies_file)
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
    }

    // El temporal de verificación se borra.
    let restos: Vec<_> = std::fs::read_dir(&config.data_dir)
        .unwrap()
        .filter_map(Result::ok)
        .filter(|e| e.file_name().to_string_lossy().starts_with(".cookies-"))
        .collect();
    assert!(restos.is_empty(), "quedaron temporales: {restos:?}");

    let estado = manager.status().await.unwrap();
    assert_eq!(estado["configurado"], true);
    assert_eq!(estado["bytes"], COOKIES_OK.len());
    assert!(estado["modificado"].as_str().unwrap().contains('T'));
    assert_eq!(estado["verificacion"]["ok"], true);
    assert!(estado["verificacion"]["validado_en"].is_string());

    let (status, _, body) = send(&router, Method::GET, "/settings/cookies", &[], None).await;
    assert_eq!(status, StatusCode::OK);
    let data = json_body(&body);
    assert_eq!(data["configurado"], true);
    let serializado = data.to_string();
    assert!(!serializado.contains("SID"));
    assert!(!serializado.contains("abc123"));

    let (status, _, body) = send(&router, Method::POST, "/settings/cookies/check", &[], None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json_body(&body)["ok"], true);
    assert_eq!(controller.calls.load(Ordering::SeqCst), 2);

    let (status, _, body) = send(&router, Method::DELETE, "/settings/cookies", &[], None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json_body(&body)["ok"], true);
    assert!(!config.cookies_file.exists());
    assert!(!manager.state_file().exists());
    assert!(manager.cookie_file().await.unwrap().is_none());
}

#[tokio::test]
async fn formato_invalido_no_guarda_y_sella_estado() {
    let dir = tempfile::tempdir().unwrap();
    let (config, controller, manager, state) = build_with_mock(&dir);
    let router = openwave_backend::build_router(state);

    let (status, _, body) = send(
        &router,
        Method::PUT,
        "/settings/cookies",
        &[("Content-Type", "application/json")],
        Some(r#"{"content":"no es netscape"}"#),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let data = json_body(&body);
    assert_eq!(data["ok"], false);
    assert!(data["error"].as_str().unwrap().contains("7 campos"));
    assert!(!config.cookies_file.exists());
    assert_eq!(controller.calls.load(Ordering::SeqCst), 0);
    assert_eq!(
        manager.status().await.unwrap(),
        json!({"configurado": false})
    );
    let estado: Value =
        serde_json::from_str(&std::fs::read_to_string(manager.state_file()).unwrap()).unwrap();
    assert_eq!(estado["ok"], false);
    assert!(estado["validado_en"].is_string());

    let (status, _, body) = send(
        &router,
        Method::PUT,
        "/settings/cookies",
        &[("Content-Type", "application/json")],
        Some(r#"{}"#),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json_body(&body)["ok"], false);

    let (status, _, body) = send(
        &router,
        Method::PUT,
        "/settings/cookies",
        &[],
        Some("{no-json"),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(json_body(&body)["code"], "E-REQ-01");
}

#[tokio::test]
async fn sesion_invalida_no_pisa_cookies_anteriores() {
    let dir = tempfile::tempdir().unwrap();
    let (config, controller, manager, _state) = build_with_mock(&dir);
    std::fs::write(&config.cookies_file, COOKIES_OK).unwrap();
    *controller.result.lock().unwrap() =
        json!({"ok": false, "error": "YouTube no reconoce la sesión"});

    let resultado = manager
        .save(".youtube.com\tTRUE\t/\tTRUE\t4102444800\tSID\tnueva\n".to_string())
        .await
        .unwrap();
    assert_eq!(resultado["ok"], false);
    assert_eq!(resultado["error"], "YouTube no reconoce la sesión");
    assert_eq!(
        std::fs::read_to_string(&config.cookies_file).unwrap(),
        COOKIES_OK
    );
    let estado = manager.status().await.unwrap();
    assert_eq!(estado["verificacion"]["ok"], false);
    assert_eq!(
        estado["verificacion"]["error"],
        "YouTube no reconoce la sesión"
    );
    assert!(estado["verificacion"]["validado_en"].is_string());
}

#[tokio::test]
async fn normaliza_crlf_al_guardar_y_auth_variants() {
    let dir = tempfile::tempdir().unwrap();
    let (config, _controller, manager, _state) = build_with_mock(&dir);
    let crlf = COOKIES_OK.replace('\n', "\r\n");
    let resultado = manager.save(crlf).await.unwrap();
    assert_eq!(resultado["ok"], true);
    assert_eq!(
        std::fs::read_to_string(&config.cookies_file).unwrap(),
        COOKIES_OK
    );

    assert_eq!(
        manager.cookie_file().await.unwrap(),
        Some(config.cookies_file.clone())
    );
    let variantes = manager.auth_variants().await.unwrap();
    assert_eq!(
        variantes[0],
        json!({"cookiefile": config.cookies_file.to_string_lossy()})
    );
    assert_eq!(variantes.len(), 5);
    assert_eq!(variantes[1], json!({"cookiesfrombrowser": ["chrome"]}));
    assert_eq!(variantes[2], json!({"cookiesfrombrowser": ["firefox"]}));
    assert_eq!(variantes[3], json!({"cookiesfrombrowser": ["edge"]}));
    assert_eq!(variantes[4], json!({"cookiesfrombrowser": ["brave"]}));

    // Sin archivo guardado solo quedan los navegadores.
    manager.delete().await.unwrap();
    let variantes = manager.auth_variants().await.unwrap();
    assert_eq!(variantes.len(), 4);
    assert_eq!(variantes[0], json!({"cookiesfrombrowser": ["chrome"]}));
}

#[tokio::test]
async fn check_saved_reverifica_y_actualiza_estado() {
    let dir = tempfile::tempdir().unwrap();
    let (config, controller, manager, _state) = build_with_mock(&dir);
    std::fs::write(&config.cookies_file, COOKIES_OK).unwrap();
    let resultado = manager.check_saved().await.unwrap();
    assert_eq!(resultado["ok"], true);
    assert_eq!(resultado["cookies"], 2);
    assert!(resultado["validado_en"].is_string());
    assert_eq!(controller.calls.load(Ordering::SeqCst), 1);
    assert_eq!(manager.status().await.unwrap()["verificacion"]["ok"], true);

    *controller.result.lock().unwrap() = json!({"ok": false, "error": "sesión caducada"});
    let resultado = manager.check_saved().await.unwrap();
    assert_eq!(resultado["ok"], false);
    assert_eq!(manager.status().await.unwrap()["verificacion"]["ok"], false);
}

#[tokio::test]
async fn cookie_file_ignora_directorios() {
    let dir = tempfile::tempdir().unwrap();
    let (_config, _controller, manager, _state) = build_with_mock(&dir);
    std::fs::create_dir_all(manager.cookies_file()).unwrap();
    assert!(manager.cookie_file().await.unwrap().is_none());
    let variantes = manager.auth_variants().await.unwrap();
    assert_eq!(variantes.len(), 4);
}

#[tokio::test]
async fn ruta_guardar_respeta_el_contrato_json() {
    let dir = tempfile::tempdir().unwrap();
    let (_config, _controller, _manager, state) = build_with_mock(&dir);
    let router = openwave_backend::build_router(state);

    let (status, _, body) = send(
        &router,
        Method::PUT,
        "/settings/cookies",
        &[("Content-Type", "application/json")],
        Some(&json!({"content": COOKIES_OK}).to_string()),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let data = json_body(&body);
    assert_eq!(data["ok"], true);
    assert_eq!(data["cookies"], 2);

    let (status, _, body) = send(&router, Method::GET, "/settings/cookies", &[], None).await;
    assert_eq!(status, StatusCode::OK);
    let data = json_body(&body);
    assert_eq!(data["configurado"], true);
}
