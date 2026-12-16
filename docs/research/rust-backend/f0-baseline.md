# F0 — Línea base del backend Python de OpenWave

- **Rama:** `rust-backend/p0-baseline`
- **Commit base:** `0e5680903da450fa5b085256a4d19ea8c9bde24e` (`docs(readme): mover los endpoints de la API a docs/api.md`)
- **Fecha de medición:** 2026-12-16
- **Equipo:** Linux x86_64, 12 CPU lógicas, 14 GiB de RAM, red con YouTube accesible por IPv6 (el backend mantiene su reintento a IPv4).
- **App analizada:** versión `1.4.0`; backend FastAPI + ytmusicapi + yt-dlp del repo; runtime empaquetado de `build/staging-linux` (Python 3.14.9, `yt-dlp` 2026.11.23, `ytmusicapi` 1.12.3, FastAPI 0.111.0, uvicorn 0.30.0) y ffmpeg estático `n8.1.3-39-g660b5aa7db`.

> **Aislamiento de la medición:** no se usó la base de datos de producción ni cookies del usuario. El backend se lanzó con `OPENWAVE_DATA_DIR` en `/tmp`, `HOME` vacío (para que los intentos de `cookiesfrombrowser` de yt-dlp fallen sin leer navegadores reales), puerto `18765` y sin añadir `cookies.txt`. Las descargas, el vídeo de prueba y los logs quedaron en `/tmp`.

## Resumen ejecutivo

| Métrica | Resultado (medido) |
| --- | --- |
| `/health` en frío (3 corridas, mediana) | **0,563 s** de pared (rango 0,533–0,572 s); 460 ms dentro del backend |
| `/health` en caliente (3 corridas, mediana) | **0,312 s** de pared (rango 0,303–0,331 s); 262 ms dentro del backend |
| Cierre ordenado (mediana) | **0,364 s** |
| RSS en reposo tras precarga/warmup | **90,8 MiB** (pico 93,4 MiB) |
| Pico RSS de la sesión funcional | **165,6 MiB** (tras preparar vídeo); 136,9 MiB en reposo con vídeo ya cargado |
| `/search` frío (mediana de 3 consultas) | **1,549 s**; acierto de caché 0,002 s |
| `/home/for-you` con historial (red) | **0,928 s**; caché 0,001 s |
| Primera muestra de audio (`/stream/play`, Range 0-) | **1,687 s** frío; **0,089 s** con URL caliente |
| Descarga MP3 192 kb/s de un clip de 19 s | **4,506 s** (SSE, ±0,5 s); MP3 de 475.666 B |
| Preparar vídeo (`oficial=0`, 19 s, 720p pedido → 240p real) | **13,518 s** (SSE, ±0,5 s); MP4 de 629.172 B |
| Payload staging Linux sin comprimir | runtime **242,50 MiB** + backend **0,74 MiB** + ffmpeg **167,26 MiB** = **410,50 MiB** |
| Artefactos locales actuales | `.deb` **220,27 MiB**, `.AppImage` **311,47 MiB**, `.pkg.tar.zst` **146,17 MiB**, MSI 1.3.2 **85,19 MiB** |
| Futuro estimado (Rust + yt-dlp standalone + ffmpeg actual) | **~212,5–221,5 MiB** de payload sin comprimir; ahorro **~46–48 %** |

## 1. Línea base del backend Python

### 1.1 Arranque, `/health`, cierre y RSS

Definiciones usadas:

- **Frío:** data dir nuevo, `HOME` limpio y caché de disco del payload descartada con `posix_fadvise(POSIX_FADV_DONTNEED)` sobre los 8.337 ficheros de `build/staging-linux` (sin necesitar `root` ni vaciar la caché global del sistema). Se midió la pared desde `Popen` hasta la primera respuesta HTTP 200 de `GET /health`.
- **Caliente:** proceso nuevo con el mismo data dir ya inicializado y sin descartar la caché de página del sistema.
- `uptime_ms` es el valor que devuelve `/health` y se mide desde el inicio de `main.py`; `pared` incluye el arranque del intérprete y la conexión HTTP.
- Las mediciones de arranque son 3 corridas por condición; las funcionales son una sesión limpia con datos públicos de prueba.

