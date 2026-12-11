import React, { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { cinemaPalette } from "../../utils/cinemaPalette";
import {
  cinemaHasGlitch,
  cinemaMode,
  cinemaRows,
  cinemaWords,
  estimateCinemaRowWidth,
  fitCinemaLayout,
} from "../../utils/cinemaLayout";
import "../../styles/cinema.css";

const EXTRUSION_COUNT = 8;
const EXIT_MS = 200;
const TITLE_HOLD_MS = 2200;
const TITLE_DONE_MS = 2420;

function useReducedMotion() {
  const [reduced, setReduced] = useState(false);

  useEffect(() => {
    if (typeof window === "undefined" || typeof window.matchMedia !== "function") return undefined;
    const query = window.matchMedia("(prefers-reduced-motion: reduce)");
    const update = () => setReduced(Boolean(query.matches));
    update();
    if (typeof query.addEventListener === "function") {
      query.addEventListener("change", update);
      return () => query.removeEventListener("change", update);
    }
    query.addListener?.(update);
    return () => query.removeListener?.(update);
  }, []);

  return reduced;
}

function useStageSize(stageRef) {
  const [size, setSize] = useState({ width: 0, height: 0 });

  useLayoutEffect(() => {
    const element = stageRef.current;
    if (!element) return undefined;
    const read = () => {
      const rect = element.getBoundingClientRect();
      const width = Math.max(0, rect.width);
      const height = Math.max(0, rect.height);
      setSize((previous) =>
        previous.width === width && previous.height === height ? previous : { width, height },
      );
    };
    read();
    const observer = typeof ResizeObserver === "function" ? new ResizeObserver(read) : null;
    observer?.observe(element);
    window.addEventListener("resize", read);
    return () => {
      observer?.disconnect();
      window.removeEventListener("resize", read);
    };
  }, [stageRef]);

  return size;
}

function useCinemaFonts() {
  const [ready, setReady] = useState(false);

  useEffect(() => {
    let mounted = true;
    if (!document.fonts?.load) {
      setReady(true);
      return undefined;
    }
    Promise.all([
      document.fonts.load('100px "Archivo Black"'),
      document.fonts.load('600 100px "Bodoni Moda"'),
    ])
      .catch(() => [])
      .then(() => {
        if (mounted) setReady(true);
      });
    return () => {
      mounted = false;
    };
  }, []);

  return ready;
}

function hasRepetition(words) {
  return new Set(words).size !== words.length;
}

function CinemaTextCopy({ rows, wordIdx, className, current = false, testWords = false, style }) {
  let index = -1;
  return (
    <div className={`cinema-copy ${className}`} style={style} aria-hidden="true">
      {rows.map((row, rowIndex) => (
        <span className="cinema-row" key={`${rowIndex}-${row}`}>
          {row.split(" ").map((word, columnIndex) => {
            index += 1;
            const wordIndex = index;
            const revealed = wordIndex <= wordIdx;
            return (
              <React.Fragment key={`${wordIndex}-${word}`}>
                <span
                  className={`cinema-word ${revealed ? "is-revealed" : "is-future"} ${
                    current && wordIndex === wordIdx ? "is-current" : ""
                  }`}
                  style={{ visibility: revealed ? "visible" : "hidden" }}
                  data-word-index={wordIndex}
                  data-testid={testWords ? `cinema-word-${wordIndex}` : undefined}
                >
                  {word}
                </span>
                {columnIndex < row.split(" ").length - 1 ? " " : null}
              </React.Fragment>
            );
          })}
        </span>
      ))}
    </div>
  );
}

function CinemaLine({
  visual,
  active,
  clickSeek,
  onSeek,
  lite,
  motion,
  beatEnabled = false,
  beatPulse = 0,
  beatStrength = 0,
}) {
  const { index, rows, words, wordIdx, mode, layout, time } = visual;
  const repeated = hasRepetition(words);
  const glitch = active && motion && !lite && cinemaHasGlitch(index);
  const visibleText = words.slice(0, Math.max(0, wordIdx + 1)).join(" ");
  const pulseRef = useRef(null);
  const [beating, setBeating] = useState(false);
  const lastBeatRef = useRef(beatPulse);
  // Con el rebote por beat, el pulso por palabra sobra: competirían dos
  // transformaciones sobre la misma línea. La animación de la palabra
  // actual (cromado/entrada) se conserva.
  const pulse = motion && !lite && mode !== "void" && !beatEnabled;

  useEffect(() => {
    if (!pulse || !pulseRef.current?.getAnimations) return;
    // Reinicia la keyframe ya montada; no cambia clases, layout ni texturas.
    pulseRef.current.getAnimations().forEach((animation) => {
      if (animation.animationName === "cinema-word-block-pulse") {
        animation.cancel();
        animation.play();
      }
    });
  }, [pulse, index, wordIdx]);

  useEffect(() => {
    if (
      !active ||
      !beatEnabled ||
      !motion ||
      lite ||
      !beatPulse ||
      lastBeatRef.current === beatPulse
    ) {
      setBeating(false);
      return undefined;
    }
    lastBeatRef.current = beatPulse;
    // Clase solo durante el golpe: la animación arranca de cero en cada
    // beat. No se monta al aparecer la línea (el pulso actual ya está en
    // lastBeatRef y no se repite hasta el siguiente golpe).
    setBeating(true);
    const timer = window.setTimeout(() => setBeating(false), 200);
    return () => window.clearTimeout(timer);
  }, [beatPulse, active, beatEnabled, motion, lite]);

  const beatStyle = beatEnabled
    ? {
        "--cinema-beat-strength": String(Math.max(0.35, Math.min(1, Number(beatStrength) || 0))),
      }
    : undefined;
  const copies = (
    <>
      {!lite && mode !== "void" && (
        <>
          <CinemaTextCopy
            rows={rows}
            wordIdx={wordIdx}
            current={false}
            className="cinema-copy--echo cinema-copy--echo-far"
          />
        </>
      )}
      {!lite &&
        mode !== "void" &&
        Array.from({ length: EXTRUSION_COUNT }, (_, copyIndex) => {
          const depth = EXTRUSION_COUNT - copyIndex;
          return (
            <CinemaTextCopy
              key={depth}
              rows={rows}
              wordIdx={wordIdx}
              current={false}
              className="cinema-copy--extrusion"
              style={{
                zIndex: EXTRUSION_COUNT - depth,
                transform: `translate(${-depth * 0.0025}em, ${depth * 0.0055}em)`,
              }}
            />
          );
        })}
      {!lite && mode !== "void" && (
        <CinemaTextCopy
          rows={rows}
          wordIdx={wordIdx}
          current={false}
          className="cinema-copy--bloom"
        />
      )}
      <CinemaTextCopy
        rows={rows}
        wordIdx={wordIdx}
        current={active}
        testWords={active}
        className="cinema-copy--front"
      />
    </>
  );

  return (
    <div className={`cinema-line-position ${active ? "is-active" : "is-exiting"}`}>
      <div
        className={`cinema-line-motion ${active ? "is-active" : "is-exiting"} ${
          glitch ? "has-glitch" : ""
        } ${active && beatEnabled ? "is-beat-in" : ""}`}
      >
        <div
          ref={pulseRef}
          className={pulse ? "cinema-word-pulse" : undefined}
          data-pulse={`${index}-${wordIdx}`}
        >
          <div
            className={`cinema-line-frame cinema-line--${mode} ${repeated ? "has-repetition" : ""}`}
            style={{
              width: `${layout.width}px`,
              height: `${layout.height}px`,
              maxWidth: `${layout.targetPercent * 100}%`,
              maxHeight: "65%",
            }}
            data-testid={active ? "cinema-layout" : undefined}
          >
            <button
              type="button"
              className={`cinema-line-button ${clickSeek && active ? "is-seekable" : ""}`}
              disabled={!clickSeek || !active}
              aria-label={active ? `Buscar: ${visibleText}` : undefined}
              tabIndex={active && clickSeek ? 0 : -1}
              onClick={() => {
                if (active && clickSeek && Number.isFinite(time)) onSeek?.(time);
              }}
            >
              <div className={`cinema-line-beat ${beating ? "is-beating" : ""}`} style={beatStyle}>
                <div
                  className="cinema-line-scale"
                  style={{
                    "--cinema-scale-x": layout.scaleX,
                    "--cinema-font-size": `${layout.fontSize}px`,
                  }}
                >
                  <div className="cinema-type-stack">{copies}</div>
                </div>
              </div>
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}

/**
 * Motor visual Cine. Recibe todo por props: no conoce settings, almacenamiento,
 * red ni reproductor. La sincronización solo cambia React en línea/palabra.
 */
export function CinemaLyricsStage({
  background = null,
  lyrics = [],
  currentLine = -1,
  wordIdx = -1,
  accentColor = "#a78bfa",
  baseFontPx = 36,
  animate = true,
  clickSeek = false,
  onSeek,
  title = "",
  artist = "",
  showTitle = false,
  onTitleDone,
  lite = false,
  beatEnabled = false,
  beatPulse = 0,
  beatStrength = 0,
}) {
  const stageRef = useRef(null);
  const measureRef = useRef(null);
  const size = useStageSize(stageRef);
  const fontsReady = useCinemaFonts();
  const reduced = useReducedMotion();
  const list = Array.isArray(lyrics) ? lyrics : [];
  const active = list.length && currentLine >= 0 ? Math.min(currentLine, list.length - 1) : -1;
  const activeText = active >= 0 ? String(list[active]?.text || "") : "";
  const words = useMemo(() => cinemaWords(activeText), [activeText]);
  const rows = useMemo(() => cinemaRows(activeText, active), [activeText, active]);
  const mode = active >= 0 ? cinemaMode(activeText, active) : "compact";
  const base = Number.isFinite(Number(baseFontPx)) ? Number(baseFontPx) : 36;
  // Suelo en 0: si el reloj aún no ha escrito la palabra (wordIdx -1), la
  // línea activa enseña al menos la primera en vez de quedarse en blanco.
  const activeWord = Math.min(words.length - 1, Math.max(0, Number(wordIdx) || 0));
  const measurementKey = `${active}|${rows.join("/")}|${size.width}x${size.height}|${base}|${fontsReady}`;
  const [measurement, setMeasurement] = useState({ key: "", widths: [] });

  useLayoutEffect(() => {
    if (active < 0 || !measureRef.current) return;
    const widths = [...measureRef.current.children].map(
      (element, index) =>
        element.getBoundingClientRect().width || estimateCinemaRowWidth(rows[index]),
    );
    setMeasurement((previous) =>
      previous.key === measurementKey && previous.widths.every((width, i) => width === widths[i])
        ? previous
        : { key: measurementKey, widths },
    );
  }, [active, measurementKey, rows]);

  const rowWidths =
    measurement.key === measurementKey && measurement.widths.length === rows.length
      ? measurement.widths
      : rows.map(estimateCinemaRowWidth);
  const layout = useMemo(
    () =>
      fitCinemaLayout({
        rowWidths: rowWidths.length ? rowWidths : [1],
        rowCount: rows.length,
        width: size.width,
        height: size.height,
        baseFontPx: base,
        mode,
      }),
    [rowWidths, rows.length, size.width, size.height, base, mode],
  );
  const palette = useMemo(() => cinemaPalette(accentColor), [accentColor]);
  const visual = {
    index: active,
    rows,
    words,
    wordIdx: activeWord,
    mode,
    layout,
    time: active >= 0 ? Number(list[active]?.time) : Number.NaN,
    text: activeText,
  };
  const previousVisual = useRef(visual);
  const prior = previousVisual.current;
  previousVisual.current = visual;
  const [outgoing, setOutgoing] = useState(null);
  const motion = animate && !reduced;

  useEffect(() => {
    if (
      !motion ||
      active < 0 ||
      prior.index < 0 ||
      prior.index === active ||
      prior.text !== list[prior.index]?.text
    ) {
      setOutgoing(null);
      return undefined;
    }
    setOutgoing(prior);
    const timer = window.setTimeout(() => setOutgoing(null), EXIT_MS);
    return () => window.clearTimeout(timer);
    // prior es la imagen comprometida justo antes de este cambio de línea.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [active, motion]);

  const titleCallback = useRef(onTitleDone);
  titleCallback.current = onTitleDone;
  const [titleCard, setTitleCard] = useState({ visible: showTitle, leaving: false });

  useEffect(() => {
    if (!showTitle) {
      setTitleCard({ visible: false, leaving: false });
      return undefined;
    }
    setTitleCard({ visible: true, leaving: false });
    const hold = window.setTimeout(
      () => setTitleCard({ visible: true, leaving: true }),
      TITLE_HOLD_MS,
    );
    const done = window.setTimeout(() => {
      setTitleCard({ visible: false, leaving: false });
      titleCallback.current?.();
    }, TITLE_DONE_MS);
    return () => {
      window.clearTimeout(hold);
      window.clearTimeout(done);
    };
  }, [showTitle, title, artist]);

  const cssPalette = {
    "--cinema-accent": palette.accent,
    "--cinema-front": palette.front,
    "--cinema-bright": palette.bright,
    "--cinema-hot": palette.hot,
    "--cinema-title": palette.title,
    "--cinema-extrusion": palette.extrusion,
    "--cinema-extrusion-deep": palette.extrusionDeep,
    "--cinema-shadow": palette.shadow,
    "--cinema-glow": palette.glow,
    "--cinema-bloom": palette.bloom,
    "--cinema-echo": palette.echo,
    "--cinema-echo-near": palette.echoNear,
    "--cinema-scanline": palette.scanline,
    "--cinema-scanline-light": palette.scanlineLight,
    "--cinema-chroma-a": palette.chromaA,
    "--cinema-chroma-b": palette.chromaB,
    "--cinema-grade": palette.grade,
    "--cinema-vignette": palette.vignette,
    "--cinema-void": palette.void,
    "--cinema-artist-size": `${Math.max(10, base * 0.34)}px`,
    "--cinema-title-size": `${Math.min(base * 2.65, size.width * 0.075 || base * 2.65)}px`,
    "--cinema-title-artist-size": `${base * 0.52}px`,
  };

  return (
    <div
      ref={stageRef}
      className={`cinema-stage ${lite ? "is-lite" : ""} ${motion ? "" : "is-static"} ${
        reduced ? "is-reduced" : ""
      }`}
      style={cssPalette}
      data-testid="cinema-stage"
      data-mode={mode}
      data-width={size.width}
      data-height={size.height}
      data-accent={palette.accent}
      role="group"
      aria-label="Letras estilo Cine"
    >
      {/* El clip de fondo va dentro del escenario: la capa aislada de Cine
          (blend modes, grade y viñeta) se pinta encima y el vídeo no queda
          tapado por el grupo de composición. */}
      {background}
      <div className="cinema-grade" aria-hidden="true" />
      {active >= 0 && (
        <div className="cinema-lines">
          {outgoing && outgoing.index !== active && (
            <CinemaLine
              key={`out-${outgoing.index}`}
              visual={outgoing}
              active={false}
              clickSeek={false}
              lite={lite}
              motion={false}
            />
          )}
          <CinemaLine
            key={`active-${active}`}
            visual={visual}
            active
            clickSeek={clickSeek}
            onSeek={onSeek}
            lite={lite}
            motion={motion}
            beatEnabled={beatEnabled}
            beatPulse={beatPulse}
            beatStrength={beatStrength}
          />
          <p className="cinema-sr-only" aria-live="off">
            {words.slice(0, Math.max(0, activeWord + 1)).join(" ")}
          </p>
        </div>
      )}
      {active >= 0 && rows.length > 0 && (
        <div ref={measureRef} className="cinema-measure" aria-hidden="true">
          {rows.map((row) => (
            <span className="cinema-measure-row" key={row}>
              {row}
            </span>
          ))}
        </div>
      )}
      {artist && active >= 0 && !titleCard.visible && <div className="cinema-artist">{artist}</div>}
      <div className="cinema-vignette" aria-hidden="true" />
      {!lite && <div className="cinema-scanlines" aria-hidden="true" />}
      {!lite && <div className="cinema-grain" aria-hidden="true" />}
      {titleCard.visible && (
        <div
          className={`cinema-title ${titleCard.leaving ? "is-leaving" : "is-entering"}`}
          data-testid="cinema-title-card"
          aria-label={`${artist} ${title}`.trim()}
        >
          <div className="cinema-title-lockup">
            {artist && <span className="cinema-title-artist">{artist}</span>}
            <span className="cinema-title-name">{title || "Sin título"}</span>
            <span className="cinema-title-rule" aria-hidden="true" />
          </div>
        </div>
      )}
    </div>
  );
}
