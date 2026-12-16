# Ola D — Hardening y cierre del backend Rust

- **Rama:** `rust-backend/hardening`
- **Commit base:** `4aee0a2f1d573c27b5173274ad8e688904e15aa8` (`BASE_D`)
- **Fecha de medición:** 2026-12-16
- **Equipo:** Linux x86_64 (`7.3.6-17-omarchy`), 12 CPU lógicas, 14 GiB de RAM, Rust 1.100.1, Node v22.24.0, Python 3.14.10.
- **Aislamiento:** las pruebas de arranque/RSS usan un `OPENWAVE_DATA_DIR` temporal, `HOME` vacío, puerto `18765`, sin cookies ni base de datos de producción. La medición con red usa el mismo clip público corto `jNQXAC9IVRw` que el informe F0, sin cookies y con `HOME` vacío.

## Resumen ejecutivo

Comparativa frente a `docs/research/rust-backend/f0-baseline.md` (backend Python de 1.4.0) y la pasada Rust de esta ola:

| Métrica | Antes (F0 Python 1.4.0) | Después (Rust, Ola D) |
| --- | ---: | ---: |
| `/health` en frío, pared (mediana 3 corridas) | 0,5628 s | **0,0060 s** (corridas 0,0167 / 0,0060 / 0,0058 s) |
| `/health` en frío, `uptime_ms` | 460 ms | **1 ms** |
| `/health` en caliente, pared (mediana 3) | 0,3120 s | **0,0059 s** |
| `/health` en caliente, `uptime_ms` | 262 ms | **3 ms** |
| Cierre ordenado (mediana) | 0,3640 / 0,3642 s | **0,0011 s** (y ~2 s acotados si hay SSE/streaming abiertos) |
| RSS justo tras `/health` | 68,2 MiB | **10,0 MiB** (`VmHWM` 10,0 MiB, 14 hilos) |
| RSS en reposo 4 s después | 90,8 MiB (pico 93,4 MiB) | **10,0 MiB** (pico 10,0 MiB) |
| Pico RSS de la sesión funcional | 165,6 MiB (tras preparar vídeo) | **10,0–10,3 MiB** medidos en arranque/reposo (no se muestreó el pico con red) |
| Staging Linux sin comprimir | 410,50 MiB | **222,31 MiB** (233.113.644 B, 8 ficheros de recursos) |
| Binario del backend | — | **12,82 MiB** en staging (13.438.040 B, con `strip --strip-unneeded`); 16,88 MiB sin strip en `target/release` |
| `.deb` | 220,27 MiB | **120,77 MiB** (126.638.876 B) |
| `.AppImage` | 311,47 MiB | **276,58 MiB** (290.010.304 B) |
| `.pkg.tar.zst` (Arch) | 146,17 MiB | **116,10 MiB** (121.743.425 B) |
| MSI de Windows | 1.3.2: 85,19 MiB | **Pendiente** de compilar/verificar en la copia Windows |
| Tests del backend Rust | 279 (278 ok + 1 `ignored`) | **317 ok, 0 fallidos, 0 ignorados** |
| Tests frontend (Vitest) | 1160 / 69 ficheros | **1160 / 69 ficheros** (sin cambios) |
| Tests backend Python legado | 705 / 29 ficheros | **705 passed** (sin cambios) |

El staging Rust pesa **188,19 MiB menos (-45,8 %)** que el staging Python (242,50 MiB de runtime + 0,74 MiB de backend sustituidos por 12,82 MiB de backend Rust + 39,28 MiB de `yt-dlp` + 2,42 MiB de QuickJS-ng + 0,27 MiB de licencias). El `.deb` baja un 45,2 %, el paquete Arch un 20,6 % y el AppImage un 11,2 % (el AppImage sigue arrastrando bibliotecas del sistema empaquetadas por `linuxdeploy`).

## 1. Benchmarks de arranque, memoria y tamaño

Script reproducible nuevo: `scripts/measure-rust-backend.py` (solo biblioteca estándar de Python). Salida de la última pasada sin red:

```bash
cd src-tauri && cargo build --release -p openwave-backend
./scripts/measure-rust-backend.py --runs 3 --out /tmp/openwave-rust-bench.json
./scripts/measure-rust-backend.py --network --full --out /tmp/openwave-rust-net.json
```

