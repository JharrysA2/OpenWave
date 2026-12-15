import React from "react";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { CinemaLyricsStage } from "./CinemaLyricsStage";

const LYRICS = [
  { time: 1, text: "Yo sigo mi instinto de animal" },
  { time: 5, text: "A mi media chapa toda la industria musical" },
  { time: 9, text: "Toda mi gente pide flow flow flow" },
  { time: 13, text: "El silencio también dice algo" },
];

let stageSize;
let observers;
let mediaMatches;
let measureRowReads;

class ResizeObserverMock {
  constructor(callback) {
    this.callback = callback;
    this.observe = vi.fn();
    this.disconnect = vi.fn();
    observers.push(this);
  }
}

function renderStage(props = {}) {
  return render(
    <CinemaLyricsStage
      lyrics={LYRICS}
      currentLine={0}
      wordIdx={2}
      accentColor="#a78bfa"
      baseFontPx={36}
      animate
      clickSeek
      onSeek={() => {}}
      title="Canción"
      artist="Artista"
      showTitle={false}
      onTitleDone={() => {}}
      lite={false}
      {...props}
    />,
  );
}

function rerenderStage(result, props = {}) {
  result.rerender(
    <CinemaLyricsStage
      lyrics={LYRICS}
      currentLine={0}
      wordIdx={2}
      accentColor="#a78bfa"
      baseFontPx={36}
      animate
      clickSeek
      onSeek={() => {}}
      title="Canción"
      artist="Artista"
      showTitle={false}
      onTitleDone={() => {}}
      lite={false}
      {...props}
    />,
  );
}

beforeEach(() => {
  cleanup();
  stageSize = { width: 1280, height: 720 };
  observers = [];
  mediaMatches = false;
  measureRowReads = 0;
  vi.stubGlobal("ResizeObserver", ResizeObserverMock);
  vi.stubGlobal(
    "matchMedia",
    vi.fn(() => ({
      matches: mediaMatches,
      addEventListener: vi.fn(),
      removeEventListener: vi.fn(),
    })),
  );
  vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(function measure() {
    if (this.classList.contains("cinema-stage")) {
      return { ...stageSize, top: 0, left: 0, right: stageSize.width, bottom: stageSize.height };
    }
    if (this.classList.contains("cinema-measure-row")) {
      measureRowReads += 1;
      const width = this.textContent.length * 62;
      return { width, height: 84, top: 0, left: 0, right: width, bottom: 84 };
    }
    return { width: 0, height: 0, top: 0, left: 0, right: 0, bottom: 0 };
  });
});

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  vi.useRealTimers();
});

