import React from "react";
import { describe, it, expect, beforeEach, afterEach, vi } from "vitest";
import { render, screen, fireEvent, cleanup, waitFor } from "@testing-library/react";
import { DepthLyricsStage } from "./DepthLyricsStage";

const LYRICS = [
  { time: 1, text: "Linea uno" },
  { time: 5, text: "Linea dos" },
  { time: 9, text: "Linea tres" },
  { time: 13, text: "Linea cuatro" },
  { time: 17, text: "Linea cinco" },
  { time: 21, text: "Linea seis" },
  { time: 25, text: "Linea siete" },
];

function renderStage(props = {}) {
  return render(
    <DepthLyricsStage
      lyrics={LYRICS}
      currentLine={2}
      wordIdx={-1}
      lyricsFontSize="36px"
      accentColor="#a78bfa"
      animate={false}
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

describe("DepthLyricsStage — estilo Profundidad", () => {
  it("coloca la activa al frente y las anteriores en un arco 3D", () => {
    renderStage();
    const stage = screen.getByTestId("lyrics-depth-stage");
    expect(stage.style.perspective).toBe("1100px");

    const active = screen.getByTestId("depth-line-2");
    expect(active).toHaveTextContent("Linea tres");
    expect(active.style.transform).toContain("translate3d(0px, 0.00px, 0.00px)");
    expect(active.style.transform).toContain("rotateX(0.00deg)");
    expect(active.style.transform).toContain("scale(1.000)");
    expect(active.style.opacity).toBe("1");
    expect(active.style.filter).toBe("blur(0.00px)");
    expect(active.style.animation).toContain("ow-depth-in");

    const previous = screen.getByTestId("depth-line-1");
    expect(previous.style.transform).toContain("rotateX(10.00deg)");
    expect(previous.style.transform).toContain("translate3d(0px, -62.5");
    expect(previous.style.opacity).toBe("0.83");
    expect(previous.style.filter).toBe("blur(0.45px)");
    expect(previous.style.animation).toBe("none");
    expect(previous).toHaveAttribute("aria-hidden", "true");

    // Con active=2 aún caben las dos anteriores (0 y 1).
    expect(screen.getByTestId("depth-line-0")).toBeInTheDocument();
  });

  it("no pinta más atrás del límite de cinco anteriores", () => {
    renderStage({ currentLine: 6 });
    expect(screen.queryByTestId("depth-line-0")).toBeNull();
    expect(screen.getByTestId("depth-line-1")).toBeInTheDocument();
    expect(screen.getByTestId("depth-line-6")).toBeInTheDocument();
  });

  it("la activa se monta más grande y con karaoke cuando toca", () => {
    renderStage({ wordIdx: 1, animate: true });
    const active = screen.getByTestId("depth-line-2");
    expect(active.style.fontSize).toBe("42.5px");
    expect(active.textContent).toBe("Linea tres");
    expect(active.querySelectorAll("span").length).toBeGreaterThan(0);
  });

  it("clic en una línea visible pide el seek", () => {
    const onLineClick = vi.fn();
    renderStage({ onLineClick });
    fireEvent.click(screen.getByTestId("depth-line-1"));
    expect(onLineClick).toHaveBeenCalledWith(5);
    fireEvent.click(screen.getByTestId("depth-line-2"));
    expect(onLineClick).toHaveBeenCalledWith(9);
  });

  it("respeta reduced motion: sin animación, transición ni blur", async () => {
    vi.stubGlobal(
      "matchMedia",
      vi.fn(() => ({
        matches: true,
        addEventListener: () => {},
        removeEventListener: () => {},
      })),
    );
    renderStage();
    const active = screen.getByTestId("depth-line-2");
    const previous = screen.getByTestId("depth-line-1");
    await waitFor(() => expect(active.style.animation).toBe("none"));
    expect(active.style.transition).toBe("none");
    expect(previous.style.filter).toBe("blur(0.00px)");
  });
});
