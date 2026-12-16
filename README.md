# 🎵 OpenWave — App de Música

App de música de escritorio para Windows y Linux construida con **Tauri 2 + React 18** (frontend) y **FastAPI + ytmusicapi + yt-dlp** (backend Python).

- ✅ Streaming desde YouTube Music con **crossfade** (fade simultáneo A→B)
- ✅ **Cola** con radio de YouTube Music, recomendaciones opcionales y feedback de reproducción
- ✅ **Letras sincronizadas** en estilo karaoke o escenario **Cine** (LRCLib, YTMusic y Genius), con opción de ocultar la letra y **vídeo de fondo** opcional
- ✅ **Temas dinámicos**: el acento se extrae de la portada de la canción
- ✅ Vistas de **Álbum, Artista y Playlist**, búsqueda de canciones y vídeos, likes, historial y descargas
- ✅ **Descarga automática** en segundo plano y reproducción **sin conexión** con MP3, portadas y letras locales
- ✅ Interfaz oscura con paneles translúcidos y **blur** (`backdrop-filter`) en la barra del reproductor y las hojas
- ✅ Paquetes para Windows (`.msi`) y Linux (`.deb`, `.AppImage` y `.pkg.tar.zst` de Arch)
- ✅ Suite de pruebas: **1160 tests unitarios** de frontend (Vitest, 69 ficheros), **705 tests** de backend (Pytest, 29 ficheros) y **19 tests** de Rust

---

## 📸 Capturas

**Inicio** — recientes, para ti, tendencias y álbumes:

![OpenWave — vista de inicio](docs/screenshots/inicio.jpg)

|                       Búsqueda                        |                      Letras sincronizadas                       |
| :---------------------------------------------------: | :-------------------------------------------------------------: |
| ![OpenWave — búsqueda](docs/screenshots/busqueda.jpg) | ![OpenWave — letras sincronizadas](docs/screenshots/letras.jpg) |

---

## 📥 Descarga e instalación (usuarios)

