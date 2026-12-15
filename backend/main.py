"""
OpenWave Backend — FastAPI + ytmusicapi + yt-dlp
Entry point delgado que importa y monta todos los módulos.
"""

import asyncio
import contextlib
import json
import os
import re
import socket
import sys
import threading
import time

# Bootstrap de sys.path: el Python embebido de Windows (`python314._pth`)
# ignora la carpeta del script y el cwd, así que los imports planos de abajo
# fallan con ModuleNotFoundError en la app instalada.
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

# stdio: Tauri redirige stdout/stderr a backend.err.log y Python abre esos
# flujos con la locale de Windows (cp1252), que no puede escribir el '→' del
# logging y ensuciaba el log con un "Logging error" por registro.
for _stream in (sys.stdout, sys.stderr):
    _reconf = getattr(_stream, "reconfigure", None)
    if callable(_reconf):
        # Un flujo raro (cerrado, capturado por los tests) no debe tumbar el
        # arranque: si no se puede reconfigurar, se escribe como hasta ahora.
        with contextlib.suppress(Exception):
            _reconf(encoding="utf-8", errors="replace")

# Instante de referencia para medir el arranque (el log lo usa en /health y al
# crear el servidor). Antes de importar nada pesado.
_T0 = time.perf_counter()
_INICIO_EPOCH = time.time()

# Canal de ciclo de vida con la app Tauri: Rust abre stdin como tubería y
# escribe «shutdown» al cerrar. Si la app muere de golpe, el pipe se cierra
# solo y el EOF significa lo mismo. Así el cierre es ordenado (uvicorn deja de
# aceptar, se ejecutan los atexit de SQLite) y no queda un backend huérfano
# ocupando el puerto. Solo se activa si Tauri lo pide expresamente: ejecutar
# `python main.py` a mano no debe cerrarse al recibir EOF de la terminal.
_cierre_pedido = False
_servidor_uvicorn = None


def _pedir_cierre() -> None:
    """Marca el cierre y avisa a uvicorn si el servidor ya existe."""
    global _cierre_pedido
    _cierre_pedido = True
    servidor = _servidor_uvicorn
    if servidor is not None:
        servidor.should_exit = True
    # Durante el import de `main` el logger aún no existe: ahí solo importa
    # dejar el flag puesto y salir antes de enlazar el puerto.
    log_cierre = globals().get("logger")
    if log_cierre is not None:
        log_cierre.info("cierre ordenado solicitado por la app")


def _leer_orden_cierre(entrada) -> bool:
    """True si la app pide cerrar o cierra el canal (EOF)."""
    if entrada is None:
        return False
    try:
        for linea in entrada:
            if linea.strip().lower() == "shutdown":
                return True
    except (OSError, ValueError):
        # Un stdin cerrado a mitad de lectura también significa «la app se fue».
        return True
    return True


def _vigilar_ciclo_de_vida() -> None:
    if _leer_orden_cierre(sys.stdin):
        _pedir_cierre()


if os.environ.get("OPENWAVE_LIFECYCLE_STDIN") == "1":
    threading.Thread(
        target=_vigilar_ciclo_de_vida,
        name="openwave-lifecycle",
        daemon=True,
    ).start()

from cache import api_cache_get, api_cache_set
from config import API_HOST, API_PORT, BASE_DIR, MUSIC_DIR
from db import init_db
from fastapi import FastAPI, HTTPException, Request
from fastapi.middleware.cors import CORSMiddleware
from fastapi.middleware.gzip import GZipMiddleware
from fastapi.responses import JSONResponse, Response
from fastapi.staticfiles import StaticFiles
from fastapi.utils import is_body_allowed_for_status_code
from identity import avisar_si_falta_identidad
from lazy_imports import LazyModule
from logging_config import get_logger
from rate_limit import limiter
from routes import api_router
from slowapi import _rate_limit_exceeded_handler
from slowapi.errors import RateLimitExceeded
from slowapi.middleware import SlowAPIMiddleware
from starlette.exceptions import HTTPException as StarletteHTTPException

logger = get_logger(__name__)
httpx = LazyModule("httpx")

