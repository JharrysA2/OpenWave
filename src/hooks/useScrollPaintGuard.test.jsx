import { renderHook, act } from "@testing-library/react";
import { describe, it, expect, vi, beforeEach, afterEach } from "vitest";

const invokeMock = vi.fn(() => Promise.resolve());
vi.mock("@tauri-apps/api/core", () => ({ invoke: (...args) => invokeMock(...args) }));

import { useScrollPaintGuard, SCROLL_IDLE_MS } from "./useScrollPaintGuard";

describe("useScrollPaintGuard — blindaje de pintado al hacer scroll", () => {
  beforeEach(() => {
    vi.useFakeTimers();
    invokeMock.mockClear();
    document.documentElement.classList.remove("ow-scrolling");
    delete window.__TAURI_INTERNALS__;
  });

  afterEach(() => {
    vi.useRealTimers();
    document.documentElement.classList.remove("ow-scrolling");
    delete window.__TAURI_INTERNALS__;
  });

  it("marca html.ow-scrolling mientras dura el scroll y lo quita al parar", () => {
    renderHook(() => useScrollPaintGuard());
    act(() => {
      document.dispatchEvent(new Event("scroll"));
    });
    expect(document.documentElement).toHaveClass("ow-scrolling");

    act(() => {
      vi.advanceTimersByTime(SCROLL_IDLE_MS - 1);
    });
    expect(document.documentElement).toHaveClass("ow-scrolling");

    act(() => {
      vi.advanceTimersByTime(2);
    });
    expect(document.documentElement).not.toHaveClass("ow-scrolling");
  });

  it("al terminar el scroll pide refrescar_webview en runtime Tauri", () => {
    window.__TAURI_INTERNALS__ = {};
    renderHook(() => useScrollPaintGuard());
    act(() => {
      document.dispatchEvent(new Event("scroll"));
      vi.advanceTimersByTime(SCROLL_IDLE_MS + 1);
    });
    return Promise.resolve().then(() => {
      expect(invokeMock).toHaveBeenCalledWith("refrescar_webview");
    });
  });

  it("refresca como mucho una vez cada 200 ms durante un scroll largo", async () => {
    window.__TAURI_INTERNALS__ = {};
    renderHook(() => useScrollPaintGuard());
    act(() => {
      // Ráfaga de eventos en el mismo instante: un solo IPC inicial.
      for (let i = 0; i < 5; i++) document.dispatchEvent(new Event("scroll"));
      vi.advanceTimersByTime(90);
      document.dispatchEvent(new Event("scroll")); // t=90: aún sin repintar
    });
    await Promise.resolve();
    expect(invokeMock).toHaveBeenCalledTimes(1);

    act(() => {
      vi.advanceTimersByTime(70);
      document.dispatchEvent(new Event("scroll")); // t=160: aún sin repintar
    });
    await Promise.resolve();
    expect(invokeMock).toHaveBeenCalledTimes(1);

    act(() => {
      vi.advanceTimersByTime(60);
      document.dispatchEvent(new Event("scroll")); // t=220: pulso permitido
    });
    await Promise.resolve();
    expect(invokeMock).toHaveBeenCalledTimes(2);
  });

  it("fuera de Tauri no invoca IPC y limpia el timer al desmontar", () => {
    const { unmount } = renderHook(() => useScrollPaintGuard());
    act(() => {
      document.dispatchEvent(new Event("scroll"));
    });
    unmount();
    expect(document.documentElement).not.toHaveClass("ow-scrolling");
    act(() => {
      vi.advanceTimersByTime(SCROLL_IDLE_MS + 10);
    });
    expect(invokeMock).not.toHaveBeenCalled();
  });
});
