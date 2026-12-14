import { readFileSync } from "node:fs";
import { join } from "node:path";
import { act, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { calcularPosicionInstantanea, useGlassSnapshot } from "./useGlassSnapshot";

const invokeMock = vi.hoisted(() => vi.fn(() => Promise.resolve(null)));
vi.mock("@tauri-apps/api/core", () => ({ invoke: invokeMock }));

function crearBarra(top = 700) {
  const bar = document.createElement("div");
  bar.getBoundingClientRect = () => ({
    left: 100,
    right: 700,
    top,
    bottom: top + 80,
    width: 600,
    height: 80,
    x: 100,
    y: top,
    toJSON: () => {},
  });
  return bar;
}

describe("calcularPosicionInstantanea", () => {
  it("mueve la textura con el scroll y la alinea con el borde izquierdo de la barra", () => {
    const info = calcularPosicionInstantanea({
      barRect: { left: 120, height: 80 },
      viewportWidth: 1920,
      snapshotWidth: 420,
      snapshotHeight: 200,
      cropBottom: 900,
      scrollTop: 1200,
      capturedTop: 1000,
    });
    expect(info.backgroundPosition).toBe("-120px -1006px");
    expect(info.backgroundSize.startsWith("1920px ")).toBe(true);
  });

  it("devuelve null sin geometría suficiente", () => {
    expect(
      calcularPosicionInstantanea({
        barRect: null,
        viewportWidth: 1920,
        snapshotWidth: 420,
        snapshotHeight: 200,
        cropBottom: 900,
      }),
    ).toBeNull();
  });
});

describe("useGlassSnapshot", () => {
  beforeEach(() => {
    invokeMock.mockClear();
    invokeMock.mockResolvedValue(null);
    window.__TAURI_INTERNALS__ = {};
  });

  afterEach(() => {
    delete window.__TAURI_INTERNALS__;
    vi.useRealTimers();
  });

  it("programa una captura al arrancar y mueve la instantánea con el scroll", async () => {
    vi.useFakeTimers();
    const bar = crearBarra();
    const snap = document.createElement("div");
    const scroller = document.createElement("div");
    Object.defineProperty(scroller, "scrollTop", { value: 0, writable: true });
    document.body.appendChild(scroller);
    invokeMock.mockResolvedValue({ image: "data:image/jpeg;base64,abc", width: 420, height: 180 });

    const barRef = { current: bar };
    const snapRef = { current: snap };
    const { result } = renderHook(() => useGlassSnapshot({ barRef, snapRef }));

    await act(async () => {
      await vi.advanceTimersByTimeAsync(950);
      await Promise.resolve();
    });

    expect(invokeMock).toHaveBeenCalledWith(
      "capturar_fondo_cristal",
      expect.objectContaining({ cropBottom: 700 }),
    );
    expect(result.current.snapshot?.image).toContain("data:image/jpeg");

    act(() => {
      scroller.scrollTop = 80;
      scroller.dispatchEvent(new Event("scroll"));
    });
    expect(snap.style.backgroundPosition).not.toBe("");

    await act(async () => {
      await vi.advanceTimersByTimeAsync(180);
      await Promise.resolve();
    });

    scroller.remove();
  });

  it("no intenta capturar fuera de Tauri", () => {
    delete window.__TAURI_INTERNALS__;
    const bar = crearBarra();
    const snap = document.createElement("div");
    const barRef = { current: bar };
    const snapRef = { current: snap };
    renderHook(() => useGlassSnapshot({ barRef, snapRef }));
    expect(invokeMock).not.toHaveBeenCalled();
  });
});

describe("cristal móvil — regresiones", () => {
  it("el player bar usa la instantánea y no mantiene el blur vivo cuando está lista", () => {
    const src = readFileSync(join(process.cwd(), "src/components/PlayerBar.jsx"), "utf8");
    expect(src).toContain("useGlassSnapshot");
    expect(src).toContain('usaInstantanea ? "none" : "block"');
    expect(src).toContain('backgroundRepeat: "repeat-y"');
  });

  it("no hay transición global de --neon en :root", () => {
    const css = readFileSync(join(process.cwd(), "src/dynamic-theme.css"), "utf8");
    expect(css).not.toMatch(/transition:\s*--neon/);
  });
});
