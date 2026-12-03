import React from "react";
import { describe, it, expect, beforeEach, afterEach, vi } from "vitest";
import { render, screen, fireEvent, cleanup } from "@testing-library/react";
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
  it("la activa aparece grande, al frente y en un lado", () => {
    renderStage();
    const stage = screen.getByTestId("lyrics-depth-stage");
    expect(stage.style.perspective).toBe("800px");
    // `overflow:hidden` aquí aplanaba el contexto 3D; el recorte lo hace el
    // contenedor de letras.
    expect(stage.style.overflow).not.toBe("hidden");

    const active = screen.getByTestId("depth-line-2");
    expect(active).toHaveTextContent("Linea tres");
    expect(active.style.transform).toContain("translate3d(0.00%");
    expect(active.style.transform).toContain("scale(1.000)");
    // La línea izquierda gira su borde derecho (el del centro) hacia atrás.
    expect(active.style.transform).toContain("rotateY(");
    expect(active.style.transform).not.toContain("rotateY(-");
    expect(active.style.opacity).toBe("1");
    expect(active.style.filter).toBe("");
    expect(active.style.animation).toBe("none");
    // Nada de shadow grande: WebKitGTK lo rasteriza como un panel oscuro.
    expect(screen.getByTestId("depth-text-2").style.textShadow).toBe("0 1px 2px rgba(0,0,0,.55)");

    const text = screen.getByTestId("depth-text-2");
    expect(text.style.fontSize).toBe("63px");
    expect(text.style.animation).toContain("ow-depth-line-in");

    // Índice par → izquierda/arriba; el anterior (impar) → derecha/abajo.
    // Nunca comparten lado ni banda, así no se apilan en el centro.
    const activeAnchor = screen.getByTestId("depth-anchor-2");
    const previousAnchor = screen.getByTestId("depth-anchor-1");
    expect(activeAnchor).toHaveAttribute("data-side", "left");
    expect(previousAnchor).toHaveAttribute("data-side", "right");
    expect(parseFloat(activeAnchor.style.top)).toBeLessThan(45);
    expect(parseFloat(previousAnchor.style.top)).toBeGreaterThan(55);
  });

  it("las anteriores caen hacia el centro y se alejan en Z", () => {
    renderStage();
    const previous = screen.getByTestId("depth-line-1");
    expect(previous).toHaveTextContent("Linea dos");
    expect(previous.style.transform).toMatch(/translate3d\(-/);
    expect(previous.style.transform).toContain("rotateY(");
    expect(previous.style.transform).toMatch(/translate3d\([^)]*px, [^)]*-[0-9.]+px\)/);
    expect(previous.style.opacity).toBe("0");
    expect(previous.style.filter).toBe("");
    expect(screen.getByTestId("depth-text-1").style.textShadow).toBe("none");
    expect(previous.style.animation).toBe("none");
    expect(screen.getByTestId("depth-anchor-1").style.visibility).toBe("hidden");

    const text = screen.getByTestId("depth-text-1");
    expect(text.style.fontSize).toBe("39.6px");
    expect(text.style.animation).toBe("none");
    expect(previous).toHaveAttribute("aria-hidden", "true");
  });

  it("al cambiar de línea la anterior se traga en el agujero", () => {
    const { rerender } = renderStage({ currentLine: 2 });
    rerender(
      <DepthLyricsStage
        lyrics={LYRICS}
        currentLine={3}
        wordIdx={-1}
        lyricsFontSize="36px"
        accentColor="#a78bfa"
        animate={false}
        clickSeek
        onLineClick={() => {}}
      />,
    );

    const falling = screen.getByTestId("depth-line-2");
    expect(falling.style.animation).toContain("ow-depth-fall");
    expect(falling.style.getPropertyValue("--ow-fall-x")).not.toBe("");
    expect(falling.style.getPropertyValue("--ow-fall-y")).not.toBe("");
    expect(screen.getByTestId("depth-anchor-2").style.visibility).toBe("visible");
    expect(screen.getByTestId("depth-text-2").style.fontSize).toBe("63px");

    // La nueva activa entra en el lado contrario y con su animación de humo.
    expect(screen.getByTestId("depth-anchor-3")).toHaveAttribute("data-side", "right");
    expect(screen.getByTestId("depth-text-3").style.animation).toContain("ow-depth-line-in");
  });

  it("la línea derecha gira el borde izquierdo hacia el centro", () => {
    renderStage({ currentLine: 3 });
    const transform = screen.getByTestId("depth-line-3").style.transform;
    expect(transform).toContain("rotateY(-");
  });

  it("no pinta más atrás del límite de cinco anteriores", () => {
    renderStage({ currentLine: 6 });
    expect(screen.queryByTestId("depth-line-0")).toBeNull();
    expect(screen.getByTestId("depth-line-1")).toBeInTheDocument();
    expect(screen.getByTestId("depth-line-6")).toBeInTheDocument();
  });

  it("cada línea conserva su sitio entre renders (ancla estable)", () => {
    const { unmount } = renderStage({ currentLine: 2 });
    const first = screen.getByTestId("depth-anchor-2");
    const top = first.style.top;
    const left = first.style.left;
    const text = screen.getByTestId("depth-line-1").style.transform;
    unmount();

    renderStage({ currentLine: 2 });
    const second = screen.getByTestId("depth-anchor-2");
    expect(second.style.top).toBe(top);
    expect(second.style.left).toBe(left);
    expect(screen.getByTestId("depth-line-1").style.transform).toBe(text);
  });

  it("la activa se monta con karaoke cuando toca", () => {
    renderStage({ wordIdx: 1, animate: true });
    const active = screen.getByTestId("depth-text-2");
    expect(active.textContent).toBe("Linea tres");
    expect(active.querySelectorAll("span").length).toBeGreaterThan(0);
  });

  it("clic en la línea activa pide el seek", () => {
    const onLineClick = vi.fn();
    renderStage({ onLineClick });
    fireEvent.click(screen.getByTestId("depth-line-1"));
    expect(onLineClick).not.toHaveBeenCalled();
    fireEvent.click(screen.getByTestId("depth-line-2"));
    expect(onLineClick).toHaveBeenCalledWith(9);
  });

  it("respeta reduced motion: sin entrada, caída, transición ni blur", () => {
    vi.stubGlobal(
      "matchMedia",
      vi.fn(() => ({
        matches: true,
        addEventListener: () => {},
        removeEventListener: () => {},
      })),
    );
    const { rerender } = renderStage({ currentLine: 2 });
    expect(screen.getByTestId("depth-text-2").style.animation).toBe("none");
    expect(screen.getByTestId("depth-line-2").style.transition).toBe("none");
    expect(screen.getByTestId("depth-line-1").style.filter).toBe("");

    rerender(
      <DepthLyricsStage
        lyrics={LYRICS}
        currentLine={3}
        wordIdx={-1}
        lyricsFontSize="36px"
        accentColor="#a78bfa"
        animate={false}
        clickSeek
        onLineClick={() => {}}
      />,
    );
    expect(screen.getByTestId("depth-line-2").style.animation).toBe("none");
  });
});
