import { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";

/** Espera tras el último scroll para volver al cristal real. */
const FIN_SCROLL_MS = 170;
/** Deja enfriar la interfaz antes de capturar y difuminar. */
const ESPERA_CAPTURA_MS = 320;
/** Dos capturas seguidas cuestan; no se repiten antes de este margen. */
const MIN_ENTRE_CAPTURAS_MS = 1500;

/**
 * Calcula la posición de la textura dentro del player bar.
 *
 * La captura contiene el contenido que había por encima de la barra. Para
 * que la textura acompañe al scroll, se desplaza hacia arriba lo mismo que
 * el contenedor activo. Al llegar al final de la imagen, `repeat-y` la
 * continúa; el desenfoque hace invisible la costura.
 *
 * Exportada para poder verificar la aritmética sin WebKit.
 */
export function calcularPosicionInstantanea({
  barRect,
  viewportWidth,
  snapshotWidth,
  snapshotHeight,
  cropBottom,
  scrollTop,
  capturedTop,
}) {
  if (!barRect || !snapshotWidth || !snapshotHeight || !viewportWidth) return null;
  const altoCss = (snapshotHeight / snapshotWidth) * viewportWidth;
  const base = Math.max(0, cropBottom - barRect.height - 14);
  const delta = (Number(scrollTop) || 0) - (Number(capturedTop) || 0);
  const sourceY = base + delta;
  return {
    backgroundPosition: `${-barRect.left}px ${-sourceY}px`,
    backgroundSize: `${viewportWidth}px ${altoCss}px`,
  };
}

/** Busca el contenedor con scroll que hay justo detrás de la barra. */
function buscarScrollerBajoBarra(bar) {
  if (typeof document === "undefined" || typeof document.elementsFromPoint !== "function") {
    return null;
  }
  const rect = bar.getBoundingClientRect();
  if (rect.width <= 0 || rect.height <= 0) return null;
  const x = Math.min(window.innerWidth - 2, Math.max(2, rect.left + rect.width / 2));
  const y = Math.max(2, rect.top - 24);
  const candidatos = document.elementsFromPoint(x, y);
  for (const inicio of candidatos) {
    let el = inicio;
    while (el && el !== document.body && el !== document.documentElement) {
      const estilo = window.getComputedStyle(el);
      if (/(auto|scroll)/.test(estilo.overflowY || "") && el.scrollHeight > el.clientHeight + 4) {
        return el;
      }
      el = el.parentElement;
    }
  }
  return null;
}

/**
 * Genera una instantánea pre-difuminada del fondo y la mueve con el scroll.
 *
 * - Mientras no hay captura (arranque o fallo), el PlayerBar conserva su
 *   cristal real con `backdrop-filter`.
 * - Con la instantánea lista, el PlayerBar usa esa textura y oculta el blur
 *   vivo. Mover `background-position` con el scroll es una operación de
 *   compositor, sin capturas ni difuminados por frame.
 * - Al parar el scroll o cambiar la vista se prepara una nueva captura en
 *   segundo plano (una sola vez, con la interfaz quieta).
 *
 * Fuera de Tauri (tests/web) no se intenta capturar: queda el cristal real.
 */
export function useGlassSnapshot({ barRef, snapRef }) {
  const [snapshot, setSnapshot] = useState(null);
  const snapshotRef = useRef(null);
  const scrollerRef = useRef(null);
  const aliveRef = useRef(false);
  const scrollingRef = useRef(false);
  const scrollEndTimerRef = useRef(null);
  const captureTimerRef = useRef(null);
  const idleRef = useRef(null);
  const capturingRef = useRef(false);
  const ultimaCapturaRef = useRef(0);

  const esTauri = useCallback(
    () =>
      typeof window !== "undefined" &&
      Boolean(window.__TAURI_INTERNALS__) &&
      typeof window.innerWidth === "number",
    [],
  );

  const posicionar = useCallback(() => {
    const snap = snapshotRef.current;
    const bar = barRef.current;
    const layer = snapRef.current;
    if (!snap || !bar || !layer) return;
    const info = calcularPosicionInstantanea({
      barRect: bar.getBoundingClientRect(),
      viewportWidth: window.innerWidth,
      snapshotWidth: snap.width,
      snapshotHeight: snap.height,
      cropBottom: snap.cropBottom,
      scrollTop: snap.scroller?.scrollTop ?? 0,
      capturedTop: snap.capturedTop,
    });
    if (!info) return;
    layer.style.backgroundPosition = info.backgroundPosition;
    layer.style.backgroundSize = info.backgroundSize;
  }, [barRef, snapRef]);

  const capturar = useCallback(async () => {
    if (!aliveRef.current || capturingRef.current || !esTauri()) return;
    const bar = barRef.current;
    if (!bar) return;
    const rect = bar.getBoundingClientRect();
    if (rect.width < 80 || rect.height < 20) return;
    const ahora = Date.now();
    if (ahora - ultimaCapturaRef.current < MIN_ENTRE_CAPTURAS_MS) return;

    const scroller = scrollerRef.current || buscarScrollerBajoBarra(bar);
    if (scroller) scrollerRef.current = scroller;
    const capturedTop = scroller?.scrollTop ?? 0;
    const cropBottom = Math.min(window.innerHeight - 1, Math.max(160, rect.top));
    capturingRef.current = true;
    try {
      const data = await invoke("capturar_fondo_cristal", {
        viewportHeight: window.innerHeight,
        cropBottom,
      });
      if (!aliveRef.current || !data?.image || !data.width || !data.height) return;
      ultimaCapturaRef.current = Date.now();
      const siguiente = {
        image: data.image,
        width: data.width,
        height: data.height,
        cropBottom,
        capturedTop,
        scroller,
      };
      snapshotRef.current = siguiente;
      setSnapshot(siguiente);
      posicionar();
    } catch {
      // Sin runtime Tauri o fallo del snapshot: se conserva el cristal real.
    } finally {
      capturingRef.current = false;
    }
  }, [barRef, esTauri, posicionar]);

  const programarCaptura = useCallback(
    (delay = ESPERA_CAPTURA_MS) => {
      if (!aliveRef.current || !esTauri()) return;
      clearTimeout(captureTimerRef.current);
      captureTimerRef.current = setTimeout(() => {
        if (!aliveRef.current) return;
        if (scrollingRef.current) {
          programarCaptura(ESPERA_CAPTURA_MS);
          return;
        }
        const ejecutar = () => {
          if (!aliveRef.current) return;
          if (scrollingRef.current) {
            programarCaptura(ESPERA_CAPTURA_MS);
            return;
          }
          void capturar();
        };
        if (typeof window.requestIdleCallback === "function") {
          idleRef.current = window.requestIdleCallback(ejecutar, { timeout: 1200 });
        } else {
          ejecutar();
        }
      }, delay);
    },
    [capturar, esTauri],
  );

  useEffect(() => {
    aliveRef.current = true;
    if (!esTauri()) {
      return () => {
        aliveRef.current = false;
      };
    }

    const onScroll = (e) => {
      const target = e.target;
      if (typeof Element === "undefined" || !(target instanceof Element)) return;
      scrollerRef.current = target;
      const snap = snapshotRef.current;
      if (snap && !snap.scroller) {
        // La captura inicial puede hacerse antes del primer scroll: se
        // enlaza con el scroller que acaba de moverse.
        snap.scroller = target;
      } else if (snap && snap.scroller !== target) {
        snapshotRef.current = null;
        setSnapshot(null);
      }
      scrollingRef.current = true;
      posicionar();
      clearTimeout(scrollEndTimerRef.current);
      scrollEndTimerRef.current = setTimeout(() => {
        scrollingRef.current = false;
        programarCaptura(260);
      }, FIN_SCROLL_MS);
    };

    const onResize = () => {
      posicionar();
      programarCaptura(260);
    };

    const onVista = () => {
      // Navegación/cambio de vista: el fondo cambia sin scroll.
      scrollerRef.current = null;
      programarCaptura(420);
    };

    const onVisibility = () => {
      if (document.visibilityState === "visible") programarCaptura(800);
    };

    document.addEventListener("scroll", onScroll, true);
    window.addEventListener("ow:vista-cambiada", onVista);
    window.addEventListener("ow:contenido-listo", onVista);
    document.addEventListener("visibilitychange", onVisibility);
    window.addEventListener("resize", onResize);
    programarCaptura(900);

    return () => {
      aliveRef.current = false;
      clearTimeout(scrollEndTimerRef.current);
      clearTimeout(captureTimerRef.current);
      if (idleRef.current !== null && typeof window.cancelIdleCallback === "function") {
        window.cancelIdleCallback(idleRef.current);
      }
      document.removeEventListener("scroll", onScroll, true);
      window.removeEventListener("ow:vista-cambiada", onVista);
      window.removeEventListener("ow:contenido-listo", onVista);
      document.removeEventListener("visibilitychange", onVisibility);
      window.removeEventListener("resize", onResize);
    };
  }, [esTauri, posicionar, programarCaptura]);

  useEffect(() => {
    if (snapshot) posicionar();
  }, [snapshot, posicionar]);

  return { snapshot };
}