| Corrida | Pared hasta `/health` | `uptime_ms` | Cierre ordenado |
| --- | ---: | ---: | ---: |
| Frío 0 | 0,5628 s | 460 ms | 0,3642 s |
| Frío 1 | 0,5328 s | 446 ms | 0,3640 s |
| Frío 2 | 0,5722 s | 469 ms | 0,3141 s |
| **Frío (mediana)** | **0,5628 s** | **460 ms** | **0,3640 s** |
| Caliente 0 | 0,3120 s | 262 ms | 0,3139 s |
| Caliente 1 | 0,3314 s | 282 ms | 0,3642 s |
| Caliente 2 | 0,3030 s | 259 ms | 0,3642 s |
| **Caliente (mediana)** | **0,3120 s** | **262 ms** | **0,3642 s** |

En la sesión funcional (caché caliente) `/health` respondió en 0,2885 s con `uptime_ms=245`. El log confirma el camino crítico: `app importada en 227 ms`, `primer /health a los 246 ms del arranque`, `precarga de httpx/yt-dlp en 102 ms` y `warmup ✓ 20 trending songs cached` aproximadamente 3 s después (warmup en hilo daemon, no bloquea `/health`).

| Momento | VmRSS | VmHWM (pico hasta ese punto) | Hilos |
| --- | ---: | ---: | ---: |
| Justo tras `/health` (módulos perezosos sin cargar) | 68,2 MiB | 68,2 MiB | 6 |
| Reposo 4 s después (precarga + warmup terminados) | 90,8 MiB | 93,4 MiB | 2 |
| Tras 3 búsquedas + `/search/videos` | 104,7 MiB | 104,7 MiB | 3 |
| Tras secciones de home | 106,7 MiB | 111,3 MiB | 4 |
| Tras primera muestra de audio | 111,4 MiB | 113,2 MiB | 4 |
| Tras descarga MP3 | 113,9 MiB | 141,0 MiB | 6 |
| Tras preparar vídeo | 136,9 MiB | **165,6 MiB** | 7 |

### 1.2 Búsqueda, home y primera muestra de audio

Todas las cifras de red son de Python empaquetado con datos vacíos y sin cookies; la latencia de YouTube/red varía entre ejecuciones.

| Operación | HTTP | Tiempo | Resultado / notas |
| --- | ---: | ---: | --- |
| `GET /search?q=Daft Punk&limit=10` (frío) | 200 | 1,5108 s | 20 canciones, 4 artistas, 20 álbumes |
| `GET /search?q=Bad Bunny&limit=10` (frío) | 200 | 1,5494 s | 20 canciones, 13 artistas, 19 álbumes |
| `GET /search?q=The Beatles&limit=10` (frío) | 200 | 1,6304 s | 20 canciones, 13 artistas, 20 álbumes |
| **`/search` frío (mediana)** | — | **1,5494 s** | — |
| `GET /search` misma consulta (caché en memoria) | 200 | 0,0021 s | `api_cache` |
| `GET /search/videos?q=Daft Punk&limit=5` (frío) | 200 | 1,1863 s | 5 resultados, vía yt-dlp |
| `GET /home/quick-picks` (BD vacía) | 200 | 0,0014 s | 0 resultados, solo SQLite |
| `GET /home/for-you` (BD vacía) | 200 | 0,0011 s | 20 resultados; devolvió tendencias ya cacheadas por warmup |
| `GET /home/albums` (BD vacía) | 200 | 0,0007 s | 0 resultados |
| `GET /home/quick-picks` (3 canciones sembradas) | 200 | 0,0011 s | 3 resultados |
| `GET /home/for-you` (3 canciones sembradas, radio YTM) | 200 | 0,9282 s | 25 resultados; repetir en caché 0,0012 s |
| `GET /home/albums` (3 canciones sembradas, búsqueda YTM) | 200 | 0,4719 s | 20 resultados; repetir en caché 0,0006 s |
| `GET /trending?country=GT` | 200 | 0,0011 s | 20 resultados; ya cacheado por warmup |
| `GET /stream/play/jNQXAC9IVRw?quality=standard` con `Range: bytes=0-` (frío) | 206 | **1,6865 s** hasta cabeceras y primera lectura de 1.024 B | `audio/mp4`, `Content-Range: bytes 0-252181/252182`, `Accept-Ranges: bytes` |
| Mismo `/stream/play` (URL de audio cacheada en proceso) | 206 | **0,0888 s** | Mismo rango, 252.182 B totales |
| `GET /stream-url/jNQXAC9IVRw?quality=standard` tras calentar | 200 | 0,0022 s | Devuelve URL; ya estaba en caché |

