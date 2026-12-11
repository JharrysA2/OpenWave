import React, { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";

// Slots de la constelación: posiciones repartidas por el área de letras. Cada
// palabra de una línea usa uno distinto, así que la composición cambia de una
// línea a otra. La profundidad y el giro se calculan sobre la marcha.
const WORD_SLOTS = [
  { x: 22, y: 26, z: -40 },
  { x: 40, y: 20, z: -10 },
  { x: 62, y: 25, z: -65 },
  { x: 78, y: 32, z: -25 },
  { x: 26, y: 44, z: -80 },
  { x: 49, y: 42, z: -20 },
  { x: 73, y: 48, z: -55 },
  { x: 22, y: 62, z: -15 },
  { x: 39, y: 70, z: -70 },
  { x: 59, y: 64, z: -30 },
  { x: 78, y: 68, z: -90 },
  { x: 50, y: 55, z: -45 },
];

const EXIT_MS = 900;
const TRAIL_SIZE = 4;
const TRAIL_OPACITY = [1, 0.7, 0.42, 0.2];

// Recorrido equilibrado por los slots: arriba/abajo, izquierda/derecha. Cada
// línea empieza en un punto distinto, así que la constelación cambia sin que
// las primeras palabras se apilen en una esquina.
const SLOT_ORDER = [0, 9, 4, 3, 7, 6, 1, 10, 5, 2, 8, 11];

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

/** Tamaño del panel para limitar el cuerpo de letra en ventanas estrechas. */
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

function hash32(text) {
  let h = 2166136261;
  for (let i = 0; i < text.length; i += 1) {
    h ^= text.charCodeAt(i);
    h = Math.imul(h, 16777619);
  }
  return h >>> 0;
}

function clamp(min, max, value) {
  return Math.max(min, Math.min(max, value));
}

function splitWords(text) {
  return String(text || "")
    .trim()
    .split(/\s+/)
    .filter(Boolean);
}

/**
 * Reparte las palabras de una línea en slots únicos y calcula su tiempo de
 * entrada (proporcional a los caracteres, igual que el reloj de la app).
 */
function buildWordLayout(line, lineIndex, nextTime) {
  const words = splitWords(line?.text);
  if (words.length === 0) return [];

  const start = Number(line?.time) || 0;
  const end = Number.isFinite(Number(nextTime)) ? Number(nextTime) : start + 5;
  const duration = Math.max(end - start, 0.5);
  const totalChars = words.reduce((sum, word) => sum + word.length, 0) || 1;
  const startSlot = hash32(`${lineIndex}|${line?.text || ""}`) % WORD_SLOTS.length;
  let charsBefore = 0;

  return words.map((word, index) => {
    const h = hash32(`${lineIndex}|${index}|${word}|${line?.text || ""}`);
    const cycle = Math.floor(index / WORD_SLOTS.length);
    const slotIndex = SLOT_ORDER[(startSlot + (index % WORD_SLOTS.length)) % WORD_SLOTS.length];
    const slot = WORD_SLOTS[slotIndex];
    const jitterX = (((h >>> 8) % 100) / 100) * 3 - 1.5;
    const jitterY = (((h >>> 16) % 100) / 100) * 3 - 1.5;
    const cycleX = cycle % 2 === 0 ? 0 : 3;
    const cycleY = ((cycle % 3) - 1) * 3;
    const x = slot.x + jitterX + cycleX;
    const y = slot.y + jitterY + cycleY;
    const ry = clamp(-18, 18, (50 - x) * 0.36 + ((((h >>> 24) % 100) / 100) * 4 - 2));
    const rx = (((h >>> 4) % 100) / 100) * 4 - 2;
    const rz = (((h >>> 12) % 100) / 100) * 5 - 2.5;
    const time = start + (charsBefore / totalChars) * duration;
    charsBefore += word.length;

    return { word, index, x, y, z: slot.z, ry, rx, rz, time };
  });
}

const DepthWord = React.memo(function DepthWord({
  item,
  fontPx,
  age = 0,
  isExiting,
  animate,
  reduced,
  clickSeek,
  onLineClick,
}) {
  const trail = TRAIL_OPACITY[Math.min(TRAIL_SIZE - 1, Math.max(0, age))];
  const animation =
    !animate || reduced
      ? "none"
      : isExiting
        ? `ow-depth-word-out .38s cubic-bezier(.4,0,.2,1) ${Math.min(420, item.index * 35)}ms both`
        : "ow-depth-word-in .52s cubic-bezier(.16,1,.3,1) both";

  return (
    <div
      data-testid={isExiting ? `depth-exit-slot-${item.index}` : `depth-word-slot-${item.index}`}
      aria-hidden={isExiting ? "true" : undefined}
      className="ow-depth-word-slot"
      style={{
        position: "absolute",
        left: `${item.x.toFixed(2)}%`,
        top: `${item.y.toFixed(2)}%`,
        transform: "translate(-50%, -50%)",
        transformStyle: "preserve-3d",
        zIndex: isExiting ? 8 - age : 20 - age,
        pointerEvents: "none",
      }}
    >
      <div
        className="ow-depth-word-3d"
        style={{
          transform: `translateZ(${item.z}px) rotateX(${item.rx.toFixed(
            2,
          )}deg) rotateY(${item.ry.toFixed(2)}deg) rotateZ(${item.rz.toFixed(2)}deg)`,
          transformStyle: "preserve-3d",
          backfaceVisibility: "hidden",
          opacity: trail,
          transition: reduced ? "none" : "opacity .4s ease",
        }}
      >
        <span
          data-testid={isExiting ? `depth-exit-word-${item.index}` : `depth-word-${item.index}`}
          className="ow-depth-word"
          onClick={() => clickSeek && !isExiting && onLineClick?.(item.time)}
          style={{
            display: "inline-block",
            fontSize: `${fontPx}px`,
            fontWeight: 700,
            lineHeight: 1,
            letterSpacing: "-0.02em",
            color: "#ffffff",
            textShadow: "0 1px 2px rgba(0,0,0,.55)",
            whiteSpace: "nowrap",
            userSelect: "none",
            cursor: clickSeek && !isExiting ? "pointer" : "default",
            pointerEvents: clickSeek && !isExiting ? "auto" : "none",
            animation,
          }}
        >
          {item.word}
        </span>
      </div>
    </div>
  );
});

/**
 * Estilo «Profundidad»: tipografía cinética palabra por palabra. Cada palabra
 * aparece sola en un punto distinto del área de letras, con una inclinación 3D
 * hacia el centro. Las palabras ya cantadas se quedan quietas formando una
 * constelación; al cambiar de línea, la constelación anterior se aleja y se
 * desvanece en grupo. Solo usa transform y opacity; no hay rAF ni filtros.
 */
export function DepthLyricsStage({
  lyrics,
  currentLine,
  wordIdx,
  lyricsFontSize,
  animate,
  clickSeek,
  onLineClick,
}) {
  const stageRef = useRef(null);
  const size = useStageSize(stageRef);
  const reduced = useReducedMotion();
  const list = useMemo(() => (Array.isArray(lyrics) ? lyrics : []), [lyrics]);
  const active =
    list.length > 0
      ? Math.max(0, Math.min(list.length - 1, currentLine >= 0 ? currentLine : 0))
      : -1;
  const activeLine = active >= 0 ? list[active] : null;
  const nextTime = active >= 0 ? list[active + 1]?.time : undefined;

  const activeItems = useMemo(
    () => (activeLine ? buildWordLayout(activeLine, active, nextTime) : []),
    [active, activeLine, nextTime],
  );

  const visibleCount = reduced
    ? activeItems.length
    : wordIdx >= 0
      ? Math.min(activeItems.length, wordIdx + 1)
      : 0;
  // Solo queda un rastro de las últimas palabras: la línea completa nunca se
  // ve de golpe. La más reciente va al frente; las anteriores se apagan.
  const trailStart = reduced ? 0 : Math.max(0, wordIdx - (TRAIL_SIZE - 1));
  const trailItems = reduced ? activeItems : activeItems.slice(trailStart, visibleCount);

  const prevRef = useRef({ line: active, count: visibleCount });
  const [exiting, setExiting] = useState(null);

  if (prevRef.current.line !== active) {
    const prev = prevRef.current;
    if (prev.line >= 0 && prev.count > 0 && animate && !reduced) {
      setExiting({ line: prev.line, count: prev.count, token: `${prev.line}-${active}` });
    }
    prevRef.current = { line: active, count: visibleCount };
  } else {
    prevRef.current.count = visibleCount;
  }

  if (exiting && (exiting.line === active || reduced || !animate)) {
    setExiting(null);
  }

  useEffect(() => {
    if (!exiting) return undefined;
    const timer = setTimeout(() => setExiting(null), EXIT_MS);
    return () => clearTimeout(timer);
  }, [exiting]);

  const exitingItems = useMemo(() => {
    if (!exiting) return [];
    const line = list[exiting.line];
    if (!line) return [];
    const layout = buildWordLayout(line, exiting.line, list[exiting.line + 1]?.time);
    return layout.slice(Math.max(0, exiting.count - TRAIL_SIZE), exiting.count);
  }, [exiting, list]);

  if (active < 0) return null;

  const basePx = parseFloat(lyricsFontSize) || 36;
  const baseWordPx = Math.min(basePx * 1.7, size.width > 0 ? size.width * 0.145 : Infinity);
  const fontFor = (word) => {
    const scale = Math.max(0.6, 1 - Math.max(0, word.length - 7) * 0.055);
    return Math.round(baseWordPx * scale * 10) / 10;
  };

  return (
    <div
      ref={stageRef}
      data-testid="lyrics-depth-stage"
      className="ow-depth-stage"
      style={{
        position: "absolute",
        inset: 0,
        perspective: "1100px",
        perspectiveOrigin: "50% 50%",
        transformStyle: "preserve-3d",
        pointerEvents: "none",
        zIndex: 1,
      }}
    >
      {/* Viñeta suave: separa la constelación del vídeo sin taparlo. */}
      <div
        aria-hidden="true"
        className="ow-depth-vignette"
        style={{
          position: "absolute",
          inset: 0,
          pointerEvents: "none",
          background:
            "radial-gradient(ellipse at 50% 50%, transparent 26%, rgba(4,4,9,.16) 62%, rgba(4,4,9,.38) 100%)",
        }}
      />

      {exitingItems.map((item) => (
        <DepthWord
          key={`exit-${exiting.line}-${exiting.token}-${item.index}`}
          item={item}
          fontPx={fontFor(item.word)}
          age={Math.max(0, exiting.count - 1 - item.index)}
          isExiting
          animate={animate}
          reduced={reduced}
          clickSeek={false}
          onLineClick={onLineClick}
        />
      ))}

      {trailItems.map((item) => (
        <DepthWord
          key={`word-${active}-${item.index}`}
          item={item}
          fontPx={fontFor(item.word)}
          age={reduced ? 0 : wordIdx - item.index}
          isExiting={false}
          animate={animate}
          reduced={reduced}
          clickSeek={clickSeek}
          onLineClick={onLineClick}
        />
      ))}
    </div>
  );
}
