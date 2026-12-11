import { describe, expect, it } from "vitest";
import { crearDetectorBeat } from "./beatDetector";

describe("crearDetectorBeat", () => {
  it("detecta un golpe fuerte sobre una base tranquila", () => {
    const detector = crearDetectorBeat();
    for (let i = 0; i < 12; i++) {
      expect(detector.push(0.01 + (i % 3) * 0.002, i * 33)).toBeNull();
    }
    const pulso = detector.push(0.22, 400);
    expect(pulso).not.toBeNull();
    expect(pulso.fuerza).toBeGreaterThan(0.2);
    expect(pulso.at).toBe(400);
  });

  it("respeta el refractario y no dispara dos veces el mismo golpe", () => {
    const detector = crearDetectorBeat({ refractarioMs: 260 });
    for (let i = 0; i < 12; i++) detector.push(0.01, i * 33);
    expect(detector.push(0.25, 400)).not.toBeNull();
    expect(detector.push(0.24, 500)).toBeNull(); // mismo golpe
    // La energía baja entre golpes; si no, el detector la considera sostenida.
    for (let t = 533; t < 700; t += 33) detector.push(0.01, t);
    expect(detector.push(0.25, 700)).not.toBeNull(); // siguiente ataque
  });

  it("sigue una secuencia constante de bombos (reggaetón)", () => {
    const detector = crearDetectorBeat();
    let pulsos = 0;
    for (let frame = 0; frame < 300; frame++) {
      const phase = frame % 16; // ~480 ms por golpe a 30 lecturas/s
      const energia = phase === 0 ? 0.38 : phase === 1 ? 0.14 : 0.035;
      if (detector.push(energia, frame * 30)) pulsos += 1;
    }
    // 9 s a ~125 BPM: ~18 golpes; el detector no debe perder la mayoría.
    expect(pulsos).toBeGreaterThanOrEqual(15);
  });

  it("con energía constante no inventa beats", () => {
    const detector = crearDetectorBeat();
    for (let i = 0; i < 80; i++) {
      expect(detector.push(0.08, i * 33)).toBeNull();
    }
  });

  it("el silencio y los valores no finitos no disparan", () => {
    const detector = crearDetectorBeat();
    for (let i = 0; i < 40; i++) expect(detector.push(0, i * 33)).toBeNull();
    expect(detector.push(Number.NaN, 2000)).toBeNull();
  });

  it("reset limpia la historia y el último pulso", () => {
    const detector = crearDetectorBeat();
    for (let i = 0; i < 12; i++) detector.push(0.01, i * 33);
    expect(detector.push(0.3, 400)).not.toBeNull();
    detector.reset();
    for (let i = 0; i < 12; i++) detector.push(0.01, 500 + i * 33);
    expect(detector.push(0.3, 900)).not.toBeNull();
  });
});
