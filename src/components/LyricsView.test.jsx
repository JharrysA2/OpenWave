import React from "react";
import { readFileSync, readdirSync } from "fs";
import { join } from "path";
import { render, screen, fireEvent, waitFor, act } from "@testing-library/react";
import { describe, it, expect, vi, beforeEach, afterEach } from "vitest";
import { SettingsProvider } from "../contexts/SettingsContext";
import { PerformanceProvider } from "../contexts/PerformanceContext";
import { SW_SETTINGS_KEY } from "../constants";
import { LyricsView } from "./LyricsView";
import { parseLrc } from "../utils/lrc";
import { setLyricsOverride, getLyricsOverride } from "../utils/lyricsOverrides";
import { COLORS, safeAccentText } from "../utils/theme";
import { expectOverlayGlassBudget, inlineBlurred } from "../test-utils";

// JSDOM no implementa scrollIntoView; los synced lyrics lo necesitan
Element.prototype.scrollIntoView = vi.fn();

// Test helper: wrap in SettingsProvider (component uses useSettings)

function renderWithSettings(component) {
  return render(<SettingsProvider>{component}</SettingsProvider>);
}

// Mocks

vi.mock("./MusicCover", () => ({
  MusicCover: ({ alt, style }) => <div data-testid="music-cover" aria-label={alt} style={style} />,
}));

vi.mock("../icons/Icons", () => ({
  Ic: {
    close: <span data-testid="icon-close">X</span>,
    mic: () => <span data-testid="icon-mic">🎤</span>,
    lock: (s) => <span data-testid="icon-lock">🔒</span>,
    unlock: (s) => <span data-testid="icon-unlock">🔓</span>,
    eye: (s) => <span data-testid="icon-eye">👁</span>,
    eyeSlash: (s) => <span data-testid="icon-eye-slash">🙈</span>,
  },
}));

const mockApiGet = vi.fn();
const mockApiPost = vi.fn();
vi.mock("../utils/api", () => ({
  api: {
    base: "http://127.0.0.1:8765",
    get: (...args) => mockApiGet(...args),
    post: (...args) => mockApiPost(...args),
  },
}));

// Helpers

function song(id, overrides = {}) {
  return {
    videoId: id,
    title: `Song ${id}`,
    artist: `Artist ${id}`,
    thumbnail: `https://example.com/${id}.jpg`,
    thumbnails: [{ url: `https://example.com/${id}.jpg`, width: 200, height: 200 }],
    duration: 180,
    ...overrides,
  };
}

const defaultProps = {
  song: song("1"),
  open: true,
  onClose: () => {},
  queue: [],
  playSong: () => {},
  onSeek: () => {},
  progressRef: { current: 0 },
  accentColor: "#a78bfa",
};

function renderLyrics(props = {}) {
  // Ref NUEVO en cada render: el objeto de `defaultProps` es compartido y un
  // test que hace clic en una línea escribe ahí (`progressRef.current = time`),
  // contaminando la línea activa de los tests siguientes.
  return renderWithSettings(
    <LyricsView {...defaultProps} progressRef={{ current: 0 }} {...props} />,
  );
}

// Tests

// Estado persistente limpio en CADA test: tanto la caché de letras
// persistidas (sw_lyrics_cache_v1, nueva) como los overrides y ajustes no
// deben filtrarse de un test a otro.
beforeEach(() => {
  localStorage.clear();
});

