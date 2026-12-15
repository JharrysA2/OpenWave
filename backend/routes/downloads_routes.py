"""OpenWave Backend — Rutas de gestión de descargas."""

import asyncio
import json
import threading

from cache import download_progress
from config import COVERS_DIR, LYRICS_DIR, MUSIC_DIR
from db import _parse_thumbs_json, get_db
from downloads import do_download, get_mp3_path
from fastapi import APIRouter, HTTPException, Request
from fastapi.responses import StreamingResponse
from logging_config import get_logger
from rate_limit import limiter

from utils import cover_local_url, require_valid_video_id

logger = get_logger(__name__)

router = APIRouter()

# Tope del SSE de progreso: sin él, un yt-dlp colgado contestaba
# {"status": "downloading"} para SIEMPRE (conexión abierta indefinida +
# spinner infinito en el cliente). 10 min > cualquier descarga real
# (ffmpeg tiene timeout de 300 s por etapa).
_SSE_MAX_SECONDS = 600.0
# Igual que en /video/progress: GZipMiddleware retiene los frames pequeños de
# un text/event-stream; identity deja pasar el SSE sin comprimir.
_SSE_HEADERS = {
    "Cache-Control": "no-cache",
    "Content-Encoding": "identity",
    "X-Accel-Buffering": "no",
}


def _row_get(row, key: str, default: str = "") -> str:
    """Leer una columna tolerando tablas antiguas sin ella."""
    try:
        return row[key] or default
    except (IndexError, KeyError):
        return default


@router.post("/download/{video_id}")
@limiter.limit("30/minute")
async def start_download(video_id: str, request: Request):
    """Iniciar descarga de una canción."""
    require_valid_video_id(video_id)
    body = await request.json()
    # Idempotencia rápida: si ya está descargada o hay una descarga en curso,
    # no lanzar otro yt-dlp (la descarga automática y el botón manual pueden
    # coincidir sobre la misma canción).
    if get_mp3_path(video_id).exists():
        return {"ok": True, "already": True, "downloaded": True}
    if (download_progress.get(video_id) or {}).get("status") in (
        "downloading",
        "converting",
        "saving",
    ):
        return {"ok": True, "already": True}
    # Iniciar en background thread
    thread = threading.Thread(
        target=do_download,
        args=(
            video_id,
            body.get("title", ""),
            body.get("artist", ""),
            body.get("thumbnail", ""),
            int(body.get("duration", 0) or 0),
            body.get("album_title", "") or body.get("albumTitle", ""),
            body.get("album_type", "") or body.get("albumType", ""),
            body.get("album_browse_id", "") or body.get("albumBrowseId", ""),
            body.get("artist_browse_id", "") or body.get("artistBrowseId", ""),
        ),
        kwargs={
            "thumbnails": body.get("thumbnails", []),
            "quality": body.get("quality", "") or "192",
            "year": body.get("year", "") or "",
        },
        daemon=True,
    )
    thread.start()
    return {"ok": True}


def _album_key(browse_id: str) -> str:
    return f"album:{browse_id}"


def _download_album_thread(key: str, body: dict, tracks: list):
    """Descargar un álbum completo de forma secuencial (thread aparte).

    Reutiliza do_download por pista (que ya es idempotente) y expone un
    progreso agregado en download_progress[key].
    """
    total = len(tracks)
    errors = 0
    download_progress[key] = {
        "status": "downloading",
        "progress": 0,
        "done": 0,
        "total": total,
        "current": "",
    }
    try:
        for i, t in enumerate(tracks):
            vid = t.get("videoId") or t.get("video_id") or ""
            if not vid:
                continue
            download_progress[key] = {
                "status": "downloading",
                "progress": round(i / total * 100, 1),
                "done": i,
                "total": total,
                "current": t.get("title", ""),
            }
            do_download(
                vid,
                t.get("title", ""),
                t.get("artist", ""),
                t.get("thumbnail", "") or body.get("thumbnail", ""),
                int(t.get("duration", 0) or 0),
                album_title=t.get("albumTitle", "")
                or t.get("album_title", "")
                or body.get("title", ""),
                album_type=t.get("albumType", "")
                or t.get("album_type", "")
                or body.get("type", ""),
                album_browse_id=body.get("browseId", ""),
                artist_browse_id=body.get("artistBrowseId", ""),
                thumbnails=t.get("thumbnails") or body.get("thumbnails") or [],
                quality=body.get("quality", "") or "192",
                year=body.get("year", "") or "",
            )
            if download_progress.get(vid, {}).get("status") == "error":
                errors += 1
        status = "error" if errors == total else "done"
        download_progress[key] = {
            "status": status,
            "progress": 100,
            "done": total,
            "total": total,
            "errors": errors,
            "current": "",
        }
    except Exception as e:  # noqa: BLE001
        logger.exception("album download failed: %s", e)
        download_progress[key] = {"status": "error", "progress": 0, "error": str(e)}


@router.post("/downloads/album")
@limiter.limit("5/minute")
async def download_album(request: Request):
    """Descargar todas las canciones de un álbum (progreso agregado)."""
    body = await request.json()
    tracks = [t for t in (body.get("tracks") or []) if t.get("videoId")]
    if not tracks:
        raise HTTPException(status_code=400, detail="No hay canciones en el álbum")
    key = _album_key(body.get("browseId") or body.get("title") or "")
    current = download_progress.get(key, {})
    if current.get("status") == "downloading":
        return {"ok": True, "already": True}
    thread = threading.Thread(
        target=_download_album_thread, args=(key, body, tracks), daemon=True
    )
    thread.start()
    return {"ok": True, "total": len(tracks)}


