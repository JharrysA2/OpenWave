import { useEffect } from "react";
import { invoke } from "@tauri-apps/api/core";

/**
 * Blindaje de pintado durante el scroll (WebKitGTK 2.54 + Skia).
 *
 * El motor repinta por regiones dañadas y, al desplazar scrollers anidados
 * (bandas de tarjetas, listas), puede dejar zonas con el frame anterior o
 * frames cortados. Este hook:
 *
 *  1. Marca `<html class="ow-scrolling">` mientras hay scroll activo para
 *     que el CSS desactive transiciones/animaciones de tarjetas y filas.
 *  2. Al detenerse el scroll (140 ms sin eventos) quita la clase y pide al
 *     backend nativo un `queue_draw` completo del WebView (`refrescar_webview`),
 *     de modo que cualquier resto no pintado se recomponga al instante.
 *
 * Fuera de Tauri (navegador/tests) no invoca nada: el comando solo existe en
 * el runtime nativo.
 */
export const SCROLL_IDLE_MS = 140;
/** Refresco completo máximo cada ~200 ms mientras el scroll sigue activo. */
export const SCROLL_REPAINT_MS = 200;

export function useScrollPaintGuard() {
  useEffect(() => {
    if (typeof document === "undefined") return undefined;
    const root = document.documentElement;
    let timer = null;
    let lastPulse = 0;

    const pedirRepintado = () => {
      if (typeof window !== "undefined" && window.__TAURI_INTERNALS__) {
        Promise.resolve()
          .then(() => invoke("refrescar_webview"))
          .catch(() => {});
      }
    };

    const onScroll = () => {
      if (!root.classList.contains("ow-scrolling")) {
        root.classList.add("ow-scrolling");
      }
      const ahora = Date.now();
      if (ahora - lastPulse >= SCROLL_REPAINT_MS) {
        lastPulse = ahora;
        pedirRepintado();
      }
      if (timer !== null) clearTimeout(timer);
      timer = setTimeout(() => {
        timer = null;
        lastPulse = 0;
        root.classList.remove("ow-scrolling");
        // Repintado final al soltar: limpia cualquier tile que el compositor
        // haya dejado con el frame anterior al terminar el gesto.
        pedirRepintado();
      }, SCROLL_IDLE_MS);
    };

    // Captura + passive: detecta también scrollers internos (el evento scroll
    // no burbujea, pero sí se captura en document sin bloquear el hilo).
    document.addEventListener("scroll", onScroll, { capture: true, passive: true });
    return () => {
      document.removeEventListener("scroll", onScroll, { capture: true });
      if (timer !== null) clearTimeout(timer);
      root.classList.remove("ow-scrolling");
    };
  }, []);
}