describe("LyricsView", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mockApiGet.mockImplementation((path) => {
      if (path.startsWith("/lyrics/")) {
        return Promise.resolve({ lyrics: null, source: "test" });
      }
      if (path.startsWith("/queue/")) {
        return Promise.resolve({ tracks: [] });
      }
      return Promise.resolve({});
    });
  });

  // Render null

  it("should return null when open is false", () => {
    const { container } = renderLyrics({ open: false });
    expect(container.innerHTML).toBe("");
  });

  it("should return null when song is null", () => {
    const { container } = renderLyrics({ song: null });
    expect(container.innerHTML).toBe("");
  });

  // Header / song info

  it("should render the song title and artist", () => {
    renderLyrics();
    expect(screen.getByText("Song 1")).toBeInTheDocument();
    expect(screen.getByText("Artist 1")).toBeInTheDocument();
  });

  // Close button

  it("should render a close button", () => {
    renderLyrics();
    const closeBtn = screen.getByTitle("Cerrar letras");
    expect(closeBtn).toBeInTheDocument();
  });

  it("should call onClose when close button is clicked", () => {
    const onClose = vi.fn();
    renderLyrics({ onClose });
    fireEvent.click(screen.getByTitle("Cerrar letras"));
    expect(onClose).toHaveBeenCalledOnce();
  });

  // Queue

  it("should render songs in the queue", () => {
    const queue = [song("q1"), song("q2")];
    renderLyrics({ queue });
    expect(screen.getByText("Song q1")).toBeInTheDocument();
    expect(screen.getByText("Song q2")).toBeInTheDocument();
    expect(screen.getByText("Artist q1")).toBeInTheDocument();
    expect(screen.getByText("Artist q2")).toBeInTheDocument();
  });

  it("should call playSong(fromQueue) + setQueueIndex when a queue song is clicked", () => {
    const playSong = vi.fn();
    const setQueueIndex = vi.fn();
    const queue = [song("q1")];
    renderLyrics({ queue, playSong, setQueueIndex });
    fireEvent.click(screen.getByText("Song q1"));
    // Panel de cola: fromQueue=true para NO reconstruir la radio, y el
    // índice lo pone el wrapper (setQueueIndex con la posición viva)
    expect(playSong).toHaveBeenCalledWith(expect.objectContaining({ videoId: "q1" }), 0, true);
    expect(setQueueIndex).toHaveBeenCalledWith(0);
  });

  it("should show current song highlighted in queue with queueIndex", () => {
    const queue = [song("q1"), song("q2"), song("q3")];
    renderLyrics({ queue, queueIndex: 1 });
    expect(screen.getByText("Song q1")).toBeInTheDocument();
    expect(screen.getByText("Song q2")).toBeInTheDocument();
    expect(screen.getByText("Song q3")).toBeInTheDocument();
  });

  // Lyric states

  it("should show loading state while fetching lyrics", async () => {
    mockApiGet.mockImplementation((path) => {
      if (path.startsWith("/lyrics/")) {
        return new Promise(() => {});
      }
      return Promise.resolve({ tracks: [] });
    });
    renderLyrics();
    await waitFor(() => {
      // Skeleton loading is shown instead of text
      expect(document.querySelector(".skeleton")).toBeInTheDocument();
    });
  });

  it("should show empty lyrics message when no lyrics found", async () => {
    renderLyrics();
    await waitFor(() => {
      expect(screen.getByText("Letras no encontradas para esta canción")).toBeInTheDocument();
    });
    // El icono del micrófono se pinta de verdad (Ic.mic es una función).
    expect(screen.getByTestId("icon-mic")).toBeInTheDocument();
  });

  it("should show plain text lyrics when lyrics have no time tags", async () => {
    const lyricsLines = ["This is line one", "This is line two", "This is line three"];
    mockApiGet.mockImplementation((path) => {
      if (path.startsWith("/lyrics/")) {
        return Promise.resolve({ lyrics: lyricsLines, source: "lrcLib" });
      }
      if (path.startsWith("/queue/")) {
        return Promise.resolve({ tracks: [] });
      }
      return Promise.resolve({});
    });
    renderLyrics();
    await waitFor(() => {
      expect(screen.getByText("This is line one")).toBeInTheDocument();
    });
    expect(screen.getByText("This is line two")).toBeInTheDocument();
    expect(screen.getByText("This is line three")).toBeInTheDocument();
  });

  it("should parse synced .lrc lyrics and display them", async () => {
    const lrcLines = ["[00:01.00]Line one", "[00:05.00]Line two", "[00:10.00]Line three"];
    mockApiGet.mockImplementation((path) => {
      if (path.startsWith("/lyrics/")) {
        return Promise.resolve({ lyrics: lrcLines, source: "lrcLib" });
      }
      if (path.startsWith("/queue/")) {
        return Promise.resolve({ tracks: [] });
      }
      return Promise.resolve({});
    });
    renderLyrics();
    await waitFor(() => {
      expect(screen.getByText("Line one")).toBeInTheDocument();
    });
    expect(screen.getByText("Line two")).toBeInTheDocument();
    expect(screen.getByText("Line three")).toBeInTheDocument();
  });

  it("should show lyrics source in footer", async () => {
    mockApiGet.mockImplementation((path) => {
      if (path.startsWith("/lyrics/")) {
        return Promise.resolve({ lyrics: ["Test lyric"], source: "lrcLib" });
      }
      if (path.startsWith("/queue/")) {
        return Promise.resolve({ tracks: [] });
      }
      return Promise.resolve({});
    });
    renderLyrics();
    await waitFor(() => {
      expect(screen.getByText(/Letras vía lrcLib/)).toBeInTheDocument();
    });
  });

  it("should handle API error gracefully", async () => {
    mockApiGet.mockImplementation((path) => {
      if (path.startsWith("/queue/")) {
        return Promise.resolve({ tracks: [] });
      }
      return Promise.reject(new Error("Network error"));
    });
    renderLyrics();
    // Un fallo real NO se muestra como "Letras no encontradas": lleva su
    // propio estado con el código reportable + Recargar.
    await waitFor(() => {
      expect(screen.getByTestId("status-state")).toBeInTheDocument();
    });
    expect(screen.getByTestId("error-code")).toHaveTextContent("E-CNX-01");
    expect(screen.getByText(/Reintentar/)).toBeInTheDocument();
    expect(screen.queryByText("Letras no encontradas para esta canción")).not.toBeInTheDocument();
  });

  // Queue (la cola viene del prop, no de API en LyricsView)

  it("should render queue songs passed as prop", () => {
    const queue = [
      { videoId: "q1", title: "Queue 1", artist: "Art 1", thumbnails: [], duration: 200 },
      { videoId: "q2", title: "Queue 2", artist: "Art 2", thumbnails: [], duration: 200 },
    ];
    renderLyrics({ queue });
    expect(screen.getByText("Queue 1")).toBeInTheDocument();
    expect(screen.getByText("Queue 2")).toBeInTheDocument();
  });

  it("should call playSong(fromQueue) when a queue song is clicked (via queueIndex)", () => {
    const playSong = vi.fn();
    const setQueueIndex = vi.fn();
    const queue = [song("q1"), song("q2")];
    renderLyrics({ queue, queueIndex: 0, playSong, setQueueIndex });
    fireEvent.click(screen.getByText("Song q2"));
    expect(playSong).toHaveBeenCalledWith(expect.objectContaining({ videoId: "q2" }), 0, true);
    expect(setQueueIndex).toHaveBeenCalledWith(1);
  });

  // Empty state

  it("should show empty queue message when queue is empty", async () => {
    renderLyrics({ queue: [] });
    await waitFor(() => {
      expect(screen.getByText("Sin canciones en cola")).toBeInTheDocument();
    });
  });

  it("should call onSeek when a synced lyric line with timestamps is clicked", async () => {
    const onSeek = vi.fn();
    const lrcLines = ["[00:01.00]Line one", "[00:05.00]Line two"];
    mockApiGet.mockImplementation((path) => {
      if (path.startsWith("/lyrics/")) {
        return Promise.resolve({ lyrics: lrcLines, source: "lrcLib" });
      }
      if (path.startsWith("/queue/")) {
        return Promise.resolve({ tracks: [] });
      }
      return Promise.resolve({});
    });
    renderLyrics({ onSeek });
    await waitFor(() => {
      expect(screen.getByText("Line one")).toBeInTheDocument();
    });
    fireEvent.click(screen.getByText("Line one"));
    expect(onSeek).toHaveBeenCalledWith(expect.any(Number));
  });

  it("should not allow text selection when dragging over synced lyrics", () => {
    // Bug: mantener el clic y arrastrar sobre las letras marcaba el texto
    // con subrayado azul → el panel de letras es user-select: none.
    renderLyrics();
    expect(screen.getByTestId("lyrics-scroll").style.userSelect).toBe("none");
  });

  // Edge cases

  it("should handle songs without thumbnails", () => {
    const noThumbSong = song("1", { thumbnails: undefined, thumbnail: undefined });
    renderLyrics({ song: noThumbSong });
    expect(screen.getByText("Song 1")).toBeInTheDocument();
  });

  it("should handle songs without duration in queue", () => {
    const queue = [song("q1", { duration: 0 })];
    renderLyrics({ queue });
    expect(screen.getByText("Song q1")).toBeInTheDocument();
  });

  it("should render MusicCover components", () => {
    renderLyrics();
    const covers = screen.getAllByTestId("music-cover");
    expect(covers.length).toBeGreaterThan(0);
  });

  // Estado inicial (antes del primer timestamp)

  it("keeps the first lines visible before the first timestamp is reached", async () => {
    const lyricsLines = ["[00:05.00]Line one", "[00:10.00]Line two"];
    mockApiGet.mockImplementation((path) => {
      if (path.startsWith("/lyrics/")) {
        return Promise.resolve({ lyrics: lyricsLines, source: "lrcLib" });
      }
      if (path.startsWith("/queue/")) {
        return Promise.resolve({ tracks: [] });
      }
      return Promise.resolve({});
    });
    renderLyrics({ progressRef: { current: 0 } });
    await waitFor(() => {
      expect(screen.getByText("Line one")).toBeInTheDocument();
    });
    // currentLine === -1 → las primeras líneas tienen opacidad por distancia (0.64).
    const row = document.querySelector('[data-testid="lyric-line-0"]');
    expect(row).not.toBeNull();
    expect(row.style.opacity).toBe("0.64");
  });

  // Karaoke: resaltado palabra por palabra

  it("highlights words progressively with karaoke timing", async () => {
    const lrcLines = ["[00:01.00]Hello beautiful world", "[00:30.00]Second line"];
    mockApiGet.mockImplementation((path) => {
      if (path.startsWith("/lyrics/")) {
        return Promise.resolve({ lyrics: lrcLines, source: "lrcLib" });
      }
      if (path.startsWith("/queue/")) {
        return Promise.resolve({ tracks: [] });
      }
      return Promise.resolve({});
    });
    const progressRef = { current: 1.5 };
    renderLyrics({ progressRef });
    const row = await screen.findByTestId("lyric-line-0");
    expect(row).not.toBeNull();

    // El color iluminado es el primario; el no-iluminado es el terciario.
    // jsdom normaliza `style.color`, así que normalizamos el esperado igual.
    const unlitColor = (() => {
      const el = document.createElement("span");
      el.style.color = COLORS.textTertiary;
      return el.style.color;
    })();
    const litCount = () =>
      Array.from(row.querySelectorAll("span")).filter(
        (s) => s.style.color && s.style.color !== unlitColor,
      ).length;

    // Esperar a que la línea 0 quede ACTIVA (el karaoke solo corre en la activa)
    // El reloj es rAF: frame-preciso, así que basta con esperar unos frames.
    await waitFor(() => expect(row.style.opacity).toBe("1"), { timeout: 3000 });
    await waitFor(() => expect(litCount()).toBeGreaterThan(0), { timeout: 3000 });
    const earlyCount = litCount();

    // Avanzar dentro de la línea → más palabras iluminadas
    act(() => {
      progressRef.current = 20;
    });
    await waitFor(
      () => {
        expect(litCount()).toBeGreaterThan(earlyCount);
      },
      { timeout: 3000 },
    );
  });

  it("las palabras iluminadas llevan fade de color y peso, sin sombra", async () => {
    // Medido 2026-10-03: la transición de text-shadow re-rasterizaba el
    // doble glow en cada frame por palabra (pareja K: −10,7 pts quitando
    // la sombra; el radio de32px, −4 pts solo — PD/PE), PERO el snap total
    // rompió la suavidad palabra a palabra. Sonda J: el fade de color
    // costó ~0 pts (19,9% vs 20,0% de control pareado) → se restaura
    // color .5s + font-weight .15s (el peso sí toca layout: acortar la
    // transición recorta los re-layout por palabra sin escalonar nada) y
    // se mantiene fuera la sombra.
    const lrcLines = ["[00:01.00]Hello beautiful world"];
    mockApiGet.mockImplementation((path) => {
      if (path.startsWith("/lyrics/")) {
        return Promise.resolve({ lyrics: lrcLines, source: "lrcLib" });
      }
      if (path.startsWith("/queue/")) {
        return Promise.resolve({ tracks: [] });
      }
      return Promise.resolve({});
    });
    const progressRef = { current: 1.5 };
    renderLyrics({ progressRef });
    const row = await screen.findByTestId("lyric-line-0");
    const unlitColor = (() => {
      const el = document.createElement("span");
      el.style.color = COLORS.textTertiary;
      return el.style.color;
    })();
    await waitFor(() => expect(row.style.opacity).toBe("1"), { timeout: 3000 });
    await waitFor(
      () =>
        Array.from(row.querySelectorAll("span")).some(
          (s) => s.style.color && s.style.color !== unlitColor,
        ),
      { timeout: 3000 },
    );
    const spans = Array.from(row.querySelectorAll("span")).filter((s) =>
      s.style.transition.includes("color .5s"),
    );
    expect(spans.length).toBeGreaterThan(2);
    spans.forEach((s) => {
      expect(s.style.transition).toContain("color .5s");
      expect(s.style.transition).toContain("font-weight .15s");
      // Nada escalonado: `steps()` en el peso se veía a tirones (probado y
      // descartado) — la iluminación palabra a palabra debe ser continua.
      expect(s.style.transition).not.toContain("steps(");
      expect(s.style.transition).not.toContain("text-shadow");
    });
    const lit = spans.find((s) => s.style.color && s.style.color !== unlitColor);
    expect(lit).toBeTruthy();
    expect(lit.style.textShadow).toBe("");
    // Un solo escalón de peso: DM Sans se declara 400–700, así que el 900 de
    // la palabra activa se recortaba a 700 (glifos idénticos) pero su
    // interpolación 700↔900 seguía marcando la línea como sucia al apagarse
    // la palabra anterior. Ningún span pide 900 ya.
    spans.forEach((s) => expect(s.style.fontWeight).not.toBe("900"));
  });

  it("el scroller de letras es capa propia para el glide del auto-scroll", async () => {
    // `scrollIntoView` suave al cambiar de línea medía ~9 pts por pico sin
    // capa: cada fotograma del desplazamiento re-rasterizaba el texto que se
    // movía. `will-change: scroll-position` deja que el compositor desplace
    // la capa ya rasterizada (mismo aspecto, sin repintar durante el glide).
    const lrcLines = ["[00:01.00]Hello beautiful world"];
    mockApiGet.mockImplementation((path) => {
      if (path.startsWith("/lyrics/")) {
        return Promise.resolve({ lyrics: lrcLines, source: "lrcLib" });
      }
      if (path.startsWith("/queue/")) {
        return Promise.resolve({ tracks: [] });
      }
      return Promise.resolve({});
    });
    renderLyrics({ progressRef: { current: 1.5 } });
    await screen.findByTestId("lyric-line-0");
    const scroller = screen.getByTestId("lyrics-scroll");
    expect(scroller.style.willChange).toBe("scroll-position");
  });

  it("el zoom de la línea activa se acorta (no se escalona) y el lente cuantiza el tamaño", async () => {
    // Interpolar `font-size` re-formaba los glifos y re-layout de toda el área
    // visible en cada frame del cambio de línea (~40 por cambio, justo cuando
    // se reposicionan las vecinas): es el pico del karaoke con vídeo detrás.
    // Se acorta la transición a .3 s —movimiento continuo, la mitad de frames—
    // y el lente queda en tres escalones, así que cada cambio de línea toca el
    // tamaño de menos líneas. `steps()` se probó y se descartó: repartía el
    // trabajo en 8 saltos y el crecimiento se veía a tirones.
    const lrcLines = [
      "[00:01.00]Linea uno",
      "[00:02.00]Linea dos",
      "[00:03.00]Linea tres",
      "[00:04.00]Linea cuatro",
      "[00:05.00]Linea cinco",
      "[00:06.00]Linea seis",
    ];
    mockApiGet.mockImplementation((path) => {
      if (path.startsWith("/lyrics/")) {
        return Promise.resolve({ lyrics: lrcLines, source: "lrcLib" });
      }
      if (path.startsWith("/queue/")) {
        return Promise.resolve({ tracks: [] });
      }
      return Promise.resolve({});
    });
    // t=2.5 → línea activa = índice 1 (empieza en 00:02.00)
    renderLyrics({ progressRef: { current: 2.5 } });
    const active = await screen.findByTestId("lyric-line-1");
    await waitFor(() => expect(active.style.opacity).toBe("1"), { timeout: 3000 });

    expect(active.style.transition).toContain("font-size .3s cubic-bezier");
    expect(active.style.transition).toContain("transform .65s");
    expect(active.style.transition).not.toContain("steps(");

    const pxAt = (i) => parseFloat(screen.getByTestId(`lyric-line-${i}`).style.fontSize);
    // Escalón de la vecina (d=1, 0.96) por encima del resto (d≥2, 0.78)
    expect(pxAt(2)).toBeGreaterThan(pxAt(3));
    // Y todas las líneas a d≥2 comparten tamaño: un cambio de línea no las toca
    expect(new Set([3, 4, 5].map(pxAt)).size).toBe(1);
  });

  // Recargar letras nunca re-usa el cache viejo ni hace doble fetch

  it("reload forces a fresh fetch and never falls back to the stale cache", async () => {
    const cached = { lyrics: ["[00:01.00]Old version"], source: "cache" };
    const fresh = { lyrics: ["[00:01.00]New version"], source: "lrclib" };
    let fetchCount = 0;
    mockApiGet.mockImplementation((path) => {
      if (path.startsWith("/lyrics/")) {
        fetchCount += 1;
        return Promise.resolve(fresh);
      }
      if (path.startsWith("/queue/")) {
        return Promise.resolve({ tracks: [] });
      }
      return Promise.resolve({});
    });
    renderLyrics({ lyricsCacheRef: { current: { 1: cached } } });

    // Carga inicial: usa el cache → sin fetch
    await waitFor(() => {
      expect(screen.getByText("Old version")).toBeInTheDocument();
    });
    expect(fetchCount).toBe(0);

    // Abrir modal y recargar
    fireEvent.click(screen.getByTitle("Configuración de letras"));
    fireEvent.click(screen.getByText("Recargar letras"));

    // Muestra la versión fresca, NO la del cache
    await waitFor(() => {
      expect(screen.getByText("New version")).toBeInTheDocument();
    });
    // Un único fetch (sin doble request que dispare el rate-limit)
    expect(fetchCount).toBe(1);
  });
});

