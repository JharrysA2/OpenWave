# P0C — Investigación de `yt-dlp`, `ffmpeg` y streaming para el backend Rust

- **Fase:** P0C (investigación del backend Rust)
- **Rama:** `rust-backend/p0-ytdlp`
- **Base:** `0e5680903da450fa5b085256a4d19ea8c9bde24e`
- **Fecha de pruebas:** 2026-12-16 (UTC)
- **Alcance:** binarios oficiales de `yt-dlp` 2026.11.23, extracción/descarga,
  cookies e impersonación, `yt-dlp-ejs`/retos n-sig, compatibilidad glibc,
  reemplazo de `curl_cffi` para streaming y encapsulación de `yt-dlp`/`ffmpeg`
  como procesos externos desde Rust.
- **Privacidad:** no se usaron cookies reales ni datos de cuenta. Las pruebas de
  cookies usaron un `cookies.txt` sintético con una única cookie inocua
  (`PREF=f6=40000000`). No se incluyen URLs firmadas de `googlevideo` ni
  cookies de sesión.

Entorno de pruebas: Arch Linux x86_64, kernel 7.3.6-17-omarchy, glibc 2.44,
Python 3.14.10, Node 22.24.0, ffmpeg 9.1, curl 8.23.0, cargo/rustc 1.100.1.
Los prototipos y descargas se hicieron en `/tmp/opencode/p0c-ytdlp`; no se
añadieron al repositorio.

## Resumen ejecutivo

1. **Binarios oficiales:** para 2026.11.23, el standalone de Windows x64 es
   `yt-dlp.exe` (23.627.865 bytes) y el de Linux x86_64 glibc es
   `yt-dlp_linux` (41.184.064 bytes). Ambos hashes coinciden con
   `SHA2-256SUMS` y con el digest de la API de GitHub.
2. **Extracción:** `yt-dlp_linux` 2026.11.23 extrae correctamente 251, 140, 18
   y `bestaudio` (251) en los vídeos de prueba cuando hay un runtime JS
   habilitado. Sin runtime JS emite un aviso de deprecación; 251/140/`bestaudio`
   siguieron funcionando en las pruebas, pero `-f 18` falló con
   `Requested format is not available`.
3. **Clientes obsoletos en el backend Python actual:** forzar
   `youtube:player_client=tv_embedded` produce
   `Skipping unsupported client "tv_embedded"` y el cliente `android` falla con
   el experimento SABR-only (`No video formats found`). El backend Rust no debe
   portar esos overrides; debe dejar los clientes por defecto de `yt-dlp` y
   aportar un runtime JS.
4. **MP3/ffmpeg:** `yt-dlp` descargó 251 (webm/opus) y ffmpeg 9.1 lo convirtió
   a MP3 192 kb/s con `libmp3lame` correctamente (ffprobe: MP3 48 kHz estéreo,
   19,006 s). `yt-dlp` standalone **no** incluye ffmpeg: hay que seguir
   empaquetándolo aparte.
5. **Cookies e impersonación:** `--cookies <fichero Netscape>` y
   `--impersonate chrome` funcionan con el standalone; este trae
   `curl_cffi 0.17.0` y `yt_dlp_ejs 0.8.0` integrados. `--cookies` reescribe el
   fichero y, si la ruta no existe, la crea con permisos de umask (0644 en la
   prueba): el wrapper Rust debe validar existencia y permisos.
6. **EJS/n-sig:** los retos se resuelven con el runtime externo que se le pase
   (`[jsc:node] Solving JS challenges using node`). Funcionaron Deno 2.9.9,
   Node 22.24.0, QuickJS-ng 0.18.0 y Bun 1.3.14 (Bun emite aviso de deprecación;
   Bun 1.4.5 emite aviso de versión no soportada). Se recomienda empaquetar
   QuickJS-ng (2,5 MB en Linux, 1,9 MB en Windows) y pasar
   `--js-runtimes quickjs:<ruta>`, con fallback a Node/Deno del sistema.
7. **glibc:** `yt-dlp_linux` declara glibc 2.17+; el ELF y las librerías
   empaquetadas extraídas confirman un máximo de símbolos `GLIBC_2.17`. Encaja
   con el objetivo Ubuntu 22.04 del `.deb`/AppImage (glibc 2.35) y con Arch
   (probado en glibc 2.44). Para musl/Alpine existe `yt-dlp_musllinux`.
8. **Streaming:** un cliente Rust estándar `reqwest 0.13.5` (features por
   defecto, rustls) obtiene **206 + Content-Range** para 251, 140, 18 y
   `bestaudio`, incluyendo rangos medios de 1 MB y 3 MB en un vídeo de 3,4 MB,
   con y sin cabeceras de `yt-dlp`, y en HTTP/1.1. No hace falta `curl_cffi`
   para el streaming actual. Se recomienda `reqwest` como cliente principal y
   `yt-dlp -o -` como fallback probado.
9. **Encapsulación:** procesos externos con argumentos vectoriales (sin shell),
   binarios pineados por SHA-256 en el bundle, `--ignore-config`,
   `--no-playlist`, `--cache-dir` en datos de la app, `--js-runtimes` explícito,
   salida JSON (`-J`) parseada con `serde`, stderr acotado, timeouts,
   cancelación por grupo de procesos/Job Object, y `.part` → rename atómico
   para MP3 y audio de baja calidad.

---

## 1. Binarios standalone oficiales de `yt-dlp` 2026.11.23

