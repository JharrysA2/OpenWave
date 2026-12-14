import { useEffect, useRef, useState } from "react";
import { crearDetectorBeat } from "../utils/beatDetector";
import { api } from "../utils/api";

/**
 * useBeatPulse — pulso rítmico en vivo para Cine.
 *
 * Analiza una copia OCULTA del audio (no el `<audio>` principal): un elemento
 * `<audio>` con `crossOrigin="anonymous"` que pide la misma canción al proxy
 * local y va sincronizado con el reloj del reproductor. Su salida se conecta
 * solo al AnalyserNode, nunca a `destination`, así que no suena ni toca el
 * audio principal.
 *
 * No se puede enganchar el `<audio>` principal directamente: sus fuentes son
 * cross-origin (URL directa de YouTube / proxy en otro puerto) y Web Audio
 * silenciaría el elemento si no hay CORS, dejando la app muda. La copia
 * aislada evita ese riesgo: si el CORS falla, solo se pierde el beat.
 *
 * Devuelve `{ pulse, strength }`:
 *   - `pulse` sube en cada golpe detectado (para reiniciar la animación).
 *   - `strength` (0..1) modula cuánto rebota la línea.
 *
 * La latencia típica es una ventana de FFT + una lectura (~30-50 ms) más el
 * desfase de sincronía de la copia; es local y no necesita red para canciones
 * descargadas.
 */

let audioContext = null;
let analyser = null;
let silencio = null;
let ultimoResume = 0;

function obtenerContexto() {
  if (typeof window === "undefined") return null;
  if (audioContext && audioContext.state === "closed") {
    audioContext = null;
    analyser = null;
    silencio = null;
  }
  if (audioContext) return audioContext;
  const Ctor = window.AudioContext || window.webkitAudioContext;
  if (!Ctor) return null;
  try {
    audioContext = new Ctor();
    analyser = audioContext.createAnalyser();
    analyser.fftSize = 1024;
    analyser.smoothingTimeConstant = 0.55;
    // El grafo debe llegar al destination para que Web Audio lo procese; se
    // hace por un GainNode a 0 para que la copia sea inaudible.
    silencio = audioContext.createGain();
    silencio.gain.value = 0;
    analyser.connect(silencio);
    silencio.connect(audioContext.destination);
    return audioContext;
  } catch {
    audioContext = null;
    analyser = null;
    silencio = null;
    return null;
  }
}

function reanudar(ctx) {
  if (!ctx || ctx.state !== "suspended") return;
  const ahora = Date.now();
  if (ahora - ultimoResume < 1000) return;
  ultimoResume = ahora;
  ctx.resume().catch(() => {});
}

