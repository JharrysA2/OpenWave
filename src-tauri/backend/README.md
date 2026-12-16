# `openwave-backend` — backend Rust (esqueleto con contratos)

Crate miembro del workspace de `src-tauri/` que sustituirá al backend Python.
No depende de Tauri/GTK/WebKit: se compila y prueba sola con
`cargo test -p openwave-backend` desde `src-tauri/`.

## Estructura

- **Infraestructura real**: `config.rs` (DATA_DIR equivalente a
  `backend/config.py` y `lib.rs`), `logging.rs` (rotación 1 MB / 3 backups),
  `security.rs` (`LocalOnlyGuard`, CORS, rate limits, códigos de error
  `E-REQ-*`/`E-INT-00`/`E-SRV-01`, gzip con exclusión de medios),
  `thumbnail.rs` (`/thumbnail-proxy` con whitelist/SSRF/caché), `range.rs`
  (HTTP Range), `utils.rs` (validación de `video_id`, thumbnails y formato de
  canciones), `lib.rs`/`main.rs`/`state.rs` (bind 127.0.0.1:8765 con
  `SO_REUSEADDR`, lifecycle por stdin, `/health`, `/music`).
- **Contratos**: `contracts.rs` define los traits y modelos compartidos.
- **Stubs de la Ola B**: `db.rs`, `cache.rs`, `cookies.rs`, `identity.rs`,
  `ytmusic/mod.rs`, `lyrics.rs`, `ytdlp.rs`, `streaming.rs`, `downloads.rs`,
  `videoclip.rs`, `video_background.rs`, `desfase.rs` y `routes/*.rs`.
  Todos devuelven `501` con `detail` + `code: E-SRV-01` (`No implementado`),
  nunca datos falsos.
- **Rutas**: `routes/mod.rs` es el agregador estable (no se edita en la Ola
  B); cada módulo expone `pub fn router() -> Router<AppState>`.

## Inyectar servicios y dependencias

Cada stub implementa `pub fn new(deps: Arc<ServiceRegistry>) -> Self` y puede
guardar `deps`. `ServiceRegistry` expone `config`, `http`, `http_no_redirect`
y getters (`database()`, `cache()`, `cookies()`, `identity()`, `ytmusic()`,
`ytdlp()`, `streaming()`, `downloads()`, `lyrics()`, `videoclip()`,
`video_background()`, `desfase()`). Los constructores no deben llamar a los
getters; hacerlo en tiempo de petición evita ciclos.

`AppState` expone esos mismos servicios y `AppState::builder(config)` permite
inyectar mocks en tests (`with_database`, `with_ytmusic`, `with_streaming`,
etc.). Las rutas acceden con `state.db()`, `state.ytmusic()`, etc.

## Variables de entorno

`OPENWAVE_DATA_DIR`, `OPENWAVE_API_PORT` (8765 por defecto; el host es
siempre 127.0.0.1), `OPENWAVE_APP_VERSION`, `OPENWAVE_LOG_FILE` y
`OPENWAVE_LIFECYCLE_STDIN=1` (`shutdown` o EOF cierran ordenadamente).

## Limitaciones conocidas del esqueleto

- Los servicios de negocio son stubs: las rutas responden `501`.
- La detección de instalación usa el hermano `runtime/` heredado del runtime
  Python; cuando desaparezca hay que cambiarla por un marcador explícito de
  empaquetado o confiar en `OPENWAVE_DATA_DIR` (ver comentario en
  `config.rs`).
- El apagado ordenado no impone aún el tope de 2 s de uvicorn para conexiones
  abiertas.
- CORS usa `AllowHeaders/AllowMethods::mirror_request()` porque
  `tower-http` no permite `*` junto a `Allow-Credentials: true`.