Release oficial:
`https://github.com/yt-dlp/yt-dlp/releases/tag/2026.11.23`

### 1.1 Assets principales verificados

| Plataforma | Asset | URL | Tamaño (bytes) | SHA-256 |
|---|---|---|---:|---|
| Windows x64 (Win10+) | `yt-dlp.exe` | https://github.com/yt-dlp/yt-dlp/releases/download/2026.11.23/yt-dlp.exe | 23.627.865 | `622ed48023cac1daa52a3bf3a6ac38f03514de214b5f0fa069389fd0f6d17e5c` |
| Linux x86_64 glibc 2.17+ standalone | `yt-dlp_linux` | https://github.com/yt-dlp/yt-dlp/releases/download/2026.11.23/yt-dlp_linux | 41.184.064 | `249ddb058234276bc449b9cd9492aad9f133bda5923c61a9e39983ae114ef17d` |

Comprobaciones realizadas:

- `sha256sum -c` contra `SHA2-256SUMS` del release: ambos assets
  **coinciden**.
- El digest `sha256:` de la API de GitHub para cada asset coincide con el hash
  calculado localmente.
- `file`:
  - `yt-dlp.exe`: PE32+ executable (console) x86-64, Windows.
  - `yt-dlp_linux`: ELF 64-bit LSB executable, x86-64, dinámico, interpreter
    `/lib64/ld-linux-x86-64.so.2`, stripped.
- `yt-dlp_linux --version` → `2026.11.23`.

`SHA2-256SUMS` oficial: 1.595 bytes, SHA-256
`40cbeef6bd7c0377479fe87e41add10488a511a1001519b7d4ba2ff67fba618c`.

### 1.2 Otras variantes oficiales del mismo release (contexto)

| Asset | Tamaño | SHA-256 | Nota |
|---|---:|---|---|
| `yt-dlp` | 3.073.120 | `e8665ed64d6b9172773e812f891fb707a0cb1ee8d9ef4fc1acb00cabee4c5256` | Zipimport Unix; **requiere Python** (el wheel 2026.11.23 declara Python >=3.11). Recomendado por upstream en Linux/BSD si hay Python. |
| `yt-dlp_linux.zip` | 41.243.981 | `cc4a3aa98fb438a1dac04a6fb006fe57acbeed00fc12db9ec84e3036dbbe6ccb` | Distribución onedir sin auto-update; contiene `yt-dlp_linux` + `_internal/` (98.872.844 bytes descomprimida). |
| `yt-dlp_musllinux` | 41.238.000 | `2c8e854c85f713bee8fa654ba40f39952f0885d9581b90fe7c911ffa56ee2366` | Linux x86_64 musl 1.2+ para Alpine/musl. |

Para el backend Rust, `yt-dlp.exe` + `yt-dlp_linux` son los binarios
standalone recomendados: no necesitan Python instalado ni entorno virtual. La
variante `yt-dlp_linux.zip` (onedir) es una alternativa razonable para
empaquetar en `.deb`/AppImage/Arch si se quiere evitar la extracción temporal de
PyInstaller onefile; no se usó en las pruebas funcionales.

### 1.3 Licencia

El README oficial de 2026.11.23 indica que los ejecutables PyInstaller incluyen
código GPLv3+ y el conjunto se distribuye bajo GPLv3+; el zipimport Unix y el
tarball incluyen componentes ISC/MIT. `yt-dlp_linux` extrae
`THIRD_PARTY_LICENSES.txt`; hay que incluir las licencias correspondientes en
los paquetes de OpenWave (el proyecto es GPL-3.0-or-later).

---

## 2. Pruebas de `yt-dlp` 2026.11.23

### 2.0 Aislamiento de configuración

El host de pruebas tenía `/etc/yt-dlp.conf` con `--js-runtimes node`. Para que
los resultados fueran reproducibles y no dependieran de la máquina se ejecutó
siempre `--ignore-config` (los tests sin runtime usaron además
`--no-js-runtimes`). **Recomendación fuerte para Rust:** pasar
`--ignore-config` siempre; el backend no debe heredar configuraciones de
usuario/sistema que cambien formatos o clientes.

Vídeos públicos usados: `jNQXAC9IVRw` («Me at the zoo», 19 s) y
`dQw4w9WgXcQ` (vídeo musical de prueba con formatos de mayor tamaño).

### 2.1 Extracción de formatos 251 / 140 / 18 / bestaudio

Comando base:

```bash
Y=/tmp/p0c/yt-dlp_linux
V=https://www.youtube.com/watch?v=jNQXAC9IVRw
$Y --ignore-config --cache-dir /tmp/p0c/cache --js-runtimes node \
  --simulate --skip-download -f 251 \
  --print 'fmt=%(format_id)s|ext=%(ext)s|acodec=%(acodec)s|abr=%(abr)s|proto=%(protocol)s' \
  "$V"
```

Resultados en `jNQXAC9IVRw` (`--js-runtimes node`, caché limpia):

| `-f` | Resultado | Formato elegido | Detalle |
|---|---|---|---|
| `251` | OK | 251 | webm / opus, abr 106,064 kb/s, https |
| `140` | OK | 140 | m4a / mp4a.40.2, abr 129,796 kb/s, https |
| `18` | OK | 18 | mp4 muxed / mp4a.40.2, tamaño ~635 KB, https |
| `bestaudio` | OK | 251 | selecciona el mejor audio-only |
| `bestaudio/best` | OK | 251 | ídem |
| `251/140/18/bestaudio` | OK | 251 | escalera de calidad de OpenWave |