### 1.1 `/health` y cierre

| Corrida | Frío: pared | Frío: `uptime_ms` | Cierre | Caliente: pared | Caliente: `uptime_ms` | Cierre |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 0 | 16,7 ms | 4 ms | 1,1 ms | 6,0 ms | 3 ms | 1,1 ms |
| 1 | 6,0 ms | 1 ms | 1,1 ms | 5,9 ms | 3 ms | 1,1 ms |
| 2 | 5,8 ms | 1 ms | 1,1 ms | 5,8 ms | 3 ms | 1,1 ms |
| **Mediana** | **6,0 ms** | **1 ms** | **1,1 ms** | **5,9 ms** | **3 ms** | **1,1 ms** |

La definición es la misma de F0: pared desde `Popen` hasta primera respuesta HTTP 200 de `GET /health`; en frío se crea un data dir nuevo y se descartan páginas del payload con `posix_fadvise(POSIX_FADV_DONTNEED)`. El cierre mide desde escribir `shutdown\n` en stdin hasta el fin del proceso.

Con SSE/streaming o descargas activas el cierre ordenado se corta a los **2 s** (igual que `timeout_graceful_shutdown=2` de uvicorn): se cierran las conexiones/tareas y los grupos de procesos hijos (`yt-dlp`/`ffmpeg`) se limpian. Cubierto por `tests/robustness.rs::cierre_con_sse_y_descarga_activa_es_acotado_y_mata_procesos`.

### 1.2 RSS

| Momento | VmRSS | VmHWM | Hilos |
| --- | ---: | ---: | ---: |
| Justo tras `/health` (frío) | 10,0 MiB | 10,0 MiB | 14 |
| Justo tras `/health` (caliente) | 10,1 MiB | 10,1 MiB | 14 |
| En reposo 4 s | 10,0 MiB | 10,0 MiB | 14 |

### 1.3 Tamaños del staging y binarios

Desglose de `build/staging-linux` (ficheros regulares):

| Componente | Bytes | MiB | Ficheros |
| --- | ---: | ---: | ---: |
| `backend/openwave-backend` | 13.438.040 | 12,82 | 1 |
| `yt-dlp/yt-dlp_linux` | 41.184.064 | 39,28 | 1 |
| `qjs/qjs` | 2.534.024 | 2,42 | 1 |
| `ffmpeg/ffmpeg` | 175.674.928 | 167,54 | 1 |
| `licenses/` | 282.588 | 0,27 | 4 |
| **Total** | **233.113.644** | **222,31** | **8** (+ `.openwave-installed` y `.ready`) |

Binario release sin strip en `src-tauri/target/release/openwave-backend`: 17.697.944 B (16,88 MiB); el staging lo deja en 13.438.040 B (12,82 MiB). Binario Tauri `OpenWave`: 24.862.408 B (23,71 MiB).

### 1.4 Paquetes Linux construidos y verificados

`./scripts/package-linux.sh` terminó con código 0 y generó los tres paquetes sin tocar versión (`1.4.0`, `pkgrel=1`):

| Artefacto | Bytes | MiB | SHA-256 |
| --- | ---: | ---: | --- |
| `src-tauri/target/release/bundle/deb/OpenWave_1.4.0_amd64.deb` | 126.638.876 | 120,77 | `641ad89551c4cd3cf8b56d90c8896e06c1fab8f8c53f3a8b256a2243ba367a13` |
| `src-tauri/target/release/bundle/appimage/OpenWave_1.4.0_amd64.AppImage` | 290.010.304 | 276,58 | `3cc9f339f0e1708fcb1decc124c04b69366a00e58ff1c2ef87e6aed532d8cbd4` |
| `packaging/arch/openwave-1.4.0-1-x86_64.pkg.tar.zst` | 121.743.425 | 116,10 | `f4c4251ed5ee7356ff4b8c0119dfc630374bf475db271053d964b6cbbf9e00f8` |

Verificación de layout/hashes (extrayendo los tres artefactos):

