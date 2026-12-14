import { useEffect, useRef } from "react";

/**
 * useDragScroll — arrastre horizontal para bandas de tarjetas (home).
 *
 * Convierte un mousedown + mover el ratón en scrollLeft sobre el contenedor,
 * para poder «arrastrar a la derecha» y ver el resto de la fila (escritorio:
 * la rueda del ratón sigue scrolleando la página en vertical; shift+rueda y
 * trackpad ya van en horizontal nativos).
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
  const state = useRef({ active: false, startX: 0, startScroll: 0, moved: false });

  useEffect(() => {
    // Cierra el arrastre sin tocar `moved`: si el mouseup se perdió, el
    // click de cierre tampoco llegará y el siguiente mousedown lo resetea.
    const terminar = () => {
      const s = state.current;
      if (!s.active) return;
      s.active = false;
      ref.current?.classList.remove("is-dragging");
    };

    const onMove = (e) => {
      const s = state.current;
      const el = ref.current;
      if (!s.active || !el) return;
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
      if (!s.moved && Math.abs(dx) < DRAG_THRESHOLD_PX) return;
      s.moved = true;
      // startScroll se congela en el mousedown: el delta se mide contra el
      // origen, no contra el último frame (acumula sin deriva).
      el.scrollLeft = s.startScroll - dx;
    };

    window.addEventListener("mousemove", onMove);
    window.addEventListener("mouseup", terminar);
    window.addEventListener("blur", terminar);
    return () => {
      window.removeEventListener("mousemove", onMove);
      window.removeEventListener("mouseup", terminar);
      window.removeEventListener("blur", terminar);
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
    el.classList.add("is-dragging");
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