En `dQw4w9WgXcQ`, con `--js-runtimes node`:

- 251: webm/opus, 128,93 kb/s, ~3.433.755 bytes.
- 140: m4a/mp4a.40.2, 129,502 kb/s, ~3.449.447 bytes.
- 18: mp4 muxed, ~11.829.048 bytes.
- `bestaudio` y `251/140/18/bestaudio`: seleccionan 251.

**Sin runtime JS (`--no-js-runtimes`)** el comportamiento observado fue:

- Aviso de `yt-dlp`:
  `No supported JavaScript runtime could be found... YouTube extraction without a JS runtime has been deprecated, and some formats may be missing.`
- En `jNQXAC9IVRw`: 251, 140 y `bestaudio` (251) funcionaron; `-f 18` falló
  con `Requested format is not available`.
- En `dQw4w9WgXcQ`: 251 y 140 funcionaron; `-f 18` falló con el mismo error.
- Con runtimes JS (Deno/Node/Bun/QuickJS) `-f 18` pasó en ambos vídeos y los
  logs mostraron la resolución del reto n-sig.

**Clientes explícitos (compatibilidad con el backend Python actual):**

| `--extractor-args` | Resultado en 2026.11.23 |
|---|---|
| `youtube:player_client=android` | Falla: formatos https omitidos por SABR-only; `No video formats found` |
| `youtube:player_client=tv_embedded` | Aviso `Skipping unsupported client "tv_embedded"`; se ignora y se usan los clientes por defecto |
| `youtube:player_client=web` | Falla: SABR/PO token; `No video formats found` |
| `youtube:player_client=ios` | Falla: formatos https omitidos; `No video formats found` |
| `youtube:player_client=tv` | Falla: `UNPLAYABLE` / página recargada |
| `youtube:player_client=visionos` | Funciona (extracción de 251/140) |
| Clientes por defecto (`--ignore-config`) | Funcionan con runtime JS; logs usan `tv_samsung`/`visionos` |

Conclusión para la implementación Rust: **no copiar los `player_client`
forzados del backend Python** (`tv_embedded`/`android`). Dejar los clientes por
defecto, habilitar un runtime JS y mantener la escalera de formatos.

### 2.2 Descarga de audio y conversión a MP3 con ffmpeg

Prueba realizada:

```bash
$Y --ignore-config --cache-dir /tmp/p0c/cache --js-runtimes node \
  -f bestaudio --no-playlist \
  -o '/tmp/p0c/out/audio/%(id)s.%(ext)s' \
  'https://www.youtube.com/watch?v=jNQXAC9IVRw'

ffmpeg -y -i /tmp/p0c/out/audio/jNQXAC9IVRw.webm \
  -vn -acodec libmp3lame -b:a 192k \
  -metadata 'title=Me at the zoo' -metadata 'artist=jawed' \
  -f mp3 /tmp/p0c/out/mp3/jNQXAC9IVRw.mp3
```

Resultado:

- `yt-dlp` descargó formato **251** (`webm/opus`, 252.182 bytes).
- ffmpeg 9.1 convirtió correctamente (salida `libmp3lame`); MP3 resultante de
  **457.431 bytes**.
- `ffprobe` sobre el MP3: `codec_name=mp3`, `codec_type=audio`,
  `sample_rate=48000`, `channels=2`, `duration=19.005542`, `format_name=mp3`,
  `bit_rate=192546`.
- El verbose de `yt-dlp` muestra `exe versions: ffmpeg 9.1 (setts), ffprobe 9.1`
  tomados del PATH: el binario standalone **no trae ffmpeg**. Hay que seguir
  empaquetando ffmpeg (como ya hacen los scripts de staging actuales) y pasarlo
  al wrapper tanto para postprocesado propio como con `--ffmpeg-location`.

### 2.3 Cookies y `--impersonate chrome`

Se creó un `cookies.txt` Netscape sintético (sin sesión, sin datos privados):

```text
# Netscape HTTP Cookie File
# Archivo de prueba con una cookie sintetica sin valor de sesion.
.youtube.com	TRUE	/	TRUE	2147483647	PREF	f6=40000000
```

Comando de prueba:

```bash
$Y --ignore-config --cache-dir /tmp/p0c/cache --js-runtimes node \
  --cookies /tmp/p0c/dummy-cookies.txt --impersonate chrome:windows-10 \
  --simulate --skip-download -f 18 \
  --print 'fmt=%(format_id)s|ext=%(ext)s|proto=%(protocol)s' \
  'https://www.youtube.com/watch?v=jNQXAC9IVRw'
```

Resultado: `fmt=18|ext=mp4|proto=https`, rc=0. Con `--print-traffic` se
observó la petición inicial a YouTube con
`user-agent: Mozilla/5.0 (Windows NT 10.0; Win64; x64) ... Chrome/152.0.0.0 ...`
y el `Cookie: PREF=f6=40000000...` aplicado, confirmando que ambos flags son
efectivos.

Otros hallazgos:

- `--list-impersonate-targets` lista múltiples perfiles Chrome/Edge/Firefox/
  Safari con `Source = curl_cffi`; `--impersonate chrome` y
  `--impersonate chrome:windows-10` se aceptan sin error.