- Los tres contienen `usr/lib/OpenWave/{backend/openwave-backend, yt-dlp/yt-dlp_linux, qjs/qjs, ffmpeg/ffmpeg, licenses/, .openwave-installed, LICENSE}` y **no contienen `runtime/` ni Python**.
- `.deb` y `.pkg.tar.zst` incluyen `usr/bin/OpenWave`, `usr/bin/openwave` y `usr/share/applications/OpenWave.desktop`; el AppImage incluye `AppRun`, `AppRun.wrapped`, `.desktop` y el icono.
- Los hashes de los cuatro binarios empaquetados coinciden exactamente con `build/staging-linux` en los tres paquetes:
  - backend `922ffdaaa7c6d76237109cfc84dc1646dfbe13fc4d4777c08b61fbdb5e790f4c`
  - yt-dlp `249ddb058234276bc449b9cd9492aad9f133bda5923c61a9e39983ae114ef17d`
  - qjs `85ded23b9fabe8c1644fc40a8d2bbdd71157affcbd807359c618cc717ee24d7d`
  - ffmpeg `a6324daa0850ecd5ca00e30d3e849bd8d73b4dc3d73364b922185e3c7ecb33b6`
- Smoke test de los tres payloads extraídos: `openwave-backend` arranca, `/health` responde 200 con `version: "1.4.0"` y cierra con código 0; `qjs -e 'console.log(...)'` imprime resultado; `yt-dlp --version` = `2026.11.23`; `ffmpeg -version` = `n8.1.4-41-gffe6cbcbb3-20261216`.

**Hallazgo y arreglo de empaquetado AppImage.** Al verificar el AppImage se detectó que `linuxdeploy` aplicaba `patchelf`/`strip` a **todos** los ELF del AppDir, incluido `usr/lib/OpenWave/qjs/qjs` (static-pie): el `RUNPATH=$ORIGIN` añadido rompía QuickJS-ng con SIGSEGV (`qjs -e` devolvía -11) y alteraba también los hashes de backend/yt-dlp. `scripts/package-linux.sh` restaura ahora los recursos intactos desde `build/staging-linux` y regenera el AppImage con `appimagetool` (`restaurar_recursos_appimage`). Tras el arreglo, el AppImage extraído tiene los hashes exactos del staging y QuickJS ejecuta correctamente.

### 1.5 Pruebas con red (opcional, misma red y clip que F0)

Medido con `--network --full` (una sesión, sin cookies). Los tiempos de red varían; se muestran las dos pasadas realizadas:

| Operación | F0 Python | Rust Ola D (pasada 1 / pasada 2) |
| --- | ---: | ---: |
| `/search?q=Daft Punk&limit=10` frío | 1,5494 s | 2,2149 s / 2,0517 s (10 canciones) |
| `/search` misma consulta (caché) | 0,0021 s | 0,0023 s / 0,0007 s |
| `/stream/play/{id}` Range `bytes=0-` frío (TTFB) | 1,6865 s | 12,5683 s / 8,2406 s |
| `/stream/play/{id}` URL caliente (TTFB) | 0,0888 s | 0,0732 s / 0,0763 s |
| 4 × `/stream/play` concurrentes (caliente) | — | 4/4 HTTP 206; total 0,146 s; TTFB 0,081–0,145 s / 1.ª pasada 0,124 s |
| Descarga MP3 192 (`/download/{id}` + SSE) | 4,506 s; 475.666 B | 10,0234 s / 9,0213 s; 475.666 B |
| Preparar vídeo (`oficial=0&max_alto=720`, SSE) | 13,518 s; 629.172 B | 32,0757 s / 27,5679 s; 629.172 B |

Conclusión: el arranque, RSS y tamaño mejoran en órdenes de magnitud, y el streaming en caliente/concurrente es igual o mejor. La extracción en frío con `yt-dlp` 2026.11.23 (clientes por defecto + `--impersonate chrome` + QuickJS-ng, sin `tv_embedded`) fue más lenta que la línea base Python en esta red/día; los tamaños de salida MP3/MP4 son idénticos. Queda como riesgo/observación para optimizar clientes o caché de extracción en una ola posterior.

## 2. Cobertura y pruebas añadidas

