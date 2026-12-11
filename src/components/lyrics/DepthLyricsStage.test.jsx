import React from "react";
import { describe, it, expect, beforeEach, afterEach, vi } from "vitest";
import { render, screen, fireEvent, cleanup } from "@testing-library/react";
import { DepthLyricsStage } from "./DepthLyricsStage";

const LYRICS = [
  { time: 1, text: "Me fallan los sistemas" },
  { time: 5, text: "Soltaste mis cadenas" },
  { time: 9, text: "Mirando tus ojeras" },
  { time: 13, text: "Una dos tres cuatro cinco seis siete" },
];

function renderStage(props = {}) {
  return render(
    <DepthLyricsStage
      lyrics={LYRICS}
      currentLine={0}
      wordIdx={2}
      lyricsFontSize="36px"
      accentColor="#a78bfa"
      animate
      clickSeek
      onLineClick={() => {}}
      {...props}
    />,
  );
}

beforeEach(() => {
  cleanup();
});

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe("DepthLyricsStage — palabras en constelación", () => {
  it("muestra palabra por palabra, no la línea completa", () => {
    renderStage();
    const stage = screen.getByTestId("lyrics-depth-stage");
    expect(stage.style.perspective).toBe("1100px");

    expect(screen.getByTestId("depth-word-0")).toHaveTextContent("Me");
    expect(screen.getByTestId("depth-word-1")).toHaveTextContent("fallan");
    expect(screen.getByTestId("depth-word-2")).toHaveTextContent("los");
    // La cuarta palabra todavía no se ha cantado.
    expect(screen.queryByTestId("depth-word-3")).toBeNull();
    // No hay una línea completa karaoke.
    expect(screen.queryByTestId("depth-text-0")).toBeNull();
  });

  it("cada palabra ocupa un slot distinto y conserva su posición", () => {
    const { rerender } = renderStage();
    const slots = [0, 1, 2].map((i) => screen.getByTestId(`depth-word-slot-${i}`));
    const positions = slots.map((el) => `${el.style.left}|${el.style.top}`);
    expect(new Set(positions).size).toBe(3);

    const first = slots[0];
    const left = first.style.left;
    const top = first.style.top;

    rerender(
      <DepthLyricsStage
        lyrics={LYRICS}
        currentLine={0}
        wordIdx={1}
        lyricsFontSize="36px"
        accentColor="#a78bfa"
        animate
        clickSeek
        onLineClick={() => {}}
      />,
    );
    expect(screen.getByTestId("depth-word-slot-0").style.left).toBe(left);
    expect(screen.getByTestId("depth-word-slot-0").style.top).toBe(top);
    expect(screen.getByTestId("depth-word-0")).toBeInTheDocument();
    expect(screen.getByTestId("depth-word-1")).toBeInTheDocument();
    expect(screen.queryByTestId("depth-word-2")).toBeNull();
  });

  it("mantiene solo un rastro de las últimas palabras, no la línea completa", () => {
    renderStage({ currentLine: 3, wordIdx: 6 });
    expect(screen.getByTestId("depth-word-6")).toHaveTextContent("siete");
    expect(screen.getByTestId("depth-word-3")).toHaveTextContent("cuatro");
    expect(screen.queryByTestId("depth-word-2")).toBeNull();
    expect(screen.queryByTestId("depth-word-1")).toBeNull();
    expect(screen.getByTestId("depth-word-slot-6").firstElementChild.style.opacity).toBe("1");
    expect(screen.getByTestId("depth-word-slot-5").firstElementChild.style.opacity).toBe("0.7");
  });

  it("la palabra entra con una animación corta y sin filtros", () => {
    renderStage();
    const word = screen.getByTestId("depth-word-1");
    expect(word.style.animation).toContain("ow-depth-word-in");
    expect(word.style.filter).toBe("");
    expect(parseFloat(word.style.fontSize)).toBeGreaterThan(40);

    const slot = screen.getByTestId("depth-word-slot-1");
    const transform = slot.firstElementChild.style.transform;
    expect(transform).toContain("translateZ(");
    expect(transform).toContain("rotateY(");
  });

  it("al cambiar de línea, la constelación anterior se despide en grupo", () => {
    const { rerender } = renderStage({ currentLine: 0, wordIdx: 2 });
    rerender(
      <DepthLyricsStage
        lyrics={LYRICS}
        currentLine={1}
        wordIdx={0}
        lyricsFontSize="36px"
        accentColor="#a78bfa"
        animate
        clickSeek
        onLineClick={() => {}}
      />,
    );

    expect(screen.getByTestId("depth-exit-word-0")).toHaveTextContent("Me");
    expect(screen.getByTestId("depth-exit-word-1")).toHaveTextContent("fallan");
    expect(screen.getByTestId("depth-exit-word-2")).toHaveTextContent("los");
    expect(screen.getByTestId("depth-exit-word-0").style.animation).toContain("ow-depth-word-out");

    // La línea nueva ya puede entrar mientras la anterior se va.
    expect(screen.getByTestId("depth-word-0")).toHaveTextContent("Soltaste");
    expect(screen.queryByTestId("depth-word-1")).toBeNull();
  });

  it("clic en una palabra busca su instante dentro de la línea", () => {
    const onLineClick = vi.fn();
    renderStage({ onLineClick });
    fireEvent.click(screen.getByTestId("depth-word-1"));
    expect(onLineClick).toHaveBeenCalledTimes(1);
    const time = onLineClick.mock.calls[0][0];
    expect(time).toBeGreaterThan(LYRICS[0].time);
    expect(time).toBeLessThan(LYRICS[1].time);
  });

  it("respeta reduced motion: todas las palabras, quietas y sin despedida", () => {
    vi.stubGlobal(
      "matchMedia",
      vi.fn(() => ({
        matches: true,
        addEventListener: () => {},
        removeEventListener: () => {},
      })),
    );
    const { rerender } = renderStage({ currentLine: 0, wordIdx: 0 });
    expect(screen.getByTestId("depth-word-0")).toBeInTheDocument();
    expect(screen.getByTestId("depth-word-1")).toBeInTheDocument();
    expect(screen.getByTestId("depth-word-2")).toBeInTheDocument();
    expect(screen.getByTestId("depth-word-0").style.animation).toBe("none");

    rerender(
      <DepthLyricsStage
        lyrics={LYRICS}
        currentLine={1}
        wordIdx={0}
        lyricsFontSize="36px"
        accentColor="#a78bfa"
        animate
        clickSeek
        onLineClick={() => {}}
      />,
    );
    expect(screen.queryByTestId("depth-exit-word-0")).toBeNull();
    expect(screen.getByTestId("depth-word-0")).toHaveTextContent("Soltaste");
  });
});