- El verbose de `yt-dlp_linux` muestra:
  `Optional libraries: ... curl_cffi-0.17.0 ... yt_dlp_ejs-0.8.0`.
  El standalone **sí** trae `curl_cffi`; el wheel PyPI de `yt-dlp` lo declara
  como extra `curl-cffi` (no en `default`), y `yt-dlp-ejs` como parte de
  `default`.
- **Gotcha de cookies:** `--cookies` con una ruta inexistente **no falla**: en
  la prueba creó el fichero (permisos 0644 según umask) y lo rellenó con
  cookies de la respuesta de YouTube. Además, `--cookies` reescribió el
  `cookies.txt` sintético añadiendo cookies de la sesión anónima de YouTube
  (el fichero pasó de 3 a 11 líneas; la cookie `PREF` se conservó).
  El wrapper Rust debe comprobar que el fichero existe antes de pasarlo, crear
  copias/ficheros con permisos `0600` si no quiere que yt-dlp modifique el
  original, y no registrar nunca su contenido ni valores de cabeceras.
- No se probaron cookies reales de cuenta (privacidad); la compatibilidad de
  `--cookies` con Netscape y la extracción con sesión anónima está verificada.

### 2.4 `yt-dlp-ejs`, retos n-sig y runtimes JS (Deno/Node/Bun/QuickJS)

Evidencia del standalone 2026.11.23:

- `--verbose` muestra `Optional libraries: ... yt_dlp_ejs-0.8.0` y
  `Request Handlers: urllib, requests, websockets, curl_cffi`.
- Con Node: `[youtube] [jsc:node] Solving JS challenges using node`,
  `Using challenge solver lib script v0.8.0 (source: python package, variant:
  minified)` y `Using challenge solver core script v0.8.0 ...`.
- Sin runtime: aviso de deprecación y formatos pueden faltar (en las pruebas
  `-f 18` falló).
- `--help` documenta `--js-runtimes RUNTIME[:PATH]` y `--no-js-runtimes`;
  prioridad oficial: `deno` > `node` > `quickjs` > `bun`; **solo `deno` está
  habilitado por defecto**. `--remote-components` no es necesario si se usa
  el ejecutable oficial o está instalado `yt-dlp-ejs` (el standalone lo lleva
  integrado; por defecto no se permiten componentes remotos).
- En el wheel de `yt-dlp` 2026.11.23, `yt-dlp-ejs==0.8.0` pertenece al extra
  `default`, y `deno>=2.9.8` al extra `deno`. El proyecto ya pinea
  `yt-dlp-ejs==0.8.0` en `backend/requirements-runtime.txt`.
- Versiones mínimas observadas en `yt_dlp/utils/_jsruntime.py` del wheel
  2026.11.23: Deno 2.3.0, Node 22.0.0, Bun 1.2.11, QuickJS
  >= 2023-12-09 (QuickJS-ng cualquier versión > 0).

Matriz probada con `yt-dlp_linux 2026.11.23` y caché limpia
(`--ignore-config`; `-f 18` en `dQw4w9WgXcQ` como caso que exige resolver el
reto):

| Runtime | Versión probada | `-f 18` | Evidencia |
|---|---|---:|---|
| Ninguno (`--no-js-runtimes`) | — | **Falla** | Aviso de deprecación; `Requested format is not available` |
| Deno | 2.9.9 | OK | `[jsc:deno] Solving JS challenges using deno` |
| Node | 22.24.0 | OK | `[jsc:node] Solving JS challenges using node` |
| QuickJS-ng (`qjs`) | 0.18.0 | OK | `[jsc:quickjs] Solving JS challenges using quickjs` |
| Bun | 1.3.14 | OK (con aviso) | `bun support has been deprecated`; funciona |
| Bun | 1.4.5 | OK (con aviso) | Aviso de versión no soportada: `1.3.14 is the last supported bun version` |

Recomendación: empaquetar **QuickJS-ng** (MIT) como runtime por defecto y
pasarlo explícitamente con
`--js-runtimes quickjs:<ruta_al_qjs>`. Es el runtime más ligero de los
probados: en el release oficial QuickJS-ng v0.18.0, `qjs-linux-x86_64` ocupa
2.534.024 bytes (SHA-256 `85ded23b9fabe8c1644fc40a8d2bbdd71157affcbd807359c618cc717ee24d7d`)
y `qjs-windows-x86_64.exe` 1.873.152 bytes (SHA-256
`ff03398d74ea6e6bd3a8e58058f7003225abcac229d7d57775b7aaae812a49c7`). Como
alternativa/fallback pueden habilitarse `--js-runtimes node` o
`--js-runtimes deno` si están en el sistema; Bun no se recomienda (deprecado y
con versión máxima soportada).

### 2.5 Compatibilidad glibc Linux (`.deb` / AppImage / Arch)

Evidencia:

- README oficial de 2026.11.23:
  `yt-dlp_linux`: **Linux (glibc 2.17+) standalone x86_64 binary**.
  `yt-dlp_musllinux`: Linux (musl 1.2+) standalone x86_64.
- `yt-dlp_linux` en la prueba: ELF 64-bit LSB x86-64, dinámico, stripped;
  `ldd` solo requiere `libdl.so.2`, `libz.so.1`, `libpthread.so.0`, `libc.so.6`
  y el loader `/lib64/ld-linux-x86-64.so.2`.