# Versión de la app que lanzó el backend (Rust la pasa por entorno). En
# desarrollo o ejecuciones manuales no existe y se anuncia como «dev».
APP_VERSION = os.environ.get("OPENWAVE_APP_VERSION", "dev")

# Orígenes permitidos (webview de Tauri + dev server de Vite). En un solo
# sitio: lo usa el middleware CORS y el handler de errores internos (ver abajo).
#
# CRÍTICO: la app EMPAQUETADA en Windows corre en WebView2 sobre
# `http://tauri.localhost` (visible en el perfil: Local Storage leveldb usa
# `_http://tauri.localhost`). Sin ese origen el fetch SÍ llega al backend y
# contesta 200, pero el navegador bloquea la lectura de la respuesta →
# TypeError en api.js → siempre «E-CNX-01» CON el backend en marcha (fallo
# visto en las dos primeras pruebas del MSI instalado).
_ORIGENES_CORS = (
    "http://tauri.localhost",
    "https://tauri.localhost",
    "tauri://localhost",
    "http://localhost:1420",
    "http://127.0.0.1:1420",
)

# Inicialización de la app
app = FastAPI(title="OpenWave")
app.state.limiter = limiter

# Errores con código para el frontend
# Todo error que sale del backend lleva además un `code` estable (p. ej.
# E-INT-00) que el frontend muestra y el usuario puede citar al reportar el
# problema: sin él hay que copiar mensajes y estados HTTP a mano.
CODIGOS_ERROR = {
    400: "E-REQ-01",  # petición malformada
    401: "E-REQ-02",  # no autenticado
    403: "E-REQ-02",  # prohibido
    404: "E-REQ-03",  # no encontrado
    429: "E-REQ-04",  # demasiadas peticiones
    500: "E-INT-00",  # error interno
    502: "E-SRV-01",  # servicio externo no disponible
    503: "E-SRV-01",  # servicio no disponible
}


def _codigo_error(status_code: int) -> str:
    """Código de error para un estado HTTP.

    Fuera del mapa: 4xx → E-REQ-01 (algo en la petición) y 5xx → E-SRV-01
    (el servicio no respondió), para que NUNCA haya un error sin código.
    """
    return CODIGOS_ERROR.get(status_code) or (
        "E-SRV-01" if status_code >= 500 else "E-REQ-01"
    )


async def _manejo_http_exception(request: Request, exc: HTTPException) -> Response:
    """HTTPException → payload de siempre (`detail`) + `code`."""
    headers = getattr(exc, "headers", None)
    if not is_body_allowed_for_status_code(exc.status_code):
        return Response(status_code=exc.status_code, headers=headers)
    return JSONResponse(
        {"detail": exc.detail, "code": _codigo_error(exc.status_code)},
        status_code=exc.status_code,
        headers=headers,
    )


async def _manejo_rate_limit(request: Request, exc: RateLimitExceeded) -> Response:
    """Rate limit de slowapi (429) → payload de siempre + `code`.

    slowapi responde con `{"error": ...}` y sus cabeceras de reintento: aquí
    solo se le inyecta el código, sin tocar lo demás.
    """
    response = _rate_limit_exceeded_handler(request, exc)
    try:
        payload = json.loads(response.body)
    except (TypeError, ValueError):
        return response
    if not isinstance(payload, dict):
        return response
    payload["code"] = _codigo_error(response.status_code)
    # content-length viejo: JSONResponse calcula el suyo con el cuerpo nuevo.
    headers = {
        k: v for k, v in response.headers.items() if k.lower() != "content-length"
    }
    return JSONResponse(payload, status_code=response.status_code, headers=headers)


