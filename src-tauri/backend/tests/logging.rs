use std::io::Write;

use openwave_backend::logging::{init_logging, RotatingFile, LOG_BACKUPS, LOG_MAX_BYTES};

#[test]
fn constantes_de_rotacion_coinciden_con_python() {
    assert_eq!(LOG_MAX_BYTES, 1_000_000);
    assert_eq!(LOG_BACKUPS, 3);
}

#[test]
fn rotacion_por_tamano_conserva_backups() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("openwave.log");
    let mut writer = RotatingFile::new(&path, 20, 2).unwrap();
    writer.write_all(b"0123456789ab").unwrap(); // 12 bytes
    writer.flush().unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), b"0123456789ab");

    writer.write_all(b"CDEFGHIJKLMN").unwrap(); // 12 → rota
    writer.flush().unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), b"CDEFGHIJKLMN");
    assert_eq!(
        std::fs::read(dir.path().join("openwave.log.1")).unwrap(),
        b"0123456789ab"
    );

    writer.write_all(b"opqrstuvwxyz").unwrap(); // 12 → rota again
    writer.flush().unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), b"opqrstuvwxyz");
    assert_eq!(
        std::fs::read(dir.path().join("openwave.log.1")).unwrap(),
        b"CDEFGHIJKLMN"
    );
    assert_eq!(
        std::fs::read(dir.path().join("openwave.log.2")).unwrap(),
        b"0123456789ab"
    );
    assert!(!dir.path().join("openwave.log.3").exists());
}

#[test]
fn init_logging_escribe_en_fichero_configurado() {
    let dir = tempfile::tempdir().unwrap();
    let mut config =
        openwave_backend::config::AppConfig::for_test_dir(dir.path().to_path_buf(), 8765);
    let custom = dir.path().join("sub").join("custom.log");
    config.log_file = custom.clone();
    let path = init_logging(&config).unwrap();
    assert_eq!(path, custom);
    tracing::info!("mensaje-de-prueba-log");
    let contenido = std::fs::read_to_string(&custom).unwrap();
    assert!(contenido.contains("mensaje-de-prueba-log"));
    // Segunda llamada (subscriber ya instalado) no es error.
    assert!(init_logging(&config).is_ok());
}