- Símbolos del bootloader: máximo `GLIBC_2.14`. Se extrajo el archivo
  PyInstaller con `pyinstxtractor` y se revisaron las librerías empaquetadas
  (`libpython3.14.so.1.0`, `libssl.so.3`, `libcrypto.so.3`, `liblzma.so.5`,
  etc.): el **máximo global es `GLIBC_2.17`** (lo exigen `libpython`, OpenSSL
  y `liblzma`; el resto ≤ 2.17). Coincide con la declaración del README.
- Ejecución real en Arch Linux con glibc 2.44: `--version`, `-F`,
  extracción, descarga y `--impersonate` funcionaron.
- El proyecto declara empaquetado Linux sobre Ubuntu 22.04 (glibc 2.35) en
  `docs/linux.md`; 2.17+ es compatible de sobra con ese `.deb`/AppImage y con
  Arch. No se ejecutó en una máquina con glibc 2.17 real: la compatibilidad se
  verificó por símbolos + declaración oficial, no por ejecución en esa base.
- La variante onefile de `yt-dlp_linux` se autodescomprime en tiempo de
  ejecución (~120 MB extraídos observados con el extractor) y puede sufrir si
  `/tmp` está montado `noexec`. Si eso importa en `.deb`/AppImage/Arch,
  `yt-dlp_linux.zip` (onedir, ~98,9 MB de contenido) evita esa extracción
  temporal; también está `yt-dlp_musllinux` para sistemas musl.

---

## 3. Reemplazo de `curl_cffi` para el streaming

Motivación: el backend Python actual usa `curl_cffi==0.15.0` con
`AsyncSession(impersonate="chrome")` en `backend/streaming.py` para reenviar
rangos a `googlevideo` y evitar 403. El objetivo es comprobar si el cliente
Rust estándar (`reqwest`) sirve para los formatos actuales.

### 3.1 Prototipo y método

Prototipo en `/tmp/opencode/p0c-ytdlp/rust-probe`:

- `reqwest 0.13.5` con features por defecto + `stream`; el árbol de
  dependencias compilado incluyó `rustls-webpki`/`hyper-rustls`/`h2` (TLS
  rustls por defecto en esta versión), `tokio 1.54.2`, `futures-util 0.3`.
- Cliente que hace `GET` con `Range` opcional, cabeceras `--header` opcionales,
  opción `--http1` y lee hasta `max_bytes` del stream sin bufferizar todo el
  cuerpo; imprime estado HTTP, versión, `Content-Range`, `Content-Length`,
  `Accept-Ranges`, bytes leídos y `Server`.
- URLs extraídas con `yt-dlp_linux 2026.11.23` (`--ignore-config
  --js-runtimes node -f <formato> --dump-single-json`) y cabeceras
  `http_headers` de la info JSON de cada formato. Las URLs no se guardan en
  este informe.

### 3.2 Resultados con `reqwest` (cliente Rust estándar)

Vídeo `jNQXAC9IVRw`, formato y rango `bytes=0-65535` o medio
`bytes=100000-165535`; cabeceras de `yt-dlp` salvo indicación `sin cabeceras`
(se omite pasar `http_headers`):

| Formato | Petición | Estado | Versión | `Content-Range` | Bytes leídos |
|---|---|---|---:|---|---:|
| 251 | `0-65535`, con cabeceras | 206 | HTTP/1.1 | `bytes 0-65535/252182` | 65.536 |
| 251 | `100000-165535`, con cabeceras | 206 | HTTP/1.1 | `bytes 100000-165535/252182` | 65.536 |
| 251 | `0-65535`, sin cabeceras | 206 | HTTP/1.1 | `bytes 0-65535/252182` | 65.536 |
| 251 | `0-65535`, `--http1` | 206 | HTTP/1.1 | `bytes 0-65535/252182` | 65.536 |
| 140 | `0-65535`, con cabeceras | 206 | HTTP/1.1 | `bytes 0-65535/309288` | 65.536 |
| 140 | `100000-165535`, con cabeceras | 206 | HTTP/1.1 | `bytes 100000-165535/309288` | 65.536 |
| 140 | `0-65535`, sin cabeceras | 206 | HTTP/1.1 | `bytes 0-65535/309288` | 65.536 |
| 18 | `0-65535`, con cabeceras | 206 | HTTP/1.1 | `bytes 0-65535/629172` | 65.536 |
| 18 | `100000-165535`, con cabeceras | 206 | HTTP/1.1 | `bytes 100000-165535/629172` | 65.536 |
| 18 | `0-65535`, sin cabeceras | 206 | HTTP/1.1 | `bytes 0-65535/629172` | 65.536 |
| `bestaudio` (251) | `0-65535`, con cabeceras | 206 | HTTP/1.1 | `bytes 0-65535/252182` | 65.536 |

En todos los casos `Accept-Ranges: bytes`, `Server: gvs 1.0` y el cuerpo
entregó bytes reales (`first_byte` presente). El servidor negoció HTTP/1.1 en
estas pruebas.

Vídeo `dQw4w9WgXcQ` (rangos más allá de 1 MB para descartar la limitación
histórica de rangos de audio-only):

| Formato | Total | Rangos pedidos | Resultado |
|---|---:|---|---|
| 251 | 3.433.755 | `0-65535`, `1000000-1065535`, `3000000-3065535` | Todos 206; `Content-Range` exacto; 65.536 bytes |
| 140 | 3.449.447 | `0-65535`, `1000000-1065535`, `3000000-3065535` | Todos 206; `Content-Range` exacto; 65.536 bytes |
| 18 | 11.829.048 | `0-65535`, `1000000-1065535`, `3000000-3065535` | Todos 206; `Content-Range` exacto; 65.536 bytes |
| 251 | 3.433.755 | Sin `Range` (lectura de 64 KiB y corte) | 200; `Content-Length: 3433755`; `Accept-Ranges: bytes` |

