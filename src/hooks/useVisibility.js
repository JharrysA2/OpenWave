import { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { setBackendHidden } from "../utils/backendHealth";

/** Evita ráfagas de reactivación mientras WebKit confirma el cambio. */
const REACTIVACION_MIN_MS = 1500;

/**
 * ¿Está la ventana minimizada (Win32 IsIconic) vía IPC de Tauri?
 *
 * CLAVE: WebView2 NO cambia `document.visibilityState` al minimizar
 * (verificado en vivo el 2026-10-02: tras ShowWindow(SW_MINIMIZE) el
 * documento seguía "visible" con focus=false). Sin esta señal la app
 * nunca se congelaría al minimizar. Fuera de Tauri (tests/jsdom) la
 * llamada lanza y se resuelve en false.
 */
export async function isWindowMinimized() {
  try {
    return !!(await getCurrentWindow().isMinimized());
  } catch {
    return false;
  }
}

/**
 * ¿La ventana de Tauri sigue visible? En WebKitGTK/Hyprland el documento
 * puede quedarse en `visibilityState = "hidden"` al volver de otro workspace
 * (o al restaurar), y entonces la app se quedaba con `app-hidden`/`app-sleep`
 * clavados: el audio seguía pero la barra, las letras y el vídeo no se
 * repintaban. La ventana de Tauri es la fuente autoritativa.
 *
 * `null` = no hay runtime Tauri (tests, web): se usa document.visibilityState.
 */
export async function isWindowVisible() {
  try {
    return !!(await getCurrentWindow().isVisible());
  } catch {
    return null;
  }
}

/**
 * useVisibility - detecta si la ventana está realmente OCULTA
 * (minimizada o con el documento hidden). NO depende del FOCO: con
 * ventanas divididas la app puede perder el foco pero seguir visible, y en
 * ese caso NADA se congela (blur, animaciones y karaoke siguen vivos).
 *
 *   visible = ventana Tauri visible (isVisible) && !IsIconic(window)
 * (sin runtime Tauri — tests/web — manda document.visibilityState)
 *
 * El foco solo dispara una RECONSULTA de IsIconic, no decide nada:
 * blur con la ventana no minimizada → sigue visible.
 *
 * Señales que reconcilian el estado:
 *   - `visibilitychange` (congelado síncrono; luego Tauri confirma)
 *   - `blur`/`focus` del window (DOM): el minimizado pierde foco siempre
 *   - `onResized` de Tauri (tao emite Resized en el WM_SIZE tanto del
 *     minimize como del restore → única señal que llega al restaurar
 *     SIN que vuelva el foco)
 *   - `onFocusChanged` de Tauri (refuerzo)
 *   - WATCHDOG: en vivo el 2026-10-03 se midió que las señales de
 *     restauración pueden llegar RETARDADAS o no llegar y la ventana
 *     quedó restaurada con app-sleep clavado (letras sin fondo y
 *     animaciones muertas con la ventana a la vista). Mientras `visible`
 *     siga false, un timer consulta IsIconic cada segundo → el despertar
 *     no puede quedar atrapado. Solo corre CONGELADO (al despertar el
 *     efecto se destruye): 1 IPC/s como máximo, cero con la app viva.
 *
 * La MUSICA SIGUE SONANDO en todos los casos: si la ventana queda
 * oculta, los efectos visuales pesados se pausan (app-hidden) y a los
 * 15 s PerformanceContext entra en sueño profundo (app-sleep); al
 * volver todo se reanuda exactamente donde quedó.
 */
export function useVisibility() {
  /** Última consulta IsIconic en vuelo: solo el resultado más reciente manda. */
  const seqRef = useRef(0);
  /** Último estado de minimizado ya conocido (para el paso síncrono). */
  const minimizedRef = useRef(false);
  /** Evita setState/IPC huérfanos tras desmontar. */
  const aliveRef = useRef(false);
  /** Última visibilidad real de la ventana Tauri (null = sin runtime Tauri). */
  const winVisibleRef = useRef(null);
  /** Solo una consulta IPC en vuelo: el watchdog no invalida sus resultados. */
  const inFlightRef = useRef(false);
  const pendingRef = useRef(false);
  /** Última reactivación del WebView (evita unmap/map en ráfaga). */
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
        // En Tauri manda la ventana real; sin Tauri (null) manda el documento.
        const nowVisible = winVisible === null ? docVisible && !min : Boolean(winVisible && !min);
        setVisible(nowVisible);
        // El heartbeat usa la misma verdad real de ventana (en WebView2
        // minimizar no cambia visibilityState y en WebKitGTK puede quedar hidden).
        setBackendHidden(winVisible === null ? null : !nowVisible);

        // WebKitGTK puede dejar la página en `hidden` tras volver de otro
        // espacio: la ventana Tauri sí está visible (y por eso aquí no se
        // aplica app-hidden), pero WebKit deja de producir frames y la UI se
        // queda con el último frame mientras el audio y la cola siguen.
        // Un ciclo unmap/map del WebView le hace reevaluar su visibilidad.
        if (winVisible === true && !min && !docVisible) {
          const ahora = Date.now();
          if (ahora - reactivacionRef.current >= REACTIVACION_MIN_MS) {
            reactivacionRef.current = ahora;
            // Fuera de Tauri (tests/web) el comando no existe: se ignora.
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
    // Si el documento sigue hidden solo porque WebKitGTK no lo actualizó,
    // no se fuerza un falso congelado en cada tick del watchdog.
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
    // Suscripción independiente por evento para no perder una si la otra falla.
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
      } catch {
        /* sin runtime Tauri: visibilitychange + blur/focus bastan */
      }
    })();

    return () => {
      cancelled = true;
      document.removeEventListener("visibilitychange", onDoc);
      window.removeEventListener("blur", onWin);
      window.removeEventListener("focus", onWin);
      unsubs.forEach((u) => {
        try {
          u();
        } catch {
          /* ya desuscripto */
        }
      });
    };
  }, [reconcile]);

  // Watchdog de despertar
  // Mientras la app esté CONGELADA consulta a Tauri cada segundo. Antes se
  // omitía con document.visibilityState === "hidden", pero en WebKitGTK el
  // documento puede quedarse hidden al volver de otro workspace y la app
  // nunca despertaba (barra, letras y vídeo parados; el audio seguía). En
  // Tauri manda la ventana real; sin Tauri el documento sigue decidiendo.
  useEffect(() => {
    if (visible) return undefined;
    const wd = setInterval(() => {
      // Con una consulta ya en vuelo no se lanza otra: si el IPC tarda más
      // de 1 s, los ticks no invalidan el resultado bueno que está por llegar.
      if (!inFlightRef.current) reconcile();
    }, 1000);
    return () => clearInterval(wd);
  }, [visible, reconcile]);

  return visible;
}
