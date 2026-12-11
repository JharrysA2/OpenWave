import { describe, expect, it } from "vitest";
import {
  CINEMA_MAX_HEIGHT,
  cinemaHasGlitch,
  cinemaMode,
  cinemaRows,
  cinemaWords,
  estimateCinemaRowWidth,
  fitCinemaLayout,
} from "./cinemaLayout";

describe("cinemaLayout", () => {
  it("normaliza a mayúsculas sin perder tildes", () => {
    expect(cinemaWords("  Mi   canción  ")).toEqual(["MI", "CANCIÓN"]);
    expect(cinemaRows("Yo sigo mi instinto de animal", 0)).toEqual([
      "YO",
      "SIGO",
      "MI INSTINTO",
      "DE ANIMAL",
    ]);
  });

  it("elige Hero, Compact y Void según la línea", () => {
    expect(cinemaMode("Yo sigo", 0)).toBe("hero");
    expect(cinemaMode("Una línea con muchas palabras para ocupar un bloque compacto", 1)).toBe(
      "compact",
    );
    expect(cinemaMode("Toda mi gente pide flow flow flow", 2)).toBe("hero");
    expect(cinemaMode("Cualquier texto", 3)).toBe("void");
    expect(cinemaMode("Otro texto", 4)).not.toBe("void");
    expect(cinemaMode("Texto", 7)).toBe("void");
  });

  it("conserva todas las palabras al repartir filas", () => {
    const source =
      "Una línea realmente larga para comprobar el reparto equilibrado de todas sus palabras";
    const rows = cinemaRows(source, 1);
    expect(rows.length).toBeGreaterThan(1);
    expect(rows.length).toBeLessThanOrEqual(4);
    expect(rows.join(" ")).toBe(cinemaWords(source).join(" "));
  });

  it("marca glitches con intervalos alternos de tres y cuatro líneas", () => {
    const indices = Array.from({ length: 20 }, (_, index) => index).filter(cinemaHasGlitch);
    expect(indices).toEqual([1, 4, 8, 11, 15, 18]);
  });

  it.each(["hero", "compact", "void"])("limita ancho y alto en modo %s", (mode) => {
    const layout = fitCinemaLayout({
      rowWidths: [1200, 900, 1000],
      rowCount: 3,
      width: 1920,
      height: 1080,
      baseFontPx: 36,
      mode,
    });
    expect(layout.targetPercent).toBeGreaterThanOrEqual(0.92);
    expect(layout.targetPercent).toBeLessThanOrEqual(0.98);
    expect(layout.width).toBeCloseTo(1920 * layout.targetPercent);
    expect(layout.height).toBeLessThanOrEqual(1080 * CINEMA_MAX_HEIGHT);
    expect(layout.fontSize).toBeGreaterThan(0);
    expect(layout.scaleX).toBeLessThanOrEqual(
      mode === "hero" ? 1.24 : mode === "compact" ? 1.08 : 1,
    );
  });

  it("usa una estimación estable antes de cargar la fuente", () => {
    expect(estimateCinemaRowWidth("FLOW FLOW")).toBeGreaterThan(0);
    expect(estimateCinemaRowWidth("FLOW FLOW")).toBe(estimateCinemaRowWidth("FLOW FLOW"));
  });
});
