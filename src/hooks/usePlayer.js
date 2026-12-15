import { useState, useRef, useCallback, useEffect } from "react";
import { api } from "../utils/api";
import { withHDThumbnails, withLocalCover } from "../utils/thumbnails";
import { getLyricsOverride } from "../utils/lyricsOverrides";
import { usePerformance } from "../contexts/PerformanceContext";

// Cachés de módulo para no leer localStorage en cada render.

const SW_QUEUE_KEY = "sw_queue";
const SW_VOLUME_KEY = "sw_volume";
/**
 * Throttle de la persistencia del volumen: el slider escribe con cada
 * mousemove (eventos de entrada a caudal) y localStorage es I/O síncrona.
 * Cabecera + cola: como mucho una escritura cada 300 ms y el último valor
 * siempre acaba guardado al terminar la ráfaga.
 */
const VOLUME_PERSIST_MS = 300;

/** Caché de volumen en localStorage. */
let _cachedVolume = null;

function loadPersistedQueue() {
  try {
    const raw = localStorage.getItem(SW_QUEUE_KEY);
    if (raw) {
      const parsed = JSON.parse(raw);
      const queue = Array.isArray(parsed?.queue) ? parsed.queue : [];
      const rawIdx = Number(parsed?.queueIndex);
      const queueIndex =
        Number.isInteger(rawIdx) && rawIdx >= -1 && rawIdx < queue.length ? rawIdx : -1;
      return { queue, queueIndex };
    }
  } catch {}
  return { queue: [], queueIndex: -1 };
}

function loadPersistedVolume() {
  if (_cachedVolume !== null) return _cachedVolume;
  try {
    const raw = localStorage.getItem(SW_VOLUME_KEY);
    const v = raw === null ? NaN : Number(raw);
    _cachedVolume = Number.isFinite(v) ? Math.max(0, Math.min(1, v)) : 0.7;
  } catch {
    _cachedVolume = 0.7;
  }
  if (_cachedVolume === null || !Number.isFinite(_cachedVolume)) _cachedVolume = 0.7;
  return _cachedVolume;
}

/** Invalidar cache de volumen (llamar después de escribir) */
function invalidateVolumeCache() {
  _cachedVolume = null;
}

// Helpers fuera del hook.

function isPageHidden() {
  return typeof document !== "undefined" && document.visibilityState === "hidden";
}

// Programa un paso del fade con timeout de respaldo si rAF está pausado.
function scheduleFadeTick(cb) {
  let done = false;
  let rafId = null;
  let timerId = null;
  const run = () => {
    if (done) return;
    done = true;
    if (rafId !== null && typeof cancelAnimationFrame === "function") {
      try {
        cancelAnimationFrame(rafId);
      } catch {}
    }
    if (timerId !== null) clearTimeout(timerId);
    cb();
  };
  if (typeof requestAnimationFrame === "function") {
    rafId = requestAnimationFrame(run);
  }
  timerId = setTimeout(run, 50);
}

// Con el ajuste "Recomendar canciones similares" activo: si quedan ≤ N
// canciones por debajo de la actual, se rellena el final con más abajo.
const QUEUE_RECS_TAIL_MIN = 5;

// pickNextIdx: próxima canción de la cola
//    Compartida por handleNext Y por el crossfade — los DOS caminos deben
//    elegir igual (antes el crossfade bypaseaba el aleatorio: con crossfade
//    activo el shuffle no hacía nada).
//    - shuffle activo → aleatoria entre las que quedan por reproducir
//      (siempre canciones de la MISMA cola);
//    - si no → la siguiente.
//    idx < 0 (canción actual fuera de la cola) → todo cuenta como "por
//    hacer". Devuelve -1 si no queda nada por reproducir.
export function pickNextIdx(q, idx, shuffle) {
  if (!Array.isArray(q) || q.length === 0) return -1;
  const from = idx < 0 ? 0 : idx + 1;
  if (from > q.length - 1) return -1;
  if (!shuffle || q.length < 2) return from;
  const upcoming = q.length - from;
  if (upcoming < 2) return from;
  return from + Math.floor(Math.random() * upcoming);
}

