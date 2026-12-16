# 🎵 OpenWave — App de Música

App de música de escritorio para Windows y Linux construida con **Tauri 2 + React 18** (frontend) y **backend Rust nativo** (`openwave-backend`, con `yt-dlp`, QuickJS-ng y `ffmpeg` pineados). El backend Python (`backend/`) se conserva en el repo como legado para desarrollo (`OPENWAVE_BACKEND=python`).

- ✅ Streaming desde YouTube Music con **crossfade** (fade simultáneo A→B)
- ✅ **Cola** con radio de YouTube Music, recomendaciones opcionales y feedback de reproducción
- ✅ **Letras sincronizadas** en estilo karaoke o escenario **Cine** (LRCLib, YTMusic y Genius), con opción de ocultar la letra y **vídeo de fondo** opcional
- ✅ **Temas dinámicos**: el acento se extrae de la portada de la canción
- ✅ Vistas de **Álbum, Artista y Playlist**, búsqueda de canciones y vídeos, likes, historial y descargas
- ✅ **Descarga automática** en segundo plano y reproducción **sin conexión** con MP3, portadas y letras locales
- ✅ Interfaz oscura con paneles translúcidos y **blur** (`backdrop-filter`) en la barra del reproductor y las hojas
- ✅ Paquetes para Windows (`.msi`) y Linux (`.deb`, `.AppImage` y `.pkg.tar.zst` de Arch)
- ✅ Suite de pruebas: **1160 tests unitarios** de frontend (Vitest, 69 ficheros), backend Rust (`cargo test -p openwave-backend`) y backend Python legado (Pytest)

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

El paquete de Arch declara las dependencias de ejecución (`gtk3`, `webkit2gtk-4.1`, GStreamer y sus plugins de vídeo) y `nodejs` solo como runtime JS alternativo. Los paquetes Linux incluyen el backend Rust (`openwave-backend`), `yt-dlp` standalone 2026.11.23, QuickJS-ng 0.18.0 y `ffmpeg` propios, además de sus licencias. `yt-dlp_linux` requiere glibc 2.17+ (x86_64).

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
- [Python](https://python.org/) 3.12+ solo si se usa el backend Python legado (`OPENWAVE_BACKEND=python` en desarrollo o sus tests)
- Windows: [Visual Studio Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/) y [WebView2](https://developer.microsoft.com/es-es/microsoft-edge/webview2/)
- Linux: dependencias de Tauri 2 (GTK 3, WebKitGTK 4.1, libsoup 3), GStreamer y `ffmpeg`; para empaquetar Arch, `makepkg` y `fakeroot`

---

## 🚀 Instalación y desarrollo

```bash
# 1. Frontend
npm install

# 2. Backend Rust
(cd src-tauri && cargo build -p openwave-backend)

# 3. Ejecutar en desarrollo
npm run tauri dev
```

`npm run tauri dev` inicia Vite y la app; en desarrollo Rust arranca el binario `openwave-backend` (busca `yt-dlp`, `qjs` y `ffmpeg` en `build/staging-linux`/`build/staging` o en el `PATH`; `./scripts/prepare-runtime.sh` deja las herramientas pineadas en `build/staging-linux`). El backend también se puede ejecutar por separado con `src-tauri/target/debug/openwave-backend` (escucha en `http://127.0.0.1:8765`).

Para validar el backend Python legado durante la transición, compílalo y arranca con `OPENWAVE_BACKEND=python npm run tauri dev` (requiere `backend/venv`; el valor `python` se ignora en builds release).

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
| `scripts/prepare-runtime.sh` | Prepara `build/staging-linux` con `openwave-backend`, `yt-dlp` 2026.11.23, QuickJS-ng 0.18.0, `ffmpeg` y licencias pineados |
| `scripts/package-arch.sh` | Empaqueta Arch con `PKGBUILD` (`--no-build` reutiliza artefactos) |
| `scripts/package-windows.ps1` | Construye y verifica el MSI completo en Windows |
| `scripts/prepare-runtime.ps1` | Prepara `openwave-backend.exe`, `yt-dlp.exe`, QuickJS-ng, `ffmpeg.exe` y licencias para Windows |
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

- API del backend: **[docs/api.md](docs/api.md)**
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
├── backend/                 Backend Python legado (FastAPI; no se empaqueta)
│   ├── main.py              entrada, /health y proxy de miniaturas
│   ├── routes/              búsqueda, canciones, streaming, descargas, vídeo,
│   │                        letras, playlists, historial, caché, cookies, identidad
│   ├── db.py, config.py     persistencia y rutas de datos
│   ├── streaming.py, downloads.py, lyrics.py, video_fondo.py, videoclip.py
│   ├── requirements.txt     dependencias de desarrollo
│   ├── requirements-runtime.txt  dependencias del backend Python legado
│   └── test_*.py            tests de Pytest
├── src-tauri/               Tauri 2 (Rust)
│   ├── src/main.rs          entry point y workarounds de WebKitGTK
│   ├── src/lib.rs           lanza openwave-backend, ventana, instancia única, ciclo de vida
│   ├── backend/             Backend Rust (openwave-backend): DB, YTMusic, streaming, letras, vídeo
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

## 🧪 QA y calidad de código

- **ESLint** + **Prettier** — frontend React/JSX
- **Vitest** — 1160 tests unitarios en 69 ficheros (componentes, hooks y utilidades)
- **Playwright** — suite e2e en `e2e/` (navegación, búsqueda, reproductor, ajustes y biblioteca)
- **Ruff** — linter y formatter del backend Python
- **Pytest** — 705 tests del backend en 29 ficheros (rutas, DB, streaming, descargas, letras, vídeo, seguridad y utilidades)
- **Cargo test** — tests del backend Rust con `cargo test -p openwave-backend` (sin dependencias GUI)
- **GitHub Actions CI** — frontend (Node 24): `eslint`, Prettier, Vitest y build; backend Rust: `cargo fmt --all --check` y `cargo test -p openwave-backend`; backend Python legado: `ruff check`, `ruff format --check` y Pytest

Gates locales del repo:

```bash
npx vitest run
npx eslint src
npx prettier --check "src/**/*.{js,jsx}"
npm run build
cd backend && ../backend/venv/bin/python -m pytest -q && ../backend/venv/bin/python -m ruff check . && ../backend/venv/bin/python -m ruff format --check .
cd src-tauri && cargo fmt --all --check && cargo test -p openwave-backend --no-fail-fast
```

---

## ⚠️ Notas legales

- **Licencia del código**: [CC BY-NC 4.0](LICENSE) — libre para uso personal: puedes copiarlo, modificarlo y redistribuirlo citando al autor, pero **no con fines comerciales** ni con ánimo de lucro. Cualquier distribución con fines de lucro corresponde a quien la realice, quedando dicha persona o entidad responsable de las consecuencias que de ello se deriven.
- OpenWave consulta contenido a través de la **API privada de YouTube Music** (`ytmusicapi`, reverse engineering). No está afiliada, patrocinada ni respaldada por Google ni por YouTube; el acceso queda sujeto a las [Condiciones de Servicio de Google](https://www.youtube.com/t/terms) y la disponibilidad del contenido depende de terceros. El uso de dicha API es responsabilidad de quien la emplee.
- Para uso personal funciona sin problemas. Para un servicio público o comercial, la alternativa legal sería la [YouTube Data API v3](https://developers.google.com/youtube/v3) oficial (gratuita con límites).
- El software se distribuye «tal cual», sin garantía de ningún tipo (Sección 5 de la licencia).