describe("parseLrc", () => {
  it("parses simple timestamps", () => {
    expect(parseLrc(["[00:01.00]Line one"])).toEqual([{ time: 1, text: "Line one" }]);
  });

  it("parses multiple timestamps per line into one entry each", () => {
    expect(parseLrc(["[00:10.50][01:20.00][03:00.00]Chorus"])).toEqual([
      { time: 10.5, text: "Chorus" },
      { time: 80, text: "Chorus" },
      { time: 180, text: "Chorus" },
    ]);
  });

  it("skips metadata tags and keeps only singable lines", () => {
    const lyrics = parseLrc([
      "[ti:Some Song]",
      "[ar:Some Artist]",
      "[by:Someone]",
      "[00:10.00]First",
      "[01:00.00]Second",
    ]);
    expect(lyrics).toEqual([
      { time: 10, text: "First" },
      { time: 60, text: "Second" },
    ]);
  });

  it("applies offset to subsequent lines", () => {
    // Offset en línea propia (formato estándar)
    const standalone = parseLrc(["[offset:+500]", "[00:10.00]First", "[00:20.00]Second"]);
    expect(standalone[0].time).toBeCloseTo(10.5);
    expect(standalone[1].time).toBeCloseTo(20.5);

    // Offset inline junto al timestamp (offset negativo)
    const inline = parseLrc(["[offset:-500][00:10.00]First"]);
    expect(inline[0].time).toBeCloseTo(9.5);
  });

  it("inherits the previous time for lines without timestamps", () => {
    expect(parseLrc(["[00:10.00]First", "plain continuation"])).toEqual([
      { time: 10, text: "First" },
      { time: 10, text: "plain continuation" },
    ]);
  });

  it("sorts output by time", () => {
    const lyrics = parseLrc(["[00:20.00]B", "[00:05.00]A"]);
    expect(lyrics.map((x) => x.text)).toEqual(["A", "B"]);
  });
});

describe("LyricsView auto-scroll latch", () => {
  afterEach(() => {
    vi.useRealTimers();
  });

  it("ignores its own programmatic scroll but honors manual scrolls", async () => {
    vi.useFakeTimers({
      toFake: [
        "setTimeout",
        "clearTimeout",
        "setInterval",
        "clearInterval",
        // El reloj de letras es rAF: hay que fakearlo para que
        // advanceTimersByTime() avance también los frames.
        "requestAnimationFrame",
        "cancelAnimationFrame",
        "Date",
        "performance",
      ],
    });
    const lrcLines = ["[00:01.00]Line one", "[00:10.00]Line two", "[00:15.00]Line three"];
    mockApiGet.mockImplementation((path) => {
      if (path.startsWith("/lyrics/")) {
        return Promise.resolve({ lyrics: lrcLines, source: "lrcLib" });
      }
      if (path.startsWith("/queue/")) {
        return Promise.resolve({ tracks: [] });
      }
      return Promise.resolve({});
    });
    const progressRef = { current: 3 };
    const { container } = renderLyrics({ progressRef });

    // Flush la cadena de promesas que resuelve el fetch de letras
    await act(async () => {
      await Promise.resolve();
      await Promise.resolve();
      await Promise.resolve();
    });

    const scrollBox = container.querySelector('[data-testid="lyrics-scroll"]');
    expect(scrollBox).not.toBeNull();
    const calls = () => Element.prototype.scrollIntoView.mock.calls.length;

    // La línea 0 queda activa en cuanto el reloj lee progressRef (3) → scroll
    // programático. (El reloj ya no es rAF: aplica al montar y después solo
    // despierta cuando toca cambiar algo, así que no hace falta avanzar
    // fotogramas para el primer centrado.)
    expect(document.querySelector('[data-testid="lyric-line-0"]').style.opacity).toBe("1");
    expect(calls()).toBe(1);

    // Scroll que dispararía el propio smooth scroll → ignorado por el latch
    act(() => {
      fireEvent.scroll(scrollBox);
    });

    // Siguiente línea: el auto-scroll sigue vivo y vuelve a centrar
    act(() => {
      progressRef.current = 12;
    });
    act(() => {
      vi.advanceTimersByTime(1000);
    });
    expect(document.querySelector('[data-testid="lyric-line-1"]').style.opacity).toBe("1");
    expect(calls()).toBe(2);

    // Fuera de la ventana del latch: un scroll MANUAL desactiva el auto-scroll
    act(() => {
      vi.advanceTimersByTime(3000);
    });
    act(() => {
      fireEvent.scroll(scrollBox);
    });

    // La línea cambia pero ya no se centra sola
    act(() => {
      progressRef.current = 18;
    });
    act(() => {
      vi.advanceTimersByTime(1000);
    });
    expect(document.querySelector('[data-testid="lyric-line-2"]').style.opacity).toBe("1");
    expect(calls()).toBe(2);

    // Tras el delay de reanudación, re-centra en la línea activa
    act(() => {
      vi.advanceTimersByTime(3000);
    });
    expect(calls()).toBe(3);
  });

  it("la banda central (30–70%) omite el scroll; fuera de banda centra con glide", async () => {
    // Medido 03/10 (sonda K): el glide en cada cambio de línea costaba
    // ~9 pts en cada pico de GPU (24–34 sin scroll vs 33–44 de control).
    // Con la banda, la línea activa en zona central no dispara scroll.
    vi.useFakeTimers({
      toFake: [
        "setTimeout",
        "clearTimeout",
        "setInterval",
        "clearInterval",
        "requestAnimationFrame",
        "cancelAnimationFrame",
        "Date",
        "performance",
      ],
    });
    const lrcLines = ["[00:01.00]Line one", "[00:10.00]Line two", "[00:15.00]Line three"];
    mockApiGet.mockImplementation((path) => {
      if (path.startsWith("/lyrics/")) {
        return Promise.resolve({ lyrics: lrcLines, source: "lrcLib" });
      }
      if (path.startsWith("/queue/")) {
        return Promise.resolve({ tracks: [] });
      }
      return Promise.resolve({});
    });
    const progressRef = { current: 3 };
    const { container } = renderLyrics({ progressRef });

    await act(async () => {
      await Promise.resolve();
      await Promise.resolve();
      await Promise.resolve();
    });

    const scrollBox = container.querySelector('[data-testid="lyrics-scroll"]');
    const calls = () => Element.prototype.scrollIntoView.mock.calls.length;
    Element.prototype.scrollIntoView.mockClear();

    // jsdom da rects a 0 (el guard cae a "centrar siempre"); hay que
    // simular un contenedor real para ejercitar la banda.
    scrollBox.getBoundingClientRect = () => ({
      top: 0,
      bottom: 400,
      height: 400,
      left: 0,
      right: 800,
      width: 800,
    });
    const line0 = document.querySelector('[data-testid="lyric-line-0"]');
    // Línea DENTRO de la banda (30–70% de 400 = 120–280) → sin scroll
    line0.getBoundingClientRect = () => ({
      top: 140,
      bottom: 200,
      height: 60,
      left: 0,
      right: 800,
      width: 800,
    });
    act(() => {
      vi.advanceTimersByTime(1000);
    });
    expect(line0.style.opacity).toBe("1");
    expect(calls()).toBe(0);

    // Línea FUERA de banda (bottom 360 > 280) → glide al centro
    const line1 = document.querySelector('[data-testid="lyric-line-1"]');
    line1.getBoundingClientRect = () => ({
      top: 300,
      bottom: 360,
      height: 60,
      left: 0,
      right: 800,
      width: 800,
    });
    act(() => {
      progressRef.current = 12;
    });
    act(() => {
      vi.advanceTimersByTime(1000);
    });
    expect(document.querySelector('[data-testid="lyric-line-1"]').style.opacity).toBe("1");
    expect(calls()).toBe(1);
  });
});

// ── Contraste: superficies con el acento de fondo (regresión portada blanca) ─

describe("LyricsView — contraste dinámico sobre acento", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mockApiGet.mockImplementation((path) => {
      if (path.startsWith("/lyrics/")) {
        return Promise.resolve({ lyrics: null, source: "test" });
      }
      if (path.startsWith("/queue/")) {
        return Promise.resolve({ tracks: [] });
      }
      return Promise.resolve({});
    });
  });

  function openSettingsPanel(rowText) {
    fireEvent.click(screen.getByTitle("Configuración de letras"));
    fireEvent.click(screen.getByText(rowText));
  }

  // jsdom normaliza los hex a rgb() al exponer style.color
  const rgbOf = (hex) => {
    const n = parseInt(hex.slice(1), 16);
    return `rgb(${(n >> 16) & 255}, ${(n >> 8) & 255}, ${n & 255})`;
  };

  it("el botón Buscar usa el acento legible, nunca blanco fijo", () => {
    renderLyrics();
    openSettingsPanel("Buscar letras");
    const btn = screen.getByText("Buscar").closest("button");
    expect(btn).toBeTruthy();
    expect(btn.style.background).toBe("rgba(255, 255, 255, 0.06)");
    expect(btn.style.color).toBe(rgbOf(safeAccentText(defaultProps.accentColor)));
    expect(btn.style.color).not.toBe("white");
  });

  it("el check de fuente seleccionada usa --neon-fg sobre el acento", () => {
    renderLyrics();
    openSettingsPanel("Fuente de letras");
    const checks = screen.getAllByText("✓");
    expect(checks.length).toBeGreaterThan(0);
    for (const check of checks) {
      expect(check.style.color).toBe("var(--neon-fg)");
    }
  });

  it("el knob del toggle Fallback encendido usa --neon-fg sobre el acento", () => {
    renderLyrics();
    openSettingsPanel("Fuente de letras");
    const label = screen.getByText("Fallback automático");
    const toggleBtn = label.parentElement.parentElement.querySelector("button");
    expect(toggleBtn).toBeTruthy();
    expect(toggleBtn.firstElementChild.style.background).toBe("var(--neon-fg)");
  });

  it("el botón Guardar cambios usa el acento legible, nunca blanco fijo", () => {
    renderLyrics();
    openSettingsPanel("Editar letras");
    const btn = screen.getByText("Guardar cambios").closest("button");
    expect(btn).toBeTruthy();
    expect(btn.style.background).toBe("rgba(255, 255, 255, 0.06)");
    expect(btn.style.color).toBe(rgbOf(safeAccentText(defaultProps.accentColor)));
    expect(btn.style.color).not.toBe("white");
  });

  it("el knob del toggle Karaoke (sección Apariencia) usa --neon-fg", () => {
    renderLyrics();
    fireEvent.click(screen.getByTitle("Configuración de letras"));
    fireEvent.click(screen.getByText("Apariencia"));
    const label = screen.getByText("Karaoke");
    const toggleBtn = label.parentElement.parentElement.querySelector("button");
    expect(toggleBtn).toBeTruthy();
    expect(toggleBtn.firstElementChild.style.background).toBe("var(--neon-fg)");
  });
});

