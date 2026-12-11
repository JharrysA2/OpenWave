import { describe, expect, it } from "vitest";
import { cinemaPalette, parseCinemaColor } from "./cinemaPalette";

describe("cinemaPalette", () => {
  it("deriva toda la pila del acento recibido", () => {
    const violet = cinemaPalette("#a78bfa");
    const green = cinemaPalette("#22c55e");

    expect(violet.accent).toBe("#a78bfa");
    expect(violet.front).not.toBe(violet.extrusion);
    expect(violet.bright).not.toBe(violet.front);
    expect(violet.glow).toContain("rgba(");
    expect(violet.scanline).toContain("rgba(");
    expect(violet.vignette).toContain("rgba(");
    expect(violet).not.toEqual(green);
    expect(green.front).toBe("#34ca6b");
  });

  it("admite hex corto y rgb, y usa un fallback seguro", () => {
    expect(parseCinemaColor("#fff")).toEqual([255, 255, 255]);
    expect(parseCinemaColor("rgb(18, 52, 86)")).toEqual([18, 52, 86]);
    expect(parseCinemaColor("no-es-un-color")).toBeNull();
    expect(cinemaPalette("no-es-un-color")).toEqual(cinemaPalette("#a78bfa"));
    expect(cinemaPalette("rgb(999, 0, 0)")).toEqual(cinemaPalette("#a78bfa"));
  });
});
