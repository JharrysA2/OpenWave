import React, { useState, useCallback, useMemo, memo } from "react";
import { API } from "../constants";
import { Ic } from "../icons/Icons";
import { getCoverCandidates, getCoverSources } from "../utils/thumbnails";

/**
 * Elige el candidato inicial según el tamaño visible de la portada.
 * Busca el más pequeño que cubra 2× el tamaño de display (densidad retina);
 * si ninguno llega, usa el mayor. Así una card de 180 px pide 576 px y no
 * descarga/decodifica un JPEG de 2048×2048 por cada tarjeta.
 */
function pickInitialIndex(candidates, displaySize) {
  if (candidates.length <= 1) return 0;
  // La portada local de una canción descargada va primero y se usa tal cual.
  if (candidates[0]?.local) return 0;
  const target = Math.max(96, Math.round((displaySize || 176) * 2));
  for (let i = candidates.length - 1; i >= 0; i--) {
    if ((candidates[i].width || 0) >= target) return i;
  }
  return 0;
}

/**
 * Imagen interna. Vive dentro de un componente con `key` estable por
 * fuente+tamaño: así un cambio de canción reinicia el fallback sin un
 * useEffect que pueda pisar un onLoad ya ocurrido (bug de portadas negras:
 * la imagen venía de caché, load ponía loaded=true y el effect de montaje lo
 * volvía a false dejándola en opacity:0 para siempre).
 *
 * La imagen principal NUNCA se oculta por estado: se pinta en cuanto el motor
 * la decodifica. Detrás queda una miniatura pequeña como placeholder (sin
 * filter blur en Linux) para que nunca haya un hueco negro.
 */
const CoverImage = memo(function CoverImage({
  thumbnails,
  src,
  alt,
  style,
  className,
  displaySize,
  priority,
  eager,
}) {
  const candidates = useMemo(() => getCoverCandidates({ thumbnails, src }), [thumbnails, src]);
  const { srcSetStr, blurSrc } = useMemo(
    () => getCoverSources({ thumbnails, src }),
    [thumbnails, src],
  );
  const [srcIdx, setSrcIdx] = useState(0);
  const [failed, setFailed] = useState(false);
  const [useProxy, setUseProxy] = useState(false);

  // Orden de intentos: primero la resolución adecuada, luego el resto
  // (menores primero para no disparar otra 2048 si basta una más ligera).
  const orderedCandidates = useMemo(() => {
    if (candidates.length <= 1) return candidates;
    const start = pickInitialIndex(candidates, displaySize);
    return [...candidates.slice(start), ...candidates.slice(0, start)];
  }, [candidates, displaySize]);

  const orderedSrcs = useMemo(() => orderedCandidates.map((c) => c.url), [orderedCandidates]);
  const activeSrc = orderedSrcs[srcIdx] || "";
  const activeIsLocal = Boolean(orderedCandidates[srcIdx]?.local);
  // La local no lleva srcset remoto: el navegador podría elegir una variante
  // de red más pequeña y romper la reproducción sin conexión.
  const useSrcSet = srcIdx === 0 && !activeIsLocal && srcSetStr;

  const proxyFallback = useMemo(() => {
    if (!activeSrc) return null;
    return `${API}/thumbnail-proxy?url=${encodeURIComponent(activeSrc)}`;
  }, [activeSrc]);

  const displaySrc = useProxy ? proxyFallback : activeSrc;
  const showPlaceholder = !activeIsLocal && blurSrc && blurSrc !== displaySrc;

  const handleError = useCallback(() => {
    setUseProxy(false);
    setSrcIdx((prev) => {
      const next = prev + 1;
      if (next >= orderedSrcs.length) {
        setFailed(true);
        return prev;
      }
      return next;
    });
  }, [orderedSrcs.length]);

  if ((!activeSrc && !proxyFallback) || failed) {
    return (
      <div
        style={{
          ...style,
          background: "rgba(255,255,255,.04)",
          display: "flex",
          alignItems: "center",
          justifyContent: "center",
          color: "#2e2e45",
        }}
      >
        {Ic.music}
      </div>
    );
  }

  return (
    <div
      style={{
        ...style,
        position: "relative",
        overflow: "hidden",
        background: "rgba(255,255,255,.04)",
      }}
      className={className}
    >
      {/* Placeholder ligero: miniatura pequeña detrás de la principal.
          En Linux va sin filter blur ni transform (Skia 2.54 tiene un flash
          conocido al terminar animaciones de opacidad sobre filtros). */}
      {showPlaceholder && (
        <img
          className="ow-cover-blur"
          src={blurSrc}
          alt=""
          aria-hidden="true"
          loading="eager"
          decoding="async"
          onError={(e) => {
            e.currentTarget.style.display = "none";
          }}
          style={{
            position: "absolute",
            inset: 0,
            width: "100%",
            height: "100%",
            objectFit: "cover",
            pointerEvents: "none",
            zIndex: 0,
          }}
        />
      )}

      {/* Imagen principal: visible siempre que el navegador la pinte, sin
          opacity gating por React (evita portadas negras por carreras de
          onLoad/useEffect con imágenes en caché). */}
      <img
        className="ow-cover-img"
        key={displaySrc}
        src={displaySrc || ""}
        srcSet={!useProxy && useSrcSet ? srcSetStr : undefined}
        sizes={!useProxy && useSrcSet ? `${displaySize}px` : undefined}
        alt={alt || ""}
        loading={priority || eager ? "eager" : "lazy"}
        fetchpriority={priority ? "high" : "auto"}
        decoding="async"
        onError={() => {
          if (!useProxy && proxyFallback) {
            setUseProxy(true);
          } else {
            handleError();
          }
        }}
        style={{
          position: "absolute",
          inset: 0,
          width: "100%",
          height: "100%",
          objectFit: "cover",
          display: "block",
          zIndex: 1,
        }}
      />
    </div>
  );
});

const MusicCover = memo(function MusicCover({
  thumbnails,
  src,
  alt,
  style,
  className,
  displaySize = 176,
  priority = false,
  eager = false,
}) {
  // Clave estable de la fuente: al cambiar de portada se remonta CoverImage
  // con estado limpio (sin reset en effect tras el primer render).
  const stableKey =
    Array.isArray(thumbnails) && thumbnails.length
      ? (thumbnails.find((t) => (t.width || 0) >= 226) || thumbnails[thumbnails.length - 1])?.url ||
        src ||
        ""
      : src || "";
  const coverKey = `${stableKey}|${displaySize ?? 176}`;

  return (
    <CoverImage
      key={coverKey}
      thumbnails={thumbnails}
      src={src}
      alt={alt}
      style={style}
      className={className}
      displaySize={displaySize}
      priority={priority}
      eager={eager}
    />
  );
});

export { MusicCover };
