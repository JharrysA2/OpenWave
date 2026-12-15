import { act, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { CURSOR_IDLE_MS, useCursorIdle } from "./useCursorIdle";

describe("useCursorIdle", () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  it("oculta a los 3 s y reaparece al mover el cursor, reiniciando el plazo", () => {
    const { result } = renderHook(() => useCursorIdle(true));

    expect(result.current).toBe(false);
    act(() => {
      vi.advanceTimersByTime(CURSOR_IDLE_MS - 1);
    });
    expect(result.current).toBe(false);
    act(() => {
      vi.advanceTimersByTime(1);
    });
    expect(result.current).toBe(true);

    act(() => {
      window.dispatchEvent(new Event("mousemove"));
    });
    expect(result.current).toBe(false);

    act(() => {
      vi.advanceTimersByTime(CURSOR_IDLE_MS - 1);
    });
    expect(result.current).toBe(false);
    act(() => {
      vi.advanceTimersByTime(1);
    });
    expect(result.current).toBe(true);
  });

  it("no oculta con hold activo y se reinicia al desactivar", () => {
    const { result, rerender } = renderHook(
      ({ enabled, hold }) => useCursorIdle(enabled, CURSOR_IDLE_MS, hold),
      { initialProps: { enabled: true, hold: true } },
    );

    act(() => {
      vi.advanceTimersByTime(5000);
    });
    expect(result.current).toBe(false);

    rerender({ enabled: true, hold: false });
    act(() => {
      vi.advanceTimersByTime(CURSOR_IDLE_MS);
    });
    expect(result.current).toBe(true);

    rerender({ enabled: false, hold: false });
    expect(result.current).toBe(false);
    act(() => {
      vi.advanceTimersByTime(5000);
    });
    expect(result.current).toBe(false);
  });

  it("una vez pulsado el puntero no oculta antes de soltarlo", () => {
    const { result } = renderHook(() => useCursorIdle(true));

    act(() => {
      vi.advanceTimersByTime(2000);
      window.dispatchEvent(new Event("pointerdown"));
    });
    act(() => {
      vi.advanceTimersByTime(5000);
    });
    expect(result.current).toBe(false);

    act(() => {
      window.dispatchEvent(new Event("pointerup"));
    });
    act(() => {
      vi.advanceTimersByTime(CURSOR_IDLE_MS - 1);
    });
    expect(result.current).toBe(false);
    act(() => {
      vi.advanceTimersByTime(1);
    });
    expect(result.current).toBe(true);
  });

  it("keydown y wheel también muestran y reprograman", () => {
    const { result } = renderHook(() => useCursorIdle(true));
    act(() => {
      vi.advanceTimersByTime(CURSOR_IDLE_MS);
    });
    expect(result.current).toBe(true);

    act(() => {
      window.dispatchEvent(new Event("keydown"));
    });
    expect(result.current).toBe(false);
    act(() => {
      vi.advanceTimersByTime(CURSOR_IDLE_MS);
    });
    expect(result.current).toBe(true);

    act(() => {
      window.dispatchEvent(new Event("wheel"));
    });
    expect(result.current).toBe(false);
  });
});