### 3.3 Comparativa con curl estándar y fallback `yt-dlp -o -`

- `curl 8.23.0` (OpenSSL 4.1.1) con las mismas cabeceras y
  `-r 1000000-1065535` obtuvo 206 + `Content-Range` exacto + 65.536 bytes para
  251, 140 y 18, tanto con `--http2` como con `--http1.1` (el servidor negoció
  HTTP/1.1). Es decir, tampoco `curl` estándar necesitó impersonación TLS.
- Fallback de streaming con `yt-dlp_linux --quiet --no-warnings -o -`:
  - `-f 251`: stdout = **3.433.755 bytes** (coincide con el total).
  - `-f 18`: stdout = **11.829.048 bytes** (coincide con el total).
  - Funciona como último recurso, pero no permite seek/Range honesto; el
    backend debe anunciar `Accept-Ranges: none` en ese camino.

### 3.4 Conclusión y alternativas

**`reqwest` estándar sirve** para los formatos actuales (251, 140, 18 y
`bestaudio`) y soporta rangos medios/más allá de 1 MB con 206. No se necesita
`curl_cffi` para el streaming en Rust; se puede eliminar esa dependencia del
backend Rust y usar `reqwest` como cliente principal, reenviando exactamente el
`Range` del navegador y las cabeceras de `yt-dlp`. Se recomienda:

- Cachear la URL extraída (con TTL/refresco) y, ante 401/403/404/410,
  invalidarla, reextraer con `yt-dlp` y reintentar una vez.
- Usar las `http_headers` devueltas por `yt-dlp` (aunque las pruebas sin
  cabeceras también pasaron, incluirlas es lo correcto y resistente a cambios).
- Mantener `yt-dlp -o -` como fallback si la extracción falla o si un futuro
  cambio de YouTube vuelve a exigir otro fingerprint; ya está probado y no
  añade dependencias nativas.
- Si en el futuro `reqwest` recibiera 403 por TLS fingerprint, las alternativas
  a evaluar serían `wreq` 0.16.5 (cliente Rust «privacy-aware» con
  impersonación, crate publicado; no fue necesario probarlo ahora),
  `libcurl-impersonate` o directamente el fallback `yt-dlp`. No hay evidencia
  actual que justifique añadir estas dependencias.

---

## 4. Encapsulación recomendada de `yt-dlp` y `ffmpeg` desde Rust

### 4.1 Principios

- Tratar `yt-dlp` y `ffmpeg` como **procesos externos pineados** (standalone
  oficiales), no embeber Python ni enlazar `yt-dlp` como biblioteca.
- Ejecutar siempre con `std::process::Command`/`tokio::process::Command` y
  argumentos vectoriales; **nunca** construir una línea de shell.
- Resolver rutas en orden: bundle de la app (`resources/` o equivalente del
  instalador) → PATH solo en desarrollo → error claro. Verificar versión y, en
  build/empaquetado, SHA-256 del binario contra un manifiesto; no invocar `-U`
  ni permitir auto-update silencioso.
- Aislar la configuración: `--ignore-config`, `--no-playlist` (salvo selección
  explícita de playlist), `--cache-dir <data_dir>/yt-dlp-cache` (nunca
  `~/.cache/yt-dlp`), y `--js-runtimes` explícito.
- Limitar concurrencia (por ejemplo, semáforo para transcodificación y para
  extracciones), aplicar timeouts y cancelación; registrar stderr acotado y
  **sanitizado** (sin URLs firmadas, cookies ni tokens).

### 4.2 Contrato de procesos y ciclo de vida

- En Unix: crear el hijo en su propio grupo (`process_group(0)`) y, al
  cancelar/cerrar, enviar SIGTERM/SIGKILL al grupo (`kill(-pgid, ...)`) para no
  dejar vivos `ffmpeg`, `qjs`/Node u otros nietos que lance `yt-dlp`.
- En Windows: ocultar consola (`CREATE_NO_WINDOW`) y usar un Job Object con
  kill-on-close (o `taskkill /T /F` como último recurso) para matar el árbol.
  El `lib.rs` actual ya usa grupo de procesos/taskkill para el backend Python;
  el backend Rust debe conservar esa garantía para sus subprocesos.
- Leer stdout/stderr en tareas separadas para evitar bloqueos por pipe lleno;
  guardar solo las últimas N KB de stderr para diagnóstico y detectar patrones
  conocidos (por ejemplo `Sign in to confirm`/`not a bot` para reintentar una
  vez con `--force-ipv4`).
- Para progreso de descarga usar salida máquina-legible de `yt-dlp`
  (`--newline` + `--progress-template` o `--print`), no parsear la barra de
  progreso ANSI.

### 4.3 Extracción y streaming

Recomendación de módulo aislado (por ejemplo un adaptador `media::yt_dlp` que
consuma el resto del backend sin acoplarse a Tauri):

```text
YtDlp::extract_audio_url(video_id, quality, auth, ipv4)
  args:
    --ignore-config --no-playlist
    --cache-dir <data_dir>/yt-dlp-cache
    --js-runtimes quickjs:<bundle>/qjs   (o node/deno si no está el bundled)
    --cookies <ruta>                     (solo si existe y es válida)
    --impersonate chrome                 (opcional; el standalone trae curl_cffi)
    -f 251/140/18/bestaudio              (calidad high; standard 18/bestaudio)
    -J --no-warnings --socket-timeout 8 --retries 0 --extractor-retries 0
    https://www.youtube.com/watch?v=<id>
  parsear stdout JSON con serde -> { format_id, ext, url, http_headers, abr, filesize }
```