describe("LyricsView — rendimiento del fondo", () => {
  it("la capa de fondo no lleva filter CSS ni capa propia en el compositor", () => {
    // 1) Sin `filter`: la cadena blur+saturate+brightness en vivo se
    //    re-ejecutaba en cada repintado (la causa del 70% con el vídeo
    //    apagado, §9.6). Va pre-difuminada en canvas.
    // 2) Sin `will-change`: con el filtro fuera, promocionar la capa solo
    //    añade una textura de pantalla completa que el compositor vuelve a
    //    mezclar cada fotograma (~8 MB a 1920×1047). Dentro de la capa raíz
    //    el fondo se redibuja únicamente en las teselas del texto (§9.7).
    const { container } = render(
      <SettingsProvider>
        <LyricsView {...defaultProps} />
      </SettingsProvider>,
    );
    const bg = container.querySelector('[data-testid="lyrics-bg"]');
    expect(bg).toBeTruthy();
    expect(bg.style.filter).toBe("");
    expect(bg.style.willChange).toBe("");
  });

  afterEach(() => {
    // Los stubs de Image/fetch del test de abajo no deben filtrarse.
    vi.unstubAllGlobals();
  });

  it("sin filtro de canvas operativo, la capa conserva el filter CSS blur(12px)", async () => {
    // WebKitGTK (Linux) acepta `ctx.filter` pero no lo aplica al rasterizar:
    // preblurUrlToDataUrl resuelve null y la capa vuelve a su respaldo CSS.
    // Si el respaldo no estuviera, la portada del fondo se vería NÍTIDA
    // (regresión del 24/10/2026 con «Vídeo de fondo» apagado).
    vi.stubGlobal(
      "fetch",
      vi.fn(async () => {
        throw new TypeError("sin red");
      }),
    );
    class FakeImage {
      set src(v) {
        this._src = v;
        queueMicrotask(() => this.onload && this.onload());
      }
      get src() {
        return this._src;
      }
    }
    vi.stubGlobal("Image", FakeImage);

    const { container } = renderLyrics();
    const bg = container.querySelector('[data-testid="lyrics-bg"]');
    expect(bg).toBeTruthy();
    await waitFor(() => expect(bg.style.filter).toContain("blur(12px)"));
  });

  it("«Girar el fondo» usa steps(720) y capa diagonal hypot(): continuo caro y360 se veía en pausas", () => {
    // Medido en vivo 2026-10-03 (Radeon 740M). La rotación CONTINUA
    // repinta la capa en cada vsync (+14–37 pts de GPU 3D). A/B pareado:
    // steps(720) 44,1% vs steps(360) 40,4%, pero el 1°/250 ms se VEÍA en
    // pausas («se mira que avanza en pausas») → se revierte a 720
    // (0,5°/125 ms, aceptado visualmente). El ahorro vuelve por la capa:
    // lado = hypot(100vw,100vh)×1.02 = diagonal mínima que cubre en todo
    // ángulo → 720@diagonal 38,9% < 40,4% del 360@150vmax (−39% píxeles;
    // hypot validado en el WebView2 real: offsetWidth=2246 a 1920×1079).
    // jump-none cierra el último paso en 360°=0° → bucle seamless.
    localStorage.setItem(
      SW_SETTINGS_KEY,
      JSON.stringify({
        perfMode: "balanced",
        perfModeMigrated: true,
        lyricsRotateBg: true,
      }),
    );
    const { container } = render(
      <SettingsProvider>
        <LyricsView {...defaultProps} />
      </SettingsProvider>,
    );
    const bg = container.querySelector('[data-testid="lyrics-bg"]');
    expect(bg).toBeTruthy();
    expect(bg.style.animation).toContain("sw-bg-spin");
    expect(bg.style.animationTimingFunction).toBe("steps(720, jump-none)");
    // jsdom re-serializa el calc() (p. ej. "calc(1.02 * hypot(…)"), así
    // que comprobamos los substrings esenciales en vez de la cadena literal.
    expect(bg.style.width).toContain("hypot");
    expect(bg.style.height).toContain("hypot");
    expect(bg.style.width).toContain("1.02");
    localStorage.clear();
  });
});

describe("LyricsView — app-sleep (≥15 s con la ventana oculta)", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    // Promesa que nunca se resuelve: evita setState de LyricsView fuera de
    // act() al cerrar el test (la letra no interesa aquí, solo la capa bg).
    mockApiGet.mockImplementation(() => new Promise(() => {}));
    // perfMode equilibrado explícito: sin GPU en jsdom el modo «auto»
    // resolvería a sólido y la capa de fondo no montaría (gate !solidOn).
    localStorage.setItem(
      SW_SETTINGS_KEY,
      JSON.stringify({ perfMode: "balanced", perfModeMigrated: true }),
    );
  });

  afterEach(() => {
    vi.useRealTimers();
    delete document.visibilityState;
    localStorage.clear();
  });

  it("desmonta la capa de fondo al dormirse (libera textura) y la remonta al despertar", async () => {
    vi.useFakeTimers();
    Object.defineProperty(document, "visibilityState", {
      configurable: true,
      get: () => "hidden",
    });

    const { container } = render(
      <SettingsProvider>
        <PerformanceProvider>
          <LyricsView {...defaultProps} />
        </PerformanceProvider>
      </SettingsProvider>,
    );
    const bg = () => container.querySelector('[data-testid="lyrics-bg"]');

    // t=0 oculta → congelado (app-hidden) pero la textura aún montada
    expect(document.documentElement.className).toContain("app-hidden");
    expect(document.documentElement.className).not.toContain("app-sleep");
    expect(bg()).toBeTruthy();

    // t=15 s → app-sleep: la capa 150vmax se descarga
    act(() => {
      vi.advanceTimersByTime(15000);
    });
    expect(document.documentElement.className).toContain("app-sleep");
    expect(bg()).toBeNull();

    // Restaurar → todo vuelve a la normalidad al instante
    Object.defineProperty(document, "visibilityState", {
      configurable: true,
      get: () => "visible",
    });
    await act(async () => {
      document.dispatchEvent(new Event("visibilitychange"));
    });
    expect(document.documentElement.className).not.toContain("app-sleep");
    expect(document.documentElement.className).not.toContain("app-hidden");
    expect(bg()).toBeTruthy();
  });
});

// Regresión: la letra elegida (Buscar/Editar) debe sobrevivir al cierre
//  El overlay de letras se DESMONTA al cerrarlo, así que el estado local se
//  pierde: la elección vive en localStorage (sw_lyrics_overrides_v1).

describe("LyricsView — letras elegidas persisten al salir de la pantalla", () => {
  const OVERRIDES_KEY = "sw_lyrics_overrides_v1";

  beforeEach(() => {
    vi.clearAllMocks();
    localStorage.clear();
    mockApiGet.mockImplementation((path) => {
      if (path.startsWith("/lyrics/")) {
        return Promise.resolve({ lyrics: null, source: "test" });
      }
      if (path.startsWith("/queue/")) {
        return Promise.resolve({ tracks: [] });
      }
      return Promise.resolve({});
    });
  });

  afterEach(() => {
    localStorage.clear();
  });

  it("la letra aplicada desde «Buscar letras» sigue al salir y volver a entrar", async () => {
    mockApiGet.mockImplementation((path) => {
      if (path.startsWith("/lyrics/search")) {
        return Promise.resolve({
          results: [
            {
              title: "Otro nombre",
              artist: "Otro artista",
              source: "LRCLib",
              synced: false,
              text: "Letra encontrada con otro nombre",
            },
          ],
        });
      }
      if (path.startsWith("/lyrics/")) {
        return Promise.resolve({ lyrics: null, source: "test" });
      }
      if (path.startsWith("/queue/")) {
        return Promise.resolve({ tracks: [] });
      }
      return Promise.resolve({});
    });

    const lyricsCacheRef = {
      current: { 1: { lyrics: ["Letra original automática"], source: "auto" } },
    };

    // 1) Abrir letras: se muestra la letra original
    const first = renderLyrics({ lyricsCacheRef });
    await waitFor(() => {
      expect(screen.getByText("Letra original automática")).toBeInTheDocument();
    });

    // 2) Buscar con OTRO nombre y elegir un resultado
    fireEvent.click(screen.getByTitle("Configuración de letras"));
    fireEvent.click(screen.getByText("Buscar letras"));
    fireEvent.change(screen.getByPlaceholderText("Título de la canción"), {
      target: { value: "Otro nombre" },
    });
    fireEvent.change(screen.getByPlaceholderText("Artista"), {
      target: { value: "Otro artista" },
    });
    fireEvent.click(screen.getByText("Buscar").closest("button"));

    await waitFor(() => {
      expect(screen.getByText("Otro nombre")).toBeInTheDocument();
    });
    fireEvent.click(screen.getByText("Otro nombre"));

    await waitFor(() => {
      expect(screen.getByText("Letra encontrada con otro nombre")).toBeInTheDocument();
    });

    // Quedó persistida en localStorage, lista para el próximo montaje
    const stored = JSON.parse(localStorage.getItem(OVERRIDES_KEY));
    expect(stored["1"].source).toBe("LRCLib");
    expect(getLyricsOverride("1").lines).toEqual(["Letra encontrada con otro nombre"]);

    // 3) Salir de la pantalla de letras (desmonta el overlay)…
    first.unmount();

    // 4) …y volver a entrar: la letra buscada gana sobre la original
    renderLyrics({ lyricsCacheRef });
    await waitFor(() => {
      expect(screen.getByText("Letra encontrada con otro nombre")).toBeInTheDocument();
    });
    expect(screen.queryByText("Letra original automática")).not.toBeInTheDocument();
  });

  it("la letra editada manualmente sigue al salir y volver a entrar", async () => {
    const lyricsCacheRef = {
      current: { 1: { lyrics: ["Letra original automática"], source: "auto" } },
    };

    const first = renderLyrics({ lyricsCacheRef });
    await waitFor(() => {
      expect(screen.getByText("Letra original automática")).toBeInTheDocument();
    });

    fireEvent.click(screen.getByTitle("Configuración de letras"));
    fireEvent.click(screen.getByText("Editar letras"));
    const textarea = first.container.querySelector("textarea");
    expect(textarea).toBeTruthy();
    fireEvent.change(textarea, { target: { value: "Letra editada a mano" } });
    fireEvent.click(screen.getByText("Guardar cambios"));

    await waitFor(() => {
      expect(screen.getByText("Letra editada a mano")).toBeInTheDocument();
    });
    expect(getLyricsOverride("1").source).toBe("editado");

    // Cerrar y reabrir: la edición no se pierde
    first.unmount();
    renderLyrics({ lyricsCacheRef });
    await waitFor(() => {
      expect(screen.getByText("Letra editada a mano")).toBeInTheDocument();
    });
    expect(screen.queryByText("Letra original automática")).not.toBeInTheDocument();
  });

  it("«Recargar letras» descarta la letra elegida y trae la automática fresca", async () => {
    setLyricsOverride("1", { lines: ["Letra elegida por el usuario"], source: "LRCLib" });

    let lyricFetches = 0;
    mockApiGet.mockImplementation((path) => {
      if (path.startsWith("/lyrics/")) {
        lyricFetches += 1;
        return Promise.resolve({ lyrics: ["Letra automática fresca"], source: "lrclib" });
      }
      if (path.startsWith("/queue/")) {
        return Promise.resolve({ tracks: [] });
      }
      return Promise.resolve({});
    });

    const lyricsCacheRef = {
      current: { 1: { lyrics: ["Letra original automática"], source: "auto" } },
    };

    // El override tiene prioridad sobre el cache → sin fetch
    const first = renderLyrics({ lyricsCacheRef });
    await waitFor(() => {
      expect(screen.getByText("Letra elegida por el usuario")).toBeInTheDocument();
    });
    expect(lyricFetches).toBe(0);

    // Recargar = volver a la fuente automática
    fireEvent.click(screen.getByTitle("Configuración de letras"));
    fireEvent.click(screen.getByText("Recargar letras"));

    await waitFor(() => {
      expect(screen.getByText("Letra automática fresca")).toBeInTheDocument();
    });
    expect(lyricFetches).toBe(1);
    expect(getLyricsOverride("1")).toBeNull();

    // Reabrir: debe quedar la fresca (no la elegida, no la vieja del cache)
    first.unmount();
    renderLyrics({ lyricsCacheRef });
    await waitFor(() => {
      expect(screen.getByText("Letra automática fresca")).toBeInTheDocument();
    });
    expect(screen.queryByText("Letra elegida por el usuario")).not.toBeInTheDocument();
    expect(lyricFetches).toBe(1);
  });
});

// Regresión: presupuesto de GPU de los overlays de letras. Un modal subía la
// iGPU del 33 % al 76 % por los blur apilados repintándose detrás; con
// `overlay-open` congelando el fondo basta el cristal de modal `blur(40px)`.
// Reglas en docs/PERFORMANCE.md §7 y expectOverlayGlassBudget.