Para la prueba de audio se usó el vídeo público corto `jNQXAC9IVRw` (~19 s). La primera llamada a `/stream/play` paga la extracción con yt-dlp (`tv_embedded`/default) y la sesión TLS impersonada; la segunda reutiliza la URL en caché. En condiciones normales la app pide el proxy `/stream/play` como primer intento, así que la cifra relevante de «primera muestra» es la fría.

### 1.3 Descarga MP3 y preparación de vídeo

Se usó el mismo vídeo público corto (`jNQXAC9IVRw`) con el endpoint de descarga en calidad `192` y `/video/prepare` con `oficial=0&max_alto=720` (para medir descarga + mux sin añadir la búsqueda del videoclip oficial ni la medición de desfase). Los tiempos se leen por SSE, que muestrea cada 0,5 s; por tanto hay una granularidad de ±0,5 s.

| Fase | Tiempo / valor | Detalle |
| --- | ---: | --- |
| `POST /download/jNQXAC9IVRw` | 0,0022 s | 200 `{"ok": true}`; el trabajo corre en hilo |
| Descarga: `downloading` → `converting` | 3,006 s | yt-dlp `bestaudio/best` |
| Conversión/guardado: `converting` → `saving` | 3,505 s | ffmpeg libmp3lame + portada/etiquetas |
| Fin: `saving` → `done` | **4,506 s** | Transición `done` observada por SSE |
| Salida MP3 | 475.666 B | 19,0 s, 192 kb/s nominal, 200.222 bit/s medido, portada JPEG 480×360 embebida; portada suelta 15.921 B |
| `POST /video/prepare/jNQXAC9IVRw?oficial=0&max_alto=720` | 0,0019 s | 200 `{"ok": true}` |
| Vídeo: `downloading` → `muxing` | 3,005 s | yt-dlp |
| Vídeo: `muxing` → `done` | **13,518 s** | `desfase: 0.0`; el primer intento `web_embedded` falló (`No video formats found!`) y se usó un fallback |
| Salida vídeo | 629.172 B | H.264 320×240 + AAC, 18,947 s, 265.648 bit/s; sidecar `medida=320x240` |

**Nota sobre el clip de prueba:** `jNQXAC9IVRw` es un clip público corto de baja resolución; no representa el tamaño/tiempo de un videoclip musical de 3–4 min a 1080p. En el log se ven varios intentos fallidos de clientes de YouTube y comprobaciones de cookies (fallidas porque `HOME` estaba vacío), lo que alarga el tiempo de preparación. La comparación entre Python y Rust debería repetirse con el mismo vídeo y la misma red.

## 2. Tamaños actuales

### 2.1 Staging Linux (`build/staging-linux`)

Los tamaños de ficheros regulares suman bytes aparentes; entre paréntesis, el tamaño en MiB. `du -sh` en este sistema reporta además bloques asignados, por eso el runtime aparece como 265 MiB asignados frente a 242,50 MiB de bytes de ficheros.

| Componente | Bytes (ficheros regulares) | MiB | MB decimal | Ficheros | Notas |
| --- | ---: | ---: | ---: | ---: | --- |
| `runtime/` | 254.266.915 B | **242,50 MiB** | 254,27 MB | 8.273 (+1.046 symlinks) | `du -sh` 265 MiB asignados; Python 3.14.9 |
| `backend/` | 779.215 B | **0,74 MiB** | 0,78 MB | 62 | 31 `.py` de producción (327.748 B) + `.pyc` compilado |
| `ffmpeg/` | 175.384.112 B | **167,26 MiB** | 175,38 MB | 1 | ffmpeg estático n8.1.3, GPL, stripped |
| **Total staging** | **430.430.306 B** | **410,50 MiB** | **430,43 MB** | **8.337** | Incluye `.ready` (64 B); `du -sh` 434 MiB asignados |

Desglose del runtime (bytes de ficheros):

| Parte | Bytes | MiB | Comentario |
| --- | ---: | ---: | --- |
| `bin/` | 78.585.839 B | 74,94 MiB | Incluye `python3.14` de 78.578.896 B; `python` y `python3` son symlinks |
| `lib/` | 173.249.879 B | 165,23 MiB | `libpython3.14.so.1.0` 32.249.744 B (30,76 MiB) + **site-packages 122.003.476 B (116,35 MiB)** |
| `share/` | 2.440.969 B | 2,33 MiB | `terminfo` 2,2 MiB entre otros |

