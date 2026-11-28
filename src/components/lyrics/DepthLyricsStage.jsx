import React, { useEffect, useLayoutEffect, useRef, useState } from "react";
import { COLORS } from "../../utils/theme";
import { KaraokeWords } from "./KaraokeWords";

const MAX_PREVIOUS = 5;

/** Respeta la preferencia del sistema, también en tests sin matchMedia. */
function useReducedMotion() {
  const [reduced, setReduced] = useState(false);

  useEffect(() => {
    if (typeof window === "undefined" || typeof window.matchMedia !== "function") {
      return undefined;
    }
    const mq = window.matchMedia("(prefers-reduced-motion: reduce)");
    const update = () => setReduced(!!mq.matches);
    update();
    if (typeof mq.addEventListener === "function") {
      mq.addEventListener("change", update);
      return () => mq.removeEventListener("change", update);
    }
    mq.addListener?.(update);
    return () => mq.removeListener?.(update);
  }, []);

  return reduced;
}

/** Tamaño del panel para adaptar el radio del arco sin tocar el layout. */
function useStageSize(ref) {
  const [size, setSize] = useState({ width: 0, height: 0 });

  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return undefined;
    const read = () => {
      const r = el.getBoundingClientRect();
      setSize((prev) =>
        prev.width === r.width && prev.height === r.height
          ? prev
          : { width: r.width, height: r.height },
      );
    };
    read();
    const observer = typeof ResizeObserver !== "undefined" ? new ResizeObserver(read) : null;
    observer?.observe(el);
    window.addEventListener("resize", read);
    return () => {
      observer?.disconnect();
      window.removeEventListener("resize", read);
    };
  }, [ref]);

  return size;
}

/**
 * Estilo «Profundidad»: la línea activa al frente y las anteriores sobre un
 * arco que se aleja hacia arriba y hacia el fondo. Solo usa transiciones CSS;
 * no hay rAF ni animación por frame.
 */
