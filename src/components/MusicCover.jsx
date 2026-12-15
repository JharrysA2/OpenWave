import React, { useState, useCallback, useMemo, memo } from "react";
import { API } from "../constants";
import { Ic } from "../icons/Icons";
import { getCoverCandidates, getCoverSources } from "../utils/thumbnails";

/** Densidad de pantalla limitada a 2. */
function coverPixelRatio() {
  const raw =
    typeof window !== "undefined" && typeof window.devicePixelRatio === "number"
      ? window.devicePixelRatio
      : 1;
  return Math.min(2, Math.max(1, Number.isFinite(raw) ? raw : 1));
}

function pickInitialIndex(candidates, displaySize, pixelRatio = 1) {
  if (candidates.length <= 1) return 0;
  // La portada local va primero.
  if (candidates[0]?.local) return 0;
  // Elegir el ancho acorde al tamaño visible y la densidad.
  const target = Math.max(96, Math.round((displaySize || 176) * pixelRatio));
  for (let i = candidates.length - 1; i >= 0; i--) {
    if ((candidates[i].width || 0) >= target) return i;
  }
  return 0;
}

/** Imagen con fallback de candidatos; se remonta al cambiar la fuente. */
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
  const { blurSrc } = useMemo(() => getCoverSources({ thumbnails, src }), [thumbnails, src]);
  const pixelRatio = coverPixelRatio();
  const [srcIdx, setSrcIdx] = useState(0);
  const [failed, setFailed] = useState(false);
  const [useProxy, setUseProxy] = useState(false);

  // Primero la resolución elegida; el resto de menor a mayor.
  const orderedCandidates = useMemo(() => {
    if (candidates.length <= 1) return candidates;
    const start = pickInitialIndex(candidates, displaySize, pixelRatio);
    const selected = candidates[start];
    if (!selected) return candidates;
    const rest = candidates
      .filter((_, index) => index !== start)
      .sort((a, b) => (a.width || 0) - (b.width || 0));
    return [selected, ...rest];
  }, [candidates, displaySize, pixelRatio]);

  const orderedSrcs = useMemo(() => orderedCandidates.map((c) => c.url), [orderedCandidates]);
  const activeSrc = orderedSrcs[srcIdx] || "";
  const activeIsLocal = Boolean(orderedCandidates[srcIdx]?.local);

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
      {/* Miniatura de respaldo detrás de la imagen principal. */}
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

      {/* URL única por tamaño/densidad, sin srcset. */}
      <img
        className="ow-cover-img"
        key={displaySrc}
        src={displaySrc || ""}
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
  // Remontar CoverImage si cambia la fuente o el tamaño.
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
