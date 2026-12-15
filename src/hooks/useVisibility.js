import { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { setBackendHidden } from "../utils/backendHealth";

// Espera mínima entre reactivaciones del WebView.
const REACTIVACION_MIN_MS = 1500;

/** Devuelve true si la ventana está minimizada (llamada Tauri). */
export async function isWindowMinimized() {
  try {
    return !!(await getCurrentWindow().isMinimized());
  } catch {
    return false;
  }
}

/** Visibilidad de la ventana Tauri, o null fuera de Tauri. */
export async function isWindowVisible() {
  try {
    return !!(await getCurrentWindow().isVisible());
  } catch {
    return null;
  }
}

/** Detecta si la ventana está oculta (minimizada o documento hidden). */
export function useVisibility() {
  // Última consulta en vuelo.
  const seqRef = useRef(0);
  const minimizedRef = useRef(false);
  const aliveRef = useRef(false);
  // Última visibilidad conocida de la ventana Tauri.
  const winVisibleRef = useRef(null);
  const inFlightRef = useRef(false);
  const pendingRef = useRef(false);
  const reactivacionRef = useRef(0);

  useEffect(() => {
    aliveRef.current = true;
    return () => {
      aliveRef.current = false;
      seqRef.current += 1;
      setBackendHidden(null);
    };
  }, []);

  const [visible, setVisible] = useState(() => {
    if (typeof document === "undefined") return true;
    return document.visibilityState !== "hidden";
  });

  const consultarVentana = useCallback(() => {
    if (!aliveRef.current) return;
    if (inFlightRef.current) {
      pendingRef.current = true;
      return;
    }
    inFlightRef.current = true;
    const seq = ++seqRef.current;
    Promise.all([isWindowMinimized(), isWindowVisible()])
      .then(([min, winVisible]) => {
        if (!aliveRef.current || seq !== seqRef.current) return;
        minimizedRef.current = min;
        winVisibleRef.current = winVisible;
        const docVisible = typeof document === "undefined" || document.visibilityState !== "hidden";
        // En Tauri decide la ventana; si no hay runtime, document.visibilityState.
        const nowVisible = winVisible === null ? docVisible && !min : Boolean(winVisible && !min);
        setVisible(nowVisible);
        // El heartbeat usa la visibilidad real de la ventana.
        setBackendHidden(winVisible === null ? null : !nowVisible);

        // Si la ventana está visible pero WebKit sigue hidden, reactivar el WebView.
        if (winVisible === true && !min && !docVisible) {
          const ahora = Date.now();
          if (ahora - reactivacionRef.current >= REACTIVACION_MIN_MS) {
            reactivacionRef.current = ahora;
            Promise.resolve()
              .then(() => invoke("reactivar_webview"))
              .catch(() => {});
          }
        }
      })
      .finally(() => {
        inFlightRef.current = false;
        if (pendingRef.current && aliveRef.current) {
          pendingRef.current = false;
          consultarVentana();
        }
      });
  }, []);

  const reconcile = useCallback(() => {
    const docVisible = typeof document === "undefined" || document.visibilityState !== "hidden";
    const staleDocHidden = !docVisible && winVisibleRef.current === true && !minimizedRef.current;
    if (!staleDocHidden) {
      setVisible(docVisible ? !minimizedRef.current : false);
    }
    consultarVentana();
  }, [consultarVentana]);

  useEffect(() => {
    const onDoc = () => reconcile();
    const onWin = () => reconcile(); // blur/focus: solo RECONSULTA IsIconic

    document.addEventListener("visibilitychange", onDoc);
    window.addEventListener("blur", onWin);
    window.addEventListener("focus", onWin);
    reconcile(); // estado inicial (por si arranca minimizada)

    // Eventos de ventana de Tauri: fuera de Tauri (tests) lanza y se omite.
    let cancelled = false;
    const unsubs = [];
    (async () => {
      try {
        const w = getCurrentWindow();
        const results = await Promise.allSettled([
          w.onResized(() => reconcile()),
          w.onFocusChanged(() => reconcile()),
        ]);
        for (const r of results) {
          if (r.status !== "fulfilled") continue;
          if (cancelled) {
            try {
              r.value();
            } catch {}
          } else {
            unsubs.push(r.value);
          }
        }
      } catch {}
    })();

    return () => {
      cancelled = true;
      document.removeEventListener("visibilitychange", onDoc);
      window.removeEventListener("blur", onWin);
      window.removeEventListener("focus", onWin);
      unsubs.forEach((u) => {
        try {
          u();
        } catch {}
      });
    };
  }, [reconcile]);

  // Mientras esté oculta, reconciliar con Tauri cada segundo.
  useEffect(() => {
    if (visible) return undefined;
    const wd = setInterval(() => {
      if (!inFlightRef.current) reconcile();
    }, 1000);
    return () => clearInterval(wd);
  }, [visible, reconcile]);

  return visible;
}