export function DepthLyricsStage({
  lyrics,
  currentLine,
  wordIdx,
  lyricsFontSize,
  accentColor,
  animate,
  clickSeek,
  onLineClick,
}) {
  const stageRef = useRef(null);
  const size = useStageSize(stageRef);
  const reduced = useReducedMotion();
  const list = Array.isArray(lyrics) ? lyrics : [];
  const active =
    list.length > 0
      ? Math.max(0, Math.min(list.length - 1, currentLine >= 0 ? currentLine : 0))
      : -1;

  // Mantiene la animación de entrada durante su duración aunque el karaoke
  // vuelva a renderizar la línea.
  const [prevActive, setPrevActive] = useState(active);
  const [entering, setEntering] = useState(active);
  if (prevActive !== active) {
    setPrevActive(active);
    setEntering(active);
  }
  useEffect(() => {
    if (entering === null) return undefined;
    const timer = setTimeout(() => setEntering(null), 760);
    return () => clearTimeout(timer);
  }, [entering]);

  if (active < 0) return null;

  const start = Math.max(0, active - MAX_PREVIOUS);
  const indices = [];
  for (let i = start; i <= active; i += 1) indices.push(i);

  // En pantallas/paneles bajos el radio baja con ellos; con 0 (tests) se usa
  // un valor seguro para que las transformaciones sigan siendo válidas.
  const radius = size.height > 0 ? Math.min(420, Math.max(210, size.height * 0.42)) : 360;
  const basePx = parseFloat(lyricsFontSize) || 36;

  return (
    <div
      ref={stageRef}
      data-testid="lyrics-depth-stage"
      className="ow-depth-stage"
      style={{
        position: "absolute",
        inset: 0,
        overflow: "hidden",
        perspective: "1100px",
        perspectiveOrigin: "50% 54%",
        transformStyle: "preserve-3d",
        pointerEvents: "none",
        zIndex: 1,
      }}
    >
      {/* Niebla/vignette: refuerza la profundidad sin tapar el vídeo. */}
      <div
        aria-hidden="true"
        style={{
          position: "absolute",
          inset: 0,
          pointerEvents: "none",
          background:
            "radial-gradient(ellipse at 50% 48%, transparent 30%, rgba(5,5,10,.34) 100%), linear-gradient(180deg, rgba(5,5,10,.22), transparent 26%, transparent 72%, rgba(5,5,10,.30))",
        }}
      />
      <div
        aria-hidden="true"
        style={{
          position: "absolute",
          left: "50%",
          top: "52%",
          width: "min(70%, 620px)",
          height: "min(42%, 300px)",
          transform: "translate(-50%, -50%)",
          borderRadius: "50%",
          background: `radial-gradient(ellipse at center, ${accentColor}1f, transparent 68%)`,
          opacity: 0.8,
          pointerEvents: "none",
        }}
      />

      <div
        className="ow-depth-drift"
        style={{
          position: "absolute",
          inset: 0,
          transformStyle: "preserve-3d",
          animation: reduced ? "none" : "ow-depth-drift 12s ease-in-out infinite",
          pointerEvents: "none",
        }}
      >
        {indices.map((i) => {
          const line = list[i];
          const d = active - i;
          const theta = (d * 10 * Math.PI) / 180;
          const thetaDeg = (theta * 180) / Math.PI;
          const y = -radius * Math.sin(theta);
          const z = -radius * (1 - Math.cos(theta));
          const scale = Math.max(0.62, 1 - d * 0.045);
          const opacity = Math.max(0.12, 1 - d * 0.17);
          const blur = reduced ? 0 : d === 0 ? 0 : Math.min(2.2, d * 0.45);
          const isActive = d === 0;
          const isEntering = isActive && entering === i && !reduced;

          return (
            <div
              key={i}
              className="ow-depth-line-wrap"
              style={{
                position: "absolute",
                left: "50%",
                top: "52%",
                width: "88%",
                transform: "translate(-50%, -50%)",
                transformStyle: "preserve-3d",
                pointerEvents: "none",
              }}
            >
              <div
                data-testid={`depth-line-${i}`}
                className="ow-depth-line"
                aria-hidden={isActive ? undefined : "true"}
                onClick={() => clickSeek && onLineClick?.(line.time)}
                style={{
                  position: "relative",
                  zIndex: 30 - d,
                  transform: `translate3d(0px, ${y.toFixed(2)}px, ${z.toFixed(
                    2,
                  )}px) rotateX(${thetaDeg.toFixed(2)}deg) scale(${scale.toFixed(3)})`,
                  transformOrigin: "center center",
                  opacity,
                  filter: `blur(${blur.toFixed(2)}px)`,
                  textAlign: "center",
                  fontSize: isActive ? `${(basePx * 1.18).toFixed(1)}px` : `${basePx}px`,
                  fontWeight: isActive ? 800 : 600,
                  lineHeight: 1.28,
                  color: isActive ? "#ffffff" : COLORS.textSecondary,
                  textShadow: isActive
                    ? `0 0 28px ${accentColor}55, 0 2px 12px rgba(0,0,0,.85)`
                    : "0 2px 10px rgba(0,0,0,.7)",
                  backfaceVisibility: "hidden",
                  whiteSpace: "pre-wrap",
                  overflowWrap: "anywhere",
                  wordBreak: "break-word",
                  cursor: clickSeek ? "pointer" : "default",
                  pointerEvents: clickSeek ? "auto" : "none",
                  willChange: "transform, opacity, filter",
                  transition: reduced
                    ? "none"
                    : "transform .72s cubic-bezier(.16,1,.3,1), opacity .65s ease, filter .65s ease",
                  animation: isEntering ? "ow-depth-in .72s cubic-bezier(.16,1,.3,1) both" : "none",
                }}
              >
                {isActive && wordIdx >= 0 && animate ? (
                  <KaraokeWords
                    text={line.text}
                    activeWordIdx={wordIdx}
                    accentColor={accentColor}
                  />
                ) : (
                  line.text || "\u00A0"
                )}
              </div>
            </div>
          );
        })}
      </div>
    </div>
  );
}
