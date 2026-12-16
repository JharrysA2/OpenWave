#!/usr/bin/env python3
"""Medición reproducible del backend Rust de OpenWave.

Mide, en un directorio de datos temporal y aislado (`OPENWAVE_DATA_DIR`,
`HOME` vacío):
  - `/health` en frío y en caliente (pared y `uptime_ms`), cierre ordenado;
  - RSS/VmHWM/hilos de `/proc/<pid>/status`;
  - tamaños de binario, staging y paquetes locales si existen;
  - opcionalmente (--network) búsqueda, primera muestra de audio, streaming
    concurrente y, con --full, descarga MP3 y preparación de vídeo con el clip
    público corto jNQXAC9IVRw (mismo método que docs/research/rust-backend/
    f0-baseline.md).

No necesita dependencias externas (solo biblioteca estándar de Python 3).
Uso:
  ./scripts/measure-rust-backend.py
  ./scripts/measure-rust-backend.py --network --full --out /tmp/medida.json
"""

from __future__ import annotations

import argparse
import http.client
import json
import os
import shutil
import statistics
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
DEFAULT_BACKEND = ROOT / "src-tauri" / "target" / "release" / "openwave-backend"
DEFAULT_STAGING = ROOT / "build" / "staging-linux"
PORT = 18765
CLIP = "jNQXAC9IVRw"


def _advise_dontneed(path: Path) -> None:
    if not hasattr(os, "posix_fadvise"):
        return
    try:
        with open(path, "rb", buffering=0) as f:
            os.posix_fadvise(f.fileno(), 0, 0, os.POSIX_FADV_DONTNEED)
    except OSError:
        pass


def drop_payload_cache(backend: Path, staging: Path) -> None:
    for path in [backend]:
        if path.is_file():
            _advise_dontneed(path)
    if not staging.is_dir():
        return
    for _root, _dirs, files in os.walk(staging):
        for name in files:
            p = Path(_root) / name
            if p.is_file() and not p.is_symlink():
                _advise_dontneed(p)


def staging_env(staging: Path) -> dict[str, str]:
    env: dict[str, str] = {}
    candidates = {
        "OPENWAVE_YTDLP": ["yt-dlp/yt-dlp_linux", "yt-dlp/yt-dlp"],
        "OPENWAVE_QJS": ["qjs/qjs"],
        "OPENWAVE_FFMPEG": ["ffmpeg/ffmpeg"],
    }
    for key, rels in candidates.items():
        for rel in rels:
            p = staging / rel
            if p.is_file():
                env[key] = str(p)
                break
    return env


def rss_mib(pid: int) -> dict:
    status = Path(f"/proc/{pid}/status")
    valores: dict[str, str] = {}
    try:
        for line in status.read_text().splitlines():
            if ":" in line:
                k, v = line.split(":", 1)
                valores[k.strip()] = v.strip()
    except OSError:
        return {}
    out: dict[str, object] = {}
    for campo, clave in (("VmRSS", "rss_mib"), ("VmHWM", "hwm_mib")):
        raw = valores.get(campo, "")
        if raw.endswith("kB"):
            out[clave] = round(int(raw.split()[0]) / 1024.0, 1)
    threads = valores.get("Threads")
    if threads:
        out["threads"] = int(threads)
    return out


def mediana(valores: list[float]) -> float:
    return statistics.median(valores) if valores else 0.0


def resumen(valores: list[float]) -> dict:
    return {
        "mediana": round(mediana(valores), 4),
        "min": round(min(valores), 4) if valores else 0.0,
        "max": round(max(valores), 4) if valores else 0.0,
        "corridas": [round(v, 4) for v in valores],
    }