@router.get("/download/progress/album/{browse_id}")
async def download_album_progress(browse_id: str):
    """SSE con el progreso agregado de una descarga de álbum."""
    key = _album_key(browse_id)

    async def event_stream():
        elapsed = 0.0
        while True:
            progress = download_progress.get(key)
            if progress is None:
                progress = {
                    "status": "downloading",
                    "progress": 0,
                    "done": 0,
                    "total": 0,
                }
            yield f"data: {json.dumps(progress)}\n\n"
            if progress.get("status") in ("done", "error"):
                break
            if elapsed >= _SSE_MAX_SECONDS:
                # Cerrar con error explícito en vez de quedarse abierto
                # para siempre (la descarga puede seguir en su thread).
                yield 'data: {"status": "error", "error": "timeout"}\n\n'
                break
            await asyncio.sleep(0.5)
            elapsed += 0.5

    return StreamingResponse(
        event_stream(), media_type="text/event-stream", headers=_SSE_HEADERS
    )


@router.get("/download/progress/{video_id}")
async def download_progress_route(video_id: str):
    """SSE endpoint para progreso de descarga."""
    require_valid_video_id(video_id)

    async def event_stream():
        elapsed = 0.0
        while True:
            progress = download_progress.get(
                video_id, {"status": "downloading", "progress": 0}
            )
            yield f"data: {json.dumps(progress)}\n\n"
            if progress.get("status") in ("done", "error"):
                break
            if elapsed >= _SSE_MAX_SECONDS:
                yield 'data: {"status": "error", "error": "timeout"}\n\n'
                break
            await asyncio.sleep(0.5)
            elapsed += 0.5

    return StreamingResponse(
        event_stream(), media_type="text/event-stream", headers=_SSE_HEADERS
    )


@router.get("/downloads")
async def list_downloads():
    """Listar canciones descargadas."""
    loop = asyncio.get_running_loop()

    def _read():
        with get_db() as conn:
            rows = conn.execute(
                "SELECT * FROM downloads ORDER BY downloaded_at DESC"
            ).fetchall()
        songs = []
        for r in rows:
            mp3_path = get_mp3_path(r["video_id"])
            size = mp3_path.stat().st_size if mp3_path.exists() else 0
            parsed_thumbs = _parse_thumbs_json(r["thumbnails"])

            songs.append(
                {
                    "videoId": r["video_id"],
                    "title": r["title"],
                    "artist": r["artist"],
                    "thumbnail": r["thumbnail"],
                    "thumbnails": parsed_thumbs,
                    "duration": r["duration"],
                    "downloaded": True,
                    "coverLocal": cover_local_url(r["video_id"]),
                    "size": size,
                    "albumTitle": r["album_title"] or "",
                    "albumType": r["album_type"] or "",
                    "albumBrowseId": _row_get(r, "album_browse_id"),
                    "artistBrowseId": _row_get(r, "artist_browse_id"),
                }
            )
        return songs

    return await loop.run_in_executor(None, _read)


@router.delete("/downloads/all")
@limiter.limit("10/minute")
async def delete_all_downloads(request: Request):
    """Eliminar todas las descargas."""
    for f in MUSIC_DIR.glob("*.mp3"):
        f.unlink()
    for f in MUSIC_DIR.glob("*.json"):
        f.unlink()
    for f in COVERS_DIR.glob("*.jpg"):
        f.unlink()
    for f in LYRICS_DIR.glob("*.lrc"):
        f.unlink()
    with get_db() as conn:
        conn.execute("DELETE FROM downloads")
    return {"ok": True}


@router.delete("/downloads/{video_id}")
@limiter.limit("10/minute")
async def delete_download(request: Request, video_id: str):
    """Eliminar una descarga."""
    require_valid_video_id(video_id)
    mp3_path = get_mp3_path(video_id)
    if mp3_path.exists():
        mp3_path.unlink()
    # Eliminar cover
    cover = COVERS_DIR / f"{video_id}.jpg"
    if cover.exists():
        cover.unlink()
    # Eliminar lyrics
    lrc = LYRICS_DIR / f"{video_id}.lrc"
    if lrc.exists():
        lrc.unlink()
    # Eliminar metadata
    meta = MUSIC_DIR / f"{video_id}.json"
    if meta.exists():
        meta.unlink()
    with get_db() as conn:
        conn.execute("DELETE FROM downloads WHERE video_id=?", (video_id,))
    return {"ok": True}


@router.post("/downloads/delete")
@limiter.limit("10/minute")
async def delete_selected_downloads(request: Request):
    """Eliminar descargas seleccionadas."""
    body = await request.json()
    video_ids = body.get("videoIds", [])
    for vid in video_ids:
        require_valid_video_id(vid)
        mp3 = get_mp3_path(vid)
        if mp3.exists():
            mp3.unlink()
        cover = COVERS_DIR / f"{vid}.jpg"
        if cover.exists():
            cover.unlink()
        lrc = LYRICS_DIR / f"{vid}.lrc"
        if lrc.exists():
            lrc.unlink()
    with get_db() as conn:
        placeholders = ",".join("?" for _ in video_ids)
        conn.execute(
            f"DELETE FROM downloads WHERE video_id IN ({placeholders})",
            video_ids,
        )
    return {"ok": True}
