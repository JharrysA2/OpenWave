import { renderHook } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { useBeatPulse } from "./useBeatPulse";

describe("useBeatPulse", () => {
  it("sin AudioContext no rompe ni inventa pulsos", () => {
    const { result } = renderHook(() =>
      useBeatPulse({ audioRef: { current: null }, enabled: true }),
    );
    expect(result.current).toEqual({ pulse: 0, strength: 0 });
  });

  it("desactivado se queda a cero", () => {
    const { result } = renderHook(() =>
      useBeatPulse({ audioRef: { current: null }, enabled: false }),
    );
    expect(result.current).toEqual({ pulse: 0, strength: 0 });
  });
});
