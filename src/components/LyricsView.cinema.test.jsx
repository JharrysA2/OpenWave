import React from "react";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { SettingsProvider } from "../contexts/SettingsContext";
import { PerformanceProvider } from "../contexts/PerformanceContext";
import { SW_SETTINGS_KEY } from "../constants";
import { LyricsView } from "./LyricsView";

vi.mock("./MusicCover", () => ({
  MusicCover: ({ alt, style }) => <div data-testid="music-cover" aria-label={alt} style={style} />,
}));

Element.prototype.scrollIntoView = vi.fn();

const mockApiGet = vi.fn();
const mockApiPost = vi.fn();
vi.mock("../utils/api", () => ({
  api: {
    base: "http://127.0.0.1:8765",
    get: (...args) => mockApiGet(...args),
    post: (...args) => mockApiPost(...args),
  },
}));

const LRC = [
  "[00:01.00]Linea uno",
  "[00:05.00]Linea dos",
  "[00:09.00]Linea tres",
  "[00:13.00]Linea cuatro",
];

const song = {
  videoId: "cine-1",
  title: "Canción Cine",
  artist: "Artista Cine",
  thumbnail: "https://example.com/cine.jpg",
  thumbnails: [{ url: "https://example.com/cine.jpg", width: 200, height: 200 }],
  duration: 180,
};

const defaultProps = {
  song,
  open: true,
  onClose: () => {},
  queue: [],
  playSong: () => {},
  onSeek: () => {},
  progressRef: { current: 0 },
  accentColor: "#a78bfa",
};

function saveSettings(extra = {}) {
  localStorage.setItem(
    SW_SETTINGS_KEY,
    JSON.stringify({
      perfMode: "balanced",
      perfModeMigrated: true,
      lyricsStyle: "cinema",
      ...extra,
    }),
  );
}

function mockLyrics(lines = LRC) {
  mockApiGet.mockImplementation((path) => {
    if (path.startsWith("/lyrics/")) return Promise.resolve({ lyrics: lines, source: "lrcLib" });
    if (path.startsWith("/queue/")) return Promise.resolve({ tracks: [] });
    if (path.startsWith("/video/status/")) return Promise.resolve({ prepared: true });
    return Promise.resolve({});
  });
}

function ui(props = {}, providers = false) {
  const view = <LyricsView {...defaultProps} {...props} />;
  if (!providers) return <SettingsProvider>{view}</SettingsProvider>;
  return (
    <SettingsProvider>
      <PerformanceProvider>{view}</PerformanceProvider>
    </SettingsProvider>
  );
}

function renderLyrics(props = {}) {
  return render(ui(props));
}

beforeEach(() => {
  localStorage.clear();
  vi.clearAllMocks();
  mockApiPost.mockResolvedValue({ ok: true });
  mockLyrics();
});

