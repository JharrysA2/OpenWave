//! Robustez operativa: migración de datos 1.4.0 por HTTP, cancelación de
//! streaming al cerrar el cliente, limpieza de procesos hijos, cierre acotado
//! con tareas/SSE activos, puerto ocupado y logs sin secretos.

mod common;
mod media_support;

use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use common::json_body;
use http_body_util::BodyExt;
use media_support::{write_fake_qjs, write_fake_ytdlp};
use openwave_backend::config::AppConfig;
use openwave_backend::state::AppState;
use rusqlite::Connection;
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tower::ServiceExt;

fn puerto_libre() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.local_addr().unwrap().port()
}

fn bin_path() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_openwave-backend"))
}

#[cfg(unix)]
fn proceso_vivo(pid: u32) -> bool {
    let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) else {
        return false;
    };
    let Some(resto) = stat.rsplit_once(')').map(|(_, r)| r.trim()) else {
        return false;
    };
    !resto.starts_with('Z')
}

#[cfg(unix)]
async fn esperar_pids(path: &Path, min: usize) -> Vec<u32> {
    for _ in 0..200 {
        if let Ok(texto) = std::fs::read_to_string(path) {
            let pids: Vec<u32> = texto
                .lines()
                .filter_map(|l| l.trim().parse().ok())
                .collect();
            if pids.len() >= min {
                return pids;
            }
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("no aparecieron pids en {}", path.display());
}

#[cfg(unix)]
async fn esperar_muertos(pids: &[u32]) {
    for _ in 0..200 {
        if pids.iter().all(|&pid| !proceso_vivo(pid)) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let vivos: Vec<u32> = pids
        .iter()
        .copied()
        .filter(|&pid| proceso_vivo(pid))
        .collect();
    panic!("procesos hijos siguen vivos: {vivos:?}");
}

async fn esperar_health(client: &reqwest::Client, port: u16) {
    let url = format!("http://127.0.0.1:{port}/health");
    for _ in 0..150 {
        if let Ok(resp) = client.get(&url).send().await {
            if resp.status().is_success() {
                return;
            }
        }
        tokio::time::sleep(Duration::from_millis(40)).await;
    }
    panic!("el backend no respondió a /health");
}

async fn esperar_salida(
    child: &mut tokio::process::Child,
    timeout: Duration,
) -> std::process::ExitStatus {
    let espera = tokio::time::timeout(timeout, async {
        loop {
            if let Ok(Some(status)) = child.try_wait() {
                return status;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await;
    match espera {
        Ok(status) => status,
        Err(_) => {
            let _ = child.kill().await;
            panic!("el backend no terminó en {timeout:?}");
        }
    }
}

async fn spawn_backend(
    port: u16,
    data_dir: &Path,
    extra_env: &[(&str, String)],
    stderr_path: Option<&Path>,
) -> tokio::process::Child {
    let mut cmd = tokio::process::Command::new(bin_path());
    cmd.env("OPENWAVE_DATA_DIR", data_dir)
        .env("OPENWAVE_API_PORT", port.to_string())
        .env("OPENWAVE_LIFECYCLE_STDIN", "1")
        .env("OPENWAVE_APP_VERSION", "test")
        .env("RUST_LOG", "warn")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .kill_on_drop(true);
    if let Some(path) = stderr_path {
        let file = std::fs::File::create(path).unwrap();
        cmd.stderr(Stdio::from(file));
    } else {
        cmd.stderr(Stdio::null());
    }
    for (k, v) in extra_env {
        cmd.env(k, v);
    }
    cmd.spawn().expect("spawn openwave-backend")
}

// ---------------------------------------------------------------------------
// Migración desde datos de OpenWave 1.4.0
// ---------------------------------------------------------------------------

#[tokio::test]
async fn migracion_de_datos_y_url_cache_de_1_4_0_por_http() {
    let dir = tempfile::tempdir().unwrap();
    let config = AppConfig::for_test_dir(dir.path().to_path_buf(), 8765);

    // Base de datos exacta de 1.4.0 (versión 3) con datos del usuario.
    {
        let conn = Connection::open(&config.db_file).unwrap();
        conn.execute_batch(
            "PRAGMA journal_mode=WAL;
             CREATE TABLE history (
                video_id TEXT PRIMARY KEY, title TEXT, artist TEXT,
                thumbnail TEXT, duration INTEGER DEFAULT 0,
                play_count INTEGER DEFAULT 1,
                last_played_at TEXT DEFAULT (strftime('%Y-%m-%dT%H:%M:%S','now')),
                album_browse_id TEXT DEFAULT '', artist_browse_id TEXT DEFAULT '',
                album_title TEXT DEFAULT '', album_type TEXT DEFAULT '',
                thumbnails TEXT DEFAULT '[]'
             );
             CREATE INDEX idx_h_count ON history(play_count DESC);
             CREATE TABLE playlists (
                id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL,
                created_at TEXT DEFAULT (strftime('%Y-%m-%dT%H:%M:%S','now')),
                cover TEXT, color TEXT
             );
             CREATE TABLE playlist_songs (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                playlist_id INTEGER NOT NULL REFERENCES playlists(id) ON DELETE CASCADE,
                video_id TEXT NOT NULL, title TEXT, artist TEXT, thumbnail TEXT,
                duration INTEGER DEFAULT 0,
                added_at TEXT DEFAULT (strftime('%Y-%m-%dT%H:%M:%S','now')),
                thumbnails TEXT DEFAULT '[]'
             );
             CREATE INDEX idx_pl_songs ON playlist_songs(playlist_id);
             CREATE TABLE downloads (
                video_id TEXT PRIMARY KEY, title TEXT, artist TEXT, thumbnail TEXT,
                duration INTEGER DEFAULT 0, file_path TEXT,
                downloaded_at TEXT DEFAULT (strftime('%Y-%m-%dT%H:%M:%S','now')),
                album_title TEXT DEFAULT '', album_type TEXT DEFAULT '',
                album_browse_id TEXT DEFAULT '', artist_browse_id TEXT DEFAULT '',
                thumbnails TEXT DEFAULT '[]'
             );
             CREATE TABLE song_feedback (
                id INTEGER PRIMARY KEY AUTOINCREMENT, video_id TEXT NOT NULL,
                action TEXT NOT NULL, artist TEXT DEFAULT '', track_title TEXT DEFAULT '',
                created_at TEXT DEFAULT (strftime('%Y-%m-%dT%H:%M:%S','now'))
             );
             CREATE TABLE play_events (
                id INTEGER PRIMARY KEY AUTOINCREMENT, video_id TEXT NOT NULL,
                played_at TEXT DEFAULT (datetime('now'))
             );
             CREATE TABLE videoclip_oficial (
                video_id TEXT PRIMARY KEY, oficial_id TEXT DEFAULT '',
                desajuste INTEGER, desfase REAL,
                resuelto_at TEXT DEFAULT (strftime('%Y-%m-%dT%H:%M:%S','now'))
             );
             PRAGMA user_version = 3;
             INSERT INTO history(video_id,title,artist,thumbnail,duration,play_count,last_played_at,thumbnails)
                VALUES('legacy_h','Canción vieja','Artista viejo','t.jpg',210,4,'2026-01-01T00:00:00',
                       '[{\"url\":\"https://example.com/t.jpg\",\"width\":480,\"height\":360}]');
             INSERT INTO playlists(id,name,cover,color) VALUES(7,'Playlist 1.4','c.jpg','#fff');
             INSERT INTO playlist_songs(playlist_id,video_id,title,artist,thumbnail,duration,thumbnails)
                VALUES(7,'legacy_s','Tema','Artista','t.jpg',180,'[]');
             INSERT INTO downloads(video_id,title,artist,duration,file_path,album_title,thumbnails)
                VALUES('legacy_d','Descarga','Artista',200,'legacy_d.mp3','Álbum','[]');",
        )
        .unwrap();
    }
    std::fs::write(config.music_dir.join("legacy_h.mp3"), b"mp3").unwrap();
    std::fs::write(config.covers_dir.join("legacy_h.jpg"), b"jpg").unwrap();
    std::fs::write(config.music_dir.join("legacy_d.mp3"), b"mp3-d").unwrap();

    // url_cache.json exacto del backend Python 1.4.0 (con espacios de
    // json.dumps, cabeceras y una entrada caducada de más de 6 h).
    let ahora = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs_f64();
    let url_cache = format!(
        "{{\"legacyvid\": [\"https://upstream.test/legacy\", {{\"User-Agent\": \"UA\", \"X-Test\": \"canción\"}}, {ahora}], \
         \"oldvid\": [\"https://upstream.test/old\", {{}}, {}]}}",
        ahora - 7.0 * 3600.0
    );
    std::fs::write(&config.url_cache_file, url_cache).unwrap();

    let state = AppState::for_tests(config.clone());
    let router = openwave_backend::build_router(state.clone());

    let (status, _, body) = common::send(&router, Method::GET, "/history", &[], None).await;
    assert_eq!(status, StatusCode::OK);
    let hist = json_body(&body);
    let h = hist
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["videoId"] == "legacy_h")
        .unwrap();
    assert_eq!(h["title"], "Canción vieja");
    assert_eq!(h["playCount"], 4);
    assert_eq!(h["downloaded"], true);
    assert_eq!(h["coverLocal"], "/music/covers/legacy_h.jpg");
    assert_eq!(h["thumbnails"][0]["url"], "https://example.com/t.jpg");

    let (status, _, body) =
        common::send(&router, Method::GET, "/playlists/7/songs", &[], None).await;
    assert_eq!(status, StatusCode::OK);
    let songs = json_body(&body);
    assert_eq!(songs[0]["videoId"], "legacy_s");

    let (status, _, body) = common::send(&router, Method::GET, "/downloads", &[], None).await;
    assert_eq!(status, StatusCode::OK);
    let downloads = json_body(&body);
    let dl = downloads
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["videoId"] == "legacy_d")
        .unwrap();
    assert_eq!(dl["size"], 5);
    assert_eq!(dl["downloaded"], true);

    // La URL cacheada vigente de 1.4.0 se reutiliza sin invocar yt-dlp.
    let (status, _, body) = common::send(
        &router,
        Method::GET,
        "/stream-url/legacyvid?quality=standard",
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let data = json_body(&body);
    assert_eq!(data["url"], "https://upstream.test/legacy");
    assert_eq!(data["headers"]["User-Agent"], "UA");
    assert_eq!(data["headers"]["X-Test"], "canción");
    assert_eq!(state.cache().stats().await.unwrap().disk, 1);

    // La entrada caducada no se sirve y no cuenta en la caché de disco.
    assert!(state
        .cache()
        .get_cached_url("oldvid")
        .await
        .unwrap()
        .is_none());

    // Las escrituras nuevas conviven con los datos migrados.
    let (status, _, body) = common::send(
        &router,
        Method::POST,
        "/history",
        &[("Content-Type", "application/json")],
        Some(r#"{"videoId":"nuevo_h","title":"Nuevo","artist":"A"}"#),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json_body(&body), json!({"ok": true}));
    let (_, _, body) = common::send(&router, Method::GET, "/history", &[], None).await;
    let hist = json_body(&body);
    let ids: Vec<&str> = hist
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|i| i["videoId"].as_str())
        .collect();
    assert!(ids.contains(&"legacy_h"));
    assert!(ids.contains(&"nuevo_h"));
}

// ---------------------------------------------------------------------------
// Cancelación de streaming y procesos
// ---------------------------------------------------------------------------

#[cfg(unix)]
#[tokio::test]
async fn cerrar_cliente_de_streaming_cancela_ytdlp_y_mata_hijos() {
    let dir = tempfile::tempdir().unwrap();
    let config = AppConfig::for_test_dir(dir.path().to_path_buf(), 8765);
    write_fake_qjs(&config);
    let pids = config.data_dir.join("stream_pids.txt");
    let script = format!(
        r#"stdout_stream=0
prev=""
for a in "$@"; do
  if [ "$prev" = "-o" ] && [ "$a" = "-" ]; then stdout_stream=1; fi
  prev="$a"
done
if [ "$stdout_stream" = "1" ]; then
  sleep 30 &
  echo $! >> {pids}
  echo $$ >> {pids}
  printf 'CHUNK-INICIAL'
  while true; do sleep 1; done
else
  printf 'ERROR: fallo de extraccion\n' >&2
  exit 1
fi
"#,
        pids = media_support::sh_quote(&pids.to_string_lossy())
    );
    write_fake_ytdlp(&config, &script);

    let state = AppState::for_tests(config.clone());
    let router = openwave_backend::build_router(state);
    let request = Request::builder()
        .method(Method::GET)
        .uri("/stream/play/cancelstream")
        .header("Range", "bytes=0-")
        .body(Body::empty())
        .unwrap();
    let response = router.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let mut body = response.into_body();
    let frame = tokio::time::timeout(Duration::from_secs(5), body.frame())
        .await
        .expect("primer chunk a tiempo")
        .expect("frame")
        .unwrap();
    let data = frame.into_data().expect("datos");
    assert_eq!(&data[..], b"CHUNK-INICIAL");

    let pids = esperar_pids(&pids, 2).await;
    drop(body);
    drop(router);
    esperar_muertos(&pids).await;
}

// ---------------------------------------------------------------------------
// Ciclo de vida del binario
// ---------------------------------------------------------------------------

#[cfg(unix)]
#[tokio::test]
async fn cierre_con_sse_y_descarga_activa_es_acotado_y_mata_procesos() {
    let dir = tempfile::tempdir().unwrap();
    let data_dir = dir.path().join("datos");
    std::fs::create_dir_all(&data_dir).unwrap();
    let port = puerto_libre();
    let pids = dir.path().join("backend_pids.txt");
    let script = dir.path().join("yt-dlp-lento.sh");
    let body = format!(
        "#!/bin/sh\nsleep 30 &\necho $! >> {pids}\necho $$ >> {pids}\nsleep 30\nexit 0\n",
        pids = media_support::sh_quote(&pids.to_string_lossy())
    );
    std::fs::write(&script, body).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    let mut child = spawn_backend(
        port,
        &data_dir,
        &[("OPENWAVE_YTDLP", script.to_string_lossy().into_owned())],
        None,
    )
    .await;
    let client = reqwest::Client::new();
    esperar_health(&client, port).await;

    // Lanza una descarga en segundo plano (su yt-dlp queda bloqueado).
    let resp = client
        .post(format!("http://127.0.0.1:{port}/download/shutdownvid"))
        .header("Content-Type", "application/json")
        .body(r#"{"title":"Shutdown"}"#)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let pids_list = esperar_pids(&pids, 2).await;

    // Mantén un SSE abierto (conexión HTTP viva que bloquea el cierre ordenado).
    let mut sse = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    sse.write_all(
        b"GET /download/progress/shutdownvid HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: keep-alive\r\n\r\n",
    )
    .await
    .unwrap();
    let mut buf = vec![0u8; 4096];
    let mut texto = String::new();
    for _ in 0..50 {
        let n = tokio::time::timeout(Duration::from_millis(200), sse.read(&mut buf))
            .await
            .unwrap_or(Ok(0))
            .unwrap();
        if n > 0 {
            texto.push_str(&String::from_utf8_lossy(&buf[..n]));
            if texto.contains("data:") {
                break;
            }
        }
    }
    assert!(texto.contains("data:"), "SSE inicial: {texto}");

    let inicio = Instant::now();
    {
        let mut stdin = child.stdin.take().unwrap();
        stdin.write_all(b"shutdown\n").await.unwrap();
        stdin.shutdown().await.unwrap();
    }
    let status = esperar_salida(&mut child, Duration::from_secs(5)).await;
    let elapsed = inicio.elapsed();
    assert!(status.success(), "código de salida: {status}");
    assert!(
        elapsed < Duration::from_secs(4),
        "cierre demasiado lento: {elapsed:?}"
    );
    assert!(
        elapsed >= Duration::from_secs(1),
        "debía agotar el plazo acotado con el SSE abierto: {elapsed:?}"
    );
    esperar_muertos(&pids_list).await;
    // El socket SSE se cierra al terminar el backend.
    let mut fin = [0u8; 16];
    let leido = tokio::time::timeout(Duration::from_secs(2), sse.read(&mut fin))
        .await
        .unwrap_or(Ok(0))
        .unwrap();
    let _ = leido;

    // El log deja constancia del cierre forzado.
    let log = std::fs::read_to_string(data_dir.join("openwave.log")).unwrap_or_default();
    assert!(
        log.contains("cierre ordenado no completado") || log.contains("backend detenido"),
        "log: {log}"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn cierre_sin_conexiones_abiertas_es_rapido() {
    let dir = tempfile::tempdir().unwrap();
    let port = puerto_libre();
    let mut child = spawn_backend(port, dir.path(), &[], None).await;
    let client = reqwest::Client::new();
    esperar_health(&client, port).await;

    let inicio = Instant::now();
    {
        let mut stdin = child.stdin.take().unwrap();
        stdin.write_all(b"shutdown\n").await.unwrap();
        stdin.shutdown().await.unwrap();
    }
    let status = esperar_salida(&mut child, Duration::from_secs(3)).await;
    assert!(status.success());
    assert!(
        inicio.elapsed() < Duration::from_secs(1),
        "cierre lento sin conexiones: {:?}",
        inicio.elapsed()
    );
}

#[tokio::test]
async fn puerto_ocupado_y_config_invalida_salen_con_codigo_1() {
    let dir = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();

    let mut child = spawn_backend(port, dir.path(), &[], None).await;
    let status = esperar_salida(&mut child, Duration::from_secs(4)).await;
    assert_eq!(status.code(), Some(1));
    // El listener existente sigue siendo el dueño del puerto.
    assert_eq!(listener.local_addr().unwrap().port(), port);

    /*** invalid OPENWAVE_API_PORT ***/
    let mut cmd = tokio::process::Command::new(bin_path());
    cmd.env("OPENWAVE_DATA_DIR", dir.path())
        .env("OPENWAVE_API_PORT", "no-es-puerto")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let salida = tokio::time::timeout(Duration::from_secs(3), cmd.output())
        .await
        .expect("config inválida no debe colgarse")
        .unwrap();
    assert_eq!(salida.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&salida.stderr);
    assert!(
        stderr.contains("configuración inválida") || stderr.contains("OPENWAVE_API_PORT"),
        "stderr: {stderr}"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn logs_y_respuestas_no_filtran_secretos_de_cookies_ni_urls() {
    let dir = tempfile::tempdir().unwrap();
    let data_dir = dir.path().join("datos");
    std::fs::create_dir_all(&data_dir).unwrap();
    let port = puerto_libre();
    let script = dir.path().join("yt-dlp-secreto.sh");
    let cookie_path = data_dir.join("cookies.txt");
    let script_body = format!(
        "#!/bin/sh\ncat >&2 <<'EOF'\nERROR: fallo Cookie: SID=COOKIESECRETO123; HSID=COOKIEVALORX; Authorization: Bearer TOKENSUPERSecreto https://youtube.test/x?token=URLSECRETO en {}\nEOF\nexit 1\n",
        cookie_path.display()
    );
    std::fs::write(&script, script_body).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let stderr_path = dir.path().join("backend-stderr.log");
    let mut child = spawn_backend(
        port,
        &data_dir,
        &[("OPENWAVE_YTDLP", script.to_string_lossy().into_owned())],
        Some(&stderr_path),
    )
    .await;
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()
        .unwrap();
    esperar_health(&client, port).await;

    // 1) Error de extracción de stream vía API.
    let resp = client
        .get(format!(
            "http://127.0.0.1:{port}/stream-url/secerrvid01?quality=standard"
        ))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 500);
    let texto = resp.text().await.unwrap();
    assert_secretos_ausentes(&texto, &data_dir);

    // 2) Descarga fallida: el progreso SSE tampoco expone secretos.
    let resp = client
        .post(format!("http://127.0.0.1:{port}/download/dlsecerr01"))
        .header("Content-Type", "application/json")
        .body(r#"{"title":"Secreto","artist":"A"}"#)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let sse = tokio::time::timeout(
        Duration::from_secs(8),
        client
            .get(format!(
                "http://127.0.0.1:{port}/download/progress/dlsecerr01"
            ))
            .send(),
    )
    .await
    .expect("SSE de progreso a tiempo")
    .unwrap();
    let sse_text = tokio::time::timeout(Duration::from_secs(8), sse.text())
        .await
        .expect("SSE cierra con error")
        .unwrap();
    assert!(sse_text.contains("\"status\":\"error\""), "SSE: {sse_text}");
    assert_secretos_ausentes(&sse_text, &data_dir);

    // 3) Verificación de cookies con yt-dlp: el error tampoco filtra nada.
    let cookies =
        "# Netscape HTTP Cookie File\n.youtube.com\tTRUE\t/\tTRUE\t4102444800\tSID\tCOOKIEVALORX\n";
    let resp = client
        .put(format!("http://127.0.0.1:{port}/settings/cookies"))
        .header("Content-Type", "application/json")
        .body(json!({"content": cookies}).to_string())
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let texto = resp.text().await.unwrap();
    assert!(texto.contains("\"ok\":false"), "respuesta cookies: {texto}");
    assert_secretos_ausentes(&texto, &data_dir);
    assert!(!texto.contains("COOKIEVALORX"));
    let estado = std::fs::read_to_string(data_dir.join("cookies.estado.json")).unwrap_or_default();
    assert_secretos_ausentes(&estado, &data_dir);
    assert!(!estado.contains("COOKIEVALORX"));

    // 4) Log del backend y stderr: sin secretos ni ruta de datos.
    {
        let mut stdin = child.stdin.take().unwrap();
        stdin.write_all(b"shutdown\n").await.unwrap();
        stdin.shutdown().await.unwrap();
    }
    let status = esperar_salida(&mut child, Duration::from_secs(4)).await;
    assert!(status.success());
    let log = std::fs::read_to_string(data_dir.join("openwave.log")).unwrap_or_default();
    let err = std::fs::read_to_string(&stderr_path).unwrap_or_default();
    for contenido in [&log, &err] {
        assert_secretos_ausentes(contenido, &data_dir);
    }
}

fn assert_secretos_ausentes(texto: &str, data_dir: &Path) {
    for secreto in [
        "COOKIESECRETO123",
        "TOKENSUPERSecreto",
        "URLSECRETO",
        "COOKIEVALORX",
        "SID=COOKIESECRETO123",
        "Bearer TOKENSUPERSecreto",
        "https://youtube.test/x?token=URLSECRETO",
    ] {
        assert!(
            !texto.contains(secreto),
            "se filtró {secreto:?} en: {texto}"
        );
    }
    let ruta = data_dir.to_string_lossy();
    assert!(
        !texto.contains(ruta.as_ref()),
        "se filtró la ruta de datos en: {texto}"
    );
}