Paquetes más pesados dentro de `site-packages`: `curl_cffi` 31,70 MB (30,2 MiB), `yt_dlp` 21,42 MB, `uvloop` 16,25 MB, `pygments` 8,99 MB, `pydantic_core` 5,09 MB, `pydantic` 4,00 MB, `yaml` 3,10 MB, `rich` 2,95 MB, `dnspython` 2,63 MB, `websockets` 1,73 MB, `httptools` 1,60 MB, `anyio` 1,44 MB. Las dependencias de CLI (`fastapi-cli`, `typer`, `rich`, `pygments`, etc.) están en el cierre transitivo de `requirements-runtime.txt`.

### 2.2 Artefactos locales disponibles

Los artefactos no están versionados en git; se midieron en la copia local del repo (no se modificaron). En Windows local solo hay un MSI de la versión **1.3.2**, dos versiones por detrás de `1.4.0`; no existe `build/staging` de Windows ni logs de `prepare-runtime.ps1` locales, por lo que **no hay desglose equivalente de runtime/backend/ffmpeg de Windows** verificable localmente. Sí se midió el tamaño del MSI y sus hashes.

| Artefacto | Versión / fecha | Tamaño | SHA-256 (prefijo o completo) |
| --- | --- | ---: | --- |
| `src-tauri/target/release/bundle/deb/OpenWave_1.4.0_amd64.deb` | 1.4.0, 2026-12-15 | 230.970.034 B (**220,27 MiB**) | `c7285a82292b94dd…` |
| `src-tauri/target/release/bundle/appimage/OpenWave_1.4.0_amd64.AppImage` | 1.4.0, 2026-12-15 | 326.603.968 B (**311,47 MiB**) | `1ceda81720a750bd…` |
| `packaging/arch/openwave-1.4.0-1-x86_64.pkg.tar.zst` | 1.4.0-1, 2026-12-15 | 153.273.257 B (**146,17 MiB**) | `0b58c79899a5df1c…` |
| `build/windows/OpenWave-1.3.2-x64-es-ES.msi` | 1.3.2, 2026-12-11 | 89.325.568 B (**85,19 MiB**) | `791d6445f8ad4710…` |
| `src-tauri/target/release/OpenWave` (binario Tauri, no instalador) | 1.4.0 | 24.846.792 B (23,70 MiB) sin strip; 17.113.920 B (16,32 MiB) con `strip --strip-unneeded` | — |

Referencia de compresión (no es el formato exacto de los instaladores): `tar | zstd -10` da runtime 69.879.072 B (27,5 % del bruto), backend 227.471 B y ffmpeg 61.455.278 B (35,0 % del bruto). En el `.deb` local, `data.tar` está comprimido con gzip y pesa 230.745.139 B para un árbol de datos de 638 MB.

### 2.3 Hallazgo de empaquetado: symlinks del runtime duplicados

El runtime del `.deb` y del `AppDir` **no conserva los enlaces simbólicos del staging**: Tauri copia los recursos resolviendo los symlinks como ficheros regulares. Medido en el `.deb` extraído local:

- Runtime empaquetado: **444.756.559 B en 9.318 ficheros regulares** (`du -sh` 446 MiB), frente a 254.266.915 B y 8.273 ficheros en staging.
- Incremento: **+190.489.644 B (+181,66 MiB)** por materializar los 1.046 symlinks del staging.
- Casos claros: `python3.14`, `python3` y `python` aparecen los tres como ficheros de 78.578.896 B; `libpython3.14.so.1.0` y `libpython3.14.so` aparecen dos veces de 32.249.744 B; además se duplican enlaces de `terminfo` y otros.
- El `OpenWave.AppDir` de la AppImage muestra el mismo runtime de 446 MiB (`du -sh`).

Esto infla los artefactos actuales (el `.deb` tiene 638 MB de datos sin comprimir) y es independiente de si se migra a Rust: si se mantuviera Python habría que preservar symlinks; con Rust + yt-dlp standalone se elimina el problema de raíz, pero conviene comprobar que el empaquetado futuro no dereferencie otros symlinks.

### 2.4 Hallazgo: recortar el intérprete Python no es trivial

El ejecutable `runtime/bin/python3.14` ocupa 78.578.896 B y `file` lo reporta con `debug_info, not stripped`; `libpython3.14.so.1.0` también aparece sin strip. Se probó en `/tmp` una copia con `strip --strip-unneeded` y con `strip --strip-debug`:

- `python3.14` baja de 78.578.896 B a ~29,66 MB (un 62 % menos), pero **queda roto**: el loader falla con `undefined symbol: , version` y avisos de `.dynstr`.
- `libpython3.14.so.1.0` no baja (el `strip` del sistema avisa `la sección asignada «.dynstr» no está en el segmento` y no la modifica).
- Es coherente con el escollo ya documentado en `CHANGELOG.md`/`docs/linux.md` para el `strip` de makepkg sobre python-build-standalone. No debe contarse el strip como ahorro disponible sin cambiar de estrategia de runtime.

## 3. Estimación del tamaño futuro: Rust + yt-dlp standalone + ffmpeg

**Qué es medición y qué es estimación**

- **Medido:** tamaños actuales de staging/runtime/backend/ffmpeg, runtime duplicado en `.deb`, tamaños de artefactos locales, tiempo/RSS/endpoints, tamaños de assets `yt-dlp_linux` y `yt-dlp.exe` publicados para la versión pineada (Content-Length del release oficial), y el tamaño del binario Tauri actual antes/después de strip.
- **Estimado:** tamaño del futuro binario Rust de backend (aún no existe), total futuro resultante, reducción de artefactos comprimidos y posible recorte de ffmpeg. No se ha compilado ningún prototipo Rust de backend para esta medición.

| Componente futuro | Base | Valor | ¿Medido o estimado? |
| --- | --- | ---: | --- |
| Binario Rust del backend | Referencia: binario Tauri actual 23,70 MiB sin strip / 16,32 MiB con strip; un backend HTTP/JSON+SQLite+yt-dlp en Rust suele ser menor | **6–15 MiB** (≈6–16 MB) | **Estimación** (referencia Tauri sí medida) |
| `yt-dlp` standalone Linux | Asset oficial `yt-dlp_linux` de la release `2026.11.23` (misma versión que `requirements-runtime.txt`), `Content-Length` | **41.184.064 B = 39,28 MiB** (41,18 MB) | **Medido** (tamaño publicado; no descargado/ejecutado) |
| `yt-dlp` standalone Windows (referencia) | Asset `yt-dlp.exe` de la misma release | 23.627.865 B = 22,53 MiB | **Medido** (tamaño publicado) |
| `ffmpeg` | Se asume el binario estático actual sin cambios | **175.384.112 B = 167,26 MiB** (175,38 MB) | **Medido** (actual); su continuidad es supuesto |
| **Payload futuro total** | 6–15 MiB + 39,28 + 167,26 MiB | **212,5–221,5 MiB** (**222,9–232,3 MB**) | **Estimación** con dos componentes medidos |
| **Ahorro frente a 410,50 MiB actuales** | Runtime + backend actuales (255,05 MB brutos) sustituidos por Rust + yt-dlp | **189,0–198,0 MiB** (**46–48 %**) | **Estimación** |

Desglose del cálculo: el staging actual sin comprimir son 410,50 MiB (242,50 runtime + 0,74 backend + 167,26 ffmpeg). La sustitución elimina 243,24 MiB de runtime Python/backend y añade entre 45,28 y 54,28 MiB (Rust 6–15 + yt-dlp 39,28), mientras ffmpeg se mantiene. Si el `yt-dlp_linux` final o el binario Rust tienen otro tamaño, el total se recalcula sumando sus bytes a `167,26 MiB`.

**Otras estimaciones, separadas de la tabla anterior:**

- **ffmpeg recortado:** el build estático actual pesa 167,26 MiB y será el componente dominante del payload futuro (~75–79 %). Un build solo con códecs/formatos que usa la app (MP3/AAC/Opus, H.264/AAC, MP4/WebM, PCM para desfase) podría quedar en **~40–60 MiB** (estimación, no medido). No se asume en el total principal.
- **Paquetes comprimidos:** como referencia medida, `zstd -10` comprime runtime a 69,88 MB, backend a 0,23 MB y ffmpeg a 61,46 MB. La reducción de artefactos comprimidos será menor que el 46–48 % del payload sin comprimir; orientativamente **~25–40 %** para `.deb`/AppImage/Arch si se eliminan también los symlinks duplicados actuales (estimación, no medida). No hay un MSI 1.4.0 local para estimar el efecto exacto en Windows.

