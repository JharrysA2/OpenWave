mod media_support;

use std::sync::Arc;

use media_support::*;
use openwave_backend::config::AppConfig;
use openwave_backend::state::AppState;
use openwave_backend::ytdlp;

fn test_config() -> (tempfile::TempDir, AppConfig) {
    let dir = tempfile::tempdir().unwrap();
    let config = AppConfig::for_test_dir(dir.path().to_path_buf(), 8765);
    (dir, config)
}

#[tokio::test]
async fn resolve_cookie_file_usa_servicio_o_config_sin_navegadores() {
    let (_dir, config) = test_config();
    let state = AppState::builder(config.clone())
        .with_cookies(Arc::new(MockCookies::none()))
        .build()
        .unwrap();
    assert!(ytdlp::resolve_cookie_file(&state.registry).await.is_none());

    // Fallback al cookies.txt de config si existe.
    std::fs::write(&config.cookies_file, "# Netscape HTTP Cookie File\n").unwrap();
    assert_eq!(
        ytdlp::resolve_cookie_file(&state.registry).await,
        Some(config.cookies_file.clone())
    );

    // Si el servicio de cookies da una ruta, manda sobre la de config.
    let otro = config.data_dir.join("otro-cookies.txt");
    std::fs::write(&otro, "# Netscape HTTP Cookie File\n").unwrap();
    let state2 = AppState::builder(config.clone())
        .with_cookies(Arc::new(MockCookies::with_file(otro.clone())))
        .build()
        .unwrap();
    assert_eq!(
        ytdlp::resolve_cookie_file(&state2.registry).await,
        Some(otro)
    );
}

#[cfg(unix)]
#[tokio::test]
async fn check_cookies_usa_copia_temporal_y_no_toca_el_original() {
    let (_dir, config) = test_config();
    let cookies = config.data_dir.join("cookies.txt");
    let original =
        "# Netscape HTTP Cookie File\n.youtube.com\tTRUE\t/\tTRUE\t4102444800\tSID\tabc123\n";
    std::fs::write(&cookies, original).unwrap();
    let captured = config.data_dir.join("cookie_path.txt");
    let calls = config.data_dir.join("calls.txt");
    let script = format!(
        r#"printf 'x\n' >> {calls}
prev=""
for a in "$@"; do
  if [ "$prev" = "--cookies" ]; then
    printf '%s' "$a" > {captured}
    printf '# rewritten\n' >> "$a"
  fi
  prev="$a"
done
printf '{{"_type":"playlist","entries":[]}}\n'
"#,
        calls = sh_quote(&calls.to_string_lossy()),
        captured = sh_quote(&captured.to_string_lossy())
    );
    write_fake_ytdlp(&config, &script);
    let result = ytdlp::check_cookies_with_ytdlp(&config, &cookies).await;
    assert_eq!(result["ok"], true);
    assert_eq!(result["metodo"], "Watch Later");
    assert_eq!(std::fs::read_to_string(&cookies).unwrap(), original);
    let used = std::fs::read_to_string(&captured).unwrap();
    assert_ne!(used, cookies.to_string_lossy());
    assert!(!std::path::Path::new(&used).exists());
    assert_eq!(std::fs::read_to_string(&calls).unwrap().lines().count(), 1);
}

#[cfg(unix)]
#[tokio::test]
async fn check_cookies_rechaza_fichero_demasiado_grande() {
    let (_dir, config) = test_config();
    write_fake_ytdlp(&config, "exit 0");
    let cookies = config.data_dir.join("cookies.txt");
    let grande = vec![b'x'; ytdlp::MAX_COOKIES_BYTES + 1];
    std::fs::write(&cookies, grande).unwrap();
    let result = ytdlp::check_cookies_with_ytdlp(&config, &cookies).await;
    assert_eq!(result["ok"], false);
    let error = result["error"].as_str().unwrap();
    assert!(error.contains("legible") || error.contains("tamaño"));
}
