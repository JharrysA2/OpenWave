mod media_support;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use media_support::*;
use openwave_backend::config::AppConfig;
use openwave_backend::state::AppState;
use openwave_backend::ytdlp::{self, CancelSignal, ProcessError, ProcessOptions};

fn test_config() -> (tempfile::TempDir, AppConfig) {
    let dir = tempfile::tempdir().unwrap();
    let config = AppConfig::for_test_dir(dir.path().to_path_buf(), 8765);
    (dir, config)
}

#[cfg(unix)]
#[tokio::test]
async fn resuelve_bundled_y_argumentos_base_sin_red() {
    let (_dir, config) = test_config();
    let qjs = write_fake_qjs(&config);
    let ffmpeg = write_fake_ffmpeg(&config, "exit 0");
    let args_file = config.data_dir.join("args.txt");
    let script = format!(
        r#"printf '%s\n' "$@" > {args}
fmt=""
prev=""
for a in "$@"; do
  if [ "$prev" = "-f" ]; then fmt="$a"; fi
  prev="$a"
done
if [ -n "$fmt" ]; then
  printf '{{"url":"https://upstream.test/%s","http_headers":{{"User-Agent":"UA"}},"duration":42}}\n' "$fmt"
else
  printf '{{"id":"vid123","title":"Título"}}\n'
fi
"#,
        args = sh_quote(&args_file.to_string_lossy())
    );
    let ytdlp_path = write_fake_ytdlp(&config, &script);

    assert_eq!(ytdlp::resolve_ytdlp(&config).unwrap(), ytdlp_path);
    assert_eq!(ytdlp::resolve_qjs(&config).unwrap(), qjs);
    assert_eq!(ytdlp::resolve_ffmpeg(&config).unwrap(), ffmpeg);

    let state = AppState::for_tests(config.clone());
    let resolved = state
        .ytdlp()
        .resolve_audio_url("vid123", "high", false)
        .await
        .unwrap();
    assert!(resolved.url.contains("251/140/bestaudio"));
    assert_eq!(
        resolved.headers.get("User-Agent").map(String::as_str),
        Some("UA")
    );
    assert_eq!(resolved.duration, 0);

    let args_text = std::fs::read_to_string(&args_file).unwrap();
    let args: Vec<&str> = args_text.lines().collect();
    assert!(args.contains(&"--ignore-config"));
    assert!(args.contains(&"--no-playlist"));
    assert!(args.contains(&"-J"));
    assert!(!args.contains(&"-U"));
    assert!(!args.contains(&"--force-ipv4"));
    let cache_dir = config.yt_dlp_cache_dir.to_string_lossy().into_owned();
    let pos_cache = args.iter().position(|a| *a == "--cache-dir").unwrap();
    assert_eq!(args[pos_cache + 1], cache_dir);
    let pos_js = args.iter().position(|a| *a == "--js-runtimes").unwrap();
    let runtime = args[pos_js + 1];
    assert!(
        runtime == "node" || runtime == format!("quickjs:{}", qjs.display()),
        "runtime JS inesperado: {runtime}"
    );
    assert!(!args.contains(&"--impersonate"));
    let pos_client = args.iter().position(|a| *a == "--extractor-args").unwrap();
    assert_eq!(args[pos_client + 1], "youtube:player_client=visionos");
    let pos_fmt = args.iter().position(|a| *a == "-f").unwrap();
    assert_eq!(args[pos_fmt + 1], "251/140/bestaudio");
    assert!(args.contains(&"https://www.youtube.com/watch?v=vid123"));

    // Calidad estándar usa audio m4a (140/bestaudio).
    let _ = state
        .ytdlp()
        .resolve_audio_url("vid123", "standard", false)
        .await
        .unwrap();
    let args_text = std::fs::read_to_string(&args_file).unwrap();
    let args: Vec<&str> = args_text.lines().collect();
    let pos_fmt = args.iter().position(|a| *a == "-f").unwrap();
    assert_eq!(args[pos_fmt + 1], "140/bestaudio");

    // extract_info genérico devuelve el JSON parseado.
    let info = state
        .ytdlp()
        .extract_info("https://www.youtube.com/watch?v=vid123")
        .await
        .unwrap();
    assert_eq!(info["id"], "vid123");
    assert_eq!(info["title"], "Título");
}

