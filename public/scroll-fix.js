// Intercept scroll BEFORE React loads - capture phase catches it first
(function () {
  var resetScroll = function () {
    if (document.documentElement.scrollTop !== 0) document.documentElement.scrollTop = 0;
    if (document.body.scrollTop !== 0) document.body.scrollTop = 0;
    if (window.scrollY !== 0) window.scrollTo(0, 0);
  };
    // Solo el scroll raíz; los scrollers internos no se tocan.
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