Se revisaron los 29 ficheros / 705 tests Python y las suites Rust existentes para cubrir huecos reales sin duplicar. Resultado: **317 tests Rust en verde, 0 ignorados** (antes 279: 278 ok + 1 ignorado).

Nuevos ficheros de integración:

- `src-tauri/backend/tests/security_hardening.rs` (10 tests): matriz de `Host`/`Origin` permitidos y bloqueados, CSRF/Origin nulo en GET/POST/preflight, CORS con credenciales y espejo de cabeceras, path traversal en todas las rutas con `video_id` (GET/POST/DELETE, IDs codificados/sobrelargo, listas), escapes de `/music` con `%2e`, cupos de rate limit de todas las rutas Python, aislamiento de cubos, 403 previo que no consume cupo, whitelist SSRF de miniaturas y contrato de errores 400/404/405.
- `src-tauri/backend/tests/utils_contract.rs` (9 tests): port de `test_utils.py` y `test_security.py` (`parse_duration`, `clean_artist_name`, `fmt_num`, `upgrade_goog_url`, `best_thumb`, `fmt_thumbs`, `fmt_song`, flags locales `downloaded`/`coverLocal`, validación de `video_id`/rutas).
- `src-tauri/backend/tests/concurrency.rs` (6 tests): descargas simultáneas del mismo vídeo (una sola llamada a `yt-dlp`/ffmpeg), descargas de vídeos distintos solapadas, 8 precargas concurrentes con dedupe y recuperación tras error, 4 `stream/play` concurrentes con una sola extracción y 206 correctos, escrituras SQLite concurrentes (8 tareas × 5 escrituras, sin pérdidas), caché concurrente.
- `src-tauri/backend/tests/robustness.rs` (6 tests): migración completa desde base SQLite 1.4.0 + `url_cache.json` de 1.4.0 (entrada vigente reutilizada sin yt-dlp, caducada descartada, flags locales y escrituras nuevas), cancelación de streaming al cerrar el cliente con muerte de `yt-dlp` y su hijo, cierre acotado con SSE + descarga activa y muerte de procesos hijos, cierre rápido sin conexiones, puerto ocupado/config inválida con código 1, y logs/respuestas/estado de cookies sin secretos ni ruta de datos.

Ampliaciones en suites existentes:

- `tests/thumbnail.rs`: bucle de redirecciones (9 peticiones → 502 `no-store`), redirect a otro puerto loopback bloqueado, 200 `text/html` rechazado y no cacheado.
- `tests/media_downloads.rs`: orden `cookies.txt` primero y reintento `bestaudio/best → 18/best`.
- `tests/video_background.rs`: preparación concurrente de la misma canción (una descarga) y de canciones distintas (en paralelo); se **activa** la prueba `cancelar_mata_el_arbol_de_procesos` que estaba `#[ignore]`.
- `src-tauri/backend/src` unitarios: redacción de secretos en `cookies.rs`, `video_background.rs` y `ytdlp.rs`.

## 3. Cambios de producción

- **Cierre ordenado acotado** (`src-tauri/backend/src/main.rs`): `tokio::select!` entre `axum::serve(...).with_graceful_shutdown` y un temporizador de 2 s tras la señal de cierre; al agotarse sale con código 0 (el runtime aborta tareas y los `KillGuard` matan los grupos `yt-dlp`/`ffmpeg`). Antes un SSE abierto podía retener el apagado hasta 600–900 s.
- **Cookies** (`src-tauri/backend/src/cookies.rs`): la verificación con `yt-dlp` usa el lanzador común (`ytdlp::run_process`: grupo de procesos, timeout, captura acotada, kill de árbol); los errores pasan por `ytdlp::sanitize_error`.
- **Redacción de errores** (`ytdlp.rs`, `video_background.rs`): además de URLs y rutas de datos, se redactan cabeceras `Cookie`/`Set-Cookie`/`Authorization` (también inline), tokens `Bearer` y valores de cookies de sesión (`SID`, `SAPISID`, `__Secure-*`…). Nuevo test end-to-end comprueba que no llegan a respuestas, SSE, `cookies.estado.json`, `openwave.log` ni stderr.
- **Empaquetado AppImage** (`scripts/package-linux.sh`): restauración de recursos intactos y regeneración con `appimagetool` para evitar el segfault de QuickJS-ng causado por `patchelf` de `linuxdeploy`.
- **Limpieza**: comentarios «Ola B stub»/«esqueleto» actualizados; no hay rutas que devuelvan 501 en producción (solo mocks de test sin implementar usan `AppError::unimplemented`).