async def _manejo_error_interno(request: Request, exc: Exception) -> Response:
    """Excepción no controlada → 500 con `code` y traceback en el log.

    El detalle es genérico a propósito (nada de rutas ni stacktrace al
    cliente); el detalle completo se queda en openwave.log / backend.err.log.
    """
    logger.error(
        "Error no controlado en %s %s: %s",
        request.method,
        request.url.path,
        exc,
        exc_info=exc,
    )
    # Este handler se ejecuta FUERA de CORSMiddleware (ServerErrorMiddleware
    # es el middleware más externo), así que sin repetir aquí las cabeceras
    # el webview no podría leer el cuerpo y se perdería el `code` justo en el
    # error que más interesa ver.
    headers = {}
    origen = request.headers.get("origin", "")
    if origen in _ORIGENES_CORS:
        headers = {
            "Access-Control-Allow-Origin": origen,
            "Access-Control-Allow-Credentials": "true",
            "Vary": "Origin",
        }
    return JSONResponse(
        {"detail": "Error interno del servidor", "code": "E-INT-00"},
        status_code=500,
        headers=headers,
    )


# Dos claves: los 404/405 los lanza Starlette con `starlette.HTTPException`
# (el router) y las rutas nuestras con `fastapi.HTTPException` (subclase de la
# anterior); sin las dos, unos errores se quedarían sin `code`.
app.add_exception_handler(HTTPException, _manejo_http_exception)
app.add_exception_handler(StarletteHTTPException, _manejo_http_exception)
app.add_exception_handler(RateLimitExceeded, _manejo_rate_limit)
app.add_exception_handler(Exception, _manejo_error_interno)


# Middleware — orden importante: GZip > CORS > Rate Limit
class MediaAwareGZipMiddleware(GZipMiddleware):
    """GZip para JSON/texto, nunca para respuestas de audio/vídeo.

    Starlette comprime también los ``StreamingResponse`` (quita
    Content-Length y trocea el cuerpo). En WebKitGTK/GStreamer una respuesta
    de audio troceada/estimada pierde la duración acotada y la barra de
    reproducción no avanza. Antes se esquivaba con ``Content-Encoding:
    identity``, pero esa cabecera en el audio provoca el mismo fallo (la
    duración crece con lo buffereado). Se excluyen las rutas de medios.
    """

    _EXCLUDED_PREFIXES = ("/stream/", "/video/file/")

    async def __call__(self, scope, receive, send):
        if scope["type"] == "http" and scope.get("path", "").startswith(
            self._EXCLUDED_PREFIXES
        ):
            await self.app(scope, receive, send)
            return
        await super().__call__(scope, receive, send)


app.add_middleware(MediaAwareGZipMiddleware, minimum_size=800)
app.add_middleware(
    CORSMiddleware,
    allow_origins=list(_ORIGENES_CORS),
    allow_methods=["*"],
    allow_headers=["*"],
    expose_headers=["Content-Range", "Accept-Ranges", "Content-Length"],
    allow_credentials=True,
)
app.add_middleware(SlowAPIMiddleware)


# Guardia local: Origin y Host. El CORS de Starlette solo decide si el
# navegador puede LEER la respuesta; un POST «simple» sin preflight llega igual
# y ejecutaría efectos (CSRF sobre la API local), así que aquí se rechaza con
# 403 cualquier
# Origin que no sea el de la webview de Tauri o el dev server de Vite.
# Sin cabecera Origin = cliente nativo (fetch de la app, curl, TestClient)
# → permitido. El check de Host cierra además el DNS rebinding: una web
# rebindada a 127.0.0.1 llegaría same-origin, pero su Host no es local.
#
# ASGI puro a propósito: BaseHTTPMiddleware envuelve el cuerpo de la
# respuesta y no queremos tocar los SSE de progreso de descarga.
_ALLOWED_HOST_RE = re.compile(r"^(?:127\.0\.0\.1|localhost)(?::\d+)?$")
# testserver: el Host por defecto de Starlette TestClient (los tests).
_ALLOWED_STATIC_HOSTS = frozenset({"testserver"})


class LocalOnlyGuard:
    """Middleware ASGI: rechaza Origin desconocido y Host no local."""

    def __init__(self, app):
        self.app = app

    async def __call__(self, scope, receive, send):
        if scope["type"] == "http":
            headers = {
                k.decode("latin-1").lower(): v.decode("latin-1")
                for k, v in scope["headers"]
            }
            origin = headers.get("origin")
            if origin is not None and origin not in _ORIGENES_CORS:
                await JSONResponse(
                    status_code=403,
                    content={"error": "Origen no permitido", "code": "E-REQ-02"},
                )(scope, receive, send)
                return
            host = headers.get("host")
            if (
                host is not None
                and host not in _ALLOWED_STATIC_HOSTS
                and not _ALLOWED_HOST_RE.match(host.lower())
            ):
                await JSONResponse(
                    status_code=403,
                    content={"error": "Host no permitido", "code": "E-REQ-02"},
                )(scope, receive, send)
                return
        await self.app(scope, receive, send)


