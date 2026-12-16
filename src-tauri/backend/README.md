# `openwave-backend` — backend Rust

Crate miembro del workspace de `src-tauri/` que implementa el backend nativo
de OpenWave. No depende de Tauri/GTK/WebKit: se compila y prueba sola con
`cargo test -p openwave-backend` desde `src-tauri/`.

## Estructura

- **Infraestructura**: `config.rs` (DATA_DIR equivalente a `backend/config.py`
  y `lib.rs`), `logging.rs` (rotación 1 MB / 3 backups), `security.rs`
  (`LocalOnlyGuard`, CORS, rate limits, códigos de error `E-REQ-*`/`E-INT-00`/
  `E-SRV-01`, gzip con exclusión de medios), `thumbnail.rs`
  (`/thumbnail-proxy` con whitelist/SSRF/caché), `range.rs` (HTTP Range),
  `utils.rs` (validación de `video_id`, thumbnails y formato de canciones),
  `lib.rs`/`main.rs`/`state.rs` (bind 127.0.0.1:8765 con `SO_REUSEADDR`,
  lifecycle por stdin, `/health`, `/music`).
- **Contratos**: `contracts.rs` define los traits y modelos compartidos.
- **Servicios reales**: `db.rs`, `cache.rs`, `cookies.rs`, `identity.rs`,
  `ytmusic/**`, `lyrics.rs`, `ytdlp.rs`, `streaming.rs`, `downloads.rs`,
  `videoclip.rs`, `video_background.rs`, `desfase.rs` y `routes/*.rs`.
  `AppState`/`ServiceRegistry` los construyen con `new(deps)`; no quedan
  respuestas `501` de esqueleto en producción.
- **Rutas**: `routes/mod.rs` es el agregador estable; cada módulo expone
  `pub fn router() -> Router<AppState>`.

## Herramientas externas y layout empaquetado

El backend invoca `yt-dlp` standalone 2026.11.23, QuickJS-ng 0.18.0 (`qjs`) y
`ffmpeg` como procesos externos; no requiere Python. El staging empaquetado
tiene este layout debajo del directorio de recursos (Linux
`/usr/lib/OpenWave`, Windows `INSTALLDIR`):

```
backend/openwave-backend(.exe)   binario de este crate
yt-dlp/yt-dlp_linux | yt-dlp.exe  yt-dlp standalone 2026.11.23
qjs/qjs | qjs.exe                 QuickJS-ng 0.18.0
ffmpeg/ffmpeg | ffmpeg.exe        ffmpeg estático
licenses/                         licencias de las herramientas
.openwave-installed               marca del layout empaquetado
```

`ytdlp.rs` y `video_background.rs` resuelven las herramientas por variables
de entorno (`OPENWAVE_YTDLP`, `OPENWAVE_QJS`, `OPENWAVE_FFMPEG`), por el
layout del bundle/staging o desde el `PATH`. `OPENWAVE_JS_RUNTIMES` permite
forzar los runtimes JS de `yt-dlp`. La detección de instalación
(`config::is_installed`) acepta la marca `.openwave-installed` (y el antiguo
hermano `runtime/` por compatibilidad).

## Inyectar servicios y dependencias

Cada servicio implementa `pub fn new(deps: Arc<ServiceRegistry>) -> Self` y
guarda `deps`. `ServiceRegistry` expone `config`, `http`, `http_no_redirect`
y getters (`database()`, `cache()`, `cookies()`, `identity()`, `ytmusic()`,
`ytdlp()`, `streaming()`, `downloads()`, `lyrics()`, `videoclip()`,
`video_background()`, `desfase()`). Los constructores no deben llamar a los
getters; hacerlo en tiempo de petición evita ciclos.

`AppState` expone esos mismos servicios y `AppState::builder(config)` permite
inyectar mocks en tests (`with_database`, `with_ytmusic`, `with_streaming`,
etc.). Las rutas acceden con `state.db()`, `state.ytmusic()`, etc.

## Variables de entorno

`OPENWAVE_DATA_DIR`, `OPENWAVE_API_PORT` (8765 por defecto; el host es
siempre 127.0.0.1), `OPENWAVE_APP_VERSION`, `OPENWAVE_LOG_FILE`,
`OPENWAVE_LIFECYCLE_STDIN=1` (`shutdown` o EOF cierran ordenadamente),
`OPENWAVE_YTDLP`/`OPENWAVE_YTDLP_BIN`, `OPENWAVE_QJS`/`OPENWAVE_QJS_BIN`,
`OPENWAVE_FFMPEG`/`OPENWAVE_FFMPEG_BIN`, `OPENWAVE_JS_RUNTIMES` y
`OPENWAVE_YTDLP_IMPERSONATE`.

## Limitaciones conocidas

- El apagado ordenado tiene el mismo tope de 2 s que uvicorn para conexiones
  abiertas (SSE, streaming o tareas activas); al agotarlo se cierra el proceso
  y los grupos de procesos hijos se limpian. La app espera hasta 3 s antes de
  forzar el cierre.
- CORS usa `AllowHeaders/AllowMethods::mirror_request()` porque
  `tower-http` no permite `*` junto a `Allow-Credentials: true`.
- `yt-dlp_linux` es el binario onefile oficial (glibc 2.17+): se
  autodescomprime en `/tmp` al ejecutarse; si `/tmp` es `noexec` habría que
  pasar a la variante onedir.
