import { useCallback, useEffect, useRef, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";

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

  const [visible, setVisible] = useState(() => {
    if (typeof document === "undefined") return true;
    return document.visibilityState !== "hidden";
  });

  const reconcile = useCallback(() => {
    const seq = ++seqRef.current;
    const docVisible = typeof document === "undefined" || document.visibilityState !== "hidden";

    // Congelado inmediato con el último estado conocido; la consulta a Tauri
    // de abajo puede despertar aunque el documento siga "hidden" (WebKitGTK
    // lo deja así al volver de otro workspace y la app quedaba clavada).
    setVisible(docVisible ? !minimizedRef.current : false);

    Promise.all([isWindowMinimized(), isWindowVisible()]).then(([min, winVisible]) => {
      if (seq !== seqRef.current) return; // otra reconciliación más reciente manda
      minimizedRef.current = min;
      // En Tauri manda la ventana real; sin Tauri (null) manda el documento.
      const nowVisible = winVisible === null ? docVisible && !min : Boolean(winVisible && !min);
      setVisible(nowVisible);
    });
  }, []);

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
        const subs = await Promise.all([
          w.onResized(() => reconcile()),
          w.onFocusChanged(() => reconcile()),
        ]);
        if (cancelled) {
          subs.forEach((u) => u());
        } else {
          unsubs.push(...subs);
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
    const wd = setInterval(() => reconcile(), 1000);
    return () => clearInterval(wd);
  }, [visible, reconcile]);

  return visible;
}