# Añadida LA ÚLTIMA → es la más externa: rechaza ANTES de CORS/rate-limit.
app.add_middleware(LocalOnlyGuard)

# Inicializar base de datos
init_db()

# Montar rutas
app.include_router(api_router)

# Montar archivos estáticos (música descargada)
app.mount("/music", StaticFiles(directory=str(MUSIC_DIR)), name="music")


# Endpoints adicionales inline


_primer_health_lock = threading.Lock()
_primer_health_logueado = False


@app.get("/health")
@limiter.limit("120/minute")
async def health(request: Request):
    """Health check — 120 req/min para monitoreo.

    Además de ``status``/``service`` (que usa el sondeo de Rust), informa de
    la versión, el PID y el tiempo de arranque: sirve para diagnosticar un
    cierre/reapertura rápida sin adivinar qué instancia responde.
    """
    global _primer_health_logueado
    with _primer_health_lock:
        primero = not _primer_health_logueado
        _primer_health_logueado = True
    if primero:
        logger.info(
            "primer /health a los %.0f ms del arranque",
            (time.perf_counter() - _T0) * 1000,
        )
    return {
        "status": "ok",
        "service": "OpenWave",
        "version": APP_VERSION,
        "pid": os.getpid(),
        "started_at": int(_INICIO_EPOCH),
        "uptime_ms": int((time.perf_counter() - _T0) * 1000),
    }


# Caché en memoria para thumbnail-proxy (TTL 10 min)
#    Evita consumir el presupuesto de rate-limit con URLs repetidas.
#    Cuando el frontend abre una vista (álbum, artista), múltiples
#    componentes pueden solicitar el mismo thumbnail simultáneamente.
#    El caché sirve la respuesta sin llamar a Google/YouTube CDN.
_THUMB_CACHE = {}
_THUMB_CACHE_TTL = 600  # 10 minutos

# Whitelist de hosts externos permitidos (regex precompiladas para no
# compilar por request). Las portadas LOCALES no van aquí: tienen reglas
# propias y estrictas en `_thumb_url_allowed` — un `re.match` por prefijo
# no basta porque httpx NORMALIZA `..` al hacer la petición:
# `.../music/covers/../../history` pasaba el prefijo y el proxy servía el
# historial/descargas del usuario a cualquier web (auditoría pre-1.0.0).
_THUMB_ALLOWED = [
    re.compile(r"^https://i\.ytimg\.com/"),
    re.compile(r"^https://lh3\.googleusercontent\.com/"),
    re.compile(r"^https://yt3\.googleusercontent\.com/"),
    re.compile(r"^https://music[\w-]*\.apple\.com/"),
    re.compile(r"^https://is[\d]-ssl\.mzstatic\.com/"),
]

# Loopback: host exacto con PUERTO obligatorio (así construye la app las
# URLs de portadas locales: `http://127.0.0.1:8765/music/covers/...`).
_LOOPBACK_URL_RE = re.compile(r"^https?://(?:127\.0\.0\.1|localhost):(\d+)/")


def _thumb_url_allowed(url: str) -> bool:
    """¿Esta URL puede pasar por /thumbnail-proxy?

    Se aplica DOS veces: a la URL pedida y a la final tras los redirects
    (follow_redirects=True), para que un CDN de la whitelist no pueda
    redirigir a loopback o a otro host de la LAN.

    - Loopback → solo el puerto del backend y un path que, YA NORMALIZADO
      por httpx (colapsa `..` y `%2e%2e`), siga dentro de `/music/covers/`.
    - Externa → whitelist de CDNs de portadas.
    """
    m = _LOOPBACK_URL_RE.match(url)
    if m:
        if ".." in url or "%2e" in url.lower():
            return False
        if int(m.group(1) or 0) != API_PORT:
            return False
        try:
            return httpx.URL(url).path.startswith("/music/covers/")
        except Exception:
            return False
    return any(p.match(url) for p in _THUMB_ALLOWED)