**Requisito a tener en cuenta en el diseño futuro:** `yt-dlp` standalone no aporta el runtime JavaScript que resuelve los retos de firma (`nsig`/PO tokens) de YouTube. El backend actual pasa `js_runtimes = {deno, node, bun, quickjs}`; en Linux depende de que exista Node o Deno en el sistema (Arch lo declara en `optdepends('nodejs')`; el `.deb` no declara Node). Para mantener la calidad de vídeo actual habrá que declarar esa dependencia o empaquetar un runtime JS (su tamaño no se ha medido).

## 4. Comandos reproducibles

Las rutas asumen el repo en `/home/jharrys/Proyectos/OpenWave` y el staging ya preparado con `scripts/prepare-runtime.sh` (aquí se midió el staging existente; no se ejecutó `prepare-runtime.sh` para no tocar el árbol compartido).

### 4.1 Tamaños y artefactos

```bash
STAGE=/home/jharrys/Proyectos/OpenWave/build/staging-linux

# Bytes aparentes y asignados del staging
du -sb "$STAGE"/runtime "$STAGE"/backend "$STAGE"/ffmpeg
du -sh "$STAGE"/runtime "$STAGE"/backend "$STAGE"/ffmpeg "$STAGE"
find "$STAGE/runtime" -type f | wc -l
find "$STAGE/runtime" -type l | wc -l
find "$STAGE/runtime" -type f -printf '%s\n' | awk '{s+=$1} END{print "runtime", s}'
find "$STAGE/backend" -type f -printf '%s\n' | awk '{s+=$1} END{print "backend", s}'
stat -c '%s %n' "$STAGE/runtime/bin/python3.14" \
  "$STAGE/runtime/lib/libpython3.14.so.1.0" "$STAGE/ffmpeg/ffmpeg"

# Runtime tal como quedó empaquetado en el .deb (duplicación de symlinks)
DEB_DATA=/home/jharrys/Proyectos/OpenWave/src-tauri/target/release/bundle/deb/OpenWave_1.4.0_amd64/data
find "$DEB_DATA/usr/lib/OpenWave/runtime" -type f -printf '%s\n' | awk '{s+=$1} END{print "runtime empaquetado", s}'
ls -l "$DEB_DATA/usr/lib/OpenWave/runtime/bin"/python* \
      "$DEB_DATA/usr/lib/OpenWave/runtime/lib"/libpython*

# Artefactos locales
stat -c '%s %y %n' \
  /home/jharrys/Proyectos/OpenWave/src-tauri/target/release/bundle/deb/OpenWave_1.4.0_amd64.deb \
  /home/jharrys/Proyectos/OpenWave/src-tauri/target/release/bundle/appimage/OpenWave_1.4.0_amd64.AppImage \
  /home/jharrys/Proyectos/OpenWave/packaging/arch/openwave-1.4.0-1-x86_64.pkg.tar.zst \
  /home/jharrys/Proyectos/OpenWave/build/windows/OpenWave-1.3.2-x64-es-ES.msi

# Referencia de compresión zstd -10 (no es el formato exacto de los instaladores)
for part in runtime backend ffmpeg; do
  echo -n "$part "
  tar -C "$STAGE" -cf - "$part" | zstd -10 -T2 -q -c | wc -c
done

# Tamaño publicado del standalone de yt-dlp para la versión pineada
curl -sIL https://github.com/yt-dlp/yt-dlp/releases/download/2026.11.23/yt-dlp_linux \
  | grep -i '^content-length:'
```

### 4.2 Lanzar el backend empaquetado aislado y medir endpoints

Para que el backend use el intérprete y ffmpeg del staging, así como su layout de instalación, se lanza `main.py` con el Python del staging y `PATH` apuntando al staging. `HOME` se apunta a un directorio vacío para que `cookiesfrombrowser` no lea navegadores reales. El puerto `18765` evita chocar con una app abierta en `8765`.