describe("LyricsView — presupuesto de glass en sus modales", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mockApiGet.mockImplementation(() => Promise.resolve({}));
    document.documentElement.classList.remove("overlay-open");
  });

  it("«Buscar letras»: presupuesto de glass (cristal 40px en la hoja) y overlay-open", () => {
    const view = renderLyrics();

    fireEvent.click(screen.getByTitle("Configuración de letras"));
    fireEvent.click(screen.getByText("Buscar letras"));

    // Scrim y capa sin blur; difuminan solo las superficies de cristal
    // (hoja de búsqueda + panel de configuración), con el cristal de modal
    expectOverlayGlassBudget();
    const blurs = inlineBlurred().map((el) => el.style.backdropFilter);
    expect(blurs.length).toBeGreaterThan(0);
    for (const b of blurs) expect(b).toBe("blur(40px)"); // presupuesto: cristal de modal
    expect(document.body.innerHTML).not.toContain("blur(8px)"); // ni el del scrim
    expect(document.body.innerHTML).not.toContain("blur(10px)");

    // Con el modal montado se pausan las animaciones infinitas de detrás
    expect(document.documentElement.classList.contains("overlay-open")).toBe(true);
    view.unmount();
    expect(document.documentElement.classList.contains("overlay-open")).toBe(false);
  });

  it("los resultados de búsqueda no crean su propia capa blur", async () => {
    mockApiGet.mockImplementation((path) => {
      if (path.startsWith("/lyrics/search")) {
        return Promise.resolve({
          results: [
            {
              title: "Otro nombre",
              artist: "Otro artista",
              source: "LRCLib",
              synced: false,
              text: "Letra encontrada",
            },
          ],
        });
      }
      return Promise.resolve({ lyrics: null, source: "test" });
    });

    renderLyrics();

    fireEvent.click(screen.getByTitle("Configuración de letras"));
    fireEvent.click(screen.getByText("Buscar letras"));
    fireEvent.change(screen.getByPlaceholderText("Título de la canción"), {
      target: { value: "Otro nombre" },
    });
    fireEvent.change(screen.getByPlaceholderText("Artista"), {
      target: { value: "Otro artista" },
    });
    fireEvent.click(screen.getByText("Buscar").closest("button"));

    await waitFor(() => {
      expect(screen.getByText("Otro nombre")).toBeInTheDocument();
    });

    // Cada resultado apilaba blur(10px) sobre el de la hoja (N blurs encadenados)
    const result = screen.getByText("Otro nombre").closest("button");
    expect(result).toBeTruthy();
    expect(result.style.backdropFilter ?? "").toBe("");
    expectOverlayGlassBudget();
  });
});

// Regresión: reloj de karaoke congelado bajo un overlay
//  Con un modal a pantalla completa las letras quedan DETRÁS del scrim:
//  seguir haciendo setState de línea/palabra repintaba un fondo invisible y
//  re-ejecutaba los backdrop-filter de detrás en cada frame (iGPU). Lo
//  congela `useOverlayActive` (hooks/useOverlayLayer.js) — mismo patrón que
//  `visible` al ocultar la ventana: al cerrar, el primer tick recalcula.

describe("LyricsView — reloj de karaoke con overlay", () => {
  afterEach(() => {
    vi.useRealTimers();
    document.documentElement.classList.remove("overlay-open");
  });

  it("se detiene bajo el modal «Buscar letras» y retoma al cerrarlo", async () => {
    vi.useFakeTimers({
      toFake: [
        "setTimeout",
        "clearTimeout",
        "setInterval",
        "clearInterval",
        "requestAnimationFrame",
        "cancelAnimationFrame",
        "Date",
        "performance",
      ],
    });
    const lrcLines = ["[00:01.00]Line one", "[00:10.00]Line two", "[00:15.00]Line three"];
    mockApiGet.mockImplementation((path) => {
      if (path.startsWith("/lyrics/")) {
        return Promise.resolve({ lyrics: lrcLines, source: "lrcLib" });
      }
      if (path.startsWith("/queue/")) {
        return Promise.resolve({ tracks: [] });
      }
      return Promise.resolve({});
    });
    Element.prototype.scrollIntoView.mockClear();

    const progressRef = { current: 3 };
    renderLyrics({ progressRef });

    // Flush la cadena de promesas que resuelve el fetch de letras
    await act(async () => {
      await Promise.resolve();
      await Promise.resolve();
      await Promise.resolve();
    });

    const calls = () => Element.prototype.scrollIntoView.mock.calls.length;
    const frozen = () => document.documentElement.classList.contains("overlay-open");

    // Línea 0 activa → auto-scroll programático
    act(() => {
      vi.advanceTimersByTime(1000);
    });
    expect(calls()).toBe(1);

    // Panel de Ajustes (320px, NO tapa las letras) → el reloj sigue vivo
    fireEvent.click(screen.getByTitle("Configuración de letras"));
    expect(frozen()).toBe(false);
    act(() => {
      progressRef.current = 11;
    });
    act(() => {
      vi.advanceTimersByTime(1000);
    });
    expect(document.querySelector('[data-testid="lyric-line-1"]').style.opacity).toBe("1");
    expect(calls()).toBe(2);

    // Modal «Buscar letras»: overlay a pantalla completa → reloj congelado
    fireEvent.click(screen.getByText("Buscar letras"));
    expect(frozen()).toBe(true);
    act(() => {
      progressRef.current = 16;
    });
    act(() => {
      vi.advanceTimersByTime(2000);
    });
    // La canción avanzó detrás del scrim, pero nada repinta: ni scroll ni
    // cambio de línea (los dos forzarían un repaint de la iGPU)
    expect(calls()).toBe(2);
    expect(document.querySelector('[data-testid="lyric-line-2"]').style.opacity).not.toBe("1");

    // Cerrar el modal → el reloj se re-programa y recalcula desde progressRef
    fireEvent.keyDown(document, { key: "Escape" });
    expect(frozen()).toBe(false);
    act(() => {
      vi.advanceTimersByTime(100);
    });
    expect(document.querySelector('[data-testid="lyric-line-2"]').style.opacity).toBe("1");
    expect(calls()).toBe(3);
  });
});

// ESC = atrás (pila de overlays: primero lo de arriba)

describe("LyricsView — ESC = atrás", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mockApiGet.mockImplementation((path) => {
      if (path.startsWith("/lyrics/")) return Promise.resolve({ lyrics: null, source: "test" });
      if (path.startsWith("/queue/")) return Promise.resolve({ tracks: [] });
      return Promise.resolve({});
    });
  });

  it("ESC cierra primero el popover de configuración y después la pantalla", () => {
    const onClose = vi.fn();
    renderLyrics({ onClose });
    fireEvent.click(screen.getByTitle("Configuración de letras"));
    expect(screen.getByText("Buscar letras")).toBeInTheDocument(); // popover abierto

    // 1ª ESC → solo el popover (la pantalla de letras no se va por detrás)
    fireEvent.keyDown(window, { key: "Escape" });
    expect(screen.queryByText("Buscar letras")).not.toBeInTheDocument();
    expect(onClose).not.toHaveBeenCalled();

    // 2ª ESC → la pantalla de letras
    fireEvent.keyDown(window, { key: "Escape" });
    expect(onClose).toHaveBeenCalledTimes(1);
  });
});

//  CSP con nonce de Tauri: las keyframes SOLO pueden vivir en index.html.
//  Con un nonce presente, 'unsafe-inline' queda anulado y un <style> creado
//  en runtime se bloquea sin error visible en la UI. Regresión real:
//  sw-bg-spin vivía en un <style> de LyricsView y «girar el fondo» no hacía
//  nada en la app instalada.

const readProjectFile = (rel) => readFileSync(join(process.cwd(), rel), "utf8");

describe("CSP con nonce — keyframes solo en index.html", () => {
  it("LyricsView no declara styles runtime ni keyframes propios", () => {
    const jsx = readProjectFile("src/components/LyricsView.jsx");
    expect(jsx).not.toMatch(/<style[\s>]/);
    expect(jsx).not.toContain("@keyframes");
    // Los usos siguen apuntando a las keyframes ahora globales
    expect(jsx).toContain('animation: "sw-modal-in');
    expect(jsx).toContain('animation: "sw-bg-spin');
  });

  it("barrido: ningún fichero de src inyecta styles en runtime", () => {
    const files = readdirSync(join(process.cwd(), "src"), { recursive: true })
      .map(String)
      .filter((f) => /\.(jsx?|tsx?)$/.test(f) && !/\.test\./.test(f));
    const offenders = files.filter((f) => {
      const txt = readFileSync(join(process.cwd(), "src", f), "utf8");
      return /<style[\s>]/.test(txt) || /createElement\(\s*["'`]style["'`]/.test(txt);
    });
    expect(offenders).toEqual([]);
  });

  it("index.html define sw-modal-in y sw-bg-spin (recibe el nonce al servir)", () => {
    const html = readProjectFile("index.html");
    expect(html).toContain("@keyframes sw-modal-in");
    expect(html).toContain("@keyframes sw-bg-spin");
  });

  it("en Linux los overlays se montan sin animación de entrada (Skia)", () => {
    const html = readProjectFile("index.html");
    expect(html).toContain('html.ow-linux [style*="sw-fade-slide-up"]');
    expect(html).toContain('html.ow-linux [style*="fadeIn"]');
  });
});

// B6: letras persistidas en localStorage + fondo local (offline)

describe("LyricsView — letras persistidas (sobreviven recargas sin internet)", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    localStorage.clear();
    mockApiGet.mockImplementation((path) => {
      if (path.startsWith("/lyrics/")) {
        return Promise.resolve({ lyrics: null, source: "test" });
      }
      if (path.startsWith("/queue/")) {
        return Promise.resolve({ tracks: [] });
      }
      return Promise.resolve({});
    });
  });

  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it("usa la letra persistida en localStorage sin volver a pedirla", async () => {
    localStorage.setItem(
      "sw_lyrics_cache_v1",
      JSON.stringify({
        persistvid: {
          lyrics: ["[00:01.00] línea guardada", "[00:05.00] otra línea"],
          source: "lrclib",
          at: Date.now(),
        },
      }),
    );

    renderLyrics({ song: song("persistvid") });

    await waitFor(() => {
      expect(screen.getByText(/línea guardada/)).toBeInTheDocument();
    });
    // Sin fetch: la pantalla se monta con lo que había en disco del navegador
    expect(mockApiGet).not.toHaveBeenCalledWith(expect.stringContaining("/lyrics/persistvid"));
  });

  it("persiste las letras recién recibidas para la próxima apertura", async () => {
    mockApiGet.mockImplementation((path) => {
      if (path.startsWith("/lyrics/")) {
        return Promise.resolve({ lyrics: ["[00:02.00] letra fresca"], source: "lrclib" });
      }
      if (path.startsWith("/queue/")) {
        return Promise.resolve({ tracks: [] });
      }
      return Promise.resolve({});
    });

    renderLyrics({ song: song("freshvid") });

    await waitFor(() => {
      expect(screen.getByText(/letra fresca/)).toBeInTheDocument();
    });
    const stored = JSON.parse(localStorage.getItem("sw_lyrics_cache_v1"));
    expect(stored.freshvid?.lyrics).toEqual(["[00:02.00] letra fresca"]);
    expect(stored.freshvid?.source).toBe("lrclib");
  });

  it("«Recargar letras» limpia la persistida (vuelve a ir a la fuente)", async () => {
    localStorage.setItem(
      "sw_lyrics_cache_v1",
      JSON.stringify({
        reloadvid: { lyrics: ["vieja línea"], source: "lrclib", at: Date.now() },
      }),
    );
    renderLyrics({ song: song("reloadvid") });
    await waitFor(() => {
      expect(screen.getByText(/vieja línea/)).toBeInTheDocument();
    });

    // Modal de configuración → «Recargar letras»: borra la persistida
    fireEvent.click(screen.getByTitle("Configuración de letras"));
    fireEvent.click(screen.getByText("Recargar letras"));

    await waitFor(() => {
      const stored = JSON.parse(localStorage.getItem("sw_lyrics_cache_v1"));
      expect(stored.reloadvid).toBeUndefined();
    });
    // …y la recarga va a la fuente (fetch de nuevo)
    await waitFor(() => {
      expect(mockApiGet).toHaveBeenCalledWith(expect.stringContaining("/lyrics/reloadvid"));
    });
  });

  it("el fondo con blur apunta a la portada LOCAL de la canción descargada", async () => {
    // Image simulado: jsdom no carga recursos, así disparamos onload a mano
    // y la capa queda con la URL de origen (el proxy de la portada local).
    class FakeImage {
      set src(v) {
        this._src = v;
        queueMicrotask(() => this.onload && this.onload());
      }
      get src() {
        return this._src;
      }
    }
    vi.stubGlobal("Image", FakeImage);

    const localUrl = "http://127.0.0.1:8765/music/covers/bglocal.jpg";
    const { container } = renderLyrics({
      song: song("bglocal", {
        downloaded: true,
        coverLocal: "/music/covers/bglocal.jpg",
        thumbnails: [
          { url: localUrl, width: 4096, height: 4096 },
          { url: "https://example.com/bglocal.jpg", width: 200, height: 200 },
        ],
      }),
    });

    const bg = container.querySelector('[data-testid="lyrics-bg"]');
    expect(bg).toBeTruthy();
    await waitFor(() => {
      // bgThumb = thumbnail MÁS GRANDE = la portada local (width 4096) →
      // el fondo sale de disco, no de internet.
      expect(bg.style.backgroundImage).toContain("/thumbnail-proxy?url=");
      expect(bg.style.backgroundImage).toContain(encodeURIComponent(localUrl));
    });
  });

  // Reset de vista al cambiar de canción

  it("al cambiar de canción, la vista de letras vuelve al inicio", () => {
    // El contenedor de scroll es el mismo (sin key): conservaba el
    // scrollTop de la canción anterior y la nueva letra arrancaba a media
    // altura en vez del principio.
    const { container, rerender } = renderLyrics();
    const scroll = container.querySelector('[data-testid="lyrics-scroll"]');
    expect(scroll).toBeTruthy();
    scroll.scrollTop = 500; // la anterior canción quedó a media altura

    rerender(
      <SettingsProvider>
        <LyricsView {...defaultProps} song={song("2")} />
      </SettingsProvider>,
    );

    expect(scroll.scrollTop).toBe(0);
  });
});