@app.get("/thumbnail-proxy")
@limiter.limit("300/minute")
async def thumbnail_proxy(request: Request, url: str):
    """Proxy para thumbnails — 300 req/min.
    Cachea respuestas en el navegador por 7 días + caché en memoria 10 min.
    Solo permite URLs de YouTube, Google y servicios de imágenes conocidos
    (y portadas locales bajo reglas estrictas, ver `_thumb_url_allowed`).
    """
    if not _thumb_url_allowed(url):
        return JSONResponse(
            status_code=403,
            content={"error": "URL no permitida"},
        )

    # Verificar caché en memoria
    cached = _THUMB_CACHE.get(url)
    if cached and (time.time() - cached["ts"]) < _THUMB_CACHE_TTL:
        return Response(
            content=cached["data"],
            media_type=cached["mime"],
            headers={
                "Cache-Control": "public, max-age=604800, immutable",
                "X-Content-Type-Options": "nosniff",
            },
        )

    async with httpx.AsyncClient(follow_redirects=True, timeout=15) as client:
        resp = await client.get(
            url,
            headers={
                "User-Agent": "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36",
                "Accept": "image/avif,image/webp,image/apng,image/*,*/*;q=0.8",
                "Referer": "https://music.youtube.com/",
            },
        )

        # Revalidar la URL FINAL: con follow_redirects un host permitido
        # podría redirigir a loopback o a la LAN (SSRF por redirect).
        if not _thumb_url_allowed(str(resp.url)):
            return JSONResponse(
                status_code=403,
                content={"error": "URL no permitida"},
            )

        content_type = resp.headers.get("content-type", "image/jpeg")
        content = resp.content

        if resp.status_code != 200 or not content_type.startswith("image/"):
            # Un 404/500 o una página HTML de error NO es una portada:
            # antes se servía con media_type image y se cacheaba 7 días.
            # no-store: que el navegador reintente en el próximo render.
            return Response(
                content=b"",
                status_code=502,
                media_type="text/plain",
                headers={"Cache-Control": "no-store"},
            )

        # Guardar en caché en memoria (solo éxitos: se escribe aquí y en el
        # ramo de caché-hit, donde siempre hay una entrada válida)
        _THUMB_CACHE[url] = {"data": content, "mime": content_type, "ts": time.time()}
        # Limpiar cachés viejas si crece demasiado
        if len(_THUMB_CACHE) > 200:
            now = time.time()
            stale = [
                k for k, v in _THUMB_CACHE.items() if (now - v["ts"]) > _THUMB_CACHE_TTL
            ]
            for k in stale:
                del _THUMB_CACHE[k]

        # Sin Access-Control-Allow-Origin a mano: lo añade el middleware
        # CORS solo para los orígenes permitidos (un `*` aquí hacía
        # legible la respuesta desde CUALQUIER web, que era justo la
        # mitad del agujero de exfiltración del proxy).
        return Response(
            content=content,
            media_type=content_type,
            headers={
                "Cache-Control": "public, max-age=604800, immutable",  # 7 días
                "X-Content-Type-Options": "nosniff",
            },
        )


def _startup_warmup():
    """Pre-cargar datos al iniciar."""
    # 0,5 s de margen (antes 2 s): lo justo para que uvicorn termine de
    # levantarse; el warmup corre en hilo daemon y no bloquea nada.
    time.sleep(0.5)
    try:
        from ytmusic_client import get_ytm

        from utils import extract_chart_items

        loop = asyncio.new_event_loop()
        asyncio.set_event_loop(loop)

        charts = get_ytm().get_charts(country="GT")
        if charts:
            songs_data = extract_chart_items(charts, limit=30, ytm=get_ytm())
            if songs_data:
                api_cache_set("trending", songs_data)
                logger.info("warmup ✓ %d trending songs cached", len(songs_data))
    except Exception as e:
        logger.warning("warmup: %s", e)