- Para la URL de streaming usar `reqwest::Client` con `bytes_stream` (sin
  bufferizar), reenviar el `Range` recibido (si el cliente no lo manda, usar
  `bytes=0-` como hace el backend actual para WebKitGTK) y devolver
  `status`, `Content-Range`, `Content-Length`, `Accept-Ranges`. Si se pidió
  Range y el upstream contesta 200, retirar `Accept-Ranges` para no prometer
  seek.
- Ante error de extracción o 401/403/404/410 de una URL cacheada, invalidar y
  reextraer una vez. Como último recurso, `yt-dlp -o -` con la escalera de
  formatos y `Accept-Ranges: none`.
- No fijar `player_client=tv_embedded` ni `android`: en 2026.11.23 son
  obsoletos/fallan (ver §2.1). Los clientes por defecto + runtime JS resuelven
  251/140/18; mantener la escalera `251/140/18/bestaudio` y
  `bestaudio/best`.

### 4.4 Descarga y conversión a MP3

- Descargar con `yt-dlp` a un directorio temporal controlado:
  `-f bestaudio/best --ignore-config --no-playlist --cache-dir ... -o <tmp>/%(id)s.%(ext)s`
  y obtener la ruta final mediante `--print after_move:filepath` (o el
  `--print-json` equivalente) para no adivinar extensiones.
- Mantener la conversión explícita con ffmpeg (como el backend actual), que
  permite tags ID3, portada embebida y publicación atómica:
  `ffmpeg -y -i <src> -vn -c:a libmp3lame -b:a <128|192|320>k ... -f mp3 <dest>.part`
  y `rename` atómico de `.part` a `.mp3`; borrar el temporal en `finally`.
  Pasar `--ffmpeg-location <dir_ffmpeg>` a `yt-dlp` para cualquier
  postprocesado/merge y usar el mismo binario en la conversión propia.
- Para calidad «Baja»: descargar `18/bestaudio` (o reutilizar el archivo de
  formato 18) y transcodificar con ffmpeg a AAC 64k en un `.part` + `rename`
  atómico; no portar el override `tv_embedded` del código Python. Coordinar
  por vídeo (single-flight) y podar la caché LRU como ya hace la app.

### 4.5 Cookies

- Aceptar una ruta a `cookies.txt` Netscape gestionada por el usuario; no
  incrustar login propio. Antes de pasarla a `yt-dlp`, comprobar que existe,
  es legible, tamaño máximo razonable y permisos
  restrictivos (`0600` en Unix; ACL de usuario en Windows). No pasar nunca el
  contenido por argv/stdout/logs.
- Como `yt-dlp` reescribe el fichero de cookies (y crea uno con umask si la
  ruta no existe), decidir explícitamente si se usa una copia temporal `0600`
  por operación o si se acepta que actualice el `cookies.txt` del usuario; no
  pasar rutas inexistentes.
- Las cookies de navegador (`--cookies-from-browser`) deberían ser una opción
  explícita del usuario (acceso al perfil del navegador y descifrado); el
  camino por defecto es `cookies.txt` o anónimo.
- Sanear cualquier error antes de devolverlo al frontend: no incluir rutas de
  cookies ni cabeceras.

### 4.6 Runtime JS y EJS

- Empaquetar `yt-dlp-ejs` es imprescindible para resolver n-sig; el binario
  standalone ya lo integra (0.8.0 en 2026.11.23), no hace falta descargar
  componentes remotos.
- Empaquetar QuickJS-ng (`qjs` en Linux, `qjs.exe` en Windows) y pasar
  `--js-runtimes quickjs:<ruta>`; como fallback permitir `--js-runtimes node`
  o `deno` si están instalados. Verificar la versión mínima (Node ≥ 22,
  Deno ≥ 2.3, QuickJS ≥ 2023-12-09/ng > 0) y no confiar en el `deno` por
  defecto (puede no existir).
- No usar Bun como runtime principal: yt-dlp 2026.11.23 marca su soporte como
  deprecado y limita la versión soportada.

### 4.7 Empaquetado y verificación

- Incluir en el bundle de cada plataforma: `yt-dlp.exe` / `yt-dlp_linux`
  (o zip onedir para Linux), `qjs`/`qjs.exe`, ffmpeg y las licencias
  (`THIRD_PARTY_LICENSES.txt` de yt-dlp, licencia MIT de QuickJS-ng, avisos de
  ffmpeg).
- Fijar URL + SHA-256 en los scripts de preparación del runtime, como ya se
  hace con Python/ffmpeg; comprobar `--version` en arranque/pruebas y fallar
  con mensaje claro si el binario no es el esperado.
- En el `.deb`/AppImage/Arch, el layout actual `lib/OpenWave/...` puede alojar
  `yt-dlp/` y `ffmpeg/`; en Windows, junto al `.exe` / recursos. Mantener las
  rutas del bundle por encima del PATH para no depender de binarios del
  usuario, y documentar que `yt-dlp_linux` exige glibc 2.17+ (x86_64).