class Backend:
    def __init__(
        self,
        backend: Path,
        *,
        data_dir: Path,
        home_dir: Path,
        port: int,
        staging: Path,
        cold: bool,
    ) -> None:
        self.backend = backend
        self.data_dir = data_dir
        self.home_dir = home_dir
        self.port = port
        self.cold = cold
        self.staging = staging
        self.proc: subprocess.Popen | None = None

    def _env(self) -> dict[str, str]:
        env = {
            "PATH": os.environ.get("PATH", "/usr/local/bin:/usr/bin:/bin"),
            "HOME": str(self.home_dir),
            "OPENWAVE_DATA_DIR": str(self.data_dir),
            "OPENWAVE_API_PORT": str(self.port),
            "OPENWAVE_LIFECYCLE_STDIN": "1",
            "OPENWAVE_APP_VERSION": "1.4.0",
            "RUST_LOG": "warn",
        }
        env.update(staging_env(self.staging))
        return env

    def start(self) -> float:
        if self.cold:
            drop_payload_cache(self.backend, self.staging)
        inicio = time.perf_counter()
        self.proc = subprocess.Popen(
            [str(self.backend)],
            stdin=subprocess.PIPE,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
            env=self._env(),
            cwd=str(self.home_dir),
        )
        return inicio

    def wait_health(self, timeout: float = 10.0) -> tuple[float, dict]:
        if self.proc is None:
            raise RuntimeError("proceso no iniciado")
        deadline = time.perf_counter() + timeout
        last = ""
        while time.perf_counter() < deadline:
            if self.proc.poll() is not None:
                raise RuntimeError(f"el backend salió antes de /health (código {self.proc.returncode})")
            conn = http.client.HTTPConnection("127.0.0.1", self.port, timeout=0.5)
            try:
                conn.request("GET", "/health")
                resp = conn.getresponse()
                body = resp.read()
                if resp.status == 200:
                    t = time.perf_counter()
                    return t, json.loads(body)
                last = f"HTTP {resp.status}"
            except OSError as exc:
                last = str(exc)
            finally:
                conn.close()
            time.sleep(0.005)
        raise RuntimeError(f"timeout esperando /health: {last}")

    def stop(self, timeout: float = 5.0) -> float:
        if self.proc is None:
            return 0.0
        inicio = time.perf_counter()
        try:
            if self.proc.stdin:
                self.proc.stdin.write(b"shutdown\n")
                self.proc.stdin.flush()
                self.proc.stdin.close()
        except OSError:
            pass
        try:
            self.proc.wait(timeout=timeout)
        except subprocess.TimeoutExpired:
            self.proc.kill()
            self.proc.wait(timeout=2)
        elapsed = time.perf_counter() - inicio
        self.proc = None
        return elapsed


def request(
    port: int,
    method: str,
    path: str,
    *,
    headers: dict[str, str] | None = None,
    body: bytes | None = None,
    read_bytes: int | None = None,
    timeout: float = 60.0,
) -> tuple[int, dict[str, str], bytes, float]:
    inicio = time.perf_counter()
    conn = http.client.HTTPConnection("127.0.0.1", port, timeout=timeout)
    try:
        conn.request(method, path, body=body, headers=headers or {})
        resp = conn.getresponse()
        data = resp.read(read_bytes) if read_bytes is not None else resp.read()
        elapsed = time.perf_counter() - inicio
        cabeceras = {k.lower(): v for k, v in resp.getheaders()}
        return resp.status, cabeceras, data, elapsed
    finally:
        conn.close()


def follow_sse(port: int, path: str, timeout: float = 120.0) -> tuple[str, float]:
    inicio = time.perf_counter()
    conn = http.client.HTTPConnection("127.0.0.1", port, timeout=timeout)
    ultimo: dict = {}
    try:
        conn.request("GET", path)
        resp = conn.getresponse()
        while True:
            linea = resp.readline()
            if not linea:
                break
            texto = linea.decode("utf-8", "replace").strip()
            if texto.startswith("data:"):
                try:
                    ultimo = json.loads(texto[5:].strip())
                except ValueError:
                    continue
                if ultimo.get("status") in ("done", "error", "sin_video"):
                    break
    finally:
        conn.close()
    return str(ultimo.get("status", "sin_respuesta")), time.perf_counter() - inicio