threading.Thread(target=_startup_warmup, daemon=True).start()

# Diagnóstico de la identidad de Windows: si el paquete sparse no está
# registrado, Task Manager separa los WebView2. Se comprueba en un hilo para
# no retrasar el arranque (en Linux/macOS no hace nada).
threading.Thread(target=avisar_si_falta_identidad, daemon=True).start()


# Entry point


def _crear_socket_servidor(host: str = API_HOST, port: int = API_PORT):
    """Socket TCP ya enlazado para pasárselo a uvicorn.

    Se comprueba antes si hay un listener activo (connect): si lo hay, el
    puerto es de otro proceso y no se toca. Si no, se enlaza con
    ``SO_REUSEADDR``, la misma política que usa uvicorn con varios workers:
    así reabrir justo después de cerrar no falla por conexiones en
    ``TIME_WAIT``. El ``bind`` de comprobación anterior, sin esa opción, era
    más estricto que uvicorn y podía abortar un arranque que habría ido bien.
    """
    if port:
        try:
            with socket.create_connection((host, port), timeout=0.25):
                logger.error(
                    "El puerto %s:%s ya está ocupado por otro proceso", host, port
                )
                return None
        except OSError:
            pass

    sock = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
    sock.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    try:
        sock.bind((host, port))
    except OSError as exc:
        sock.close()
        logger.error("No se pudo abrir %s:%s: %s", host, port, exc)
        return None
    return sock


def _precarga_pesada() -> None:
    """Importa yt-dlp/httpx con el servidor ya escuchando.

    Antes se pagaban en el import de ``main``, antes del bind: la app no veía
    ``/health`` hasta terminar. Aquí el coste queda fuera del camino crítico
    y la primera búsqueda/descarga ya los encuentra cargados.
    """
    time.sleep(0.4)
    inicio = time.perf_counter()
    try:
        import importlib

        importlib.import_module("httpx")
        importlib.import_module("yt_dlp")
        logger.info(
            "precarga de httpx/yt-dlp en %.0f ms",
            (time.perf_counter() - inicio) * 1000,
        )
    except Exception as exc:  # noqa: BLE001 - la precarga nunca debe tumbar nada
        logger.warning("precarga de módulos pesados: %s", exc)


def _arrancar_servidor() -> int:
    """Crea el servidor, lo enlaza y espera hasta el cierre ordenado."""
    global _servidor_uvicorn
    import uvicorn

    logger.info("OpenWave Backend %s — http://%s:%s", APP_VERSION, API_HOST, API_PORT)
    logger.info("app importada en %.0f ms", (time.perf_counter() - _T0) * 1000)

    if _cierre_pedido:
        logger.info("cierre pedido durante el arranque; no se abre el puerto")
        return 0

    sock = _crear_socket_servidor()
    if sock is None:
        return 1

    config = uvicorn.Config(
        app,
        reload=False,
        log_level="info",
        # Sin access log: en la app instalada el stderr va a backend.err.log
        # y cada petición saturaría el fichero sin aportar nada (la app ya
        # loguea lo importante en openwave.log).
        access_log=False,
        # Una descarga o un SSE abierto no puede retener el cierre para
        # siempre: uvicorn deja de aceptar y, a los 2 s, corta lo que quede.
        timeout_graceful_shutdown=2,
    )
    servidor = uvicorn.Server(config)
    _servidor_uvicorn = servidor
    # Si el cierre llegó entre la comprobación de arriba y este punto, el
    # hilo vigía no vio servidor todavía. Se aplica aquí.
    if _cierre_pedido:
        servidor.should_exit = True

    threading.Thread(
        target=_precarga_pesada, name="openwave-precarga", daemon=True
    ).start()

    try:
        servidor.run(sockets=[sock])
    except SystemExit as exc:
        logger.error(
            "El servidor no pudo arrancar (¿puerto %s ocupado?): %s", API_PORT, exc
        )
        return exc.code if isinstance(exc.code, int) else 1
    finally:
        _servidor_uvicorn = None
    logger.info("backend detenido")
    return 0


if __name__ == "__main__":
    sys.exit(_arrancar_servidor())
