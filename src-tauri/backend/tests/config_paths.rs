use std::path::{Path, PathBuf};

use openwave_backend::config::{
    dir_writable, is_installed, resolve_data_dir, resolve_log_file, AppConfig, DataEnv,
    INSTALL_MARKER,
};

fn tempdir() -> tempfile::TempDir {
    tempfile::tempdir().unwrap()
}

fn entorno_vacio() -> DataEnv {
    DataEnv::default()
}

fn codigo_no_escribible(tmp: &Path) -> PathBuf {
    let bloqueo = tmp.join("Program Files");
    std::fs::write(&bloqueo, "").unwrap();
    bloqueo.join("OpenWave").join("backend")
}

#[test]
fn env_openwave_data_dir_tiene_prioridad() {
    let tmp = tempdir();
    let mut env = entorno_vacio();
    env.openwave_data_dir = Some(tmp.path().join("portable").display().to_string());
    env.program_data = Some(tmp.path().join("ProgramData"));
    assert_eq!(
        resolve_data_dir(Path::new("/no-se-mira"), &env),
        tmp.path().join("portable")
    );
}

#[test]
fn desarrollo_usa_directorio_escribible() {
    let tmp = tempdir();
    let base = tmp.path().join("backend");
    std::fs::create_dir_all(&base).unwrap();
    let mut env = entorno_vacio();
    env.program_data = Some(tmp.path().join("ProgramData"));
    assert_eq!(resolve_data_dir(&base, &env), base);
}

#[test]
fn codigo_no_escribible_cae_en_xdg_o_localappdata() {
    let tmp = tempdir();
    let base = codigo_no_escribible(tmp.path());
    let mut env = entorno_vacio();
    env.xdg_data_home = Some(tmp.path().join("xdg").display().to_string());
    env.local_app_data = Some(tmp.path().join("Local"));
    assert_eq!(
        resolve_data_dir(&base, &env),
        tmp.path().join("xdg").join("OpenWave")
    );

    env.is_windows = true;
    assert_eq!(
        resolve_data_dir(&base, &env),
        tmp.path().join("Local").join("OpenWave")
    );
}

#[test]
fn windows_programdata_es_prioritario_y_se_crea() {
    let tmp = tempdir();
    let base = codigo_no_escribible(tmp.path());
    let mut env = entorno_vacio();
    env.is_windows = true;
    env.program_data = Some(tmp.path().join("ProgramData"));
    env.local_app_data = Some(tmp.path().join("Local"));
    let ruta = resolve_data_dir(&base, &env);
    assert_eq!(ruta, tmp.path().join("ProgramData").join("OpenWave"));
    assert!(ruta.is_dir());
}

#[test]
fn windows_sin_programdata_usa_localappdata() {
    let tmp = tempdir();
    let base = codigo_no_escribible(tmp.path());
    let mut env = entorno_vacio();
    env.is_windows = true;
    env.local_app_data = Some(tmp.path().join("Local"));
    assert_eq!(
        resolve_data_dir(&base, &env),
        tmp.path().join("Local").join("OpenWave")
    );
}

#[test]
fn windows_programdata_no_escribible_cae_en_localappdata() {
    let tmp = tempdir();
    let pd = tmp.path().join("ProgramData");
    std::fs::write(&pd, "").unwrap();
    let base = codigo_no_escribible(tmp.path());
    let mut env = entorno_vacio();
    env.is_windows = true;
    env.program_data = Some(pd);
    env.local_app_data = Some(tmp.path().join("Local"));
    assert_eq!(
        resolve_data_dir(&base, &env),
        tmp.path().join("Local").join("OpenWave")
    );
}

#[test]
fn windows_sin_localappdata_usa_home() {
    let tmp = tempdir();
    let base = codigo_no_escribible(tmp.path());
    let mut env = entorno_vacio();
    env.is_windows = true;
    env.home = Some(tmp.path().join("home").display().to_string());
    assert_eq!(
        resolve_data_dir(&base, &env),
        tmp.path()
            .join("home")
            .join("AppData")
            .join("Local")
            .join("OpenWave")
    );
}

#[test]
fn linux_ignora_programdata_y_usa_xdg() {
    let tmp = tempdir();
    let base = codigo_no_escribible(tmp.path());
    let mut env = entorno_vacio();
    env.program_data = Some(tmp.path().join("ProgramData"));
    env.local_app_data = Some(tmp.path().join("Local"));
    env.xdg_data_home = Some(tmp.path().join("xdg").display().to_string());
    assert_eq!(
        resolve_data_dir(&base, &env),
        tmp.path().join("xdg").join("OpenWave")
    );
}