export function usePlayer(
  toast,
  results = [],
  initialCrossfade = 0,
  initialQuality = "standard",
  initialDownloadQuality = "192",
  queueRecommendations = false,
  autoDownload = false,
  onAutoDownloaded = null,
) {
  const [currentSong, setCurrentSong] = useState(null);
  const [queue, setQueue] = useState(() => loadPersistedQueue().queue);
  const [isPlaying, setIsPlaying] = useState(false);
  const [streamLoading, setStreamLoading] = useState(false);
  const [duration, setDuration] = useState(0);
  const [volume, setVolume] = useState(loadPersistedVolume);
  const [crossfadeDuration, setCrossfadeDuration] = useState(initialCrossfade);
  const [shuffleActive, setShuffleActive] = useState(false);
  const [repeatMode, setRepeatMode] = useState("off"); // "off" | "one" | "all"
  const [lyricsOpen, setLyricsOpen] = useState(false);
  const [queueIndex, setQueueIndex] = useState(() => loadPersistedQueue().queueIndex);
  // Sincronizar el crossfade si cambia en Ajustes.
  useEffect(() => {
    setCrossfadeDuration(initialCrossfade);
  }, [initialCrossfade]);
  // Estado de rendimiento (sueño profundo y visibilidad).
  const { sleeping, visible } = usePerformance();

  useEffect(() => {
    try {
      localStorage.setItem(SW_QUEUE_KEY, JSON.stringify({ queue, queueIndex }));
    } catch {}
  }, [queue, queueIndex]);

  const audioRef = useRef(null);
  const nextAudioRef = useRef(null);
  const progressRef = useRef(0);
  const loggedSongRef = useRef(null);
  const currentlyPlayingSongRef = useRef(null);
  const queueIndexRef = useRef(queueIndex);
  queueIndexRef.current = queueIndex;
  const queueRef = useRef(queue);
  queueRef.current = queue;
  // Contexto de la cola: ids (en orden) del álbum/playlist que la originó.
  // null = cola sin contexto (reconstruida desde una canción suelta).
  // Se compara al volver a reproducir desde la misma pantalla para NO
  // resetear la cola si el usuario la reordenó o le añadió cosas.
  const queueContextRef = useRef(null);
  // Guard de obsolez de las recomendaciones: id de la canción que originó
  // la cola actual; respuestas de contextos anteriores se descartan.
  const queueRecsIdRef = useRef(null);
  // ¿La cola actual es una RADIO? (canción jugada fuera de la cola y de
  // una colección → la cola = [canción] + relacionadas). La radio nunca se
  // acaba: al llegar al final se AÑADEN +5 sin borrar nada, hasta salir
  // de esta cola. Las colecciones (álbum/playlist/...) la ponen a false.
  const queueIsRadioRef = useRef(false);
  // Ref de la setting para que playSong no se re-cree al cambiar el toggle.
  const queueRecsEnabledRef = useRef(queueRecommendations);
  queueRecsEnabledRef.current = queueRecommendations;
  // Mismo patrón para «Pausar historial»: ref siempre fresca para que el
  // log del crossfade (performCrossfade) no arrastre el valor antiguo ni
  // re-cree el callback al alternar el ajuste.
  // Petición de recomendaciones en vuelo: se reutiliza (en vez de duplicar)
  // y permite que handleNext espere el relleno al final de la cola.
  const queueRecsPendingRef = useRef(null); // clave videoId|limit|max en vuelo
  const queueRecsPromiseRef = useRef(null); // promesa de esa petición
  const fetchSongIdRef = useRef(null); // Para ignorar respuestas API de canciones anteriores
  // Token para descartar cargas viejas.
  const playReqRef = useRef(0);
  // true mientras playSong está cargando.
  const loadingRef = useRef(false);
  // Canción cargada realmente en <audio>.
  const loadedSongIdRef = useRef(null);
  // Seek pendiente de aplicar al asignar src.
  const pendingSeekRef = useRef(null);

  // Pre-cache: stream URLs, lyrics, thumbnails de las siguientes canciones
  const streamCacheRef = useRef({});
  const lyricsCacheRef = useRef({});
  const thumbnailCacheRef = useRef({}); // thumbnails HD por videoId
  const proxyRetryRef = useRef(false); // true durante la ventana de reintento proxy
  const proxyRetryTimerRef = useRef(null);
  const crossfadeActiveRef = useRef(false); // true durante crossfade activo
  const crossfadeIdRef = useRef(0); // cada crossfade tiene un ID único (para invalidar)
  const crossfadePendingRef = useRef(false); // true mientras playSong está en curso
  const crossfadeCooldownRef = useRef(0); // evita reintentos cada 300ms tras un fallo
  const seekCleanupRef = useRef(null);
  const preloadedImgsRef = useRef([]); // acumula img elements del pre-cache para limpieza (P5)
  const volumeRef = useRef(volume); // volumen actual para el fade loop (evita stale closures)
  const volumePersistRef = useRef({ last: 0, timer: null }); // throttle de escritura en localStorage
  volumeRef.current = volume;
  const qualityRef = useRef(initialQuality); // calidad de streaming (lectura fresca)
  qualityRef.current = initialQuality;
  const dlQualityRef = useRef(initialDownloadQuality); // calidad de descarga (Alta)
  dlQualityRef.current = initialDownloadQuality;
  const shuffleActiveRef = useRef(shuffleActive); // shuffle para performCrossfade
  shuffleActiveRef.current = shuffleActive;
  // Al cambiar Baja/Estándar/Alta se invalidan las URLs pre-cacheadas: sus
  // claves llevan la calidad (id|calidad), así que las de otra calidad no se
  // sirven por accidente.
  useEffect(() => {
    streamCacheRef.current = {};
  }, [initialQuality]);
  const handleNextRef = useRef(null); // red de seguridad: avanzar si el crossfade falla tras "ended"

  // ── Calidad Alta: ¿existe ya el MP3 local? (fetch crudo: api.get cachéa) ─
  const localExists = useCallback(async (videoId) => {
    try {
      const r = await fetch(`${api.base}/stream/exists/${videoId}`, { cache: "no-store" });
      if (!r.ok) return false;
      const d = await r.json();
      return !!d?.exists;
    } catch {
      return false;
    }
  }, []);

  // Descargas pedidas esta sesión.
  const downloadAskedRef = useRef(new Set());
  // Refs para que la descarga use ajustes frescos sin recrear callbacks.
  const autoDownloadRef = useRef(autoDownload);
  autoDownloadRef.current = autoDownload;
  const onAutoDownloadedRef = useRef(onAutoDownloaded);
  onAutoDownloadedRef.current = onAutoDownloaded;
  const autoDownloadInFlightRef = useRef(new Set());
  const autoDownloadNextRef = useRef(null);
  const autoDownloadRunnerRef = useRef(null);
  const recoveryInFlightRef = useRef(false);
  const lastProgressTickRef = useRef({ t: -1, at: 0 });
  const unmountedRef = useRef(false);

  const requestDownload = useCallback(async (song) => {
    if (!song?.videoId) return false;
    if (downloadAskedRef.current.has(song.videoId)) return true;
    // Reservar antes del POST para evitar descargas duplicadas.
    downloadAskedRef.current.add(song.videoId);
    try {
      await api.post(`/download/${song.videoId}`, {
        title: song.title,
        artist: song.artist,
        thumbnail: song.thumbnail,
        thumbnails: song.thumbnails || [],
        duration: song.duration,
        album_title: song.album || song.albumTitle || "",
        album_browse_id: song.albumBrowseId || "",
        artist_browse_id: song.artistBrowseId || "",
        // Misma palanca que SongOptionsSheet: Ajustes → Calidad de descarga.
        quality: dlQualityRef.current || "192",
        year: song.year || "",
      });
      return true;
    } catch {
      // Liberar el id para permitir reintentos.
      downloadAskedRef.current.delete(song.videoId);
      return false;
    }
  }, []);

  // Calidad Alta: pedir descarga (calidad de descarga) y esperar el MP3
  // Devuelve true si el archivo local está listo; false si conviene caer al
  // stream normal para no dejar la reproducción muda.
  const ensureDownloaded = useCallback(
    async (song, vigente = null) => {
      const cancelado = () =>
        (typeof vigente === "function" && !vigente()) || fetchSongIdRef.current !== song.videoId;
      if (cancelado()) return false;
      if (await localExists(song.videoId)) return !cancelado();
      if (cancelado()) return false;

      let asked = downloadAskedRef.current.has(song.videoId);
      if (!asked) asked = await requestDownload(song);
      if (cancelado()) return false;

      // Espera máxima: si nosotros lanzamos la descarga, bastante para que
      // baje + transcodifique; si el POST falló, solo un suspenso por si otra
      // vía ya la estaba descargando.
      const deadline = Date.now() + (asked ? 45_000 : 6_000);
      while (Date.now() < deadline) {
        await new Promise((r) => setTimeout(r, 700));
        if (cancelado()) return false; // pausa, otra canción o desmontaje
        if (await localExists(song.videoId)) return !cancelado();
      }
      if (asked) downloadAskedRef.current.delete(song.videoId);
      return false;
    },
    [localExists, requestDownload],
  );

  // normalizeThumbnails: Asegura que un song tenga thumbnails[] HD
  //    Si el song viene de history/downloads sin thumbnails[], genera las
  //    resoluciones HD desde la URL única y cachea el resultado.
  const normalizeThumbnails = useCallback((song) => {
    if (!song?.videoId) return song;

    // Si ya tiene thumbnails[] con al menos 2 entradas, usar tal cual
    if (song.thumbnails && Array.isArray(song.thumbnails) && song.thumbnails.length >= 2) {
      // Cachear por si otro song igual aparece sin thumbs
      if (!thumbnailCacheRef.current[song.videoId]) {
        thumbnailCacheRef.current[song.videoId] = song.thumbnails;
      }
      // Canción descargada → portada local de disco como primera fuente
      // (offline-first; identidad estable si no hay coverLocal).
      return withLocalCover(song);
    }

    // Verificar cache primero
    const cached = thumbnailCacheRef.current[song.videoId];
    if (cached) {
      return withLocalCover({
        ...song,
        thumbnails: cached,
        thumbnail: cached[cached.length - 1].url,
      });
    }

    // Siempre generar desde src URL o videoId — lógica compartida en utils/thumbnails
    const normalized = withHDThumbnails(song);
    if (normalized.thumbnails) {
      thumbnailCacheRef.current[song.videoId] = normalized.thumbnails;
    }
    return normalized;
  }, []);

  // Marcar la canción como descargada en el estado actual y la cola.
  const markSongDownloaded = useCallback(
    (videoId) => {
      if (!videoId) return;
      const coverLocal = `/music/covers/${videoId}.jpg`;
      const patch = (s) => {
        if (!s || s.videoId !== videoId) return s;
        if (s.downloaded && s.coverLocal) return s;
        return normalizeThumbnails({
          ...s,
          downloaded: true,
          coverLocal: s.coverLocal || coverLocal,
        });
      };
      setCurrentSong((prev) => {
        const next = patch(prev);
        if (next !== prev && currentlyPlayingSongRef.current?.videoId === videoId) {
          currentlyPlayingSongRef.current = next;
        }
        return next;
      });
      setQueue((q) => {
        let changed = false;
        const next = q.map((s) => {
          const p = patch(s);
          if (p !== s) changed = true;
          return p;
        });
        return changed ? next : q;
      });
    },
    [normalizeThumbnails],
  );

  // Descarga automática de la canción en reproducción.
  const autoDownloadSong = useCallback(
    (song) => {
      if (!song?.videoId || !autoDownloadRef.current) return;
      const id = song.videoId;
      if (song.downloaded) return;
      if (downloadAskedRef.current.has(id) || autoDownloadInFlightRef.current.has(id)) return;
      // Solo una descarga a la vez; las demás quedan pendientes.
      if (autoDownloadInFlightRef.current.size > 0) {
        autoDownloadNextRef.current = song;
        return;
      }
      autoDownloadInFlightRef.current.add(id);

      const run = async () => {
        let ok = false;
        try {
          if (await localExists(id)) {
            ok = true;
            if (!unmountedRef.current) {
              markSongDownloaded(id);
              onAutoDownloadedRef.current?.(song);
            }
            return;
          }
          if (!autoDownloadRef.current) return;
          if (!(await requestDownload(song))) return;
          const started = Date.now();
          while (
            !unmountedRef.current &&
            autoDownloadInFlightRef.current.has(id) &&
            Date.now() - started <= 120_000
          ) {
            await new Promise((r) => setTimeout(r, 1200));
            if (unmountedRef.current || !autoDownloadInFlightRef.current.has(id)) return;
            if (await localExists(id)) {
              ok = true;
              markSongDownloaded(id);
              onAutoDownloadedRef.current?.(song);
              return;
            }
          }
        } finally {
          // Si falló, permitir reintentar en la próxima reproducción.
          if (!ok) downloadAskedRef.current.delete(id);
          autoDownloadInFlightRef.current.delete(id);
          const next = autoDownloadNextRef.current;
          autoDownloadNextRef.current = null;
          if (next && next.videoId !== id && !unmountedRef.current) {
            setTimeout(() => {
              if (autoDownloadRef.current && !unmountedRef.current) {
                autoDownloadRunnerRef.current?.(next);
              }
            }, 0);
          }
        }
      };
      void run().catch(() => {});
    },
    [localExists, markSongDownloaded, requestDownload],
  );
  autoDownloadRunnerRef.current = autoDownloadSong;

  // Descarga automática tras 1,5 s de reproducción.
  useEffect(() => {
    if (
      !autoDownload ||
      !isPlaying ||
      streamLoading ||
      !currentSong?.videoId ||
      currentSong.downloaded
    ) {
      return undefined;
    }
    if (sleeping) return undefined;
    const id = setTimeout(() => {
      if (!unmountedRef.current) autoDownloadSong(currentSong);
    }, 1500);
    return () => clearTimeout(id);
  }, [autoDownload, isPlaying, streamLoading, currentSong, sleeping, autoDownloadSong]);

  // Crossfade simultáneo entre el audio actual y el siguiente. El feedback usa
  // currentlyPlayingSongRef para no leer un closure obsoleto.
  const performCrossfade = useCallback(
    async (cfId) => {
      // Encontrar la siguiente canción en la cola — MISMA lógica que
      // handleNext (pickNextIdx): con shuffle activo elige una aleatoria
      // de las que quedan. Antes el crossfade bypaseaba el aleatorio y,
      // con crossfade activo, el shuffle no hacía nada.
      const currentQ = queueRef.current;
      const currentIdx = queueIndexRef.current;

      let nextSong = null;
      let targetIdx = -1;
      if (currentQ.length > 0 && currentIdx >= 0 && currentIdx < currentQ.length - 1) {
        targetIdx = pickNextIdx(currentQ, currentIdx, shuffleActiveRef.current);
        if (targetIdx >= 0) nextSong = currentQ[targetIdx];
      }
      if (!nextSong || !nextSong.videoId) {
        crossfadeActiveRef.current = false;
        return;
      }

      // SHUFFLE: intercambiar la elegida con la del hueco "siguiente"
      // ANTES del fade, para que la cola (panel) muestre realmente lo que
      // está sonando. Si el fade se aborta, handleNext re-elegirá: los
      // swaps solo reordenan, nunca pierden canciones.
      if (targetIdx !== currentIdx + 1) {
        setQueue((q) => {
          const n = [...q];
          if (targetIdx < n.length && currentIdx + 1 < n.length) {
            [n[currentIdx + 1], n[targetIdx]] = [n[targetIdx], n[currentIdx + 1]];
          }
          return n;
        });
      }

      // Usar MP3 local si existe, aunque el flag esté desactualizado.
      let nextSongLocal = nextSong;
      if (!nextSongLocal.downloaded) {
        const localOk = await localExists(nextSongLocal.videoId);
        if (cfId !== crossfadeIdRef.current) return;
        if (localOk) {
          nextSongLocal = {
            ...nextSongLocal,
            downloaded: true,
            coverLocal: nextSongLocal.coverLocal || `/music/covers/${nextSongLocal.videoId}.jpg`,
          };
        }
      }

      // MP3 local si está descargado; si no, proxy con Range.
      const streamUrl = nextSongLocal.downloaded
        ? `${api.base}/stream/${nextSongLocal.videoId}`
        : `${api.base}/stream/play/${nextSongLocal.videoId}?quality=${qualityRef.current}`;
      // Si falla el crossfade y la canción ya terminó, avanzar a la siguiente.
      const failSafely = (audio) => {
        crossfadeActiveRef.current = false;
        crossfadeCooldownRef.current = Date.now() + 3000;
        if (!audio?.ended) return;
        const finishedSong = currentlyPlayingSongRef.current;
        if (finishedSong?.videoId) {
          api
            .post("/queue/feedback", {
              videoId: finishedSong.videoId,
              action: "complete",
              artist: finishedSong.artist || "",
              title: finishedSong.title || "",
            })
            .catch(() => {});
        }
        handleNextRef.current?.();
      };

      // Abortar si el usuario canceló el crossfade.
      if (cfId !== crossfadeIdRef.current) return;

      const currentAudio = audioRef.current;
      const nextAudio = nextAudioRef.current;
      if (!streamUrl || !currentAudio || !nextAudio) {
        failSafely(currentAudio);
        return;
      }

      const normalizedNext = normalizeThumbnails(nextSongLocal);

      nextAudio.src = streamUrl;
      nextAudio.currentTime = 0;
      nextAudio.volume = 0;
      try {
        await nextAudio.play();
      } catch (e) {
        nextAudio.src = "";
        if (cfId !== crossfadeIdRef.current) return;
        console.warn("[Crossfade] nextAudio.play() failed:", e?.message);
        failSafely(currentAudio);
        return;
      }

      const finishedSong = currentlyPlayingSongRef.current;

      // Fade equal-power con progreso por tiempo real.
      const fadeMs = crossfadeDuration * 1000;
      const fadeStart = performance.now();

      await new Promise((resolve) => {
        const step = () => {
          // Abortado (skip/pausa/seek → cancelCrossfade bumpió el id):
          //    restaurar volumen y salir; cancelCrossfade ya hizo el resto.
          if (cfId !== crossfadeIdRef.current) {
            nextAudio.pause();
            nextAudio.src = "";
            currentAudio.volume = volumeRef.current;
            resolve();
            return;
          }
          const progress = Math.min((performance.now() - fadeStart) / fadeMs, 1);
          // Equal-power: coseno (1→0) + seno (0→1) = potencia constante
          const fadeOut = Math.cos((progress * Math.PI) / 2);
          const fadeIn = Math.sin((progress * Math.PI) / 2);
          currentAudio.volume = Math.max(0, volumeRef.current * fadeOut);
          nextAudio.volume = volumeRef.current * fadeIn;
          if (progress < 1) {
            scheduleFadeTick(step);
          } else {
            resolve();
          }
        };
        scheduleFadeTick(step);
      });

      // Fade abortado → cancelCrossfade ya restauró el estado → salir.
      if (cfId !== crossfadeIdRef.current) return;

      // Crossfade completado: snap final a volúmenes exactos (evita valores
      //    residuales del último frame del fade)
      currentAudio.pause();
      currentAudio.src = "";
      currentAudio.volume = volumeRef.current; // reset para uso futuro
      nextAudio.volume = volumeRef.current;

      // Swappear refs para que el onEnded (en el PRIMER audio element)
      // ahora apunte al elemento que reproduce la NUEVA canción
      audioRef.current = nextAudio;
      nextAudioRef.current = currentAudio;
      loadedSongIdRef.current = normalizedNext.videoId;
      fetchSongIdRef.current = normalizedNext.videoId;
      loadingRef.current = false;

      setCurrentSong(normalizedNext);
      currentlyPlayingSongRef.current = normalizedNext;
      // Duración de la nueva canción: preferir la metadata de la cola; si no
      //    la tiene, usar la duración REAL del elemento (su metadata ya cargó
      //    durante el fade). Necesario junto al guard de durationchange en App:
      //    ese guard ignora los eventos del audio ENTRANTE durante el fade para
      //    que la barra no salte a la escala de la siguiente canción, así que
      //    este swap es el punto donde la UI adopta la nueva duración.
      const nextDuration = nextSong.duration > 0 ? nextSong.duration : nextAudio?.duration || 0;
      setDuration(nextDuration || 0);
      // Sincronizar la barra con el audio entrante.
      progressRef.current =
        nextAudio && Number.isFinite(nextAudio.currentTime) ? nextAudio.currentTime : 0;
      setIsPlaying(true);

      // Buscar la canción en la cola viva si cambió durante el fade.
      let nextQueueIndex = currentIdx >= 0 ? currentIdx + 1 : -1;
      if (queueRef.current !== currentQ) {
        const liveNextIdx = queueRef.current.findIndex(
          (s) => s?.videoId === normalizedNext.videoId,
        );
        if (liveNextIdx >= 0) nextQueueIndex = liveNextIdx;
      }
      if (nextQueueIndex >= 0) setQueueIndex(nextQueueIndex);

      crossfadeActiveRef.current = false;

      // Feedback de completado para la canción que terminó.
      const songThatWasPlaying = finishedSong;
      if (songThatWasPlaying?.videoId) {
        api
          .post("/queue/feedback", {
            videoId: songThatWasPlaying.videoId,
            action: "complete",
            artist: songThatWasPlaying.artist || "",
            title: songThatWasPlaying.title || "",
          })
          .catch(() => {});
      }
    },
    [crossfadeDuration, normalizeThumbnails, localExists],
  );

  // playSong y performCrossfade se excluyen con crossfadePendingRef.

  // appendRecommendations: relacionadas AÑADIDAS por debajo
  //    - force = true → SIEMPRE (la radio de las canciones jugadas fuera
  //      de la cola; no depende del ajuste). force = false → solo con el
  //      ajuste "queueRecommendations" (colecciones: álbum/playlist/...).
  //    Nunca reemplaza ni mueve nada: deduplica contra la cola viva y solo
  //    AÑADE por debajo. queueRecsIdRef invalida respuestas de otros
  //    contextos; una respuesta de radio además solo aterriza si la cola
  //    sigue siendo radio (force + queueIsRadioRef).
  //    Devuelve la promesa con el array añadido (vacío si no añade).
  const appendRecommendations = useCallback(
    (song, { force = false, max = 10, limit = 15 } = {}) => {
      if (!song?.videoId) return Promise.resolve([]);
      if (!force && !queueRecsEnabledRef.current) return Promise.resolve([]);
      const key = `${song.videoId}|${limit}|${max}`;
      // Misma petición ya en vuelo → reutilizarla (sin duplicar llamadas
      // y permitiendo esperarla desde handleNext al final de la cola).
      if (queueRecsPendingRef.current === key && queueRecsPromiseRef.current) {
        return queueRecsPromiseRef.current;
      }
      queueRecsIdRef.current = song.videoId;
      const p = api
        // _skipCache: el relleno debe poder reintentarse (la caché de5 min
        // del cliente devolvería el mismo vacío); los duplicados los filtra
        // el dedupe contra la cola viva.
        .get(
          `/queue/${song.videoId}?limit=${limit}&artist=${encodeURIComponent(song.artist || "")}`,
          {
            _skipCache: true,
          },
        )
        .then((data) => {
          if (queueRecsIdRef.current !== song.videoId) return []; // otro contexto
          if (force && !queueIsRadioRef.current) return []; // ya no es radio
          const tracks = data?.tracks;
          if (!tracks?.length) return [];
          const seen = new Set(queueRef.current.map((s) => s?.videoId));
          const extra = tracks.filter((t) => t?.videoId && !seen.has(t.videoId)).slice(0, max);
          if (extra.length === 0) return [];
          console.info(`[Queue] Related appended below: ${extra.length} tracks`);
          // Re-filtro contra la cola "viva" por si cambió mientras pedía:
          // solo añade, jamás reemplaza ni reordena.
          setQueue((q) => {
            const live = new Set(q.map((s) => s?.videoId));
            const add = extra.filter((t) => !live.has(t.videoId));
            return add.length > 0 ? [...q, ...add] : q;
          });
          return extra;
        })
        .catch((err) => {
          console.warn("[Queue] Related fetch failed:", err?.message);
          return [];
        })
        .finally(() => {
          if (queueRecsPendingRef.current === key) queueRecsPendingRef.current = null;
          if (queueRecsPromiseRef.current === p) queueRecsPromiseRef.current = null;
        });
      queueRecsPendingRef.current = key;
      queueRecsPromiseRef.current = p;
      return p;
    },
    [],
  );

  // maybeTopUpRecommendations: que SIEMPRE quede algo por debajo
  //    Con el ajuste activo, cuando quedan ≤ QUEUE_RECS_TAIL_MIN canciones
  //    por debajo de la actual (o ninguna), se rellena el final con más
  //    relacionadas. Solo AÑADE: la cola principal no se toca. Con el
  //    ajuste desactivado no hace nada.
  const maybeTopUpRecommendations = useCallback(
    (song) => {
      if (!queueRecsEnabledRef.current || !song?.videoId) return;
      const idx = queueRef.current.findIndex((s) => s?.videoId === song.videoId);
      const below = idx >= 0 ? queueRef.current.length - idx - 1 : 0;
      if (below > QUEUE_RECS_TAIL_MIN) return;
      appendRecommendations(song);
    },
    [appendRecommendations],
  );

  const playSong = useCallback(
    async (song, startFrom = 0, fromQueue = false, initialQueue = null) => {
      if (!song || !song.videoId) return;

      // Mismo tema con inicio explícito: solo hacer seek.
      if (currentSong?.videoId === song.videoId && Number(startFrom) > 0) {
        cancelCrossfade();
        const audio = audioRef.current;
        if (audio) {
          const req = ++playReqRef.current;
          const destino = Number(startFrom);
          audio.currentTime = destino;
          progressRef.current = destino;
          if (audio.paused && !audio.ended) {
            audio.play().catch(() => {
              if (playReqRef.current === req && audioRef.current === audio) {
                setIsPlaying(false);
              }
            });
          }
          setIsPlaying(true);
        }
        return;
      }

      // Mismo tema ya cargado: alternar pausa/reanudar sin reiniciar.
      if (
        currentSong?.videoId === song.videoId &&
        !startFrom &&
        loadedSongIdRef.current === song.videoId
      ) {
        // Reanclar la cola al contexto del clic sin recargar el audio.
        if (Array.isArray(initialQueue) && initialQueue.length > 0) {
          const contextIds = initialQueue.map((s) => s?.videoId);
          const sameContext =
            queueContextRef.current != null &&
            queueContextRef.current.length === contextIds.length &&
            queueContextRef.current.every((id, i) => id === contextIds[i]);
          if (!sameContext) {
            setQueue(initialQueue);
            queueContextRef.current = contextIds;
            queueIsRadioRef.current = false;
            queueRecsIdRef.current = song.videoId;
          }
          setQueueIndex(initialQueue.findIndex((s) => s?.videoId === song.videoId));
          fetchSongIdRef.current = song.videoId;
          maybeTopUpRecommendations(song);
        }
        const audio = audioRef.current;
        if (audio) {
          // Cancelar cualquier playSong en vuelo.
          const req = ++playReqRef.current;
          const fallo = () => {
            if (playReqRef.current === req && audioRef.current === audio) setIsPlaying(false);
          };
          crossfadePendingRef.current = false;
          loadingRef.current = false;
          setStreamLoading(false);
          if (audio.ended) {
            // Si ya terminó, reproducir de nuevo desde el inicio.
            cancelCrossfade();
            audio.currentTime = 0;
            progressRef.current = 0;
            audio.play().catch(fallo);
            setIsPlaying(true);
          } else if (isPlaying) {
            cancelCrossfade();
            audio.pause();
            setIsPlaying(false);
          } else {
            audio.play().catch(fallo);
            setIsPlaying(true);
          }
        }
        return;
      }

      // Cancelar un crossfade activo antes de cargar la nueva canción.
      const reqId = ++playReqRef.current;
      const vigente = () => playReqRef.current === reqId;
      cancelCrossfade();

      // Bloquear crossfades mientras playSong configura el audio.
      crossfadePendingRef.current = true;
      loadingRef.current = true;
      pendingSeekRef.current = null;
      if (loadedSongIdRef.current === null) loadedSongIdRef.current = "__pending__";

      // Pausar la canción anterior mientras carga la nueva.
      const oldAudio = audioRef.current;
      if (oldAudio) {
        try {
          oldAudio.pause();
        } catch {}
      }

      proxyRetryRef.current = false;
      if (proxyRetryTimerRef.current) {
        clearTimeout(proxyRetryTimerRef.current);
        proxyRetryTimerRef.current = null;
      }

      const normalizedSong = normalizeThumbnails(song);

      // ACTUALIZAR UI INMEDIATAMENTE antes de empezar la reproducción
      setCurrentSong(normalizedSong);
      currentlyPlayingSongRef.current = normalizedSong;
      setIsPlaying(true);
      setDuration(normalizedSong.duration || 0);
      progressRef.current = 0;
      setStreamLoading(true);

      // Cola: el contexto (álbum, playlist, favoritos, descargas) manda, y el
      // mismo contexto no se resetea; fromQueue no la toca; sin contexto se
      // reconstruye como radio en cada reproducción.

      if (initialQueue && Array.isArray(initialQueue) && initialQueue.length > 0) {
        const contextIds = initialQueue.map((s) => s?.videoId);
        const sameContext =
          queueContextRef.current != null &&
          queueContextRef.current.length === contextIds.length &&
          queueContextRef.current.every((id, i) => id === contextIds[i]);
        const liveIdx = queueRef.current.findIndex((s) => s?.videoId === song.videoId);

        if (sameContext && liveIdx >= 0) {
          // Mismo álbum/playlist con la cola ya montada: NO la resetea,
          // solo marca la posición de la pista clickeada en la cola viva.
          setQueueIndex(liveIdx);
          fetchSongIdRef.current = song.videoId;
          // Si el final está corto (≤ QUEUE_RECS_TAIL_MIN por debajo),
          // rellena la cola extra; no se repite el relleno completo.
          maybeTopUpRecommendations(song);
        } else {
          console.info(`[Queue] Context queue: ${initialQueue.length} tracks`);
          setQueue(initialQueue);
          setQueueIndex(initialQueue.findIndex((s) => s?.videoId === song.videoId));
          queueContextRef.current = contextIds;
          fetchSongIdRef.current = song.videoId;
          // Contexto nuevo → cola extra completa por debajo (si va activo).
          appendRecommendations(song);
        }
        // Colección → la cola NO es radio; marca la canción actual para
        // descartar cualquier radio que aún esté en vuelo de antes.
        queueIsRadioRef.current = false;
        queueRecsIdRef.current = song.videoId;
      } else if (fromQueue) {
        // fromQueue=true: la canción viene de la cola — NO tocar la cola
        // ni el índice (ya lo gestionó el caller), pero SÍ actualizar
        // fetchSongIdRef para ignorar respuestas de la canción anterior.
        fetchSongIdRef.current = song.videoId;
        maybeTopUpRecommendations(song);
      } else {
        // Sin contexto → RADIO SIEMPRE: la cola se reconstruye alrededor
        // de la canción clickeada, aunque ya esté en la cola actual — así
        // cada reproducción recibe una cola NUEVA (cada clic vuelve a pedir
        // /queue y el backend rota el orden: refresco estilo YouTube Music).
        // Nunca se rellena con la lista de donde vino la canción ni con
        // resultados de búsqueda.
        setQueue([normalizedSong]);
        setQueueIndex(0);
        queueContextRef.current = null;
        queueIsRadioRef.current = true;
        fetchSongIdRef.current = song.videoId;
        appendRecommendations(song, { force: true, max: 15 });
      }

      // Preferir MP3 local si existe; en calidad Alta, esperar la descarga.
      let preferLocal = !!song.downloaded;
      const marcarLocal = () => {
        const localSong = normalizeThumbnails({
          ...normalizedSong,
          downloaded: true,
          coverLocal: normalizedSong.coverLocal || `/music/covers/${song.videoId}.jpg`,
        });
        setCurrentSong(localSong);
        if (currentlyPlayingSongRef.current?.videoId === song.videoId) {
          currentlyPlayingSongRef.current = localSong;
        }
      };
      if (!preferLocal) {
        preferLocal = await localExists(song.videoId);
        if (!vigente() || fetchSongIdRef.current !== song.videoId) return;
        if (preferLocal) marcarLocal();
      }
      if (qualityRef.current === "high" && !preferLocal) {
        preferLocal = await ensureDownloaded(song, vigente);
        if (!vigente() || fetchSongIdRef.current !== song.videoId) return;
        if (preferLocal) marcarLocal();
      }

      // Aspecto local, luego proxy y por último URL directa.
      const tryLocalFirst = preferLocal;
      for (let attempt = 0; attempt < 2; attempt++) {
        try {
          const useLocal = tryLocalFirst && attempt === 0;
          const useProxy = !useLocal && (tryLocalFirst || attempt === 0);
          let d = null;
          if (!useLocal && !useProxy) {
            const cacheKey = `${song.videoId}|${qualityRef.current}`;
            d = streamCacheRef.current[cacheKey];
            if (d) {
              delete streamCacheRef.current[cacheKey]; // consumir cache
            } else {
              d = await api.get(`/stream-url/${song.videoId}?quality=${qualityRef.current}`);
            }
            if (!vigente()) return;
            if (!d?.url) throw new Error("No stream URL");
          }

          if (d?.duration) setDuration(song.duration || d.duration);

          if (!vigente()) return;
          const currentAudio = audioRef.current;
          if (!currentAudio) {
            loadingRef.current = false;
            setStreamLoading(false);
            crossfadePendingRef.current = false;
            return;
          }
          const srcUrl = useLocal
            ? `${api.base}/stream/${song.videoId}`
            : useProxy
              ? `${api.base}/stream/play/${song.videoId}?quality=${qualityRef.current}`
              : d.url;
          currentAudio.src = srcUrl;
          const inicio = pendingSeekRef.current ?? startFrom;
          pendingSeekRef.current = null;
          currentAudio.currentTime = inicio;
          currentAudio.volume = volumeRef.current;
          await currentAudio.play();
          if (!vigente()) return;
          currentAudio.volume = volumeRef.current;
          loadedSongIdRef.current = song.videoId;
          loadingRef.current = false;
          proxyRetryRef.current = false;
          if (proxyRetryTimerRef.current) {
            clearTimeout(proxyRetryTimerRef.current);
            proxyRetryTimerRef.current = null;
          }

          break;
        } catch (e) {
          // Ignorar errores de un playSong ya reemplazado.
          if (!vigente()) return;
          if (attempt === 0) {
            // Reintentar por la otra vía.
            console.warn(
              tryLocalFirst
                ? "Local playback failed, retrying with proxy:"
                : "Proxy playback failed, retrying direct:",
              e?.message,
            );
            proxyRetryRef.current = true;
            if (proxyRetryTimerRef.current) clearTimeout(proxyRetryTimerRef.current);
            proxyRetryTimerRef.current = setTimeout(() => {
              if (playReqRef.current === reqId) proxyRetryRef.current = false;
              proxyRetryTimerRef.current = null;
            }, 2000);
          } else {
            // Ambos intentos fallaron.
            console.error("Play error (both attempts):", e);
            loadingRef.current = false;
            proxyRetryRef.current = false;
            if (proxyRetryTimerRef.current) {
              clearTimeout(proxyRetryTimerRef.current);
              proxyRetryTimerRef.current = null;
            }
            setIsPlaying(false);
            toast?.("No se pudo reproducir la canción", "error");
          }
        }
      }

      // Fin de la carga: apagar el spinner.
      if (vigente()) {
        loadingRef.current = false;
        setStreamLoading(false);
        crossfadePendingRef.current = false;
      }
    },
    [
      normalizeThumbnails,
      isPlaying,
      currentSong,
      localExists,
      ensureDownloaded,
      appendRecommendations,
      maybeTopUpRecommendations,
      toast,
    ],
  );

  const togglePlay = useCallback(() => {
    const audio = audioRef.current;
    if (!audio || !currentSong) return;
    if (isPlaying) {
      // Pausar en medio de un crossfade CANCELA el fade (como hace howler.js
      //    con sus fades al pausar/parar): si no, el fade loop seguiría y
      //    nextAudio seguiría sonando después de la pausa — la música
      //    continuaría pese a que el usuario pausó.
      cancelCrossfade();
      // Cancelar la carga pendiente al pausar.
      playReqRef.current += 1;
      crossfadePendingRef.current = false;
      loadingRef.current = false;
      pendingSeekRef.current = null;
      setStreamLoading(false);
      audio.pause();
      setIsPlaying(false);
    } else {
      // Reintentar playSong si el audio actual no corresponde.
      if (
        (loadedSongIdRef.current !== null && loadedSongIdRef.current !== currentSong.videoId) ||
        audio.error
      ) {
        playSong(currentSong, 0, true);
        return;
      }
      const req = ++playReqRef.current;
      audio.play().catch(() => {
        if (playReqRef.current === req && audioRef.current === audio) {
          setIsPlaying(false);
        }
      });
      setIsPlaying(true);
    }
  }, [isPlaying, currentSong, playSong]);

  // Recuperar la reproducción en la posición actual si se corta.
  const recoverPlayback = useCallback(async () => {
    const song = currentlyPlayingSongRef.current;
    const audio = audioRef.current;
    if (!song?.videoId || !audio || loadingRef.current || recoveryInFlightRef.current) {
      return false;
    }
    recoveryInFlightRef.current = true;
    const req = ++playReqRef.current;
    const pos = Number.isFinite(audio.currentTime) ? audio.currentTime : progressRef.current || 0;
    loadingRef.current = true;
    try {
      const hayLocal = await localExists(song.videoId);
      if (req !== playReqRef.current || audioRef.current !== audio) return false;
      const src = hayLocal
        ? `${api.base}/stream/${song.videoId}`
        : `${api.base}/stream/play/${song.videoId}?quality=${qualityRef.current}`;
      audio.src = src;
      if (pos > 0) {
        try {
          audio.currentTime = pos;
        } catch {}
      }
      audio.volume = volumeRef.current;
      await audio.play();
      if (req !== playReqRef.current || audioRef.current !== audio) return false;
      loadedSongIdRef.current = song.videoId;
      setIsPlaying(true);
      return true;
    } catch {
      if (req === playReqRef.current) setIsPlaying(false);
      return false;
    } finally {
      if (req === playReqRef.current) {
        loadingRef.current = false;
        setStreamLoading(false);
      }
      recoveryInFlightRef.current = false;
    }
  }, [localExists]);

  // Reintentar si el audio sigue marcando play pero no avanza.
  useEffect(() => {
    if (!isPlaying || !currentSong?.videoId) return undefined;
    const id = setInterval(() => {
      const audio = audioRef.current;
      if (!audio || audio.paused || audio.ended || loadingRef.current) return;
      const t = Number.isFinite(audio.currentTime) ? audio.currentTime : 0;
      const now = Date.now();
      const last = lastProgressTickRef.current;
      if (last.t !== t) {
        last.t = t;
        last.at = now;
        return;
      }
      const sinDatos = audio.readyState < 3 || audio.networkState === 2;
      if (sinDatos && now - last.at >= 5000 && !recoveryInFlightRef.current) {
        last.at = now;
        void recoverPlayback();
      }
    }, 1500);
    return () => {
      clearInterval(id);
      lastProgressTickRef.current = { t: -1, at: 0 };
    };
  }, [isPlaying, currentSong?.videoId, recoverPlayback]);

  // sendFeedback: enviar señal al backend para entrenar recomendaciones
  // Debe estar ANTES de performCrossfade que lo referencia.
  const sendFeedback = useCallback((action, song) => {
    if (!song?.videoId) return;
    api
      .post("/queue/feedback", {
        videoId: song.videoId,
        action,
        artist: song.artist || "",
        title: song.title || "",
      })
      .catch(() => {});
  }, []);

  // Inicia un crossfade si no hay otro activo ni playSong en curso.
  const spawnCrossfade = useCallback(
    (cfId) => {
      if (crossfadePendingRef.current) {
        return false;
      }
      if (cfId !== crossfadeIdRef.current) {
        return false;
      }
      if (crossfadeActiveRef.current) {
        return false;
      }
      crossfadeActiveRef.current = true;
      Promise.resolve(performCrossfade(cfId)).catch((err) => {
        console.error("[Crossfade] fallo inesperado:", err);
        crossfadeActiveRef.current = false;
      });
      return true;
    },
    [performCrossfade],
  );

  // cancelCrossfade: cancela un crossfade en curso (skip manual, pausa, seek)
  //    A diferencia de la versión anterior (abortCrossfade):
  //    - NO borra el src del audio actual → pausa/seek/handlePrev conservan la
  //      canción y su posición; playSong pondrá otro src cuando toque.
  // -  Restaura el volumen del audio actual: antes quedaba a mitad del
  //      fade (ej: 0.3) si el usuario saltaba de canción.
  //    - El fade loop (rAF) detecta el bump de crossfadeIdRef y se detiene solo.
  function cancelCrossfade() {
    if (!crossfadeActiveRef.current) return;
    crossfadeActiveRef.current = false;
    crossfadeIdRef.current += 1; // invalida el cfId → el fade aborta en el próximo frame
    const nextAudio = nextAudioRef.current;
    if (nextAudio) {
      nextAudio.pause();
      nextAudio.src = "";
      nextAudio.volume = 0;
    }
    const currentAudio = audioRef.current;
    if (currentAudio) {
      currentAudio.volume = volumeRef.current;
    }
  }

  const handleNext = useCallback(async () => {
    // Cancelar crossfade activo si el usuario salta manualmente
    cancelCrossfade();
    const reqAlEmpezar = playReqRef.current;
    const colaAlEmpezar = queueRef.current;
    // Bajar isPlaying si el audio ya terminó, sin pausar si sigue sonando.
    const pausarSiTermino = () => {
      if (audioRef.current?.ended) setIsPlaying(false);
    };

    // Registrar skip si se salta antes de 5 s.
    if (currentlyPlayingSongRef.current?.videoId && progressRef.current < 5) {
      sendFeedback("skip", currentlyPlayingSongRef.current);
    }

    if (queue.length > 0 && queueIndex < queue.length - 1) {
      // Hay "siguiente" (incluye queueIndex === -1: la canción actual está
      // fuera de la cola — p. ej. el primer "siguiente" de una cola de API).
      // La elige la MISMA lógica que el crossfade: shuffle → aleatoria de
      // las que quedan (de la misma cola); si no → la siguiente.
      const targetIdx = pickNextIdx(queue, queueIndex, shuffleActive);
      const targetSong = queue[targetIdx];
      const nextSlot = queueIndex < 0 ? 0 : queueIndex + 1;
      if (targetIdx !== nextSlot) {
        // SHUFFLE: intercambiar la elegida con la del hueco "siguiente"
        // — la cola conserva todas sus canciones y su estructura (nada
        // queda saltado sin reproducir).
        setQueue((q) => {
          const newQ = [...q];
          if (targetIdx < newQ.length && nextSlot < newQ.length) {
            [newQ[nextSlot], newQ[targetIdx]] = [newQ[targetIdx], newQ[nextSlot]];
          }
          return newQ;
        });
      }
      // Avanzar al hueco "siguiente" (donde ahora está la elegida)
      setQueueIndex(nextSlot);
      await playSong(targetSong, 0, true);
    } else if (queue.length > 0 && queueIndex >= 0 && queueIndex === queue.length - 1) {
      // Última canción de la cola
      if (repeatMode === "all") {
        // REPEAT ALL: volver al inicio de la cola. Con shuffle activo se
        // empieza por una aleatoria (con la vuelta anterior ya sonaron todas).
        const wrapIdx =
          shuffleActive && queue.length > 1 ? Math.floor(Math.random() * queue.length) : 0;
        setQueueIndex(wrapIdx);
        await playSong(queue[wrapIdx], 0, true);
      } else if (queueIsRadioRef.current) {
        // Radio: nunca se acaba — al final se AÑADEN +5 relacionadas
        // (sin borrar ni mover nada de lo que ya hay) y se sigue.
        // Solo se sale de la radio al jugar otra canción (nuevo contexto).
        const extra = await appendRecommendations(queue[queueIndex], {
          force: true,
          max: 5,
        });
        if (playReqRef.current !== reqAlEmpezar) return; // el usuario eligió otra
        if (extra.length > 0) {
          let destino = queueIndex + 1;
          if (queueRef.current !== colaAlEmpezar) {
            const liveIdx = queueRef.current.findIndex((s) => s?.videoId === extra[0]?.videoId);
            if (liveIdx < 0) return;
            destino = liveIdx;
          }
          setQueueIndex(destino);
          await playSong(extra[0], 0, true);
        } else {
          pausarSiTermino();
        }
      } else if (queueRecsEnabledRef.current) {
        // Ajuste "Recomendar canciones similares" en colecciones: rellenar
        // el final y seguir en vez de parar. Si no queda nada, se para.
        const extra = await appendRecommendations(queue[queueIndex]);
        if (playReqRef.current !== reqAlEmpezar) return; // el usuario eligió otra
        if (extra.length > 0) {
          let destino = queueIndex + 1;
          if (queueRef.current !== colaAlEmpezar) {
            const liveIdx = queueRef.current.findIndex((s) => s?.videoId === extra[0]?.videoId);
            if (liveIdx < 0) return;
            destino = liveIdx;
          }
          setQueueIndex(destino);
          await playSong(extra[0], 0, true);
        } else {
          pausarSiTermino();
        }
      } else {
        pausarSiTermino();
      }
    } else if (results.length > 0) {
      const idx = results.findIndex((s) => s.videoId === currentSong?.videoId);
      if (idx >= 0 && idx < results.length - 1) {
        await playSong(results[idx + 1], 0, false);
      } else {
        pausarSiTermino();
      }
    } else {
      pausarSiTermino();
    }
  }, [
    queue,
    queueIndex,
    shuffleActive,
    repeatMode,
    results,
    currentSong,
    playSong,
    sendFeedback,
    appendRecommendations,
  ]);
  // Mantener handleNextRef fresco: performCrossfade lo usa como red de
  //    seguridad (failSafely) cuando el crossfade falla después de que la
  //    canción ya terminó — evita "dead air".
  useEffect(() => {
    handleNextRef.current = handleNext;
  }, [handleNext]);

  //  PROGRESS MONITORING: Disparar crossfade ANTES de que termine la canción
  //    Verifica periódicamente si faltan menos de crossfadeDuration segundos
  //    (2s de cadencia grosera lejos del disparo,300ms al acercarse).
  //    Si es así, inicia el crossfade simultáneo (fade-OUT + fade-IN).
  //    Solo se activa si crossfadeDuration > 0, isPlaying, y no hay otro
  //    crossfade activo.

  useEffect(() => {
    if (crossfadeDuration <= 0 || !isPlaying || !currentSong?.videoId || duration <= 0) return;
    // No adelantar el crossfade con la ventana oculta.
    if (!visible) return;
    if (crossfadeActiveRef.current) return;

    // repeat-one: no hay "siguiente" que mezclar — el replay lo maneja
    //    handleSongEnded. Cruzar al siguiente con repeat-one activo ignoraría
    //    la preferencia del usuario (Spotify tampoco mezcla en repeat-one).
    if (repeatMode === "one") return;

    // Protección: si la canción apenas dura más que el crossfade, no mezclar
    if (duration <= crossfadeDuration + 1) return;

    // Auto-reprogramado con setTimeout en vez de setInterval fijo: cadencia
    // grosera (2s) mientras queda margen y fina (300ms, la clásica) al entrar
    // en los últimos crossfadeDuration + 2s. Misma ventana de disparo y misma
    // reactividad (la cadena sigue viva durante el fade y tras cancelCrossfade)
    // con ~6× menos despertares por canción.
    let timer = null;

    const checkProgress = () => {
      timer = null;

      // Esperar si el documento está oculto.
      if (isPageHidden()) {
        timer = setTimeout(checkProgress, 1000);
        return;
      }

      const currentTime = progressRef.current;
      const timeLeft = currentTime > 0 && duration > 0 ? duration - currentTime : Infinity;
      const near = timeLeft <= crossfadeDuration + 2;

      if (
        !crossfadeActiveRef.current &&
        Date.now() >= crossfadeCooldownRef.current &&
        timeLeft <= crossfadeDuration + 0.2 &&
        timeLeft > 0.5
      ) {
        const cq = queueRef.current;
        const ci = queueIndexRef.current;
        const haySiguiente = cq.length > 0 && ci >= 0 && ci < cq.length - 1;
        if (haySiguiente) {
          const cfId = ++crossfadeIdRef.current;
          spawnCrossfade(cfId);
        }
      }

      timer = setTimeout(checkProgress, near ? 300 : 2000);
    };

    timer = setTimeout(checkProgress, 300);
    return () => clearTimeout(timer);
  }, [
    crossfadeDuration,
    isPlaying,
    currentSong?.videoId,
    duration,
    repeatMode,
    spawnCrossfade,
    visible,
  ]);

  const handlePrev = useCallback(() => {
    // Cancelar crossfade activo si el usuario retrocede manualmente.
    //    A diferencia de la versión anterior, el src del audio actual se
    //    conserva → "volver al inicio" (currentTime > 3s) vuelve a funcionar
    //    en medio de un crossfade.
    cancelCrossfade();

    const audio = audioRef.current;
    if (audio && audio.currentTime > 3) {
      audio.currentTime = 0;
      progressRef.current = 0;
      return;
    }
    if (queueIndex > 0) {
      // Volver a la canción anterior en la cola
      setQueueIndex((i) => i - 1);
      playSong(queue[queueIndex - 1], 0, true);
    } else if (results.length > 0) {
      const idx = results.findIndex((s) => s.videoId === currentSong?.videoId);
      if (idx > 0) playSong(results[idx - 1], 0, false);
    }
  }, [queue, queueIndex, results, currentSong, playSong]);

  const handleSeek = useCallback((time) => {
    // Cancelar crossfade activo: si el usuario busca, cambió de intención
    //    (ej: volvió atrás) — el fade no debe completar el salto de canción.
    cancelCrossfade();
    const audio = audioRef.current;
    if (!audio) return;
    const pedido = Number(time);
    if (!Number.isFinite(pedido)) return;
    const dur = Number(audio.duration);
    const destino = Math.max(0, Number.isFinite(dur) && dur > 0 ? Math.min(pedido, dur) : pedido);
    if (loadingRef.current) {
      pendingSeekRef.current = destino;
      progressRef.current = destino;
      return;
    }
    const sonaba = !audio.paused && !audio.ended;
    audio.currentTime = destino;
    progressRef.current = destino;
    if (sonaba) {
      // Algunos streams (fallback de yt-dlp sin `Accept-Ranges`) se pausan
      // al pedir un seek: el elemento queda parado aunque el usuario solo
      // quería adelantar. Si el motor dispara `seeked`/`canplay` y sigue en
      // pausa, se reanuda; si el seek fue normal, el elemento sigue sonando
      // y no se toca.
      seekCleanupRef.current?.();
      seekCleanupRef.current = null;
      let vigia = 0;
      const limpiar = () => {
        clearTimeout(vigia);
        audio.removeEventListener("seeked", reanudar);
        audio.removeEventListener("canplay", reanudar);
        if (seekCleanupRef.current === limpiar) seekCleanupRef.current = null;
      };
      const reanudar = () => {
        limpiar();
        if (audioRef.current !== audio || !audio.paused || audio.ended) return;
        audio.play().catch(() => {});
      };
      seekCleanupRef.current = limpiar;
      audio.addEventListener("seeked", reanudar, { once: true });
      audio.addEventListener("canplay", reanudar, { once: true });
      // Si el motor no dispara ninguno de los dos (stream roto), no dejar
      // listeners acumulados en un elemento que vive toda la sesión.
      vigia = setTimeout(limpiar, 5000);
    }
  }, []);

  const handleVolume = useCallback((v) => {
    const vol = Math.max(0, Math.min(1, v));
    setVolume(vol);
    volumeRef.current = vol; // reflejar de inmediato (el fade loop lee la ref)
    const audio = audioRef.current;
    if (audio) audio.volume = vol;

    // Persistencia con throttle (cabecera + cola): el audio responde ya y
    // localStorage solo recibe una escritura por ráfaga de arrastre.
    const persist = () => {
      try {
        localStorage.setItem(SW_VOLUME_KEY, String(vol));
        invalidateVolumeCache();
      } catch {}
    };
    const st = volumePersistRef.current;
    const now = Date.now();
    if (now - st.last >= VOLUME_PERSIST_MS) {
      st.last = now;
      persist();
    } else {
      clearTimeout(st.timer);
      st.timer = setTimeout(
        () => {
          st.timer = null;
          st.last = Date.now();
          persist();
        },
        VOLUME_PERSIST_MS - (now - st.last),
      );
    }
  }, []);

  useEffect(
    () => () => {
      unmountedRef.current = true;
      autoDownloadInFlightRef.current.clear();
      autoDownloadNextRef.current = null;
      clearTimeout(volumePersistRef.current.timer);
      if (proxyRetryTimerRef.current) clearTimeout(proxyRetryTimerRef.current);
      seekCleanupRef.current?.();
      seekCleanupRef.current = null;
      loadingRef.current = false;
      for (const img of preloadedImgsRef.current) img.src = "";
      preloadedImgsRef.current = [];
    },
    [],
  );

  // addToQueue: Añade al FINAL de la cola (previene duplicados)
  const addToQueue = useCallback((song) => {
    setQueue((q) => {
      if (q.some((s) => s.videoId === song.videoId)) return q; // ya existe
      return [...q, song];
    });
  }, []);

  // playNext: Inserta DESPUÉS de la canción actual (previene duplicados)
  //    Si la canción ya existe en la cola, la mueve a la nueva posición.
  //    Si no hay canción actual en la cola, al PRINCIPIO.
  //    Ajusta queueIndex si la canción eliminada estaba antes del índice actual.
  const playNext = useCallback((song) => {
    if (!song?.videoId) return;
    const idx = queueIndexRef.current;
    const currentQueue = queueRef.current;
    const existingIdx = currentQueue.findIndex((s) => s.videoId === song.videoId);
    const newQ = currentQueue.filter((s) => s.videoId !== song.videoId);
    const insertAt = idx >= 0 ? Math.min(idx + 1, newQ.length) : 0;
    newQ.splice(insertAt, 0, song);
    queueRef.current = newQ;
    setQueue(newQ);

    if (existingIdx >= 0 && existingIdx < idx) {
      setQueueIndex((prev) => Math.max(0, prev - 1));
    } else if (existingIdx >= 0 && existingIdx === idx) {
      setQueueIndex(insertAt);
    }
  }, []);

  // removeFromQueue: Eliminar canción en índice dado
  const removeFromQueue = useCallback((index) => {
    if (index < 0 || index >= queueRef.current.length) return;
    setQueue((q) => q.filter((_, i) => i !== index));
    setQueueIndex((prev) => {
      if (prev === -1) return -1;
      if (index < prev) return prev - 1;
      if (index === prev) return -1; // se eliminó la que se escuchaba
      return prev;
    });
  }, []);

  // moveUp: Mover canción hacia arriba en la cola
  const moveUp = useCallback((index) => {
    if (index <= 0 || index >= queueRef.current.length) return;
    setQueue((q) => {
      const newQ = [...q];
      [newQ[index - 1], newQ[index]] = [newQ[index], newQ[index - 1]];
      return newQ;
    });
    setQueueIndex((prev) => {
      if (prev === index) return index - 1;
      if (prev === index - 1) return index;
      return prev;
    });
  }, []);

  // moveDown: Mover canción hacia abajo en la cola
  const moveDown = useCallback((index) => {
    if (index < 0 || index >= queueRef.current.length - 1) return;
    setQueue((q) => {
      if (index < 0 || index >= q.length - 1) return q;
      const newQ = [...q];
      [newQ[index], newQ[index + 1]] = [newQ[index + 1], newQ[index]];
      return newQ;
    });
    setQueueIndex((prev) => {
      if (prev === index) return index + 1;
      if (prev === index + 1) return index;
      return prev;
    });
  }, []);

  // moveInQueue: Mover canción de fromIndex a toIndex (drag & drop)
  const moveInQueue = useCallback((fromIndex, toIndex) => {
    if (fromIndex === toIndex) return;
    const len = queueRef.current.length;
    if (fromIndex < 0 || fromIndex >= len || toIndex < 0 || toIndex >= len) return;
    setQueue((q) => {
      const newQ = [...q];
      const [removed] = newQ.splice(fromIndex, 1);
      newQ.splice(toIndex, 0, removed);
      return newQ;
    });
    setQueueIndex((prev) => {
      if (prev === -1) return -1;
      if (prev === fromIndex) return toIndex;
      if (fromIndex < prev && toIndex >= prev) return prev - 1;
      if (fromIndex > prev && toIndex <= prev) return prev + 1;
      return prev;
    });
  }, []);

  // handleSongEnded: separado de handleNext para repeat-one
  //    Cuando el audio termina NATURALMENTE, comprobamos repeatMode.
  //    - "one": reproducir la misma canción de nuevo
  //    - "all": handleNext (que se encarga del bucle)
  //    - "off": handleNext normal
  const handleSongEnded = useCallback(async () => {
    // Si hay un crossfade activo, IGNORAR este onEnded.
    //    El audio actual está en medio de un crossfade simultáneo
    //    (performCrossfade está fadeando OUT este audio mientras
    //    fadea IN el siguiente). Si handleSongEnded se ejecuta,
    //    llama a handleNext → cancelCrossfade → playSong, que detiene
    //    el crossfade y arranca la siguiente canción a volumen completo
    //    de golpe, rompiendo la transición suave.
    if (crossfadeActiveRef.current) return;

    const songThatWasPlaying = currentlyPlayingSongRef.current;
    if (songThatWasPlaying?.videoId) {
      sendFeedback("complete", songThatWasPlaying);
    }

    if (repeatMode === "one" && songThatWasPlaying?.videoId) {
      await playSong(songThatWasPlaying, 0, true);
      return;
    }
    // El crossfade ya lo manejó el progress monitoring (performCrossfade)
    //    Si llegamos aquí es porque el crossfade NO estaba habilitado o no alcanzó
    //    handleNext se llama sin parámetro (false) porque el fade ya no va aquí
    await handleNext();
  }, [repeatMode, playSong, handleNext, sendFeedback]);

  // toggleRepeatMode: cicla off → all → one → off
  //    off = no repetir al final de la cola;
  //    all = repetir la COLA ENTERA al final;
  //    one = repetir la MISMA canción una y otra vez (icono con "1").
  const toggleRepeatMode = useCallback(() => {
    setRepeatMode((prev) => {
      if (prev === "off") return "all";
      if (prev === "all") return "one";
      return "off";
    });
  }, []);

  // Pre-cachear la siguiente canción con debounce.
  const preCacheTimeoutRef = useRef(null);

  useEffect(() => {
    const prevImgs = preloadedImgsRef.current;
    if (prevImgs) {
      prevImgs.forEach((img) => {
        img.src = "";
      });
    }
    preloadedImgsRef.current = [];

    if (preCacheTimeoutRef.current) {
      clearTimeout(preCacheTimeoutRef.current);
    }
    if (sleeping) return undefined;

    let nextSong = null;
    if (queueIndex >= 0 && queueIndex < queue.length - 1) {
      nextSong = queue[queueIndex + 1];
    } else if (queue.length > 0 && queueIndex < 0) {
      nextSong = queue[0];
    }

    if (!nextSong || !nextSong.videoId) return;

    let cancelled = false;
    let idleId = null;
    preCacheTimeoutRef.current = setTimeout(() => {
      preCacheTimeoutRef.current = null;
      const doPreCache = () => {
        if (cancelled || !nextSong?.videoId) return;

        const quality = qualityRef.current;
        const streamKey = `${nextSong.videoId}|${quality}`;
        if (quality === "high") {
          // Calidad Alta: adelantar la descarga con la calidad de descarga
          // para que al llegar el turno ya esté el MP3 local (dedupe por
          // sesión: /download tiene rate limit 5/min).
          if (!nextSong.downloaded && !downloadAskedRef.current.has(nextSong.videoId)) {
            localExists(nextSong.videoId).then((ok) => {
              if (!cancelled && !ok && fetchSongIdRef.current !== nextSong.videoId) {
                requestDownload(nextSong);
              }
            });
          }
        } else if (!streamCacheRef.current[streamKey] && !nextSong.downloaded) {
          api
            .get(`/stream-url/${nextSong.videoId}?quality=${quality}`)
            .then((d) => {
              if (!cancelled && d?.url) streamCacheRef.current[streamKey] = d;
            })
            .catch(() => {});
        }

        // Si el usuario ya eligió letras para esta canción (Buscar/Editar),
        // no pre-cargues la automática: LyricsView la ignora igual (el
        // override tiene prioridad) y así ahorramos la request.
        if (!lyricsCacheRef.current[nextSong.videoId] && !getLyricsOverride(nextSong.videoId)) {
          api
            .get(
              `/lyrics/${nextSong.videoId}?title=${encodeURIComponent(nextSong.title || "")}&artist=${encodeURIComponent(nextSong.artist || "")}`,
            )
            .then((data) => {
              if (!cancelled && data?.lyrics) lyricsCacheRef.current[nextSong.videoId] = data;
            })
            .catch(() => {});
        }

        const normalized = normalizeThumbnails(nextSong);
        const thumbs = normalized.thumbnails || nextSong.thumbnails;
        if (Array.isArray(thumbs) && thumbs.length > 0) {
          const sorted = [...thumbs].sort((a, b) => (b.width || 0) - (a.width || 0));
          const largestThumb = sorted[0]?.url;
          if (largestThumb) {
            const imgLg = new Image();
            imgLg.fetchPriority = "high";
            imgLg.loading = "eager";
            imgLg.src = largestThumb;
            preloadedImgsRef.current.push(imgLg);
          }
        } else {
          const thumbUrl = nextSong.thumbnail || nextSong.thumbnails?.[0]?.url;
          if (thumbUrl) {
            const img = new Image();
            img.fetchPriority = "high";
            img.loading = "eager";
            img.src = thumbUrl;
            preloadedImgsRef.current.push(img);
          }
        }
      };

      if (typeof requestIdleCallback === "function") {
        idleId = requestIdleCallback(doPreCache, { timeout: 300 });
      } else {
        doPreCache();
      }
    }, 200);

    return () => {
      cancelled = true;
      if (idleId !== null && typeof cancelIdleCallback === "function") {
        cancelIdleCallback(idleId);
      }
      if (preCacheTimeoutRef.current) {
        clearTimeout(preCacheTimeoutRef.current);
        preCacheTimeoutRef.current = null;
      }
    };
  }, [
    queue,
    queueIndex,
    normalizeThumbnails,
    initialQuality,
    localExists,
    requestDownload,
    sleeping,
  ]);

  // Sueño profundo (app-sleep): liberar portadas precargadas
  //    A los 15 s con la ventana oculta, PerformanceContext pone sleeping=true:
  //    las Image detached del precaché mantienen su bitmap decodificado en la
  //    caché de imágenes aunque no estén en el DOM → se vacían (src=""). Al
  //    despertar no hace falta re-precachear nada: solo precarga la SIGUIENTE
  //    canción, que volverá a dispararse con el primer cambio de cola.
  useEffect(() => {
    if (!sleeping) return;
    preloadedImgsRef.current.forEach((img) => {
      img.src = "";
    });
    preloadedImgsRef.current = [];
    if (preCacheTimeoutRef.current) {
      clearTimeout(preCacheTimeoutRef.current);
      preCacheTimeoutRef.current = null;
    }
  }, [sleeping]);

  // Sincronizar volumen con el elemento audio

  // Volumen se sincroniza via handleVolume; no se necesita efecto extra

  return {
    currentSong,
    setCurrentSong,
    queue,
    setQueue,
    queueIndex,
    setQueueIndex,
    isPlaying,
    setIsPlaying,
    streamLoading,
    setStreamLoading,
    duration,
    setDuration,
    volume,
    crossfadeDuration,
    setCrossfadeDuration,
    shuffleActive,
    setShuffleActive,
    repeatMode,
    toggleRepeatMode,
    lyricsOpen,
    setLyricsOpen,
    audioRef,
    nextAudioRef,
    progressRef,
    loggedSongRef,
    currentlyPlayingSongRef,
    loadingRef,
    streamCacheRef,
    lyricsCacheRef,
    proxyRetryRef,
    crossfadeActiveRef,
    crossfadePendingRef,
    cancelCrossfade,
    sendFeedback,
    playSong,
    togglePlay,
    recoverPlayback,
    handleNext,
    handleSongEnded,
    handlePrev,
    handleSeek,
    handleVolume,
    addToQueue,
    playNext,
    removeFromQueue,
    moveUp,
    moveDown,
    moveInQueue,
  };
}