```bash
STAGE=/home/jharrys/Proyectos/OpenWave/build/staging-linux
TMP=/tmp/openwave-p0a
rm -rf "$TMP"
mkdir -p "$TMP"/data "$TMP"/home "$TMP"/work
cd "$TMP/work"

# (Opcional, solo para corrida "fría": descartar páginas limpias del payload)
python3 - <<'PY'
import os
from pathlib import Path
root = Path("/home/jharrys/Proyectos/OpenWave/build/staging-linux")
for p in root.rglob("*"):
    if p.is_file() and not p.is_symlink():
        fd = os.open(p, os.O_RDONLY)
        try:
            os.posix_fadvise(fd, 0, 0, os.POSIX_FADV_DONTNEED)
        finally:
            os.close(fd)
PY

# Arrancar (medir T0 antes de este comando si se quiere tiempo pared)
T0=$(date +%s%N)
env -i HOME="$TMP/home" PATH="$STAGE/runtime/bin:$STAGE/ffmpeg:/usr/local/bin:/usr/bin:/bin" \
  OPENWAVE_DATA_DIR="$TMP/data" OPENWAVE_API_PORT=18765 OPENWAVE_APP_VERSION=1.4.0 \
  PYTHONDONTWRITEBYTECODE=1 PYTHONUNBUFFERED=1 \
  "$STAGE/runtime/bin/python3" "$STAGE/backend/main.py" >"$TMP/backend.log" 2>&1 &
PID=$!
# Esperar la primera respuesta 200 de /health
while ! curl -fsS http://127.0.0.1:18765/health; do sleep 0.01; done; echo
# Pared aproximada hasta /health (para la cifra exacta se usó un cliente
# Python que mide perf_counter desde Popen y reintenta cada 5 ms)
echo "T0=$T0"
curl -fsS http://127.0.0.1:18765/health; echo

# RSS/pico del proceso
awk '/VmRSS|VmHWM|Threads/{print}' /proc/$PID/status
```

Con el servidor anterior en marcha, las operaciones funcionales se reproducen así (para medir tiempos exactos se usó un `http.client` que cronometra cada petición; `curl -w` es suficiente para una comprobación manual):

```bash
# Búsqueda fría; repetir la misma URL para ver el acierto de caché
curl -sS -o /dev/null -w 'search %{http_code} %{time_total}s\n' \
  'http://127.0.0.1:18765/search?q=Daft%20Punk&limit=10'
curl -sS -o /dev/null -w 'search_videos %{http_code} %{time_total}s\n' \
  'http://127.0.0.1:18765/search/videos?q=Daft%20Punk&limit=5'

# Home local; con historial sembrado vía POST /history se observan los tiempos de red
curl -sS -o /dev/null -w 'quick_picks %{http_code} %{time_total}s\n' \
  'http://127.0.0.1:18765/home/quick-picks'
curl -sS -o /dev/null -w 'for_you %{http_code} %{time_total}s\n' \
  'http://127.0.0.1:18765/home/for-you'

# Primera muestra de audio: cabecera + primer byte en una lectura (proxy /stream/play)
curl -sS -D - -o /dev/null --max-time 30 -H 'Range: bytes=0-' \
  -w 'stream_play http=%{http_code} ttfb=%{time_starttransfer}s\n' \
  'http://127.0.0.1:18765/stream/play/jNQXAC9IVRw?quality=standard'

# Descarga MP3 192: POST y luego seguir el SSE hasta "done"
curl -sS -X POST -H 'Content-Type: application/json' \
  -d '{"title":"Me at the zoo","artist":"jawed","thumbnail":"https://i.ytimg.com/vi/jNQXAC9IVRw/hqdefault.jpg","duration":19,"quality":"192","year":"2005"}' \
  'http://127.0.0.1:18765/download/jNQXAC9IVRw'
curl -sS -N 'http://127.0.0.1:18765/download/progress/jNQXAC9IVRw'

# Preparar vídeo (sin videoclip oficial, tope 720p): POST y SSE hasta "done"
curl -sS -X POST 'http://127.0.0.1:18765/video/prepare/jNQXAC9IVRw?oficial=0&max_alto=720'
curl -sS -N 'http://127.0.0.1:18765/video/progress/jNQXAC9IVRw'

# Comprobar ficheros generados
find "$TMP/data" -maxdepth 3 -type f -printf '%s %p\n' | sort -nr | head -20
ffprobe -v error -show_entries format=duration,size,bit_rate \
  -show_entries stream=codec_name,codec_type,width,height -of json \
  "$TMP/data/downloads/jNQXAC9IVRw.mp3"
ffprobe -v error -show_entries format=duration,size,bit_rate \
  -show_entries stream=codec_name,codec_type,width,height -of json \
  "$TMP/data/video/jNQXAC9IVRw.mp4"

# Detener
kill "$PID"
```

Para el arranque en caliente se repite el lanzamiento con el mismo `$TMP/data` sin el bloque `posix_fadvise`. En la medición real se usó además `OPENWAVE_LIFECYCLE_STDIN=1` y se envió `shutdown` por stdin para medir el cierre ordenado (0,31–0,36 s); el script de medición de descarga/vídeo siguió el SSE leyendo las líneas `data:` con `http.client` y cronometrando desde antes del POST.

