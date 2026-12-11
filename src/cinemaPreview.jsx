import React, { useMemo, useState } from "react";
import { createRoot } from "react-dom/client";
import { CinemaLyricsStage } from "./components/lyrics/CinemaLyricsStage";
import { cinemaMode, cinemaWords } from "./utils/cinemaLayout";

const LYRICS = [
  { time: 0, text: "Yo sigo mi instinto de animal" },
  { time: 4, text: "A mi media chapa toda la industria musical" },
  { time: 8, text: "Toda mi gente pide flow flow flow" },
  { time: 12, text: "El silencio también dice algo" },
  { time: 16, text: "No corro cuando ya gané la carrera" },
  { time: 20, text: "La noche conoce mi nombre" },
  { time: 24, text: "Una larga línea para comprobar cómo respira el modo compacto" },
  { time: 28, text: "Mirar sin hacer ruido" },
];

const CURRENT_SONG_VIDEO = "http://127.0.0.1:8765/video/file/eMUDCgaX9N4";

const FRAMES = {
  title: { line: 0, word: 5, title: true },
  instinct: { line: 0, word: 5, title: false },
  industry: { line: 1, word: 7, title: false },
  flow: { line: 2, word: 6, title: false },
};

function initialFrame() {
  const frame = new URLSearchParams(window.location.search).get("frame");
  return FRAMES[frame]
    ? { name: frame, ...FRAMES[frame] }
    : { name: "", line: 0, word: 0, title: false };
}

export function CinemaPreview() {
  const [frame] = useState(initialFrame);
  const [currentLine, setCurrentLine] = useState(frame.line);
  const [wordIdx, setWordIdx] = useState(frame.word);
  const [accentColor, setAccentColor] = useState("#ef233c");
  const [lite, setLite] = useState(false);
  const [animate, setAnimate] = useState(!frame.name);
  const [showTitle, setShowTitle] = useState(frame.title);
  const [selectedMode, setSelectedMode] = useState("auto");
  const [videoSrc] = useState(
    () => new URLSearchParams(window.location.search).get("video") || CURRENT_SONG_VIDEO,
  );
  const words = useMemo(() => cinemaWords(LYRICS[currentLine].text), [currentLine]);
  const actualMode = cinemaMode(LYRICS[currentLine].text, currentLine);

  const selectLine = (line) => {
    setCurrentLine(line);
    setWordIdx(0);
    setSelectedMode("auto");
    setShowTitle(false);
  };

  const selectMode = (mode) => {
    setSelectedMode(mode);
    setShowTitle(false);
    if (mode === "auto") return;
    const line = LYRICS.findIndex((item, index) => cinemaMode(item.text, index) === mode);
    if (line >= 0) {
      setCurrentLine(line);
      setWordIdx(cinemaWords(LYRICS[line].text).length - 1);
    }
  };

  return (
    <main
      className={`cinema-preview ${frame.name ? "is-capture" : ""}`}
      style={{ "--preview-accent": accentColor }}
    >
      <div className="cinema-preview-media" aria-hidden="true">
        <img src="/logo-plate.png" alt="" />
        <video
          className="cinema-preview-video"
          data-testid="cinema-preview-video"
          src={videoSrc}
          autoPlay
          muted
          loop
          playsInline
          preload="auto"
        />
      </div>
      <div className="cinema-preview-stage">
        <CinemaLyricsStage
          lyrics={LYRICS}
          currentLine={currentLine}
          wordIdx={wordIdx}
          accentColor={accentColor}
          baseFontPx={36}
          animate={animate}
          clickSeek
          onSeek={(time) => {
            const line = LYRICS.findIndex((item) => item.time === time);
            if (line >= 0) selectLine(line);
          }}
          title="Freestyle II"
          artist="C.R.O"
          showTitle={showTitle}
          onTitleDone={() => setShowTitle(false)}
          lite={lite}
        />
      </div>
      <header className="cinema-preview-header">
        <div className="cinema-preview-brand">
          <strong>OpenWave</strong> / Cine
        </div>
        <div className="cinema-preview-status">
          {actualMode} · {lite ? "lite" : "pila completa"}
        </div>
      </header>
      <section className="cinema-preview-controls" aria-label="Controles de la preview Cine">
        <label className="cinema-preview-control">
          <span>
            Línea <output>{currentLine + 1} / 8</output>
          </span>
          <input
            aria-label="Línea"
            type="range"
            min="0"
            max={LYRICS.length - 1}
            value={currentLine}
            onChange={(event) => selectLine(Number(event.target.value))}
          />
        </label>
        <label className="cinema-preview-control">
          <span>
            Palabra{" "}
            <output>
              {Math.min(wordIdx + 1, words.length)} / {words.length}
            </output>
          </span>
          <input
            aria-label="Palabra"
            type="range"
            min="0"
            max={Math.max(0, words.length - 1)}
            value={Math.min(wordIdx, words.length - 1)}
            onChange={(event) => {
              setWordIdx(Number(event.target.value));
              setShowTitle(false);
            }}
          />
        </label>
        <div className="cinema-preview-control">
          <span>Modo</span>
          <div className="cinema-preview-modes">
            {["auto", "hero", "compact", "void"].map((mode) => (
              <button
                key={mode}
                type="button"
                className={selectedMode === mode ? "is-selected" : ""}
                onClick={() => selectMode(mode)}
              >
                {mode === "auto" ? "Auto" : mode[0].toUpperCase() + mode.slice(1)}
              </button>
            ))}
          </div>
        </div>
        <label className="cinema-preview-control">
          <span>Acento</span>
          <span className="cinema-preview-color">
            <input
              aria-label="Acento"
              type="color"
              value={accentColor}
              onChange={(event) => setAccentColor(event.target.value)}
            />
            {accentColor}
          </span>
        </label>
        <div className="cinema-preview-checks">
          <label>
            <input
              type="checkbox"
              checked={lite}
              onChange={(event) => setLite(event.target.checked)}
            />
            Lite
          </label>
          <label>
            <input
              type="checkbox"
              checked={animate}
              onChange={(event) => setAnimate(event.target.checked)}
            />
            Animar
          </label>
        </div>
        <button
          className="cinema-preview-title-button"
          type="button"
          onClick={() => setShowTitle(true)}
        >
          Repetir título
        </button>
      </section>
    </main>
  );
}

createRoot(document.getElementById("cinema-preview-root")).render(<CinemaPreview />);
