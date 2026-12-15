import { useEffect, useRef, useState } from "react";

export const CURSOR_IDLE_MS = 3000;

/**
 * Detecta inactividad del cursor/teclado mientras `enabled` esté activo.
 *
 * Devuelve `true` cuando pasan `delay` ms sin movimiento ni interacción. Con
 * `hold` (modal/popup/arrastre) no se oculta y se mantiene visible. Al
 * desactivarse limpia listeners y timer y vuelve a visible al instante.
 */
export function useCursorIdle(enabled, delay = CURSOR_IDLE_MS, hold = false) {
  const [idle, setIdle] = useState(false);
  const timerRef = useRef(null);

  useEffect(() => {
    const clearTimer = () => {
      if (timerRef.current !== null) {
        clearTimeout(timerRef.current);
        timerRef.current = null;
      }
    };

    if (!enabled || hold) {
      clearTimer();
      setIdle(false);
      return undefined;
    }

    let active = true;
    let pressed = false;

    const schedule = () => {
      clearTimer();
      timerRef.current = setTimeout(() => {
        timerRef.current = null;
        if (active && !pressed) setIdle(true);
      }, delay);
    };

    const wake = () => {
      if (!active) return;
      setIdle(false);
      if (pressed) {
        clearTimer();
      } else {
        schedule();
      }
    };

    const onPointerMove = () => wake();
    const onPointerDown = () => {
      pressed = true;
      wake();
    };
    const onPointerUp = () => {
      if (!pressed) return;
      pressed = false;
      wake();
    };
    const onKeyDown = () => wake();
    const onWheel = () => wake();
    const onBlur = () => {
      if (!pressed) return;
      pressed = false;
      wake();
    };

    window.addEventListener("pointermove", onPointerMove, { passive: true });
    window.addEventListener("mousemove", onPointerMove, { passive: true });
    window.addEventListener("pointerdown", onPointerDown, { passive: true });
    window.addEventListener("pointerup", onPointerUp);
    window.addEventListener("pointercancel", onPointerUp);
    window.addEventListener("keydown", onKeyDown);
    window.addEventListener("wheel", onWheel, { passive: true });
    window.addEventListener("blur", onBlur);
    schedule();

    return () => {
      active = false;
      clearTimer();
      window.removeEventListener("pointermove", onPointerMove);
      window.removeEventListener("mousemove", onPointerMove);
      window.removeEventListener("pointerdown", onPointerDown);
      window.removeEventListener("pointerup", onPointerUp);
      window.removeEventListener("pointercancel", onPointerUp);
      window.removeEventListener("keydown", onKeyDown);
      window.removeEventListener("wheel", onWheel);
      window.removeEventListener("blur", onBlur);
    };
  }, [enabled, delay, hold]);

  return enabled && !hold ? idle : false;
}