// Vídeo de fondo (ajuste «Vídeo de fondo» de ⋮ → Apariencia)

describe("LyricsView — vídeo de fondo", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mockApiGet.mockImplementation((path) => {
      if (path.startsWith("/lyrics/")) {
        return Promise.resolve({ lyrics: null, source: "test" });
      }
      if (path.startsWith("/queue/")) {
        return Promise.resolve({ tracks: [] });
      }
      return Promise.resolve({});
    });
    mockApiPost.mockResolvedValue({ ok: true });
  });

  afterEach(() => {
    vi.unstubAllGlobals();
    localStorage.clear();
  });

  const conAjuste = () =>
    localStorage.setItem(SW_SETTINGS_KEY, JSON.stringify({ lyricsVideoBg: true }));

  function stubEventSource() {
    let instance = null;
    vi.stubGlobal(
      "EventSource",
      class {
        constructor() {
          instance = this;
        }
        close() {}
        get i() {
          return instance;
        }
      },
    );
    return () => instance;
  }

  it("con el ajuste encendido prepara el vídeo al abrir y lo pinta al terminar", async () => {
    conAjuste();
    const es = stubEventSource();
    mockApiGet.mockImplementation((path) => {
      if (path.startsWith("/lyrics/")) return Promise.resolve({ lyrics: null });
      if (path.startsWith("/video/status/")) return Promise.resolve({ prepared: false });
      return Promise.resolve({});
    });

    renderLyrics({ audioRef: { current: { currentTime: 0, paused: true } } });

    // Se pregunta por el estado y, como no está preparado, se lanza solo.
    await waitFor(() =>
      expect(mockApiGet).toHaveBeenCalledWith(expect.stringContaining("/video/status/1?max_alto=")),
    );
    await waitFor(() =>
      expect(mockApiPost).toHaveBeenCalledWith(
        expect.stringContaining("/video/prepare/1?max_alto="),
      ),
    );
    await waitFor(() => expect(es()).not.toBeNull());

    act(() =>
      es().onmessage({
        data: JSON.stringify({ status: "downloading", progress: 42 }),
      }),
    );
    expect(await screen.findByTestId("lyrics-video-progress")).toHaveTextContent(
      "Preparando el vídeo… 42%",
    );
    // Mientras se prepara, el fondo sigue siendo la portada.
    expect(screen.queryByTestId("lyrics-video")).not.toBeInTheDocument();

    act(() => es().onmessage({ data: JSON.stringify({ status: "done", progress: 100 }) }));

    const video = await screen.findByTestId("lyrics-video");
    expect(video).toHaveAttribute("src", "http://127.0.0.1:8765/video/file/1");
    expect(video.muted).toBe(true);
    expect(screen.queryByTestId("lyrics-video-progress")).not.toBeInTheDocument();
  });

  it("si el backend ya prepara el vídeo, sigue el SSE sin repetir el POST", async () => {
    conAjuste();
    const es = stubEventSource();
    mockApiGet.mockImplementation((path) => {
      if (path.startsWith("/lyrics/")) return Promise.resolve({ lyrics: null });
      if (path.startsWith("/video/status/")) {
        return Promise.resolve({ prepared: false, preparing: true, progress: 42 });
      }
      return Promise.resolve({});
    });

    renderLyrics();
    await waitFor(() => expect(es()).not.toBeNull());
    expect(mockApiPost).not.toHaveBeenCalled();

    act(() => es().onmessage({ data: JSON.stringify({ status: "downloading", progress: 42 }) }));
    expect(await screen.findByTestId("lyrics-video-progress")).toHaveTextContent(
      "Preparando el vídeo… 42%",
    );
  });

  it("un 429 del preparador no muestra error: se engancha al progreso", async () => {
    conAjuste();
    const es = stubEventSource();
    let statusCalls = 0;
    mockApiGet.mockImplementation((path) => {
      if (path.startsWith("/lyrics/")) return Promise.resolve({ lyrics: null });
      if (path.startsWith("/video/status/")) {
        statusCalls += 1;
        // Primera consulta: IDLE → POST. Tras el 429 se consulta de nuevo y
        // confirma que ya hay una preparación en marcha.
        return Promise.resolve(
          statusCalls === 1 ? { prepared: false } : { preparing: true, progress: 10 },
        );
      }
      return Promise.resolve({});
    });
    mockApiPost.mockRejectedValue(Object.assign(new Error("HTTP 429"), { status: 429 }));

    renderLyrics({ audioRef: { current: { currentTime: 0, paused: true } } });

    await waitFor(() => expect(es()).not.toBeNull());
    expect(screen.queryByTestId("lyrics-video-error")).not.toBeInTheDocument();

    act(() => es().onmessage({ data: JSON.stringify({ status: "done", progress: 100 }) }));
    expect(await screen.findByTestId("lyrics-video")).toBeInTheDocument();
  });

  it("si ya está preparado pinta el vídeo sin preparar nada", async () => {
    conAjuste();
    mockApiGet.mockImplementation((path) => {
      if (path.startsWith("/lyrics/")) return Promise.resolve({ lyrics: null });
      if (path.startsWith("/video/status/")) return Promise.resolve({ prepared: true });
      return Promise.resolve({});
    });

    renderLyrics();

    const video = await screen.findByTestId("lyrics-video");
    expect(video).toHaveAttribute("src", "http://127.0.0.1:8765/video/file/1");
    // Sin autoPlay: el sincronizador busca la posición del audio y después
    // llama a play(); si el navegador arranca solo, el clip empieza en 0.
    expect(video).not.toHaveAttribute("autoplay");
    // El clip llena el área en cuanto aparece: «cover» no necesita conocer su
    // relación de aspecto ni el tamaño del fichero. Sin fondo propio (ni negro
    // ni franjas del reproductor): el recorte es del propio vídeo.
    expect(video).toHaveStyle({ objectFit: "cover" });
    expect(video.style.backgroundColor).toBe("");
    expect(mockApiPost).not.toHaveBeenCalled();
  });

  it("si la canción no tiene videoclip oficial deja la portada y lo avisa", async () => {
    conAjuste();
    mockApiGet.mockImplementation((path) => {
      if (path.startsWith("/lyrics/")) return Promise.resolve({ lyrics: null });
      if (path.startsWith("/video/status/")) {
        return Promise.resolve({ prepared: false, sin_videoclip: true });
      }
      return Promise.resolve({});
    });

    renderLyrics();

    await waitFor(() =>
      expect(mockApiGet).toHaveBeenCalledWith(expect.stringContaining("/video/status/1?max_alto=")),
    );
    expect(mockApiPost).not.toHaveBeenCalled();
    expect(screen.queryByTestId("lyrics-video")).not.toBeInTheDocument();
    expect(screen.queryByTestId("lyrics-video-progress")).not.toBeInTheDocument();
    expect(await screen.findByTestId("lyrics-video-sin-clip")).toHaveTextContent(
      "Esta canción no tiene videoclip",
    );
  });

  it("un fallo en la preparación muestra el aviso y permite reintentar", async () => {
    conAjuste();
    const es = stubEventSource();
    mockApiGet.mockImplementation((path) => {
      if (path.startsWith("/lyrics/")) return Promise.resolve({ lyrics: null });
      if (path.startsWith("/video/status/")) return Promise.resolve({ prepared: false });
      return Promise.resolve({});
    });

    renderLyrics({ audioRef: { current: { currentTime: 0, paused: true } } });

    await waitFor(() => expect(es()).not.toBeNull());
    act(() => es().onmessage({ data: JSON.stringify({ status: "error", error: "boom" }) }));

    const aviso = await screen.findByTestId("lyrics-video-error");
    expect(aviso).toHaveTextContent("No se pudo preparar el vídeo");
    expect(mockApiPost).toHaveBeenCalledTimes(1);

    fireEvent.click(screen.getByTestId("lyrics-video-retry"));

    await waitFor(() => expect(mockApiPost).toHaveBeenCalledTimes(2));
    expect(screen.queryByTestId("lyrics-video-error")).not.toBeInTheDocument();
    // El reintento vuelve a la píldora de progreso mientras prepara.
    await screen.findByTestId("lyrics-video-progress");
  });

  it("si el <video> falla al cargar se avisa en vez de quedarse mudo", async () => {
    conAjuste();
    mockApiGet.mockImplementation((path) => {
      if (path.startsWith("/lyrics/")) return Promise.resolve({ lyrics: null });
      if (path.startsWith("/video/status/")) return Promise.resolve({ prepared: true });
      return Promise.resolve({});
    });

    renderLyrics();

    const video = await screen.findByTestId("lyrics-video");
    fireEvent.error(video);

    expect(await screen.findByTestId("lyrics-video-error")).toBeInTheDocument();
    expect(screen.queryByTestId("lyrics-video")).not.toBeInTheDocument();
  });

  it("con el ajuste apagado no consulta ni prepara el vídeo", async () => {
    renderLyrics();

    await waitFor(() => expect(mockApiGet).toHaveBeenCalled());
    expect(mockApiGet.mock.calls.some(([path]) => String(path).startsWith("/video/"))).toBe(false);
    expect(mockApiPost).not.toHaveBeenCalled();
    expect(screen.queryByTestId("lyrics-video")).not.toBeInTheDocument();
  });

  it("el interruptor «Vídeo de fondo» del modal enciende el ajuste", async () => {
    renderLyrics();

    fireEvent.click(screen.getByTitle("Configuración de letras"));
    fireEvent.click(await screen.findByText("Apariencia"));
    const label = await screen.findByText("Vídeo de fondo");
    const fila = label.parentElement.parentElement;

    fireEvent.click(fila.querySelector("button"));

    const guardado = JSON.parse(localStorage.getItem(SW_SETTINGS_KEY) || "{}");
    expect(guardado.lyricsVideoBg).toBe(true);
  });

  // Cristal local con el vídeo de fondo (⋮ → Apariencia)

  it("con el vídeo de fondo solo los botones de arriba llevan cristal", async () => {
    conAjuste();
    mockApiGet.mockImplementation((path) => {
      if (path.startsWith("/lyrics/")) return Promise.resolve({ lyrics: null });
      if (path.startsWith("/video/status/")) return Promise.resolve({ prepared: true });
      return Promise.resolve({});
    });

    renderLyrics();
    await screen.findByTestId("lyrics-video");

    // Portada + cola: quedan fuera del área del clip, así que no llevan
    // cristal ni `backdrop-filter` (ese desenfoque se re-evaluaba con cada
    // fotograma del clip y era el pase caro de la pantalla).
    const panel = screen.getByTestId("lyrics-panel");
    expect(panel.style.backdropFilter ?? "").toBe("");
    expect(panel.style.background).not.toContain("gradient");

    // Los dos botones de arriba (⋮ y X) sí flotan sobre el clip → cristal
    expect(screen.getByTitle("Cerrar letras").style.backdropFilter).toBe("blur(6px)");
    expect(screen.getByTitle("Configuración de letras").style.backdropFilter).toBe("blur(6px)");

    // El clip lleva un velo plano para que la letra gane contraste
    expect(screen.getByTestId("lyrics-dim").style.background).toContain("rgba(5, 5, 10");
  });

  // Encuadre del clip en el área de letras

  /** Coloca la columna de letras donde estaría en la app real. */
  async function medirArea(left, anchoArea, altoArea) {
    const video = await screen.findByTestId("lyrics-video");
    const col = screen.getByTestId("lyrics-scroll");
    col.getBoundingClientRect = () => ({
      left,
      top: 0,
      right: left + anchoArea,
      bottom: altoArea,
      width: anchoArea,
      height: altoArea,
      x: left,
      y: 0,
      toJSON: () => {},
    });
    act(() => window.dispatchEvent(new Event("resize")));
    return video;
  }

  function preparado() {
    conAjuste();
    mockApiGet.mockImplementation((path) => {
      if (path.startsWith("/lyrics/")) return Promise.resolve({ lyrics: null });
      if (path.startsWith("/video/status/")) return Promise.resolve({ prepared: true });
      return Promise.resolve({});
    });
  }

  it("al buscar, posiciona el clip antes de llamar a play()", async () => {
    preparado();
    const audio = Object.assign(new EventTarget(), {
      currentTime: 10,
      paused: true,
      ended: false,
      readyState: 4,
    });
    renderLyrics({ audioRef: { current: audio } });
    const video = await screen.findByTestId("lyrics-video");

    const orden = [];
    let posicion = 0;
    Object.defineProperty(video, "currentTime", {
      configurable: true,
      get: () => posicion,
      set: (valor) => {
        posicion = valor;
        orden.push(`seek:${Math.round(valor)}`);
      },
    });
    video.play = vi.fn(() => {
      orden.push("play");
      return Promise.resolve();
    });
    video.pause = vi.fn(() => {
      orden.push("pause");
    });

    audio.paused = false;
    audio.currentTime = 50;
    act(() => audio.dispatchEvent(new Event("seeked")));

    // Primero el seek, después play: al revés el clip arrancaba en 0 y el
    // seek lo pausaba (se veía como un reinicio).
    expect(orden[0]).toBe("seek:50");
    expect(orden).toContain("play");
  });

  it("no arranca el vídeo hasta que el audio suena de verdad (no solo play())", async () => {
    preparado();
    const audio = Object.assign(new EventTarget(), {
      currentTime: 0,
      paused: false,
      ended: false,
      readyState: 1, // play() llamado, pero aún sin datos
    });
    renderLyrics({ audioRef: { current: audio } });
    const video = await screen.findByTestId("lyrics-video");

    const play = vi.fn(() => Promise.resolve());
    video.play = play;

    act(() => audio.dispatchEvent(new Event("play")));
    expect(play).not.toHaveBeenCalled();

    audio.readyState = 4;
    audio.currentTime = 0.1;
    act(() => audio.dispatchEvent(new Event("playing")));
    expect(play).toHaveBeenCalled();
  });

  it("al despertar del sueño profundo el vídeo se remonta y reanuda con el audio", async () => {
    vi.useFakeTimers();
    conAjuste();
    localStorage.setItem(
      SW_SETTINGS_KEY,
      JSON.stringify({ perfMode: "balanced", perfModeMigrated: true, lyricsVideoBg: true }),
    );
    mockApiGet.mockImplementation((path) => {
      if (path.startsWith("/lyrics/")) return Promise.resolve({ lyrics: null });
      if (path.startsWith("/queue/")) return Promise.resolve({ tracks: [] });
      if (path.startsWith("/video/status/")) return Promise.resolve({ prepared: true });
      return Promise.resolve({});
    });
    const play = vi.spyOn(window.HTMLMediaElement.prototype, "play").mockResolvedValue();
    const audio = Object.assign(new EventTarget(), {
      currentTime: 12,
      paused: false,
      ended: false,
      readyState: 4,
    });
    Object.defineProperty(document, "visibilityState", {
      configurable: true,
      get: () => "hidden",
    });
    render(
      <SettingsProvider>
        <PerformanceProvider>
          <LyricsView
            {...defaultProps}
            progressRef={{ current: 12 }}
            audioRef={{ current: audio }}
          />
        </PerformanceProvider>
      </SettingsProvider>,
    );

    try {
      await act(async () => {
        await Promise.resolve();
        await Promise.resolve();
      });
      expect(screen.getByTestId("lyrics-video")).toBeInTheDocument();

      // 15 s oculta → sueño profundo: el vídeo se desmonta.
      act(() => {
        vi.advanceTimersByTime(15000);
      });
      expect(screen.queryByTestId("lyrics-video")).not.toBeInTheDocument();

      // Volver a la ventana: se remonta y el efecto se reengancha para
      // reanudarlo con el audio (antes quedaba en pausa en 0).
      Object.defineProperty(document, "visibilityState", {
        configurable: true,
        get: () => "visible",
      });
      await act(async () => {
        document.dispatchEvent(new Event("visibilitychange"));
        await Promise.resolve();
        await Promise.resolve();
      });
      expect(screen.getByTestId("lyrics-video")).toBeInTheDocument();
      expect(play).toHaveBeenCalled();
    } finally {
      play.mockRestore();
      delete document.visibilityState;
      vi.useRealTimers();
    }
  });

  it("el clip llena el área de letras con zoom, sea cual sea su aspecto", async () => {
    preparado();
    renderLyrics();

    const video = await medirArea(380, 1540, 1048);

    // «cover»: se escala lo justo para no dejar hueco en ningún eje (un clip
    // panorámico recorta los lados; uno vertical, arriba y abajo).
    expect(video.style.objectFit).toBe("cover");
    expect(video.style.objectPosition).toMatch(/center/);
    // Y no invade el panel de portada y cola: empieza donde acaba el panel.
    expect(video.style.left).toBe("380px");
    // El ancho y el alto van explícitos: un `<video>` es reemplazado y con
    // `top/bottom/left/right` NO se estira, se queda en su tamaño intrínseco
    // (eso era el hueco de abajo). La caja tiene que ser el área de letras.
    expect(video.style.width).toBe("calc(100% - 380px)");
    expect(video.style.height).toBe("100%");
  });

  it("el clip empieza en el borde del panel, no dentro, cuando cambia la ventana", async () => {
    preparado();
    renderLyrics();

    const video = await medirArea(320, 1000, 700);

    expect(video.style.left).toBe("320px");
    expect(video.style.width).toBe("calc(100% - 320px)");
    expect(video.style.objectFit).toBe("cover");
  });

  it("sin medida del área el clip arranca igualmente en el borde del panel", async () => {
    preparado();
    renderLyrics();

    // Con la portada oculta por defecto (Lista y Cine) el área de letras
    // empieza en 0; al abrir la portada pasa a 380.
    const video = await screen.findByTestId("lyrics-video");
    expect(video.style.left).toBe("0px");
    expect(video.style.width).toBe("calc(100% - 0px)");
    expect(video.style.objectFit).toBe("cover");

    fireEvent.click(screen.getByTestId("lyrics-panel-toggle"));
    expect(video.style.left).toBe("380px");
    expect(video.style.width).toBe("calc(100% - 380px)");
  });

  it("sin el ajuste no hay cristal local y el fondo cubre todo como siempre", () => {
    renderLyrics();

    // Fondo de siempre: la portada difuminada a pantalla completa
    expect(screen.getByTestId("lyrics-bg")).toBeInTheDocument();
    expect(screen.getByTestId("lyrics-panel").style.backdropFilter ?? "").toBe("");
    expect(screen.getByTitle("Cerrar letras").style.backdropFilter ?? "").toBe("");
    expect(screen.getByTitle("Configuración de letras").style.backdropFilter ?? "").toBe("");
    // Y el velo es el fuerte (sin vídeo), no el del clip
    expect(screen.getByTestId("lyrics-dim").style.backgroundImage).not.toMatch(
      /rgba\(5,5,10,\.36\)/,
    );
  });

  it("con el ajuste encendido pero sin videoclip oficial, tampoco hay cristal local", async () => {
    conAjuste();
    mockApiGet.mockImplementation((path) => {
      if (path.startsWith("/lyrics/")) return Promise.resolve({ lyrics: null });
      if (path.startsWith("/video/status/")) {
        return Promise.resolve({ prepared: false, sin_videoclip: true });
      }
      return Promise.resolve({});
    });

    renderLyrics();

    await waitFor(() =>
      expect(mockApiGet).toHaveBeenCalledWith(expect.stringContaining("/video/status/1?max_alto=")),
    );
    // Sin vídeo el fondo sigue siendo la portada: nada de cristal por pieza
    expect(screen.getByTestId("lyrics-bg")).toBeInTheDocument();
    expect(screen.getByTestId("lyrics-panel").style.backdropFilter ?? "").toBe("");
    expect(screen.getByTitle("Cerrar letras").style.backdropFilter ?? "").toBe("");
    expect(screen.getByTitle("Configuración de letras").style.backdropFilter ?? "").toBe("");
  });
});