def medir_arranque(
    backend: Path,
    staging: Path,
    runs: int,
    port: int,
    base_tmp: Path,
) -> dict:
    resultados: dict = {}

    cold_wall: list[float] = []
    cold_uptime: list[float] = []
    cold_close: list[float] = []
    cold_rss: dict = {}
    warm_wall: list[float] = []
    warm_uptime: list[float] = []
    warm_close: list[float] = []
    warm_rss: dict = {}

    warm_data = base_tmp / "warm-data"
    warm_home = base_tmp / "warm-home"
    warm_data.mkdir(parents=True, exist_ok=True)
    warm_home.mkdir(parents=True, exist_ok=True)

    for i in range(runs):
        data = base_tmp / f"cold-data-{i}"
        home = base_tmp / f"cold-home-{i}"
        data.mkdir(parents=True, exist_ok=True)
        home.mkdir(parents=True, exist_ok=True)
        srv = Backend(
            backend,
            data_dir=data,
            home_dir=home,
            port=port,
            staging=staging,
            cold=True,
        )
        inicio = srv.start()
        t_health, health = srv.wait_health()
        pared = t_health - inicio
        rss = rss_mib(srv.proc.pid) if srv.proc else {}
        cierre = srv.stop()
        cold_wall.append(pared)
        cold_uptime.append(health.get("uptime_ms", 0) / 1000.0)
        cold_close.append(cierre)
        if i == 0:
            cold_rss = rss

    for _ in range(runs):
        srv = Backend(
            backend,
            data_dir=warm_data,
            home_dir=warm_home,
            port=port,
            staging=staging,
            cold=False,
        )
        inicio = srv.start()
        t_health, health = srv.wait_health()
        pared = t_health - inicio
        rss = rss_mib(srv.proc.pid) if srv.proc else {}
        cierre = srv.stop()
        warm_wall.append(pared)
        warm_uptime.append(health.get("uptime_ms", 0) / 1000.0)
        warm_close.append(cierre)
        if not warm_rss:
            warm_rss = rss

    # Reposo: proceso nuevo, /health y 4 s después del arranque.
    srv = Backend(
        backend,
        data_dir=warm_data,
        home_dir=warm_home,
        port=port,
        staging=staging,
        cold=False,
    )
    srv.start()
    srv.wait_health()
    tras_health = rss_mib(srv.proc.pid) if srv.proc else {}
    time.sleep(4)
    reposo = rss_mib(srv.proc.pid) if srv.proc else {}
    srv.stop()

    resultados["health_frio"] = {
        "pared_s": resumen(cold_wall),
        "uptime_ms_s": resumen(cold_uptime),
        "cierre_s": resumen(cold_close),
        "rss_tras_health": cold_rss,
    }
    resultados["health_caliente"] = {
        "pared_s": resumen(warm_wall),
        "uptime_ms_s": resumen(warm_uptime),
        "cierre_s": resumen(warm_close),
        "rss_tras_health": warm_rss,
    }
    resultados["reposo_4s"] = {"tras_health": tras_health, "reposo": reposo}
    return resultados


def tamano_arbol(path: Path) -> dict:
    if not path.exists():
        return {"bytes": 0, "mib": 0.0, "ficheros": 0, "symlinks": 0}
    total = 0
    ficheros = 0
    symlinks = 0
    if path.is_file():
        return {"bytes": path.stat().st_size, "mib": round(path.stat().st_size / 1048576, 2), "ficheros": 1, "symlinks": 0}
    for root, dirs, files in os.walk(path):
        for name in files:
            p = Path(root) / name
            if p.is_symlink():
                symlinks += 1
                continue
            try:
                total += p.stat().st_size
                ficheros += 1
            except OSError:
                pass
        for name in dirs:
            p = Path(root) / name
            if p.is_symlink():
                symlinks += 1
    return {
        "bytes": total,
        "mib": round(total / 1048576, 2),
        "ficheros": ficheros,
        "symlinks": symlinks,
    }


