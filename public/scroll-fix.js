// Intercept scroll BEFORE React loads - capture phase catches it first
(function () {
  var resetScroll = function () {
    if (document.documentElement.scrollTop !== 0) document.documentElement.scrollTop = 0;
    if (document.body.scrollTop !== 0) document.body.scrollTop = 0;
    if (window.scrollY !== 0) window.scrollTo(0, 0);
  };
  // Solo el scroll raíz (documento/ventana) se fuerza a 0. Los scrollers
  // internos (bandas de tarjetas, listas, Ajustes) NO pasan por aquí: en
  // captura el evento de cada uno recorre este handler y no hay nada que
  // resetear. passive: true — nunca llama preventDefault, así que no obliga
  // al navegador a esperar al hilo principal en cada evento de scroll.
  var onScroll = function (e) {
    var t = e.target;
    if (t !== document && t !== document.documentElement && t !== document.body && t !== window) {
      return;
    }
    resetScroll();
  };
  document.addEventListener("scroll", onScroll, { capture: true, passive: true });
  window.addEventListener("scroll", onScroll, { capture: true, passive: true });
  // Also reset on focus changes (WebView2 scrolls to focused element)
  document.addEventListener(
    "focusin",
    function () {
      setTimeout(resetScroll, 0);
    },
    true,
  );
})();