## 4. Gates ejecutados

| Gate | Resultado exacto |
| --- | --- |
| `cd src-tauri && cargo fmt --all --check` | OK |
| `cd src-tauri && cargo test -p openwave-backend --no-fail-fast` | **317 passed; 0 failed; 0 ignored** (lib, bin, 29 integraciones y doc-tests; 32 resultados de test) |
| `cd src-tauri && cargo test --lib` | **23 passed; 0 failed; 0 ignored** (1,63 s) |
| `npx vitest run` | **69 ficheros / 1160 tests passed** |
| `npx eslint src` | **0 errores**, 12 warnings (preexistentes) |
| `npx prettier --check "src/**/*.{js,jsx}"` | **All matched files use Prettier code style** |
| `npm run build` | OK (Vite build en ~5–10 s) |
| Backend Python legado: `python -m pytest -q` | **705 passed** (31,60 s, 1358 warnings) |
| `python -m ruff check .` | **All checks passed!** |
| `python -m ruff format --check .` | **61 files already formatted** |
| `./scripts/package-linux.sh` | RC 0; `.deb`, `.AppImage`, `.pkg.tar.zst` generados y verificados (hashes/layout/smoke) |
| `scripts/verify-msi.ps1` / MSI Windows | **No ejecutado**: requiere la copia Windows; revisión estática hecha (82 comprobaciones: asistente, payload Rust, frescura del staging, identidad sparse, icono taskbar). Pendiente en la copia Windows. |

## 5. Pendientes y riesgo residual

- **Windows (pendiente bloqueante para cerrar release):** ejecutar `scripts/sync-windows`, `prepare-runtime.ps1`, `package-windows.ps1` y `verify-msi.ps1` (82/82) en la copia Windows; no se han fabricado resultados.
- **AppImage:** tras el arreglo de `linuxdeploy`, el AppImage pesa 276,58 MiB porque incluye bibliotecas GTK/GStreamer del sistema; verificar en máquina limpia con `--appimage-extract-and-run` si no hay FUSE (pendiente heredado de docs/linux.md).
- **Cold-start de red:** la extracción `yt-dlp` en frío de streaming/descarga/vídeo fue ~2× más lenta que F0 en este entorno (clientes por defecto + impersonate + QuickJS-ng); conviene medir con más corridas/redes y valorar clientes o precarga.
- **`scripts/measure-perf.ps1`** sigue monitorizando el proceso `python` en lugar de `openwave-backend`; no se tocó para no ampliar el alcance (ver `CAMBIOS_SOLICITADOS`).
- **Riesgo residual de apagado forzado:** a los 2 s se cortan descargas/preparaciones activas; es el comportamiento buscado (el backend Python hacía lo mismo con uvicorn) y se pierde el trabajo en curso, que se reintenta al siguiente arranque.
- **`yt-dlp_linux` onefile** se autodescomprime en `/tmp` (glibc 2.17+): riesgo `noexec`/onedir ya documentado en `docs/linux.md` §14.
- **Legado Python:** `backend/` se conserva sin cambios y sus gates siguen en verde.

## 6. CAMBIOS_SOLICITADOS

1. **`scripts/measure-perf.ps1`:** actualizar el muestreo de CPU/RAM del backend de `python`/`python.exe` a `openwave-backend`/`openwave-backend.exe` (y, si aplica, `yt-dlp`/`qjs`/`ffmpeg` hijos) para que las mediciones de rendimiento de Windows reflejen el backend Rust actual. No modificado aquí por no ser bloqueante para la Ola D.
2. **`docs/linux.md` / CI (opcional):** el gate de packaging Linux (`verify-linux.sh` / job `build-linux.yml`) sigue pendiente de la decisión de la Ola C; no se añadió CI nuevo en esta rama.