def medir_tamanos(backend: Path, staging: Path) -> dict:
    partes = {}
    for nombre in ["backend", "yt-dlp", "qjs", "ffmpeg", "licenses"]:
        partes[nombre] = tamano_arbol(staging / nombre)
    total_staging = sum(p["bytes"] for p in partes.values())
    paquetes = {}
    rutas = {
        "deb": list((ROOT / "src-tauri" / "target" / "release" / "bundle" / "deb").glob("OpenWave_*_amd64.deb")),
        "appimage": list(
            (ROOT / "src-tauri" / "target" / "release" / "bundle" / "appimage").glob(
                "OpenWave_*_amd64.AppImage"
            )
        ),
        "arch": list((ROOT / "packaging" / "arch").glob("openwave-*-x86_64.pkg.tar.zst")),
        "msi": list((ROOT / "build" / "windows").glob("OpenWave-*.msi")),
    }
    for clave, candidatos in rutas.items():
        if candidatos:
            p = max(candidatos, key=lambda x: x.stat().st_mtime)
            size = p.stat().st_size
            paquetes[clave] = {
                "ruta": str(p.relative_to(ROOT)),
                "bytes": size,
                "mib": round(size / 1048576, 2),
            }
    return {
        "binario_backend": {
            "bytes": backend.stat().st_size if backend.is_file() else 0,
            "mib": round(backend.stat().st_size / 1048576, 2) if backend.is_file() else 0.0,
        },
        "staging": partes,
        "staging_total": {
            "bytes": total_staging,
            "mib": round(total_staging / 1048576, 2),
            "ficheros": sum(p["ficheros"] for p in partes.values()),
        },
        "paquetes": paquetes,
    }


