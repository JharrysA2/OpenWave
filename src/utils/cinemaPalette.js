const DEFAULT_ACCENT = "#a78bfa";

const clamp = (value) => Math.max(0, Math.min(255, Math.round(value)));

/** Convierte el acento de la app a RGB; no consulta tema ni almacenamiento. */
export function parseCinemaColor(color = DEFAULT_ACCENT) {
  if (typeof color !== "string") return null;
  const value = color.trim();
  const short = /^#([\da-f]{3})$/i.exec(value);
  const long = /^#([\da-f]{6})$/i.exec(value);
  if (short) {
    return [...short[1]].map((part) => Number.parseInt(part + part, 16));
  }
  if (long) {
    return [0, 2, 4].map((offset) => Number.parseInt(long[1].slice(offset, offset + 2), 16));
  }
  const rgb = /^rgba?\(\s*(\d{1,3})[\s,]+(\d{1,3})[\s,]+(\d{1,3})/i.exec(value);
  if (!rgb) return null;
  const channels = rgb.slice(1, 4).map(Number);
  return channels.every((channel) => channel >= 0 && channel <= 255) ? channels : null;
}

const mix = (color, target, amount) =>
  color.map((channel, index) => clamp(channel + (target[index] - channel) * amount));

const hex = (color) => `#${color.map((channel) => channel.toString(16).padStart(2, "0")).join("")}`;
const rgba = (color, alpha) => `rgba(${color.join(", ")}, ${alpha})`;

/**
 * Tokens exclusivos de Cine. Toda la pila —incluidos sombra, brillo y
 * aberración— nace del mismo acento, de modo que no hay un rojo prefijado.
 */
export function cinemaPalette(accentColor = DEFAULT_ACCENT) {
  const accent = parseCinemaColor(accentColor) || parseCinemaColor(DEFAULT_ACCENT);
  const white = [255, 255, 255];
  const black = [3, 3, 6];
  const front = mix(accent, white, 0.08);
  const bright = mix(accent, white, 0.38);
  const extrusion = mix(accent, black, 0.64);

  return {
    accent: hex(accent),
    front: hex(front),
    bright: hex(bright),
    hot: hex(mix(accent, white, 0.68)),
    title: hex(mix(accent, white, 0.04)),
    extrusion: hex(extrusion),
    extrusionDeep: hex(mix(accent, black, 0.84)),
    shadow: rgba(mix(accent, black, 0.92), 0.9),
    glow: rgba(bright, 0.34),
    bloom: rgba(bright, 0.22),
    echo: rgba(accent, 0.16),
    echoNear: rgba(front, 0.2),
    scanline: rgba(mix(accent, black, 0.48), 0.82),
    scanlineLight: rgba(mix(accent, white, 0.5), 0.22),
    chromaA: rgba(mix(accent, white, 0.55), 0.42),
    chromaB: rgba(mix(accent, black, 0.34), 0.58),
    grade: rgba(mix(accent, black, 0.86), 0.3),
    vignette: rgba(mix(accent, black, 0.95), 0.84),
    void: rgba(front, 0.66),
  };
}