// Letra visible (ocultar el texto sobre el vídeo/portada)

describe("LyricsView — letra visible", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    localStorage.clear();
    Element.prototype.scrollIntoView.mockClear();
    mockApiGet.mockImplementation((path) => {
      if (path.startsWith("/lyrics/")) {
        return Promise.resolve({
          lyrics: ["[00:01.00]Linea uno", "[00:05.00]Linea dos"],
          source: "test",
        });
      }
      if (path.startsWith("/queue/")) return Promise.resolve({ tracks: [] });
      return Promise.resolve({});
    });
  });

  afterEach(() => {
    localStorage.clear();
  });

  it("por defecto se ve y el ojo la oculta y la vuelve a mostrar", async () => {
    renderLyrics({ progressRef: { current: 1.5 } });
    await screen.findByText("Linea uno");

    expect(screen.getByTestId("lyrics-scroll").style.visibility).toBe("visible");
    const eye = screen.getByTestId("lyrics-visible-toggle");
    expect(eye).toHaveAttribute("title", "Ocultar letra");

    fireEvent.click(eye);

    const guardado = JSON.parse(localStorage.getItem(SW_SETTINGS_KEY) || "{}");
    expect(guardado.lyricsVisible).toBe(false);
    await waitFor(() =>
      expect(screen.getByTestId("lyrics-scroll").style.visibility).toBe("hidden"),
    );
    expect(screen.getByTestId("lyrics-scroll")).toHaveAttribute("aria-hidden", "true");
    expect(screen.getByTestId("lyrics-visible-toggle")).toHaveAttribute("title", "Mostrar letra");

    fireEvent.click(screen.getByTestId("lyrics-visible-toggle"));
    await waitFor(() =>
      expect(screen.getByTestId("lyrics-scroll").style.visibility).toBe("visible"),
    );
  });

  it("el switch del modal cambia el ajuste mientras el modal sigue usable", async () => {
    renderLyrics({ progressRef: { current: 1.5 } });
    await screen.findByText("Linea uno");

    fireEvent.click(screen.getByTitle("Configuración de letras"));
    fireEvent.click(await screen.findByText("Apariencia"));
    const toggle = await screen.findByRole("switch", { name: "Letra visible" });
    expect(toggle).toHaveAttribute("aria-checked", "true");

    fireEvent.click(toggle);

    expect(JSON.parse(localStorage.getItem(SW_SETTINGS_KEY) || "{}").lyricsVisible).toBe(false);
    await waitFor(() =>
      expect(screen.getByTestId("lyrics-scroll").style.visibility).toBe("hidden"),
    );
    // El modal sigue montado y se puede volver a activar.
    expect(screen.getByRole("switch", { name: "Letra visible" })).toBeInTheDocument();
  });

  it("con vídeo de fondo activo, ocultar la letra no quita el vídeo", async () => {
    localStorage.setItem(SW_SETTINGS_KEY, JSON.stringify({ lyricsVideoBg: true }));
    mockApiGet.mockImplementation((path) => {
      if (path.startsWith("/lyrics/")) {
        return Promise.resolve({ lyrics: ["[00:01.00]Linea uno"], source: "test" });
      }
      if (path.startsWith("/queue/")) return Promise.resolve({ tracks: [] });
      if (path.startsWith("/video/status/")) {
        return Promise.resolve({ prepared: true });
      }
      return Promise.resolve({});
    });

    renderLyrics();
    await screen.findByTestId("lyrics-video");

    fireEvent.click(screen.getByTestId("lyrics-visible-toggle"));

    expect(screen.getByTestId("lyrics-video")).toBeInTheDocument();
    expect(screen.getByTestId("lyrics-scroll").style.visibility).toBe("hidden");
  });

  it("pausa el auto-scroll con la letra oculta y lo reanuda al mostrarla", async () => {
    localStorage.setItem(SW_SETTINGS_KEY, JSON.stringify({ lyricsVisible: false }));
    Element.prototype.scrollIntoView.mockClear();

    renderLyrics({ progressRef: { current: 1.5 } });
    await screen.findByTestId("lyric-line-0");

    expect(Element.prototype.scrollIntoView).not.toHaveBeenCalled();

    fireEvent.click(screen.getByTestId("lyrics-visible-toggle"));

    await waitFor(() => expect(Element.prototype.scrollIntoView).toHaveBeenCalled());
  });
});

