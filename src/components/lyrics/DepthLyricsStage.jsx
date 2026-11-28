import React, { useEffect, useLayoutEffect, useRef, useState } from "react";
import { COLORS } from "../../utils/theme";
import { KaraokeWords } from "./KaraokeWords";

const MAX_PREVIOUS = 5;

// Slots del mod SpotyCraft (azimut, elevación). La línea activa elige uno al
// azar y alterna de lado: una a la izquierda, la siguiente a la derecha.
const LEFT_SLOTS = [
  [-22, 7],
  [-6, -12],
  [-26, -8],
  [-14, 14],
  [-18, 0],
  [-8, 9],
];
const RIGHT_SLOTS = [
  [20, -4],
  [16, 12],
  [8, 4],
  [26, 6],
  [2, -16],
  [12, -10],
];

// Las líneas anteriores no se apilan: solo se ve la activa y las que están
// cayendo. Las que ya estaban atrás al abrir la pantalla quedan ocultas.
const STILL_OPACITY = [1, 0, 0, 0, 0, 0];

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

/** Tamaño del panel: el agujero y la caída se miden sobre su caja real. */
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

/** Hash estable: la misma línea conserva su sitio entre renders y seek. */
function hash32(text) {
  let h = 2166136261;
  for (let i = 0; i < text.length; i += 1) {
    h ^= text.charCodeAt(i);
    h = Math.imul(h, 16777619);
  }
  return h >>> 0;
}

/**
 * Sitio de aparición de una línea. Alterna izquierda/derecha por índice para
 * que dos líneas seguidas nunca se tapen y cada una caiga desde un lado.
 */
function anchorFor(index, text) {
  const side = index % 2 === 0 ? "left" : "right";
  const slots = side === "left" ? LEFT_SLOTS : RIGHT_SLOTS;
  const h = hash32(`${index}|${text || ""}`);
  const [az] = slots[h % slots.length];
  const mag = Math.min(26, Math.abs(az));

  // Bandas altas/bajas alternas: la activa nunca queda justo sobre el pozo y
  // la línea que cae viene de la banda contraria, así no se pisan.
  const high = side === "left";
  const top = high ? 30 + (((h >>> 16) % 100) / 100) * 8 : 62 + (((h >>> 16) % 100) / 100) * 8;

  // El mod usa tilt 10–32°, pitch ±7° y roll ±4°. La activa lleva menos
  // inclinación para que se lea; al caer se acerca a esos valores.
  return {
    side,
    inset: 5 + (mag / 26) * 7 + (((h >>> 8) % 100) / 100) * 2 - 1,
    top,
    tilt: 7 + (((h >>> 24) % 100) / 100) * 6,
    roll: ((((h >>> 3) % 100) / 100) * 5 - 2.5) * 0.8,
    pitch: ((((h >>> 11) % 100) / 100) * 3 - 1.5) * 0.8,
  };
}