Los paquetes están en la [página de Releases](https://github.com/JharrysA2/OpenWave/releases).

### Windows

1. Descarga `OpenWave-<versión>-x64-es-ES.msi`.
2. Ejecútalo y acepta el diálogo de Windows. SmartScreen puede avisar de que el editor es desconocido (app sin firma comercial): «Más información» → «Ejecutar de todos modos».
3. Requisitos: Windows 10 u 11 con WebView2 (incluido en Windows 11; en Windows 10 se instala desde la web de Microsoft).
4. La primera ejecución necesita internet para cargar el catálogo de YouTube Music. Las canciones descargadas se reproducen sin conexión desde **Descargas**.

### Linux

La release publica tres paquetes para `amd64`:

```bash
# Debian / Ubuntu
sudo apt install ./OpenWave_<versión>_amd64.deb

# AppImage
chmod +x OpenWave_<versión>_amd64.AppImage
./OpenWave_<versión>_amd64.AppImage

# Arch Linux y derivadas
sudo pacman -U openwave-<versión>-1-x86_64.pkg.tar.zst
```

El paquete de Arch declara las dependencias de ejecución (`gtk3`, `webkit2gtk-4.1`, GStreamer y sus plugins de vídeo) y tiene `nodejs` como dependencia opcional para que `yt-dlp` resuelva los retos de YouTube al descargar en máxima calidad. Los paquetes Linux incluyen el backend Python y `ffmpeg` propios.

**Actualizaciones**: la app no tiene actualizador automático. Descarga el paquete más reciente e instálalo por encima de la versión anterior; los datos se conservan.

**Datos**: todo se guarda en tu equipo.

- Windows instalado: `%PROGRAMDATA%\OpenWave`; si no es escribible, `%LOCALAPPDATA%\OpenWave`.
- Linux instalado: `$XDG_DATA_HOME/OpenWave` (por defecto `~/.local/share/OpenWave`).
- En desarrollo: junto al código (`backend/`), si el directorio es escribible.
- La variable `OPENWAVE_DATA_DIR` fija la ruta manualmente.

La app no recopila ni envía telemetría.

---

## 📋 Requisitos

- [Node.js](https://nodejs.org/) `^20.19.0` o `>=22.12.0` para Vite 7 (el CI usa Node 24)
- [Rust](https://rustup.rs/) estable
- [Python](https://python.org/) 3.12+ para desarrollo (el CI usa 3.12; los runtimes empaquetados usan 3.14.7 en Windows y 3.14.9 en Linux)
- Windows: [Visual Studio Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/) y [WebView2](https://developer.microsoft.com/es-es/microsoft-edge/webview2/)
- Linux: dependencias de Tauri 2 (GTK 3, WebKitGTK 4.1, libsoup 3), GStreamer y `ffmpeg`; para empaquetar Arch, `makepkg` y `fakeroot`

---

## 🚀 Instalación y desarrollo

```bash
# 1. Frontend
npm install

# 2. Backend (entorno virtual en backend/venv)
python3 -m venv backend/venv
backend/venv/bin/python -m pip install -r backend/requirements.txt

# 3. Ejecutar en desarrollo
npm run tauri dev
```

`npm run tauri dev` inicia Vite y la app; en desarrollo Rust arranca el backend con `backend/venv` (o con el Python del `PATH` si no existe el entorno). También se puede ejecutar el backend por separado con `backend/venv/bin/python backend/main.py` (escucha en `http://127.0.0.1:8765`).

> 💡 En Windows también existe `start.bat`, que prepara un entorno y arranca backend + app.

---

## 📦 Scripts disponibles

### npm

| Script | Descripción |
| --- | --- |
| `npm run dev` | Inicia el servidor de desarrollo de Vite |
| `npm run build` | Build de producción del frontend |
| `npm run preview` | Previsualiza el build |
| `npm run tauri [dev]` | Comandos de Tauri |
| `npm test` | Tests unitarios de frontend (Vitest, una pasada) |
| `npm run test:watch` / `npm run test:ui` | Vitest en modo watch / interfaz |
| `npm run test:e2e` | Tests e2e con Playwright |
| `npm run test:e2e:ui` / `npm run test:e2e:debug` | Playwright con interfaz / en depuración |
| `npm run lint` / `npm run lint:fix` | ESLint sobre `src/` |
| `npm run format` / `npm run format:check` | Prettier sobre `src/` |
| `npm run check` | ESLint + comprobación de formato |
| `npm run prepare` | Inicializa los hooks de git (Husky) |

### Empaquetado y publicación

| Script | Descripción |
| --- | --- |
| `scripts/package-linux.sh` | Construye `.deb`, `.AppImage` y el paquete de Arch (`--no-arch` omite Arch) |
| `scripts/prepare-runtime.sh` | Prepara `build/staging-linux` con backend, CPython portable y `ffmpeg` pineados |
| `scripts/package-arch.sh` | Empaqueta Arch con `PKGBUILD` (`--no-build` reutiliza artefactos) |
| `scripts/package-windows.ps1` | Construye y verifica el MSI completo en Windows |
| `scripts/prepare-runtime.ps1` | Prepara Python embebido, dependencias y `ffmpeg` para Windows |
| `scripts/verify-msi.ps1` | Comprobaciones estáticas del MSI compilado (payload, manifiestos e iconos) |
| `scripts/install-msi.ps1` | Descarga e instala el MSI de una release; con `-Launch` arranca y comprueba `/health` |
| `scripts/package-appx.ps1` | Construye el paquete MSIX/APPX de identidad desde `packaging/appx/` |
| `scripts/generate-license.ps1` | Genera el texto de licencia del instalador |
| `scripts/generate-installer-art.ps1` | Genera las imágenes del asistente del instalador |
| `scripts/msi-postprocess.ps1` | Post-proceso del MSI (tipografía) |
| `scripts/bump-version.py` | Sube la versión en todos los ficheros que la declaran y en `CHANGELOG.md` |
| `scripts/measure-perf.ps1` | Mide tiempos de arranque/render en Windows |
| `scripts/sort-ico.py` | Ordena los frames de un `.ico` |
| `scripts/sync-windows` | Sincroniza la copia de trabajo de Windows desde WSL |

Documentación relacionada:

- Soporte y detalles de Linux: **[docs/linux.md](docs/linux.md)**
- Checklist de release: **[docs/release.md](docs/release.md)**
- Letras Cine: **[docs/letras-cine.md](docs/letras-cine.md)**
- Vídeo de fondo de Letras: **[docs/video-fondo.md](docs/video-fondo.md)**
- Notas de rendimiento: **[docs/PERFORMANCE.md](docs/PERFORMANCE.md)**
- Guía del instalador Windows: **[docs/instalador/README.md](docs/instalador/README.md)**
- Cambios por versión: **[CHANGELOG.md](CHANGELOG.md)**

---

## 🗂️ Estructura del proyecto

```text
openwave/
├── .github/workflows/       CI, Build MSI y Release
├── src/                     Frontend React
│   ├── App.jsx              entrada de la app
│   ├── components/          vistas, reproductor, letras, modales, ajustes y tests
│   │   ├── lyrics/          escenario Cine y karaoke
│   │   └── settings/        páginas y modales de Ajustes
│   ├── hooks/               reproducción, búsqueda, biblioteca, tema, visibilidad…
│   ├── contexts/            ajustes y rendimiento
│   ├── utils/               API, letras, portadas, tema, estilos, utilidades
│   ├── i18n/                traducciones (es/en)
│   ├── icons/               iconos SVG
│   └── dynamic-theme.css    tema dinámico
├── backend/                 Backend Python (FastAPI)
│   ├── main.py              entrada, /health y proxy de miniaturas
│   ├── routes/              búsqueda, canciones, streaming, descargas, vídeo,
│   │                        letras, playlists, historial, caché, cookies, identidad
│   ├── db.py, config.py     persistencia y rutas de datos
│   ├── streaming.py, downloads.py, lyrics.py, video_fondo.py, videoclip.py
│   ├── requirements.txt     dependencias de desarrollo
│   ├── requirements-runtime.txt  dependencias del runtime empaquetado
│   └── test_*.py            tests de Pytest
├── src-tauri/               Tauri 2 (Rust)
│   ├── src/main.rs          entry point y workarounds de WebKitGTK
│   ├── src/lib.rs           backend, ventana, instancia única, ciclo de vida
│   ├── vendor/wry/          wry 0.54.3 parcheado (ajustes de WebKitGTK antes de la WebView)
│   ├── tauri.conf.json      configuración base
│   ├── tauri.linux.conf.json configuración de empaquetado Linux
│   └── icons/
├── packaging/               appx/, arch/, linux/ (lanzador y .desktop)
├── scripts/                 empaquetado, verificación y release
├── e2e/                     tests Playwright (navigation, search, player, settings, library)
├── docs/                    documentación técnica, capturas e instalador
├── DESIGN.md                guía de diseño visual
├── CHANGELOG.md
└── README.md
```

---

## 🔌 API del backend

El backend escucha por defecto en `http://127.0.0.1:8765`.

### Sistema

| Método | Ruta | Descripción |
| --- | --- | --- |
| GET | `/health` | Salud y versión del backend |
| GET | `/thumbnail-proxy` | Proxy de miniaturas (CORS) |

### Búsqueda y home

| Método | Ruta | Descripción |
| --- | --- | --- |
| GET | `/search?q=&limit=` | Buscar canciones, artistas y álbumes |
| GET | `/search/videos?q=` | Buscar vídeos |
| GET | `/trending` | Tendencias |
| GET | `/home/quick-picks` | Reproducciones recientes |
| GET | `/home/for-you` | Mezcla personalizada |
| GET | `/home/albums` | Álbumes sugeridos |
| GET | `/home/trending-fixed` | Tendencias fijas |

### Canciones, reproducción y vídeo

| Método | Ruta | Descripción |
| --- | --- | --- |
| GET | `/stream-url/{video_id}` | URL de streaming |
| GET | `/stream/play/{video_id}` | Reproducción vía proxy |
| GET | `/stream/{video_id}` | Stream de archivo local |
| GET | `/stream/prefetch/{video_id}` | Precarga en caché |
| GET | `/stream/quality/{video_id}` | Calidad disponible |
| GET | `/stream/exists/{video_id}` | ¿Existe ya en la caché local? |
| GET | `/song/details/{video_id}` | Detalles de canción |
| GET | `/song/album/{video_id}` | Álbum de una canción |
| GET | `/album/{browse_id}` | Detalles de álbum |
| GET | `/artist/{browse_id}` | Detalles de artista |
| GET | `/artist/{browse_id}/albums` | Álbumes del artista |
| GET | `/artist/{browse_id}/songs` | Canciones del artista |
| GET | `/artist/related/{browse_id}` | Artistas relacionados |
| GET | `/queue/{video_id}` | Cola/radio de YouTube Music |
| POST | `/queue/feedback` | Feedback de reproducción |
| POST | `/video/prepare/{video_id}` | Prepara el vídeo de fondo |
| GET | `/video/progress/{video_id}` | Progreso de preparación |
| GET | `/video/status/{video_id}` | Estado de preparación |
| GET | `/video/file/{video_id}` | Fichero de vídeo preparado |
| GET | `/videos` | Vídeos preparados |
| DELETE | `/video/{video_id}` / `/videos` | Borra vídeo(s) de la caché |

### Descargas

| Método | Ruta | Descripción |
| --- | --- | --- |
| POST | `/download/{video_id}` | Iniciar descarga |
| GET | `/download/progress/{video_id}` | Progreso de descarga |
| GET | `/downloads` | Listar descargas |
| DELETE | `/downloads/{video_id}` | Eliminar descarga |
| DELETE | `/downloads/all` | Limpiar todas |
| POST | `/downloads/delete` | Eliminar selección |
| POST | `/downloads/album` | Descargar un álbum entero |
| GET | `/download/progress/album/{browse_id}` | Progreso de descarga de álbum |

### Playlists e historial

| Método | Ruta | Descripción |
| --- | --- | --- |
| GET / POST | `/playlists` | Listar / crear playlists |
| PUT / DELETE | `/playlists/{pid}` | Actualizar / eliminar playlist |
| POST | `/playlists/import` | Importar playlist (JSON) |
| GET / POST | `/playlists/{pid}/songs` | Listar / agregar canciones |
| DELETE | `/playlists/{pid}/songs/{video_id}` | Quitar canción |
| POST | `/playlists/{pid}/reorder` | Reordenar |
| GET / POST / DELETE | `/history` | Consultar / registrar / borrar entrada |
| DELETE | `/history/all` | Limpiar historial |
| POST | `/history/import` | Importar historial |

### Letras, caché, cookies e identidad

| Método | Ruta | Descripción |
| --- | --- | --- |
| GET | `/lyrics/{video_id}` | Letras automáticas |
| GET | `/lyrics/search` | Buscar letras |
| GET | `/lyrics/local/{video_id}` | Letras locales (`.lrc`) |
| GET | `/cache/stats` | Tamaño y entradas de la caché |
| POST | `/cache/clear` | Vaciar la caché |
| GET / PUT / DELETE | `/settings/cookies` | Leer / guardar / borrar cookies de YouTube |
| POST | `/settings/cookies/check` | Comprobar cookies guardadas |
| GET | `/settings/identity` | Estado de identidad local |
| POST | `/settings/identity/repair` | Reparar identidad local |

---

## 🧪 QA y calidad de código

- **ESLint** + **Prettier** — frontend React/JSX
- **Vitest** — 1160 tests unitarios en 69 ficheros (componentes, hooks y utilidades)
- **Playwright** — suite e2e en `e2e/` (navegación, búsqueda, reproductor, ajustes y biblioteca)
- **Ruff** — linter y formatter del backend Python
- **Pytest** — 705 tests del backend en 29 ficheros (rutas, DB, streaming, descargas, letras, vídeo, seguridad y utilidades)
- **Cargo test** — 19 tests de Rust
- **GitHub Actions CI** — frontend (Node 24): `eslint`, Prettier, Vitest y build; backend (Python 3.12): `ruff check`, `ruff format --check` y Pytest

Gates locales del repo:

```bash
npx vitest run
npx eslint src
npx prettier --check "src/**/*.{js,jsx}"
npm run build
cd backend && ../backend/venv/bin/python -m pytest -q && ../backend/venv/bin/python -m ruff check . && ../backend/venv/bin/python -m ruff format --check .
cd src-tauri && cargo fmt --check && cargo test
```

---

## ⚠️ Notas legales

- **Licencia del código**: [CC BY-NC 4.0](LICENSE) — libre para uso personal: puedes copiarlo, modificarlo y redistribuirlo citando al autor, pero **no con fines comerciales** ni con ánimo de lucro. Cualquier distribución con fines de lucro corresponde a quien la realice, quedando dicha persona o entidad responsable de las consecuencias que de ello se deriven.
- OpenWave consulta contenido a través de la **API privada de YouTube Music** (`ytmusicapi`, reverse engineering). No está afiliada, patrocinada ni respaldada por Google ni por YouTube; el acceso queda sujeto a las [Condiciones de Servicio de Google](https://www.youtube.com/t/terms) y la disponibilidad del contenido depende de terceros. El uso de dicha API es responsabilidad de quien la emplee.
- Para uso personal funciona sin problemas. Para un servicio público o comercial, la alternativa legal sería la [YouTube Data API v3](https://developers.google.com/youtube/v3) oficial (gratuita con límites).
- El software se distribuye «tal cual», sin garantía de ningún tipo (Sección 5 de la licencia).