describe("LyricsView — panel de portada retráctil en Lista y Cine", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    localStorage.clear();
    mockApiGet.mockImplementation((path) => {
      if (path.startsWith("/lyrics/")) return Promise.resolve({ lyrics: null, source: "test" });
      if (path.startsWith("/queue/")) return Promise.resolve({ tracks: [] });
      return Promise.resolve({});
    });
  });

  it("arranca oculto en Lista y el botón chevron compartido lo abre/cierra con la animación de la sidebar", () => {
    renderLyrics();
    const panel = screen.getByTestId("lyrics-panel");
    const core = screen.getByTestId("lyrics-panel-core");
    const toggle = screen.getByTestId("lyrics-panel-toggle");

    expect(panel.style.width).toBe("0px");
    expect(panel).toHaveAttribute("aria-hidden", "true");
    expect(panel.style.transition).toContain("width .28s cubic-bezier(.16,1,.3,1)");
    expect(core.style.width).toBe("380px");
    expect(core.style.minWidth).toBe("380px");
    expect(core.style.transform).toBe("translateX(-16px)");
    expect(core.style.opacity).toBe("0");
    expect(core.style.visibility).toBe("hidden");

    // Mismo diseño que el botón de ocultar la barra lateral de Inicio.
    expect(toggle).toHaveAttribute("title", "Mostrar portada");
    expect(toggle).toHaveAttribute("aria-expanded", "false");
    expect(toggle.style.width).toBe("26px");
    expect(toggle.style.height).toBe("26px");
    expect(toggle.style.borderRadius).toBe("8px");
    expect(toggle.style.background).toBe("transparent");
    expect(toggle.querySelector("svg")).toHaveAttribute("width", "13");
    expect(toggle.querySelector("path")).toHaveAttribute("d", "M9.5 6 L15.5 12 L9.5 18");
    expect(screen.queryByTestId("cinema-panel-toggle")).not.toBeInTheDocument();

    fireEvent.click(toggle);
    expect(panel.style.width).toBe("380px");
    expect(panel).not.toHaveAttribute("aria-hidden");
    expect(core.style.transform).toBe("translateX(0)");
    expect(core.style.opacity).toBe("1");
    expect(core.style.visibility).toBe("visible");
    expect(toggle).toHaveAttribute("title", "Ocultar portada");
    expect(toggle).toHaveAttribute("aria-expanded", "true");
    expect(toggle.querySelector("path")).toHaveAttribute("d", "M14.5 6 L8.5 12 L14.5 18");

    fireEvent.click(toggle);
    expect(panel.style.width).toBe("0px");
    expect(core.style.transform).toBe("translateX(-16px)");
    expect(core.style.opacity).toBe("0");
    expect(core.style.visibility).toBe("hidden");
  });

  it("en Cine el botón chevron aparece y el panel también arranca oculto", () => {
    localStorage.setItem(
      SW_SETTINGS_KEY,
      JSON.stringify({ lyricsStyle: "cinema", perfMode: "balanced", perfModeMigrated: true }),
    );
    renderLyrics();

    expect(screen.getByTestId("lyrics-panel-toggle")).toBeInTheDocument();
    expect(screen.getByTestId("lyrics-panel").style.width).toBe("0px");
    expect(screen.queryByTestId("cinema-panel-toggle")).not.toBeInTheDocument();
    fireEvent.click(screen.getByTestId("lyrics-panel-toggle"));
    expect(screen.getByTestId("lyrics-panel").style.width).toBe("380px");
  });

  it("al cambiar de modo vuelve a ocultar la portada", async () => {
    renderLyrics();
    const panel = screen.getByTestId("lyrics-panel");
    fireEvent.click(screen.getByTestId("lyrics-panel-toggle"));
    expect(panel.style.width).toBe("380px");

    fireEvent.click(screen.getByTitle("Configuración de letras"));
    fireEvent.click(await screen.findByText("Apariencia"));
    fireEvent.click(await screen.findByRole("button", { name: "Cine" }));

    await waitFor(() => expect(panel.style.width).toBe("0px"));
    expect(screen.getByTestId("lyrics-panel-toggle")).toHaveAttribute("title", "Mostrar portada");
  });
});

describe("LyricsView — ojo en modo Cine", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    localStorage.clear();
    mockApiGet.mockImplementation((path) => {
      if (path.startsWith("/lyrics/")) {
        return Promise.resolve({
          lyrics: ["[00:01.00]Linea uno", "[00:05.00]Linea dos"],
          source: "test",
        });
      }
      if (path.startsWith("/queue/")) return Promise.resolve({ tracks: [] });
      return Promise.resolve({});
    });
  });

  it("oculta toda la letra en Cine, no solo los efectos VHS", async () => {
    localStorage.setItem(
      SW_SETTINGS_KEY,
      JSON.stringify({ lyricsStyle: "cinema", perfMode: "balanced", perfModeMigrated: true }),
    );
    renderLyrics({ progressRef: { current: 1.5 } });

    await screen.findByTestId("cinema-stage");
    const revealed = document.querySelector(".cinema-word.is-revealed");
    expect(revealed).toBeTruthy();
    // Sin `visibility: visible` inline: hereda el hidden del panel.
    expect(revealed.style.visibility).toBe("");

    fireEvent.click(screen.getByTestId("lyrics-visible-toggle"));
    await waitFor(() =>
      expect(screen.getByTestId("lyrics-scroll").style.visibility).toBe("hidden"),
    );
    expect(screen.getByTestId("lyrics-scroll").style.opacity).toBe("0");
    expect(JSON.parse(localStorage.getItem(SW_SETTINGS_KEY) || "{}").lyricsVisible).toBe(false);
    expect(screen.getByTestId("cinema-stage")).toBeInTheDocument();
    expect(revealed.style.visibility).not.toBe("visible");

    fireEvent.click(screen.getByTestId("lyrics-visible-toggle"));
    await waitFor(() =>
      expect(screen.getByTestId("lyrics-scroll").style.visibility).toBe("visible"),
    );
    expect(screen.getByTestId("lyrics-scroll").style.opacity).toBe("1");
  });
});

describe("LyricsView — chrome que se desvanece a los 3 s", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    localStorage.clear();
    mockApiGet.mockImplementation((path) => {
      if (path.startsWith("/lyrics/")) return Promise.resolve({ lyrics: null, source: "test" });
      if (path.startsWith("/queue/")) return Promise.resolve({ tracks: [] });
      return Promise.resolve({});
    });
  });

  it("los botones superiores se desvanecen con chromeHidden y vuelven al mostrarse", () => {
    const { rerender } = renderLyrics();
    const controls = screen.getByTestId("lyrics-top-controls");
    expect(controls.style.opacity).toBe("1");
    expect(controls.style.pointerEvents).toBe("auto");
    expect(controls.style.transition).toContain("opacity .25s cubic-bezier(.16,1,.3,1)");
    // El botón de portada vive en la esquina contraria (arriba de la portada),
    // no en el grupo de botones de arriba a la derecha.
    const toggleWrap = screen.getByTestId("lyrics-panel-toggle-wrap");
    expect(toggleWrap.style.position).toBe("absolute");
    expect(toggleWrap.style.top).toBe("18px");
    expect(toggleWrap.style.left).toBe("22px");
    expect(controls).not.toContainElement(screen.getByTestId("lyrics-panel-toggle"));
    expect(toggleWrap).toContainElement(screen.getByTestId("lyrics-panel-toggle"));

    rerender(
      <SettingsProvider>
        <LyricsView {...defaultProps} progressRef={{ current: 0 }} chromeHidden />
      </SettingsProvider>,
    );
    expect(controls.style.opacity).toBe("0");
    expect(controls.style.pointerEvents).toBe("none");
    expect(controls).toHaveAttribute("aria-hidden", "true");
    expect(toggleWrap.style.opacity).toBe("0");
    expect(toggleWrap.style.pointerEvents).toBe("none");
    expect(toggleWrap).toHaveAttribute("aria-hidden", "true");
  });

  it("mantiene el chrome visible mientras hay un modal de Letras abierto", async () => {
    const onHold = vi.fn();
    renderLyrics({ onChromeHoldChange: onHold });
    expect(onHold).toHaveBeenLastCalledWith(false);

    fireEvent.click(screen.getByTitle("Configuración de letras"));
    await waitFor(() => expect(onHold).toHaveBeenLastCalledWith(true));

    fireEvent.keyDown(window, { key: "Escape" });
    await waitFor(() => expect(onHold).toHaveBeenLastCalledWith(false));
  });
});