export function useBeatPulse({ audioRef, enabled = false, videoId = "", downloaded = false } = {}) {
  const [beat, setBeat] = useState({ pulse: 0, strength: 0 });
  // El prop es un ref ({current}); se guarda en otro ref para no depender de
  // su identidad en el efecto.
  const refAudio = useRef(audioRef);
  refAudio.current = audioRef;

  useEffect(() => {
    if (!enabled || !videoId) {
      setBeat({ pulse: 0, strength: 0 });
      return undefined;
    }
    // Con movimiento reducido el CSS ya apaga la animación; no se analiza.
    if (window.matchMedia?.("(prefers-reduced-motion: reduce)")?.matches) {
      setBeat({ pulse: 0, strength: 0 });
      return undefined;
    }
    const ctx = obtenerContexto();
    if (!ctx) return undefined;
    setBeat({ pulse: 0, strength: 0 });
    reanudar(ctx);

    const copia = document.createElement("audio");
    copia.crossOrigin = "anonymous";
    copia.preload = "auto";
    copia.playsInline = true;
    // Algunos motores (WebKitGTK) tratan mejor un media element que está en
    // el documento. Va fuera de pantalla y su salida está capturada por Web
    // Audio, así que no se ve ni suena.
    copia.setAttribute("aria-hidden", "true");
    copia.style.position = "fixed";
    copia.style.left = "-9999px";
    copia.style.width = "1px";
    copia.style.height = "1px";
    copia.style.opacity = "0";
    copia.style.pointerEvents = "none";
    document.body.appendChild(copia);

    let source = null;
    try {
      source = ctx.createMediaElementSource(copia);
      source.connect(analyser);
    } catch {
      copia.remove();
      return undefined;
    }

    // La copia analiza el audio de la canción: MP3 local si está descargada
    // (offline) o el proxy de audio. No usa el vídeo preparado: pedirlo otra
    // vez competía con la reproducción del propio clip.
    const audioSrc = downloaded
      ? `${api.base}/stream/${videoId}`
      : `${api.base}/stream/play/${videoId}?quality=standard`;
    const fuentes = [audioSrc];
    const srcPrincipal = refAudio.current?.current?.src;
    if (srcPrincipal && !fuentes.includes(srcPrincipal)) fuentes.push(srcPrincipal);
    let intento = 0;
    let fallo = false;

    const detector = crearDetectorBeat();
    const datos = new Uint8Array(analyser.frequencyBinCount);
    let timer = 0;

    const cargarFuente = () => {
      if (intento >= fuentes.length) {
        fallo = true;
        window.clearInterval(timer);
        return;
      }
      copia.src = fuentes[intento];
      copia.load();
    };

    const sincronizar = () => {
      if (fallo) return;
      const main = refAudio.current?.current;
      if (!main) return false;
      if (!Number.isFinite(main.currentTime)) return false;
      if (Math.abs(copia.currentTime - main.currentTime) > 0.2) {
        copia.currentTime = main.currentTime;
      }
      if (main.playbackRate !== copia.playbackRate) copia.playbackRate = main.playbackRate;
      if (
        main.paused ||
        main.ended ||
        main.seeking === true ||
        (typeof main.readyState === "number" && main.readyState < 2)
      ) {
        if (!copia.paused) copia.pause();
        return false;
      }
      if (copia.paused) {
        copia.play().catch(() => {});
      }
      return true;
    };

    const tick = () => {
      if (fallo) return;
      reanudar(ctx);
      const sonando = sincronizar();
      // Con el audio principal en pausa no se analiza energía vieja ni se
      // intenta reanudar la copia 33 veces por segundo.
      if (!sonando) return;
      if (ctx.state !== "running" || !analyser) return;

      analyser.getByteFrequencyData(datos);
      const binHz = ctx.sampleRate / analyser.fftSize;
      const desde = Math.max(1, Math.floor(40 / binHz));
      const hasta = Math.min(datos.length - 1, Math.ceil(170 / binHz));
      let suma = 0;
      for (let i = desde; i <= hasta; i++) suma += datos[i];
      const energia = suma / Math.max(1, hasta - desde + 1) / 255;

      const pulso = detector.push(energia, performance.now());
      if (!pulso) return;
      const strength = 0.35 + 0.65 * pulso.fuerza;
      setBeat((previo) => ({ pulse: previo.pulse + 1, strength }));
    };

    const alCargar = (event) => {
      if (event?.type === "error") {
        intento += 1;
        if (intento < fuentes.length) {
          cargarFuente();
          return;
        }
        fallo = true;
        window.clearInterval(timer);
        return;
      }
      sincronizar();
    };

    // Si el navegador bloquea el play de la copia (política de autoplay de
    // un elemento nuevo), el primer gesto dentro de Letras lo desbloquea.
    const desbloquear = () => {
      // Sincroniza dentro del gesto: la copia solo suena si el principal
      // está reproduciendo.
      reanudar(ctx);
      sincronizar();
    };
    copia.addEventListener("loadedmetadata", alCargar);
    copia.addEventListener("canplay", alCargar);
    copia.addEventListener("error", alCargar);
    window.addEventListener("pointerdown", desbloquear, { once: true });
    cargarFuente();
    timer = window.setInterval(tick, 30);

    return () => {
      window.clearInterval(timer);
      window.removeEventListener("pointerdown", desbloquear);
      copia.removeEventListener("loadedmetadata", alCargar);
      copia.removeEventListener("canplay", alCargar);
      copia.removeEventListener("error", alCargar);
      copia.pause();
      copia.removeAttribute("src");
      try {
        copia.load();
      } catch {}
      try {
        source?.disconnect();
      } catch {}
      copia.remove();
    };
  }, [enabled, videoId, downloaded]);

  return beat;
}