### 4.3 Comprobar que el strip de Python rompe (hallazgo)

```bash
STAGE=/home/jharrys/Proyectos/OpenWave/build/staging-linux
mkdir -p /tmp/openwave-p0a/strip-test/bin
cp "$STAGE/runtime/bin/python3.14" /tmp/openwave-p0a/strip-test/bin/python3.14
strip --strip-debug /tmp/openwave-p0a/strip-test/bin/python3.14 2>&1 || true
stat -c '%s %n' /tmp/openwave-p0a/strip-test/bin/python3.14
# Esperado: ~32,5 MB y ELF roto con ".dynstr"/"undefined symbol" al cargar;
# no aplicar al runtime real.
```

## 5. Limitaciones y hallazgos para decisiones de empaquetado

1. **El runtime Python domina el peso actual no-ffmpeg:** 242,50 MiB de 410,50 MiB del staging (59 %); `site-packages` aporta 116,35 MiB y el ejecutable Python 74,94 MiB. Sustituirlo por Rust + yt-dlp standalone deja el payload en ~212,5–221,5 MiB manteniendo ffmpeg tal cual, un ahorro estimado del 46–48 % sin comprimir.
2. **El `.deb`/AppImage actuales duplican el runtime:** los symlinks del staging se materializan como ficheros (+181,66 MiB en el `.deb`, runtime 424,15 MiB en ficheros regulares frente a 242,50 MiB en staging). El `.deb` local tiene 638 MB de datos sin comprimir y 220,27 MiB comprimidos con gzip. Conviene no heredar ese comportamiento en el empaquetado futuro y comprobar symlinks de otros recursos.
3. **ffmpeg será el componente dominante tras la migración:** 167,26 MiB actuales (41 % del staging). Reducirlo con un build acotado de códecs es una palanca de tamaño independiente; cualquier cifra de 40–60 MiB aquí es estimación y debe medirse con un build real antes de decidir.
4. **yt-dlp standalone es medible y predecible:** 39,28 MiB para `yt-dlp_linux` en la versión pineada (22,53 MiB `yt-dlp.exe`). No incluye el runtime JS necesario para resolver firmas de YouTube; la app hoy depende de Node/Deno del sistema y el `.deb` ni siquiera lo declara. Decidir entre depender del sistema o empaquetar un runtime JS antes de prometer paridad de resolución de vídeo.
5. **El strip del intérprete Python no es una optimización segura:** aunque reduce el ejecutable un 62 % en tamaño, lo deja inejecutable por la disposición `.dynstr` de python-build-standalone. La ruta de ahorro real es eliminar el intérprete, no recortarlo.
6. **Línea base de inicio:** `/health` en frío ~0,56 s y en caliente ~0,31 s; import de app ~227 ms; cierre ~0,36 s. Un backend Rust debería mejorar claramente estos valores, pero la comparación justa debe medir el mismo camino (arranque del proceso, bind, DB y `/health`), con la misma máquina y el mismo data dir.
7. **RSS:** el backend Python en reposo con warmup queda en ~91 MiB y alcanza un pico de ~166 MiB al preparar vídeo (yt-dlp/ffmpeg dentro del proceso Python y subprocesos). Las métricas de un backend Rust deben reportarse con el mismo muestreo de `/proc/<pid>/status` y, si hay sidecars, separando proceso principal y árbol de hijos.
8. **Los tiempos de red son variables:** búsquedas, home, audio, descarga y vídeo dependen de YouTube y de los clientes/fallbacks de yt-dlp. La medición documenta el entorno, el clip público usado, la ausencia de cookies y el método exacto; para comparativas repetir varias corridas y usar el mismo clip.
9. **Windows:** localmente solo hay MSI 1.3.2 (85,19 MiB) y no existen staging ni logs de runtime de Windows en este repo; no se ha inventado un desglose equivalente. Antes de cerrar decisiones de empaquetado multi-SO conviene repetir esta medición en la copia Windows con `prepare-runtime.ps1` y el MSI 1.4.0.
10. **Sin cambios colaterales:** esta investigación no tocó `src/`, `scripts/`, `packaging/`, versiones ni datos de producción; solo se creó este documento en la rama `rust-backend/p0-baseline`. Los logs temporales y el vídeo/MP3 de prueba quedaron en `/tmp`.
