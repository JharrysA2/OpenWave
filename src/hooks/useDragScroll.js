import { useEffect, useRef } from "react";

/**
 * useDragScroll — arrastre horizontal para bandas de tarjetas (home).
 *
 * Convierte un mousedown + mover el ratón en scrollLeft sobre el contenedor,
 * para poder «arrastrar a la derecha» y ver el resto de la fila (escritorio:
 * la rueda del ratón sigue scrolleando la página en vertical; shift+rueda y
 * trackpad ya van en horizontal nativos).
 *
 * El scrollLeft se agrupa por frame con requestAnimationFrame: varios
 * mousemove en el mismo frame solo provocan un scroll/pintado (antes cada
 * evento escribía scrollLeft y disparaba layout/paint de más en WebKitGTK).
 *
 * Detalles que evitan regresiones:
 *  - Umbral de 5 px: un click normal (con su micro-movimiento) no se convierte
 *    en arrastre ni deja de activar la tarjeta.
 *  - El click que cierra un arrastre se suprime en la fase de captura: arrastrar
 *    encima de una tarjeta NO la reproduce/abre.
 *  - Solo botón izquierdo; la zona de la barra de scroll (Chromium la reporta
 *    dentro del mismo elemento) se ignora para no pelear con el arrastre nativo
 *    de la propia barra.
 *  - El arrastre se cierra también cuando el botón izquierdo ya no está
 *    pulsado (`buttons`) o la ventana pierde el foco: soltar fuera de la
 *    ventana no deja la banda scrolleando ni el cursor en grabbing.
 *  - `<img>`: el drag nativo de imágenes se anula (fantasma del navegador).
 *
 * Sin estado de React: todo vive en refs, así el arrastre no re-renderiza.
 */
const DRAG_THRESHOLD_PX = 5;

export function useDragScroll() {
  const ref = useRef(null);
  const state = useRef({
    active: false,
    startX: 0,
    startScroll: 0,
    moved: false,
    raf: null,
    pendingLeft: null,
  });

  useEffect(() => {
    const el = ref.current;
    const s = state.current;
    if (!el) return undefined;

    const cancelarFrame = () => {
      if (s.raf !== null && typeof cancelAnimationFrame === "function") {
        cancelAnimationFrame(s.raf);
      }
      s.raf = null;
    };

    const aplicarPendiente = () => {
      if (s.pendingLeft === null) return;
      el.scrollLeft = s.pendingLeft;
      s.pendingLeft = null;
    };

    // Cierra el arrastre sin tocar `moved`: si el mouseup se perdió, el
    // click de cierre tampoco llegará y el siguiente mousedown lo resetea.
    // Aplica el último desplazamiento pendiente para no perder el gesto.
    const terminar = () => {
      if (!s.active) return;
      cancelarFrame();
      aplicarPendiente();
      s.active = false;
      el.classList.remove("is-dragging");
    };

    const onMove = (e) => {
      if (!s.active) return;
      // Soltar fuera de la ventana (o perder el foco) no siempre entrega el
      // mouseup: sin este chequeo la banda seguiría scrolleando con solo
      // mover el ratón y el cursor se quedaría en grabbing. `buttons` es la
      // fuente fiable del estado real del botón.
      if ((e.buttons & 1) === 0) {
        terminar();
        return;
      }
      const dx = e.clientX - s.startX;
      // Todavía dentro del umbral: sin scroll y sin «movido» (el click cuenta).
      if (!s.moved) {
        if (Math.abs(dx) < DRAG_THRESHOLD_PX) return;
        s.moved = true;
        // La clase solo se pone cuando el gesto ya es un arrastre real: en
        // CSS desactiva `pointer-events` en las tarjetas y, si se aplicara
        // en el mousedown, el mouseup caería en la banda y el click normal
        // nunca llegaría a la tarjeta (no reproducía desde Inicio).
        el.classList.add("is-dragging");
      }
      s.pendingLeft = s.startScroll - dx;
      if (s.raf !== null) return;
      if (typeof requestAnimationFrame !== "function") {
        aplicarPendiente();
        return;
      }
      s.raf = requestAnimationFrame(() => {
        s.raf = null;
        if (!s.active) return;
        aplicarPendiente();
      });
    };

    window.addEventListener("mousemove", onMove);
    window.addEventListener("mouseup", terminar);
    window.addEventListener("blur", terminar);
    return () => {
      window.removeEventListener("mousemove", onMove);
      window.removeEventListener("mouseup", terminar);
      window.removeEventListener("blur", terminar);
      cancelarFrame();
      s.active = false;
      s.pendingLeft = null;
      el.classList.remove("is-dragging");
    };
  }, []);

  const onMouseDown = (e) => {
    const el = ref.current;
    const s = state.current;
    if (!el || e.button !== 0) return;
    // Zona de scrollbar (existe solo con overflow): la arrastra el propio
    // browser. En jsdom clientWidth es 0 → sin layout → se omite el chequeo.
    if (el.clientWidth > 0) {
      const rect = el.getBoundingClientRect();
      if (e.clientX - rect.left > el.clientWidth || e.clientY - rect.top > el.clientHeight) {
        return;
      }
    }
    // Solo un mousedown izquierdo válido reinicia el estado del gesto: un
    // clic derecho/scrollbar no debe consumir el moved del arrastre anterior.
    s.moved = false;
    s.active = true;
    s.startX = e.clientX;
    s.startScroll = el.scrollLeft;
    s.pendingLeft = null;
  };

  // Captura (antes del onClick de la tarjeta): un arrastre no debe activar nada.
  const onClickCapture = (e) => {
    if (!state.current.moved) return;
    state.current.moved = false;
    e.preventDefault();
    e.stopPropagation();
  };

  const onDragStart = (e) => e.preventDefault();

  return { ref, onMouseDown, onClickCapture, onDragStart };
}