afterEach(() => {
  cleanup();
  localStorage.clear();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe("LyricsView — integración Cine", () => {
  it("muestra Cine solo con letras sincronizadas", async () => {
    saveSettings();
    renderLyrics({ progressRef: { current: 1.5 } });

    expect(await screen.findByTestId("cinema-stage")).toBeInTheDocument();
    expect(screen.queryByTestId("lyric-line-0")).not.toBeInTheDocument();
    expect(screen.getByTestId("lyrics-scroll").style.padding).toBe("0px");
  });

  it("ignora la respuesta lenta de la canción anterior (Cine no se vacía)", async () => {
    saveSettings();
    let resolverAnterior;
    const pendienteAnterior = new Promise((resolve) => {
      resolverAnterior = resolve;
    });
    mockApiGet.mockImplementation((path) => {
      if (path.startsWith("/lyrics/cine-1")) return pendienteAnterior;
      if (path.startsWith("/lyrics/cine-2")) {
        return Promise.resolve({ lyrics: ["[00:00.00]Letra nueva"], source: "test" });
      }
      if (path.startsWith("/queue/")) return Promise.resolve({ tracks: [] });
      if (path.startsWith("/video/status/")) {
        return Promise.resolve({ prepared: false, sin_videoclip: true });
      }
      return Promise.resolve({});
    });

    const { rerender } = renderLyrics({ progressRef: { current: 0.5 } });
    const siguiente = { ...song, videoId: "cine-2", title: "Otra canción" };
    rerender(ui({ song: siguiente, progressRef: { current: 0.5 } }));

    await waitFor(() => expect(screen.getByTestId("cinema-word-0")).toHaveTextContent("LETRA"));

    // La petición de la canción anterior termina tarde (y vacía).
    await act(async () => {
      resolverAnterior({ lyrics: [], source: "test" });
      await pendienteAnterior;
    });

    expect(screen.getByTestId("cinema-stage")).toBeInTheDocument();
    expect(screen.getByTestId("cinema-word-0")).toHaveTextContent("LETRA");
  });

  it("sin timestamps cae a la lista normal aunque Cine esté elegido", async () => {
    saveSettings();
    mockLyrics(["Una letra plana", "Otra línea sin tiempo"]);
    renderLyrics();

    expect(await screen.findByText("Una letra plana")).toBeInTheDocument();
    expect(screen.queryByTestId("cinema-stage")).not.toBeInTheDocument();
  });

  it("mantiene la lista karaoke normal cuando el estilo es Lista", async () => {
    saveSettings({ lyricsStyle: "list" });
    renderLyrics({ progressRef: { current: 1.5 } });

    expect(await screen.findByTestId("lyric-line-0")).toBeInTheDocument();
    expect(screen.queryByTestId("cinema-stage")).not.toBeInTheDocument();
  });

  it("el interruptor de rebote solo aparece con Cine y se guarda", async () => {
    saveSettings({ lyricsStyle: "cinema" });
    renderLyrics({ progressRef: { current: 1.5 } });
    await screen.findByTestId("cinema-stage");

    fireEvent.click(screen.getByTitle("Configuración de letras"));
    fireEvent.click(await screen.findByText("Apariencia"));

    const toggle = await screen.findByRole("switch", { name: "Rebote al ritmo" });
    expect(toggle).toHaveAttribute("aria-checked", "true");
    fireEvent.click(toggle);
    expect(JSON.parse(localStorage.getItem(SW_SETTINGS_KEY) || "{}").lyricsCinemaBeat).toBe(false);

    fireEvent.click(screen.getByRole("button", { name: "Lista" }));
    expect(screen.queryByRole("switch", { name: "Rebote al ritmo" })).not.toBeInTheDocument();
  });

  it("el modal ⋮ cambia a Cine y lo persiste", async () => {
    saveSettings({ lyricsStyle: "list" });
    renderLyrics({ progressRef: { current: 1.5 } });
    await screen.findByTestId("lyric-line-0");

    fireEvent.click(screen.getByTitle("Configuración de letras"));
    fireEvent.click(await screen.findByText("Apariencia"));
    fireEvent.click(await screen.findByRole("button", { name: "Cine" }));

    expect(JSON.parse(localStorage.getItem(SW_SETTINGS_KEY) || "{}").lyricsStyle).toBe("cinema");
    expect(await screen.findByTestId("cinema-stage")).toBeInTheDocument();
  });

  it("el panel alterna 0↔380 y el vídeo queda fuera del escenario con has-video", async () => {
    saveSettings({ lyricsVideoBg: true });
    renderLyrics({ progressRef: { current: 1.5 } });
    const stage = await screen.findByTestId("cinema-stage");
    const video = await screen.findByTestId("lyrics-video");
    const panel = screen.getByTestId("lyrics-panel");

    expect(panel.style.width).toBe("0px");
    expect(panel).toHaveAttribute("aria-hidden", "true");
    // El vídeo vive fuera del escenario (capa de fondo); el escenario no se
    // aísla para no taparlo ni congelar la composición.
    expect(stage).not.toContainElement(video);
    expect(stage).toHaveClass("has-video");
    expect(video.style.width).toMatch(/^calc\(100% - /);
    expect(screen.getByTestId("lyrics-dim").style.background).toContain(".34");

    const toggle = screen.getByRole("button", { name: "Mostrar portada" });
    fireEvent.click(toggle);
    expect(screen.getByRole("button", { name: "Ocultar portada" })).toBeInTheDocument();
    expect(panel.style.width).toBe("380px");
    expect(panel).not.toHaveAttribute("aria-hidden");
    expect(screen.getByTestId("cinema-stage")).toBe(stage);
    expect(screen.getByTestId("lyrics-video")).toBe(video);
  });

  it("el ojo oculta Cine y conserva el vídeo de fondo", async () => {
    saveSettings({ lyricsVideoBg: true });
    renderLyrics({ progressRef: { current: 1.5 } });
    await screen.findByTestId("cinema-stage");
    expect(await screen.findByTestId("lyrics-video")).toBeInTheDocument();

    fireEvent.click(screen.getByTestId("lyrics-visible-toggle"));

    await waitFor(() =>
      expect(screen.getByTestId("lyrics-scroll").style.visibility).toBe("hidden"),
    );
    expect(screen.getByTestId("cinema-stage")).toBeInTheDocument();
    expect(screen.getByTestId("lyrics-video")).toBeInTheDocument();
    // El vídeo está en la capa de fondo, fuera de la columna que se oculta.
    expect(screen.getByTestId("lyrics-scroll")).not.toContainElement(
      screen.getByTestId("lyrics-video"),
    );
  });

  it("al hacer clic en una palabra busca el tiempo de su línea", async () => {
    saveSettings();
    const onSeek = vi.fn();
    renderLyrics({ onSeek, progressRef: { current: 1.5 } });
    await screen.findByTestId("cinema-stage");

    const wordButton = screen.getByRole("button", { name: /Buscar:/ });
    fireEvent.click(wordButton);

    expect(onSeek).toHaveBeenCalledWith(1);
  });

  it("muestra la tarjeta al empezar y no al entrar a mitad", async () => {
    saveSettings();
    const first = renderLyrics({ progressRef: { current: 1.5 } });
    expect(await screen.findByTestId("cinema-title-card")).toBeInTheDocument();
    first.unmount();

    renderLyrics({ progressRef: { current: 6.5 } });
    expect(await screen.findByTestId("cinema-stage")).toBeInTheDocument();
    await waitFor(() => expect(screen.queryByTestId("cinema-title-card")).not.toBeInTheDocument());
  });

  it("no reabre el título al volver al inicio después de entrar a mitad", async () => {
    saveSettings();
    const progressRef = { current: 6.5 };
    renderLyrics({ progressRef });
    await screen.findByTestId("cinema-stage");
    await waitFor(() => expect(screen.queryByTestId("cinema-title-card")).not.toBeInTheDocument());

    act(() => {
      progressRef.current = 1.1;
    });
    await waitFor(() => expect(screen.getByTestId("cinema-word-1")).toHaveTextContent("UNO"));
    expect(screen.queryByTestId("cinema-title-card")).not.toBeInTheDocument();
  });

  it("respeta reduced motion en el escenario integrado", async () => {
    saveSettings();
    vi.stubGlobal(
      "matchMedia",
      vi.fn(() => ({
        matches: true,
        addEventListener: vi.fn(),
        removeEventListener: vi.fn(),
      })),
    );
    renderLyrics({ progressRef: { current: 1.5 } });

    expect(await screen.findByTestId("cinema-stage")).toHaveClass("is-reduced", "is-static");
  });

  it("pasa lite cuando el rendimiento apaga las animaciones", async () => {
    saveSettings({ perfMode: "performance" });
    render(ui({ progressRef: { current: 1.5 } }, true));

    expect(await screen.findByTestId("cinema-stage")).toHaveClass("is-lite");
  });

  it("pasa lite también cuando solo blur está desactivado", async () => {
    saveSettings({ perfMode: "custom", perfBlur: false, perfAnim: true });
    render(ui({ progressRef: { current: 1.5 } }, true));

    expect(await screen.findByTestId("cinema-stage")).toHaveClass("is-lite");
  });

  it("actualiza wordIdx por palabra sin remontar el escenario ni duplicar el vídeo", async () => {
    saveSettings({ lyricsVideoBg: true });
    mockLyrics(["[00:00.00]Una frase con varias palabras", "[00:10.00]Otra línea"]);
    const progressRef = { current: 5.5 };
    renderLyrics({ progressRef });
    const stage = await screen.findByTestId("cinema-stage");
    const video = await screen.findByTestId("lyrics-video");

    await waitFor(() => expect(screen.getByTestId("cinema-word-3")).toHaveClass("is-current"));
    expect(screen.getByTestId("cinema-word-4")).toHaveClass("is-future");
    expect(stage).not.toHaveClass("is-static");

    act(() => {
      progressRef.current = 7.5;
    });
    await waitFor(() => expect(screen.getByTestId("cinema-word-4")).toHaveClass("is-current"));
    expect(screen.getByTestId("cinema-word-4")).toHaveTextContent("PALABRAS");
    expect(screen.getByTestId("cinema-stage")).toBe(stage);
    expect(screen.getByTestId("lyrics-video")).toBe(video);
    expect(document.querySelectorAll("video")).toHaveLength(1);
  });

  it("resetea la palabra al cambiar de canción y no muestra futuras", async () => {
    saveSettings();
    const { rerender } = renderLyrics({ progressRef: { current: 6.5 } });
    await screen.findByTestId("cinema-stage");
    await waitFor(() => expect(screen.getByTestId("cinema-word-1")).toHaveClass("is-future"));

    const nextSong = { ...song, videoId: "cine-2", title: "Otra canción", artist: "Otro artista" };
    const nextProgress = { current: 0 };
    rerender(ui({ song: nextSong, progressRef: nextProgress }));
    await waitFor(() => expect(screen.queryByTestId("cinema-word-0")).not.toBeInTheDocument());

    act(() => {
      nextProgress.current = 1.5;
    });
    await waitFor(() => expect(screen.getByTestId("cinema-word-0")).toHaveClass("is-current"));
    expect(screen.getByTestId("cinema-word-1")).toHaveClass("is-future");
    expect(screen.getByTestId("cinema-word-1")).toHaveTextContent("UNO");
    expect(screen.getByTestId("cinema-title-card")).toHaveTextContent("Otra canción");
  });

  it("mantiene wordIdx quieto en pausa", async () => {
    saveSettings();
    mockLyrics(["[00:00.00]Una frase con varias palabras", "[00:10.00]Otra línea"]);
    const audio = Object.assign(new EventTarget(), {
      currentTime: 5.5,
      paused: false,
      ended: false,
    });
    const emit = (event) =>
      act(() => {
        audio.dispatchEvent(new Event(event));
      });

    renderLyrics({ audioRef: { current: audio }, progressRef: { current: 5.5 } });
    await screen.findByTestId("cinema-stage");
    await waitFor(() => expect(screen.getByTestId("cinema-word-3")).toHaveClass("is-current"));

    audio.paused = true;
    emit("pause");
    audio.currentTime = 7.5;
    await act(() => new Promise((resolve) => setTimeout(resolve, 300)));
    expect(screen.getByTestId("cinema-word-3")).toHaveClass("is-current");
  });

  it("con vídeo desactivado conserva portada y gradiente sin montar el clip", async () => {
    saveSettings({ lyricsVideoBg: false });
    renderLyrics({ progressRef: { current: 1.5 } });
    expect(await screen.findByTestId("cinema-stage")).toBeInTheDocument();
    expect(screen.queryByTestId("lyrics-video")).not.toBeInTheDocument();
    expect(screen.getByTestId("lyrics-bg")).toBeInTheDocument();
    expect(screen.getByTestId("lyrics-dim").style.background).toContain(".76");
  });
});
