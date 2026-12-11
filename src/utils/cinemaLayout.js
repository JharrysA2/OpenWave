export const CINEMA_LINE_HEIGHT = 0.84;
export const CINEMA_MAX_HEIGHT = 0.65;

export function cinemaWords(text = "") {
  return String(text).trim().toLocaleUpperCase("es").split(/\s+/).filter(Boolean);
}

function repeatedWord(words) {
  const counts = new Map();
  words.forEach((word) => counts.set(word, (counts.get(word) || 0) + 1));
  return [...counts.values()].some((count) => count > 1);
}

/** Void manda sobre el resto: cada cuarta línea respira y nunca encadena otra. */
export function cinemaMode(text, index) {
  if (index % 4 === 3) return "void";
  const words = cinemaWords(text);
  const characters = words.join("").length;
  return words.length <= 6 || characters <= 28 || repeatedWord(words) ? "hero" : "compact";
}

/** Reparte frases completas, sin romper palabras ni reordenar el karaoke. */
function balanceRows(words, rowCount) {
  if (words.length <= rowCount) return words.map((word) => [word]);
  const weights = words.map((word) => word.length + 1);
  const total = weights.reduce((sum, weight) => sum + weight, 0);
  const target = total / rowCount;
  const costs = Array.from({ length: rowCount + 1 }, () => Array(words.length + 1).fill(Infinity));
  const parents = Array.from({ length: rowCount + 1 }, () => Array(words.length + 1).fill(-1));
  const prefix = [0];
  weights.forEach((weight) => prefix.push(prefix[prefix.length - 1] + weight));
  costs[0][0] = 0;

  const rangeWeight = (start, end) => prefix[end] - prefix[start];
  for (let row = 1; row <= rowCount; row += 1) {
    for (let end = row; end <= words.length; end += 1) {
      for (let start = row - 1; start < end; start += 1) {
        if (!Number.isFinite(costs[row - 1][start])) continue;
        const difference = rangeWeight(start, end) - target;
        const cost = costs[row - 1][start] + difference * difference;
        if (cost < costs[row][end]) {
          costs[row][end] = cost;
          parents[row][end] = start;
        }
      }
    }
  }

  const rows = [];
  let end = words.length;
  for (let row = rowCount; row > 0; row -= 1) {
    const start = parents[row][end];
    rows.unshift(words.slice(start, end));
    end = start;
  }
  return rows;
}

export function cinemaRows(text, index) {
  const words = cinemaWords(text);
  if (!words.length) return [];
  const mode = cinemaMode(text, index);
  const characters = words.join("").length;
  let count;
  if (mode === "void") count = Math.min(2, words.length);
  else if (mode === "compact") count = Math.min(words.length, characters > 64 ? 4 : 3);
  else count = Math.min(words.length, characters <= 10 ? 2 : 4);
  if (mode === "hero" && words.length === 6 && count === 4) {
    return [[words[0]], [words[1]], words.slice(2, 4), words.slice(4, 6)].map((row) =>
      row.join(" "),
    );
  }
  return balanceRows(words, Math.max(1, count)).map((row) => row.join(" "));
}

/** Patrón 3/4 líneas: 1 → 4 → 8 → 11 → 15…, sin aleatoriedad al hacer seek. */
export function cinemaHasGlitch(index) {
  return index >= 0 && (index % 7 === 1 || index % 7 === 4);
}

/**
 * Ajusta una tipografía medida a 100 px. El marco ocupa 92–98 % y el bloque
 * nunca supera el 65 % del alto; scaleX solo cierra el encaje, no el layout.
 */
export function fitCinemaLayout({
  rowWidths,
  rowCount,
  width,
  height,
  baseFontPx = 36,
  mode = "hero",
}) {
  const base = Number.isFinite(Number(baseFontPx)) ? Math.max(12, Number(baseFontPx)) : 36;
  const targetPercent = mode === "hero" ? 0.96 : mode === "compact" ? 0.94 : 0.92;
  const safeWidth = Math.max(1, width || base * 18);
  const safeHeight = Math.max(1, height || base * 12);
  const availableWidth = safeWidth * targetPercent;
  const availableHeight = safeHeight * CINEMA_MAX_HEIGHT;
  const widest = Math.max(1, ...rowWidths);
  const rows = Math.max(1, rowCount);
  const widthFit = (availableWidth / widest) * 100;
  const heightFit = availableHeight / (rows * CINEMA_LINE_HEIGHT);
  const maxFont = base * (mode === "hero" ? 6 : mode === "compact" ? 4.2 : 1.8);
  const fontSize = Math.max(8, Math.min(widthFit, heightFit, maxFont));
  const naturalWidth = (widest * fontSize) / 100;
  const desiredScale = availableWidth / Math.max(1, naturalWidth);
  const maxScale = mode === "hero" ? 1.24 : mode === "compact" ? 1.08 : 1;
  const scaleX = Math.max(0.96, Math.min(maxScale, desiredScale));

  return {
    fontSize: Math.round(fontSize * 10) / 10,
    scaleX: Math.round(scaleX * 1000) / 1000,
    targetPercent,
    width: Math.round(availableWidth * 10) / 10,
    height: Math.round(rows * fontSize * CINEMA_LINE_HEIGHT * 10) / 10,
  };
}

/** Medida de emergencia para el primer render y para DOM sin tipografía. */
export function estimateCinemaRowWidth(row) {
  return [...row].reduce((width, character) => width + (character === " " ? 32 : 67), 0);
}