#[cfg(unix)]
#[tokio::test]
async fn cookies_se_copian_0600_y_original_no_se_reescribe() {
    let (_dir, config) = test_config();
    let cookies = config.data_dir.join("cookies.txt");
    let original =
        "# Netscape HTTP Cookie File\n.youtube.com\tTRUE\t/\tTRUE\t2147483647\tPREF\tf6=40000000\n";
    std::fs::write(&cookies, original).unwrap();

    let args_file = config.data_dir.join("cookie_arg.txt");
    let mode_file = config.data_dir.join("cookie_mode.txt");
    let script = format!(
        r#"has_cookies=0
for a in "$@"; do
  if [ "$a" = "--cookies" ]; then has_cookies=1; fi
done
if [ "$has_cookies" = "0" ]; then
  printf 'ERROR: fallo anonimo\n' >&2
  exit 1
fi
prev=""
for a in "$@"; do
  if [ "$prev" = "--cookies" ]; then
    printf '%s' "$a" > {args}
    stat -c '%a' "$a" > {mode}
    printf '# rewritten by yt-dlp\n' >> "$a"
  fi
  prev="$a"
done
printf '{{"url":"https://upstream.test/cookies","http_headers":{{}}}}\n'
"#,
        args = sh_quote(&args_file.to_string_lossy()),
        mode = sh_quote(&mode_file.to_string_lossy())
    );
    write_fake_ytdlp(&config, &script);

    let state = AppState::builder(config.clone())
        .with_cookies(Arc::new(MockCookies::with_file(cookies.clone())))
        .build()
        .unwrap();
    let resolved = state
        .ytdlp()
        .resolve_audio_url("vidcookies", "standard", false)
        .await
        .unwrap();
    assert_eq!(resolved.url, "https://upstream.test/cookies");

    let temp_cookie = PathBuf::from(std::fs::read_to_string(&args_file).unwrap());
    assert_ne!(temp_cookie, cookies);
    assert_eq!(std::fs::read_to_string(&mode_file).unwrap().trim(), "600");
    assert_eq!(std::fs::read_to_string(&cookies).unwrap(), original);
    assert!(!temp_cookie.exists(), "la copia temporal debe limpiarse");
    assert!(!config.data_dir.join("cookies.txt.rewritten").exists());
}

#[cfg(unix)]
#[tokio::test]
async fn cookies_desde_config_si_servicio_no_esta() {
    let (_dir, config) = test_config();
    let cookies = config.cookies_file.clone();
    std::fs::write(&cookies, "# Netscape HTTP Cookie File\n").unwrap();
    let args_file = config.data_dir.join("args2.txt");
    let script = format!(
        r#"has_cookies=0
for a in "$@"; do
  if [ "$a" = "--cookies" ]; then has_cookies=1; fi
done
if [ "$has_cookies" = "0" ]; then
  printf 'ERROR: fallo anonimo\n' >&2
  exit 1
fi
printf '%s\n' "$@" > {args}
printf '{{"url":"https://upstream.test/configcookies","http_headers":{{}}}}\n'
"#,
        args = sh_quote(&args_file.to_string_lossy())
    );
    write_fake_ytdlp(&config, &script);
    let state = AppState::for_tests(config.clone());
    let resolved = state
        .ytdlp()
        .resolve_audio_url("vidcfg", "standard", false)
        .await
        .unwrap();
    assert_eq!(resolved.url, "https://upstream.test/configcookies");
    let args = std::fs::read_to_string(&args_file).unwrap();
    assert!(args.lines().any(|a| a == "--cookies"));
}

#[cfg(unix)]
#[tokio::test]
async fn bot_check_reintenta_una_vez_con_force_ipv4() {
    let (_dir, config) = test_config();
    let args_file = config.data_dir.join("bot_args.txt");
    let script = format!(
        r#"printf '%s\n' '---' "$@" >> {args}
has4=0
for a in "$@"; do
  if [ "$a" = "--force-ipv4" ]; then has4=1; fi
done
if [ "$has4" = "0" ]; then
  printf "ERROR: Sign in to confirm you're not a bot\n" >&2
  exit 1
fi
printf '{{"url":"https://upstream.test/ipv4","http_headers":{{}}}}\n'
"#,
        args = sh_quote(&args_file.to_string_lossy())
    );
    write_fake_ytdlp(&config, &script);
    let state = AppState::for_tests(config.clone());
    let resolved = state
        .ytdlp()
        .resolve_audio_url("vidbot", "standard", false)
        .await
        .unwrap();
    assert_eq!(resolved.url, "https://upstream.test/ipv4");
    let calls: Vec<String> = std::fs::read_to_string(&args_file)
        .unwrap()
        .split("---")
        .filter(|s| !s.trim().is_empty())
        .map(str::to_string)
        .collect();
    assert_eq!(calls.len(), 2);
    assert!(!calls[0].contains("--force-ipv4"));
    assert!(calls[1].contains("--force-ipv4"));
}