- `yt-dlp_linux` onefile extrae ~120 MB en `/tmp` al ejecutarse; si el
  empaquetado quiere evitar esa extracción (y posibles `/tmp` `noexec`),
  considerar la variante onedir `yt-dlp_linux.zip` y ajustar el manifiesto de
  hash/rutas. En Windows se mantiene `yt-dlp.exe`.

### 4.8 Riesgos y decisiones abiertas

- **Estabilidad de YouTube/yt-dlp:** los clientes y retos cambian con
  frecuencia (en estas pruebas `tv_embedded`/`android` ya fallaban con
  2026.11.23). Pinear versión da reproducibilidad, pero conviene un plan de
  actualización controlada (canal nightly/stable y verificación de hashes) y
  tests de humo con un vídeo público.
- **Cookies reales:** no se validó una sesión autenticada por privacidad; la
  UI debe seguir validando el fichero y los errores de sesión caducada.
- **TLS fingerprint:** `reqwest` funcionó hoy; si YouTube vuelve a exigir
  impersonación en `googlevideo`, el fallback `yt-dlp -o -` ya está probado y
  `wreq`/libcurl-impersonate quedan como alternativas futuras.
- **HTTP/2:** en el entorno de prueba el servidor negoció HTTP/1.1 con
  `reqwest` y `curl`; no se asumió HTTP/2. El cliente debe soportar ambos sin
  depender de una versión concreta.
- **Licencias:** revisar que el empaquetado de GPLv3+ de los binarios
  PyInstaller de yt-dlp y las licencias de QuickJS/ffmpeg queden reflejadas
  en el instalador y en el repositorio.

---

## 5. Reproducción

Los comandos siguientes reproducen los resultados principales (usar un
directorio temporal, por ejemplo `$TMPDIR/p0c`; no ejecutar con cookies reales
en un entorno compartido):

```bash
# 1) Descargar y verificar binarios oficiales
ver=2026.11.23
curl -fL -o SHA2-256SUMS "https://github.com/yt-dlp/yt-dlp/releases/download/$ver/SHA2-256SUMS"
curl -fL -o yt-dlp.exe   "https://github.com/yt-dlp/yt-dlp/releases/download/$ver/yt-dlp.exe"
curl -fL -o yt-dlp_linux "https://github.com/yt-dlp/yt-dlp/releases/download/$ver/yt-dlp_linux"
chmod +x yt-dlp_linux
grep -E ' (yt-dlp\.exe|yt-dlp_linux)$' SHA2-256SUMS | sha256sum -c -
./yt-dlp_linux --version   # 2026.11.23

# 2) Extracción de formatos (con runtime JS; usar --ignore-config siempre)
V='https://www.youtube.com/watch?v=jNQXAC9IVRw'
for f in 251 140 18 bestaudio; do
  ./yt-dlp_linux --ignore-config --cache-dir "$PWD/cache" --js-runtimes node \
    --simulate --skip-download -f "$f" \
    --print 'fmt=%(format_id)s|ext=%(ext)s|acodec=%(acodec)s|abr=%(abr)s' "$V"
done

# 3) Descarga + MP3 con ffmpeg del sistema
./yt-dlp_linux --ignore-config --cache-dir "$PWD/cache" --js-runtimes node \
  -f bestaudio --no-playlist -o "$PWD/audio/%(id)s.%(ext)s" "$V"
src=$(find "$PWD/audio" -type f | head -1)
ffmpeg -y -i "$src" -vn -acodec libmp3lame -b:a 192k -f mp3 "$PWD/out.mp3"
ffprobe -v error -show_entries format=format_name,duration,size,bit_rate:stream=codec_name,codec_type,sample_rate,channels -of json "$PWD/out.mp3"

# 4) Cookies sintéticas + impersonación
printf '# Netscape HTTP Cookie File\n.youtube.com\tTRUE\t/\tTRUE\t2147483647\tPREF\tf6=40000000\n' > dummy-cookies.txt
chmod 600 dummy-cookies.txt
./yt-dlp_linux --ignore-config --cache-dir "$PWD/cache" --js-runtimes node \
  --cookies "$PWD/dummy-cookies.txt" --impersonate chrome:windows-10 \
  --simulate --skip-download -f 18 --print '%(format_id)s' "$V"

# 5) Matriz de runtimes: sustituir el flag por
#    --no-js-runtimes | --js-runtimes node
#    | --js-runtimes deno:/ruta/deno | --js-runtimes quickjs:/ruta/qjs
#    | --js-runtimes bun:/ruta/bun

# 6) Comprobación glibc de yt-dlp_linux
readelf --version-info yt-dlp_linux | grep -oE 'GLIBC_[0-9.]+' | sort -Vu | tail
ldd yt-dlp_linux
# Para inspeccionar las librerías empaquetadas: extraer con pyinstxtractor y
# aplicar readelf --version-info a cada *.so* (máximo observado GLIBC_2.17).
```

El prototipo `reqwest` usado en §3 está en `/tmp/opencode/p0c-ytdlp/rust-probe`
(no versionado): `reqwest 0.13.5` + `tokio 1.54.2` + `futures-util 0.3`,
compilado con `cargo build --release`. Su CLI acepta `--url`, `--range`,
`--header`, `--http1`, `--max-bytes` y `--method`; la matriz de resultados de
§3.2 se reproduce extrayendo cada formato con
`yt-dlp_linux --dump-single-json -f <fmt>` y pasando `.url` y
`.http_headers` al prototipo, o usando `curl -r <inicio>-<fin> -D -`.