describe("CinemaLyricsStage", () => {
  it("reserva el hueco de las palabras futuras sin mostrarlas", () => {
    const { container } = renderStage();

    expect(screen.getByTestId("cinema-word-0")).toHaveTextContent("YO");
    expect(screen.getByTestId("cinema-word-2")).toHaveTextContent("MI");
    expect(screen.getByTestId("cinema-word-3")).toHaveTextContent("INSTINTO");
    expect(screen.getByTestId("cinema-word-3")).toHaveClass("is-future");
    // Sin visibility inline: las palabras heredan la visibilidad del panel
    // (si el ojo oculta la letra, también se ocultan las ya reveladas).
    expect(screen.getByTestId("cinema-word-3").style.visibility).toBe("");
    expect(screen.getByTestId("cinema-word-5").style.visibility).toBe("");
    expect(screen.getByRole("button", { name: "Buscar: YO SIGO MI" })).toBeInTheDocument();
    expect(container.querySelector(".cinema-sr-only")).toHaveTextContent("YO SIGO MI");
  });

  it("con vídeo detrás quita la capa aislada del escenario", () => {
    renderStage({ hasVideo: true });
    expect(screen.getByTestId("cinema-stage")).toHaveClass("has-video");
  });

  it("marca la línea activa con el rebote y la fuerza del beat", async () => {
    const result = renderStage({
      beatEnabled: true,
      beatPulse: 2,
      beatStrength: 0.8,
    });
    const { container } = result;

    expect(container.querySelector(".cinema-line-motion.is-beat-in")).toBeTruthy();
    // El pulso que ya existía al montar no dispara: el siguiente golpe sí.
    expect(container.querySelector(".cinema-line-beat.is-beating")).toBeNull();

    rerenderStage(result, { beatEnabled: true, beatPulse: 3, beatStrength: 0.8 });
    await waitFor(() =>
      expect(container.querySelector(".cinema-line-beat.is-beating")).toBeTruthy(),
    );
    const beat = container.querySelector(".cinema-line-beat.is-beating");
    expect(beat.style.getPropertyValue("--cinema-beat-strength")).toBe("0.8");
  });

  it("sin rebote activo no monta la animación de beat", () => {
    const { container } = renderStage({ beatEnabled: false, beatPulse: 3 });
    expect(container.querySelector(".cinema-line-motion.is-beat-in")).toBeNull();
    expect(container.querySelector(".cinema-line-beat.is-beating")).toBeNull();
  });

  it("con wordIdx -1 enseña la primera palabra en vez de una línea en blanco", () => {
    renderStage({ wordIdx: -1 });

    expect(screen.getByTestId("cinema-word-0").style.visibility).toBe("");
    expect(screen.getByTestId("cinema-word-0")).toHaveClass("is-revealed", "is-current");
    expect(screen.getByTestId("cinema-word-1")).toHaveClass("is-future");
    expect(screen.getByTestId("cinema-word-1").style.visibility).toBe("");
  });

  it("revela una palabra más sin cambiar las filas", () => {
    const { rerender } = renderStage();
    const rows = [...document.querySelectorAll(".cinema-copy--front .cinema-row")].map(
      (row) => row.textContent,
    );
    rerender(
      <CinemaLyricsStage
        lyrics={LYRICS}
        currentLine={0}
        wordIdx={3}
        accentColor="#a78bfa"
        baseFontPx={36}
        animate
        clickSeek
      />,
    );
    expect(screen.getByTestId("cinema-word-3").style.visibility).toBe("");
    expect(screen.getByTestId("cinema-word-3")).toHaveClass("is-revealed", "is-current");
    expect(
      [...document.querySelectorAll(".cinema-copy--front .cinema-row")].map(
        (row) => row.textContent,
      ),
    ).toEqual(rows);
  });

  it("observa el contenedor y recalcula al cambiar su tamaño", () => {
    renderStage();
    const stage = screen.getByTestId("cinema-stage");
    expect(observers[0].observe).toHaveBeenCalledWith(stage);
    expect(stage).toHaveAttribute("data-width", "1280");

    stageSize = { width: 1920, height: 1080 };
    act(() => observers[0].callback());
    expect(stage).toHaveAttribute("data-width", "1920");
    expect(stage).toHaveAttribute("data-height", "1080");
    expect(
      Number.parseFloat(screen.getByTestId("cinema-layout").style.maxHeight),
    ).toBeLessThanOrEqual(65);
  });

  it("busca el tiempo exacto de la línea solo cuando clickSeek está activo", () => {
    const onSeek = vi.fn();
    const { rerender } = renderStage({ onSeek });
    fireEvent.click(screen.getByRole("button", { name: "Buscar: YO SIGO MI" }));
    expect(onSeek).toHaveBeenCalledWith(1);

    rerender(
      <CinemaLyricsStage
        lyrics={LYRICS}
        currentLine={0}
        wordIdx={2}
        accentColor="#a78bfa"
        baseFontPx={36}
        clickSeek={false}
        onSeek={onSeek}
      />,
    );
    const button = screen.getByRole("button", { name: "Buscar: YO SIGO MI" });
    expect(button).toBeDisabled();
    fireEvent.click(button);
    expect(onSeek).toHaveBeenCalledTimes(1);
  });

  it("monta ocho extrusiones y un eco, y los elimina en lite", () => {
    const { container, rerender } = renderStage();
    expect(container.querySelectorAll(".cinema-copy--extrusion")).toHaveLength(8);
    expect(container.querySelectorAll(".cinema-copy--echo")).toHaveLength(1);
    expect(container.querySelector(".cinema-grain")).toBeInTheDocument();
    expect(container.querySelector(".cinema-scanlines")).toBeInTheDocument();

    rerender(
      <CinemaLyricsStage
        lyrics={LYRICS}
        currentLine={0}
        wordIdx={2}
        accentColor="#a78bfa"
        baseFontPx={36}
        animate={false}
        lite
      />,
    );
    expect(container.querySelectorAll(".cinema-copy--extrusion")).toHaveLength(0);
    expect(container.querySelector(".cinema-grain")).not.toBeInTheDocument();
    expect(container.querySelector(".cinema-scanlines")).not.toBeInTheDocument();
    expect(container.querySelector(".cinema-word-pulse")).not.toBeInTheDocument();
    expect(screen.getByTestId("cinema-stage")).toHaveClass("is-lite", "is-static");
  });

  it("convierte cada cuarta línea en Void sin ocultar su texto", () => {
    const { container } = renderStage({ currentLine: 3, wordIdx: 4 });
    expect(screen.getByTestId("cinema-stage")).toHaveAttribute("data-mode", "void");
    expect(screen.getByTestId("cinema-word-4")).toHaveTextContent("ALGO");
    expect(container.querySelectorAll(".cinema-copy--extrusion")).toHaveLength(0);
  });

  it("despide solo las palabras ya reveladas durante 200 ms", () => {
    vi.useFakeTimers();
    const { container, rerender } = renderStage({ currentLine: 0, wordIdx: 2 });
    rerender(
      <CinemaLyricsStage
        lyrics={LYRICS}
        currentLine={1}
        wordIdx={0}
        accentColor="#a78bfa"
        baseFontPx={36}
        animate
        clickSeek
      />,
    );
    const exiting = container.querySelector(".cinema-line-motion.is-exiting");
    expect(exiting).toBeInTheDocument();
    expect(exiting.querySelectorAll(".cinema-word.is-future").length).toBeGreaterThan(0);
    act(() => vi.advanceTimersByTime(201));
    expect(container.querySelector(".cinema-line-motion.is-exiting")).not.toBeInTheDocument();
  });

  it("respeta reduced motion y no genera una salida animada", () => {
    mediaMatches = true;
    const { container, rerender } = renderStage();
    expect(screen.getByTestId("cinema-stage")).toHaveClass("is-reduced", "is-static");
    rerender(
      <CinemaLyricsStage
        lyrics={LYRICS}
        currentLine={1}
        wordIdx={0}
        accentColor="#a78bfa"
        baseFontPx={36}
        animate
      />,
    );
    expect(container.querySelector(".cinema-line-motion.is-exiting")).not.toBeInTheDocument();
    expect(container.querySelector(".cinema-word-pulse")).not.toBeInTheDocument();
  });

  it("activa la entrada de la palabra nueva y reinicia el pulso del bloque", async () => {
    const { container, rerender } = renderStage({ wordIdx: 1 });
    const oldWord = screen.getByTestId("cinema-word-1");
    await waitFor(() => expect(container.querySelector(".cinema-word-pulse")).not.toBeNull());
    const oldPulse = container.querySelector(".cinema-word-pulse");

    rerender(
      <CinemaLyricsStage
        lyrics={LYRICS}
        currentLine={0}
        wordIdx={2}
        accentColor="#a78bfa"
        baseFontPx={36}
        animate
        clickSeek
      />,
    );

    const newWord = screen.getByTestId("cinema-word-2");
    expect(newWord).toHaveClass("is-current");
    expect(newWord).not.toBe(oldWord);
    await waitFor(() => expect(container.querySelector(".cinema-word-pulse")).toBe(oldPulse));
    expect(oldPulse).toHaveAttribute("data-pulse", "0-2");
    expect(oldPulse).toHaveAttribute("data-pulse", "0-2");
    expect(screen.getByTestId("cinema-word-1")).not.toHaveClass("is-current");
    expect(screen.getByTestId("cinema-word-3")).toHaveClass("is-future");
  });

  it("no vuelve a medir las filas al avanzar de palabra", () => {
    const { rerender } = renderStage();
    const before = measureRowReads;
    rerender(
      <CinemaLyricsStage
        lyrics={LYRICS}
        currentLine={0}
        wordIdx={3}
        accentColor="#a78bfa"
        baseFontPx={36}
        animate
      />,
    );
    expect(measureRowReads).toBe(before);
  });

  it("usa CRT pre-renderizado sin blur de filtro ni fondo opaco", () => {
    const css = readFileSync(join(process.cwd(), "src/styles/cinema.css"), "utf8");
    expect(css).not.toMatch(/filter:\s*blur\(/);
    expect(css).toContain("background: transparent");
    expect(css).toContain("cinema-scanlines.png");
    expect(css).toContain("mask-size: 4px 4px");
  });

  it("presenta la tarjeta Bodoni y avisa al terminar", () => {
    vi.useFakeTimers();
    const onTitleDone = vi.fn();
    renderStage({ showTitle: true, onTitleDone, title: "Freestyle II", artist: "C.R.O" });
    expect(screen.getByTestId("cinema-title-card")).toBeInTheDocument();
    expect(document.querySelector(".cinema-title-lockup")).toHaveTextContent("C.R.OFreestyle II");
    act(() => vi.advanceTimersByTime(2421));
    expect(onTitleDone).toHaveBeenCalledTimes(1);
    expect(screen.queryByTestId("cinema-title-card")).not.toBeInTheDocument();
  });

  it("propaga el acento a los tokens y no usa requestAnimationFrame", () => {
    const raf = vi.fn();
    vi.stubGlobal("requestAnimationFrame", raf);
    renderStage({ accentColor: "#22c55e" });
    const stage = screen.getByTestId("cinema-stage");
    expect(stage).toHaveAttribute("data-accent", "#22c55e");
    expect(stage.style.getPropertyValue("--cinema-front")).toBe("#34ca6b");
    expect(stage.style.getPropertyValue("--cinema-glow")).toContain("rgba(");
    expect(raf).not.toHaveBeenCalled();
  });
});