/**
 * Estilo «Profundidad» cinematográfico: cada línea aparece grande en un lado
 * aleatorio de la pantalla; al dejar de ser la activa cae hacia el centro y
 * se aleja en 3D hasta que el agujero se la traga. Solo usa animaciones y
 * transiciones CSS; no hay rAF ni animación por fotograma.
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

  // Líneas que han dejado de ser activas en esta sesión: caen con una
  // animación CSS de 2,4 s. Las que ya estaban atrás al abrir la pantalla no
  // se pintan, para que nunca haya una pila de líneas.
  const listRef = useRef(list);
  const [prevActive, setPrevActive] = useState(active);
  const [falling, setFalling] = useState([]);
  if (listRef.current !== list) {
    // Canción nueva o letra recargada: no arrastrar caídas de la anterior.
    listRef.current = list;
    if (prevActive !== active) setPrevActive(active);
    if (falling.length > 0) setFalling([]);
  } else if (prevActive !== active) {
    setPrevActive(active);
    setFalling((prev) => {
      const next = prev.filter((i) => i !== prevActive);
      if (prevActive >= 0 && prevActive < list.length) next.push(prevActive);
      return next.slice(-MAX_PREVIOUS);
    });
  }

  if (active < 0) return null;

  const start = Math.max(0, active - MAX_PREVIOUS);
  const indices = [];
  for (let i = start; i <= active; i += 1) indices.push(i);

  const basePx = parseFloat(lyricsFontSize) || 36;
  // Grande, pero con tope en ventanas estrechas para que la línea no se
  // convierta en una columna de dos palabras.
  const activePx =
    Math.round(
      Math.min(
        basePx * 1.75,
        size.width > 0 ? size.width * 0.095 : Infinity,
        size.height > 0 ? size.height * 0.13 : Infinity,
      ) * 10,
    ) / 10;
  const stillPx = Math.round(basePx * 1.1 * 10) / 10;
  const blockWidth = size.width > 0 ? Math.min(size.width * 0.6, 860) : 0;
  const holePx = size.height > 0 ? Math.min(size.width * 0.46, 420, size.height * 0.62) : 420;

  return (
    <div
      ref={stageRef}
      data-testid="lyrics-depth-stage"
      className="ow-depth-stage"
      style={{
        position: "absolute",
        inset: 0,
        overflow: "hidden",
        perspective: "1150px",
        perspectiveOrigin: "50% 50%",
        transformStyle: "preserve-3d",
        pointerEvents: "none",
        zIndex: 1,
      }}
    >
      {/* Viñeta: cierra los bordes y deja el vídeo visible en el centro. */}
      <div
        aria-hidden="true"
        style={{
          position: "absolute",
          inset: 0,
          pointerEvents: "none",
          background:
            "radial-gradient(ellipse at 50% 50%, transparent 16%, rgba(4,4,9,.16) 52%, rgba(4,4,9,.38) 86%, rgba(4,4,9,.52) 100%)",
        }}
      />

      {/* Agujero: pozo oscuro con un aro tenue del color de acento. */}
      <div
        aria-hidden="true"
        style={{
          position: "absolute",
          left: "50%",
          top: "50%",
          width: `${holePx.toFixed(1)}px`,
          height: `${holePx.toFixed(1)}px`,
          transform: "translate(-50%, -50%)",
          borderRadius: "50%",
          pointerEvents: "none",
          background:
            "radial-gradient(circle, rgba(2,2,7,.84) 0%, rgba(2,2,7,.62) 14%, rgba(2,2,7,.3) 32%, rgba(2,2,7,.1) 48%, transparent 66%)",
          border: `1px solid ${accentColor}16`,
          boxShadow: `0 0 90px 24px rgba(0,0,0,.24), inset 0 0 70px rgba(0,0,0,.5), 0 0 60px ${accentColor}12`,
        }}
      />

      {indices.map((i) => {
        const line = list[i];
        const d = active - i;
        const isActive = d === 0;
        const isFalling = !isActive && falling.includes(i) && !reduced;
        const a = anchorFor(i, line.text);
        const p = d / MAX_PREVIOUS;

        // La caída termina en el centro exacto del panel. translateX se mide
        // sobre el ancho del bloque (%), translateY y Z sobre la caja real.
        let fallX = 16;
        if (blockWidth > 0) {
          const centerX =
            a.side === "left"
              ? (size.width * a.inset) / 100 + blockWidth / 2
              : size.width - (size.width * a.inset) / 100 - blockWidth / 2;
          fallX = ((size.width / 2 - centerX) / blockWidth) * 100;
        } else {
          fallX = a.side === "left" ? 16 : -16;
        }
        const fallY = size.height > 0 ? (0.5 - a.top / 100) * size.height : 0;

        const ryBase = (a.side === "left" ? -1 : 1) * a.tilt;
        const rzBase = a.roll;
        const rxBase = a.pitch;

        const stillScale = 1 - 0.45 * p;
        const stillOpacity = STILL_OPACITY[d];
        const stillX = fallX * p * 0.85;
        const stillY = fallY * p;
        const stillZ = -820 * Math.pow(p, 0.85);
        const stillRy = (a.side === "left" ? -1 : 1) * (a.tilt + 18 * p);
        const stillRz = a.roll * (1 + p);
        const stillRx = a.pitch - 5 * p;

        const fallRy = (a.side === "left" ? -1 : 1) * (a.tilt + 20);
        const fallRz = a.roll + (a.side === "left" ? 7 : -7);

        return (
          <div
            key={i}
            data-testid={`depth-anchor-${i}`}
            data-side={a.side}
            className="ow-depth-anchor"
            style={{
              position: "absolute",
              top: `${a.top.toFixed(2)}%`,
              left: a.side === "left" ? `${a.inset.toFixed(2)}%` : "auto",
              right: a.side === "right" ? `${a.inset.toFixed(2)}%` : "auto",
              width: "min(60%, 860px)",
              transform: "translateY(-50%)",
              transformStyle: "preserve-3d",
              textAlign: a.side === "left" ? "left" : "right",
              visibility: isActive || isFalling ? "visible" : "hidden",
              pointerEvents: "none",
              zIndex: 30 - d,
            }}
          >
            <div
              data-testid={`depth-line-${i}`}
              className="ow-depth-motion"
              aria-hidden={isActive ? undefined : "true"}
              onClick={() => clickSeek && isActive && onLineClick?.(line.time)}
              style={{
                position: "relative",
                transformOrigin: "center center",
                transform: isFalling
                  ? undefined
                  : `translate3d(${stillX.toFixed(2)}%, ${stillY.toFixed(
                      2,
                    )}px, ${stillZ.toFixed(2)}px) rotateX(${stillRx.toFixed(
                      2,
                    )}deg) rotateY(${stillRy.toFixed(2)}deg) rotateZ(${stillRz.toFixed(
                      2,
                    )}deg) scale(${stillScale.toFixed(3)})`,
                opacity: isFalling ? undefined : stillOpacity,
                filter: isFalling ? undefined : "none",
                backfaceVisibility: "hidden",
                cursor: clickSeek && isActive ? "pointer" : "default",
                pointerEvents: clickSeek && isActive ? "auto" : "none",
                willChange: isActive || isFalling ? "transform, opacity, filter" : "auto",
                transition: reduced
                  ? "none"
                  : "transform .9s cubic-bezier(.22,.61,.36,1), opacity .9s ease, filter .9s ease",
                // Variables para la animación de caída: arranca exactamente
                // en el sitio/tilt de la línea activa y termina en el pozo.
                "--ow-fall-x": `${fallX.toFixed(2)}%`,
                "--ow-fall-y": `${fallY.toFixed(2)}px`,
                "--ow-fall-ry0": `${ryBase.toFixed(2)}deg`,
                "--ow-fall-rz0": `${rzBase.toFixed(2)}deg`,
                "--ow-fall-rx": `${rxBase.toFixed(2)}deg`,
                "--ow-fall-ry1": `${fallRy.toFixed(2)}deg`,
                "--ow-fall-rz1": `${fallRz.toFixed(2)}deg`,
                animation: isFalling
                  ? "ow-depth-fall 2.4s cubic-bezier(.25,.1,.25,1) forwards"
                  : "none",
              }}
            >
              <div
                data-testid={`depth-text-${i}`}
                className="ow-depth-text"
                style={{
                  fontSize: isActive || isFalling ? `${activePx}px` : `${stillPx}px`,
                  fontWeight: 700,
                  lineHeight: 1.08,
                  letterSpacing: "-0.018em",
                  textWrap: "balance",
                  overflowWrap: "break-word",
                  whiteSpace: "pre-wrap",
                  color: isActive ? "#ffffff" : COLORS.textSecondary,
                  textShadow: isActive
                    ? `0 2px 10px rgba(0,0,0,.9), 0 0 34px ${accentColor}70, 0 0 90px ${accentColor}33`
                    : "0 2px 14px rgba(0,0,0,.9)",
                  animation:
                    isActive && !reduced
                      ? "ow-depth-line-in .7s cubic-bezier(.16,1,.3,1) both"
                      : "none",
                  userSelect: "none",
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
          </div>
        );
      })}
    </div>
  );
}