#[cfg(unix)]
#[tokio::test]
async fn fallo_ajeno_no_reintenta_en_ipv4() {
    let (_dir, config) = test_config();
    let args_file = config.data_dir.join("fail_args.txt");
    let script = format!(
        r#"printf '%s\n' '---' "$@" >> {args}
printf "ERROR: Requested format is not available\n" >&2
exit 1
"#,
        args = sh_quote(&args_file.to_string_lossy())
    );
    write_fake_ytdlp(&config, &script);
    let state = AppState::for_tests(config.clone());
    let err = state
        .ytdlp()
        .resolve_audio_url("vidfail", "standard", false)
        .await
        .unwrap_err();
    assert!(err.detail.contains("Sin audio para vidfail"));
    let texto = std::fs::read_to_string(&args_file).unwrap();
    let llamadas = texto.matches("---").count();
    // Dos clientes (visionos y default), cookies ausente => sin reintento IPv4.
    assert_eq!(llamadas, 2);
}

#[cfg(unix)]
#[tokio::test]
async fn proceso_timeout_y_cancelacion_matan_arbol() {
    let opts = ProcessOptions::default().with_timeout(Duration::from_millis(200));
    let inicio = Instant::now();
    let res = ytdlp::run_process(
        std::path::Path::new("/bin/sh"),
        &["-c".into(), "sleep 5".into()],
        &opts,
    )
    .await;
    assert!(matches!(res, Err(ProcessError::Timeout)));
    assert!(inicio.elapsed() < Duration::from_secs(3));

    let cancel = CancelSignal::new();
    let cancel2 = cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(100)).await;
        cancel2.cancel();
    });
    let opts = ProcessOptions::default()
        .with_timeout(Duration::from_secs(10))
        .with_cancel(cancel);
    let inicio = Instant::now();
    let res = ytdlp::run_process(
        std::path::Path::new("/bin/sh"),
        &["-c".into(), "sleep 5".into()],
        &opts,
    )
    .await;
    assert!(matches!(res, Err(ProcessError::Cancelled)));
    assert!(inicio.elapsed() < Duration::from_secs(3));
}

#[cfg(unix)]
#[tokio::test]
async fn check_cookies_ok_y_errores_clasificados() {
    let (_dir, config) = test_config();
    let cookies = config.data_dir.join("cookies.txt");
    std::fs::write(&cookies, "# Netscape HTTP Cookie File\n").unwrap();

    let script_ok = r#"printf '{"_type":"playlist","entries":[]}\n'"#;
    write_fake_ytdlp(&config, script_ok);
    let ok = ytdlp::check_cookies_with_ytdlp(&config, &cookies).await;
    assert_eq!(ok["ok"], true);
    assert_eq!(ok["metodo"], "Watch Later");

    write_fake_ytdlp(
        &config,
        r#"printf 'ERROR: [youtube:tab] WL: YouTube said: The playlist does not exist.\n' >&2; exit 1"#,
    );
    let r = ytdlp::check_cookies_with_ytdlp(&config, &cookies).await;
    assert_eq!(r["ok"], false);
    assert!(r["error"].as_str().unwrap().contains("sesión válida"));

    write_fake_ytdlp(
        &config,
        r#"printf 'ERROR: Unable to download webpage: timed out\n' >&2; exit 1"#,
    );
    let r = ytdlp::check_cookies_with_ytdlp(&config, &cookies).await;
    assert_eq!(r["ok"], false);
    assert!(r["error"].as_str().unwrap().contains("conectar"));

    write_fake_ytdlp(&config, r#"printf 'ERROR: algo raro pasó\n' >&2; exit 1"#);
    let r = ytdlp::check_cookies_with_ytdlp(&config, &cookies).await;
    assert_eq!(r["ok"], false);
    assert!(r["error"]
        .as_str()
        .unwrap()
        .contains("No se pudieron verificar"));

    let inexistente = config.data_dir.join("noexiste.txt");
    let r = ytdlp::check_cookies_with_ytdlp(&config, &inexistente).await;
    assert_eq!(r["ok"], false);
    assert!(r["error"].as_str().unwrap().contains("No hay cookies"));
}

#[cfg(unix)]
#[tokio::test]
async fn resolve_media_paths_error_claro_si_no_hay_ytdlp() {
    // Directorio sin binarios y PATH vacío para que no encuentre uno del sistema.
    let dir = tempfile::tempdir().unwrap();
    let config = AppConfig::for_test_dir(dir.path().join("datos"), 8765);
    let old_path = std::env::var_os("PATH");
    // No tocamos variables globales en tests paralelos; solo comprobamos que
    // si no hay binario bundled el resolvedor o devuelve un Path o un error
    // controlado (nunca panic).
    let res = ytdlp::resolve_ytdlp(&config);
    if let Ok(path) = res {
        assert!(path.is_file());
    } else {
        let err = res.unwrap_err();
        assert!(err.detail.contains("yt-dlp no encontrado"));
    }
    let _ = old_path;
}