def medir_red(
    backend: Path,
    staging: Path,
    port: int,
    base_tmp: Path,
    *,
    full: bool,
) -> dict:
    data = base_tmp / "net-data"
    home = base_tmp / "net-home"
    data.mkdir(parents=True, exist_ok=True)
    home.mkdir(parents=True, exist_ok=True)
    srv = Backend(
        backend, data_dir=data, home_dir=home, port=port, staging=staging, cold=False
    )
    srv.start()
    try:
        srv.wait_health()
        out: dict = {}
        status, _, body, t = request(
            port,
            "GET",
            "/search?q=Daft%20Punk&limit=10",
            timeout=45,
        )
        data_json = json.loads(body) if status == 200 else {}
        out["search_frio"] = {
            "http": status,
            "s": round(t, 4),
            "canciones": len(data_json.get("results", []))
            if isinstance(data_json, dict)
            else 0,
        }
        status_c, _, _, tc = request(port, "GET", "/search?q=Daft%20Punk&limit=10", timeout=10)
        out["search_cache"] = {"http": status_c, "s": round(tc, 4)}

        # Primera muestra de audio: cabeceras + primeros 1024 B.
        status, headers, body, t_cold = request(
            port,
            "GET",
            f"/stream/play/{CLIP}?quality=standard",
            headers={"Range": "bytes=0-"},
            read_bytes=1024,
            timeout=60,
        )
        out["stream_play_frio"] = {
            "http": status,
            "ttfb_s": round(t_cold, 4),
            "content_type": headers.get("content-type"),
            "content_range": headers.get("content-range"),
            "bytes_leidos": len(body),
        }
        status, headers, body, t_warm = request(
            port,
            "GET",
            f"/stream/play/{CLIP}?quality=standard",
            headers={"Range": "bytes=0-"},
            read_bytes=1024,
            timeout=30,
        )
        out["stream_play_caliente"] = {
            "http": status,
            "ttfb_s": round(t_warm, 4),
            "bytes_leidos": len(body),
        }

        # Concurrencia de streaming: 4 peticiones simultáneas con URL caliente.
        resultados = []
        errores = []

        def worker() -> None:
            try:
                st, _hd, bd, tt = request(
                    port,
                    "GET",
                    f"/stream/play/{CLIP}?quality=standard",
                    headers={"Range": "bytes=0-"},
                    read_bytes=1024,
                    timeout=30,
                )
                resultados.append((st, len(bd), tt))
            except OSError as exc:
                errores.append(str(exc))

        hilos = [threading.Thread(target=worker) for _ in range(4)]
        inicio = time.perf_counter()
        for h in hilos:
            h.start()
        for h in hilos:
            h.join()
        total = time.perf_counter() - inicio
        out["stream_play_4_concurrente"] = {
            "total_s": round(total, 4),
            "peticiones_ok": sum(1 for r in resultados if r[0] == 206),
            "peticiones": len(resultados),
            "ttfb_s": [round(r[2], 4) for r in resultados],
            "errores": errores,
        }

        if full:
            body = json.dumps(
                {
                    "title": "Me at the zoo",
                    "artist": "jawed",
                    "thumbnail": f"https://i.ytimg.com/vi/{CLIP}/hqdefault.jpg",
                    "duration": 19,
                    "quality": "192",
                    "year": "2005",
                }
            ).encode()
            status, _, _, _ = request(
                port,
                "POST",
                f"/download/{CLIP}",
                headers={"Content-Type": "application/json"},
                body=body,
                timeout=15,
            )
            out["download_post_http"] = status
            estado, t_dl = follow_sse(port, f"/download/progress/{CLIP}", timeout=120)
            mp3 = data / "downloads" / f"{CLIP}.mp3"
            out["download_mp3"] = {
                "estado": estado,
                "s": round(t_dl, 4),
                "bytes": mp3.stat().st_size if mp3.is_file() else 0,
            }

            status, _, _, _ = request(
                port,
                "POST",
                f"/video/prepare/{CLIP}?oficial=0&max_alto=720",
                timeout=15,
            )
            out["video_prepare_post_http"] = status
            estado, t_vid = follow_sse(port, f"/video/progress/{CLIP}", timeout=180)
            videos = [
                p
                for p in (data / "video").glob(f"{CLIP}.*")
                if p.suffix.lower() in (".mp4", ".webm")
            ]
            out["video_prepare"] = {
                "estado": estado,
                "s": round(t_vid, 4),
                "bytes": videos[0].stat().st_size if videos else 0,
            }
        return out
    finally:
        srv.stop()


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--backend", type=Path, default=DEFAULT_BACKEND)
    parser.add_argument("--staging", type=Path, default=DEFAULT_STAGING)
    parser.add_argument("--runs", type=int, default=3)
    parser.add_argument("--port", type=int, default=PORT)
    parser.add_argument("--network", action="store_true", help="incluye pruebas con red real")
    parser.add_argument("--full", action="store_true", help="con --network: descarga y vídeo")
    parser.add_argument("--out", type=Path, help="escribir el JSON de resultados")
    args = parser.parse_args()

    backend = args.backend.resolve()
    staging = args.staging.resolve()
    if not backend.is_file():
        print(f"ERROR: no existe el binario {backend}; compila con cargo build --release -p openwave-backend", file=sys.stderr)
        return 2
    if not os.access(backend, os.X_OK):
        print(f"ERROR: {backend} no es ejecutable", file=sys.stderr)
        return 2

    base_tmp = Path(tempfile.mkdtemp(prefix="openwave-measure-rust-"))
    try:
        resultado: dict = {
            "fecha": time.strftime("%Y-%m-%d %H:%M:%S"),
            "backend": str(backend),
            "staging": str(staging),
            "equipo": {
                "cpus": os.cpu_count(),
            },
        }
        resultado["arranque"] = medir_arranque(
            backend, staging, args.runs, args.port, base_tmp
        )
        resultado["tamanos"] = medir_tamanos(backend, staging)
        if args.network:
            resultado["red"] = medir_red(
                backend, staging, args.port, base_tmp, full=args.full
            )
        texto = json.dumps(resultado, ensure_ascii=False, indent=2)
        if args.out:
            args.out.write_text(texto + "\n", encoding="utf-8")
        print(texto)
        return 0
    finally:
        shutil.rmtree(base_tmp, ignore_errors=True)


if __name__ == "__main__":
    sys.exit(main())