#[test]
fn runtime_hermano_marca_instalacion() {
    let tmp = tempdir();
    let backend = tmp.path().join("app").join("backend");
    std::fs::create_dir_all(&backend).unwrap();
    assert!(!is_installed(&backend, false));
    std::fs::create_dir_all(tmp.path().join("app").join("runtime")).unwrap();
    assert!(is_installed(&backend, false));
    assert!(is_installed(&backend, true));

    let mut env = entorno_vacio();
    env.xdg_data_home = Some(tmp.path().join("xdg").display().to_string());
    assert_eq!(
        resolve_data_dir(&backend, &env),
        tmp.path().join("xdg").join("OpenWave")
    );
}

#[test]
fn marca_layout_rust_marca_instalacion() {
    let tmp = tempdir();
    let backend = tmp.path().join("app").join("backend");
    std::fs::create_dir_all(&backend).unwrap();
    assert!(!is_installed(&backend, false));

    // El nuevo layout empaquetado (Rust + yt-dlp + QuickJS + ffmpeg) lleva
    // una marca explícita junto a backend/.
    std::fs::write(tmp.path().join("app").join(INSTALL_MARKER), b"rust").unwrap();
    assert!(is_installed(&backend, false));
    assert!(is_installed(&backend, true));

    let mut env = entorno_vacio();
    env.xdg_data_home = Some(tmp.path().join("xdg").display().to_string());
    assert_eq!(
        resolve_data_dir(&backend, &env),
        tmp.path().join("xdg").join("OpenWave")
    );
}

#[test]
fn program_files_windows_es_instalacion() {
    assert!(is_installed(
        Path::new(r"C:\Program Files\OpenWave\backend"),
        true
    ));
    assert!(is_installed(
        Path::new(r"C:\Program Files (x86)\OpenWave\backend"),
        true
    ));
    assert!(!is_installed(
        Path::new(r"C:\Program Files\OpenWave\backend"),
        false
    ));
}

#[test]
fn dir_writable_crea_y_limpia_sonda() {
    let tmp = tempdir();
    let nueva = tmp.path().join("ProgramData").join("OpenWave");
    assert!(dir_writable(&nueva));
    assert!(nueva.is_dir());
    assert!(std::fs::read_dir(&nueva).unwrap().next().is_none());

    let bloqueo = tmp.path().join("fichero");
    std::fs::write(&bloqueo, "").unwrap();
    assert!(!dir_writable(&bloqueo.join("hijo")));
}

#[test]
fn log_file_usa_override_o_data_dir() {
    let data = Path::new("/datos/openwave");
    assert_eq!(
        resolve_log_file(data, None),
        PathBuf::from("/datos/openwave/openwave.log")
    );
    assert_eq!(
        resolve_log_file(data, Some("")),
        PathBuf::from("/datos/openwave/openwave.log")
    );
    assert_eq!(
        resolve_log_file(data, Some("/tmp/custom.log")),
        PathBuf::from("/tmp/custom.log")
    );
}

#[test]
fn config_tests_crea_directorios_y_rutas_esperadas() {
    let tmp = tempdir();
    let data = tmp.path().join("datos");
    let config = AppConfig::for_test_dir(data.clone(), 9999);
    assert_eq!(config.data_dir, data);
    assert_eq!(config.music_dir, data.join("downloads"));
    assert_eq!(config.covers_dir, data.join("downloads").join("covers"));
    assert_eq!(config.lyrics_dir, data.join("lyrics"));
    assert_eq!(config.db_file, data.join("openwave.db"));
    assert_eq!(config.url_cache_file, data.join("url_cache.json"));
    assert_eq!(config.stream_cache_dir, data.join("stream_cache"));
    assert_eq!(config.video_dir, data.join("video"));
    assert_eq!(config.cookies_file, data.join("cookies.txt"));
    assert_eq!(config.yt_dlp_cache_dir, data.join("yt-dlp-cache"));
    assert_eq!(config.log_file, data.join("openwave.log"));
    assert_eq!(config.api_port, 9999);
    assert_eq!(config.api_base(), "http://127.0.0.1:9999");
    for dir in [
        &config.music_dir,
        &config.covers_dir,
        &config.lyrics_dir,
        &config.stream_cache_dir,
        &config.video_dir,
        &config.yt_dlp_cache_dir,
    ] {
        assert!(dir.is_dir(), "falta {}", dir.display());
    }
}

#[test]
fn config_tolera_directorio_imposible_sin_panico() {
    let tmp = tempdir();
    let bloqueo = tmp.path().join("raiz");
    std::fs::write(&bloqueo, "").unwrap();
    let data = bloqueo.join("datos");
    let config = AppConfig::for_test_dir(data.clone(), 8765);
    assert_eq!(config.data_dir, data);
    assert!(config.ensure_directories().len() >= 1);
}
