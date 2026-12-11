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

  it("el panel arranca oculto y alterna 0↔380 con el vídeo recolocado por ResizeObserver", async () => {
    saveSettings({ lyricsVideoBg: true });
    const observers = [];
    class ResizeObserverMock {
      constructor(callback) {
        this.callback = callback;
        observers.push(this);
      }
      observe(element) {
        this.element = element;
      }
      disconnect() {}
    }
    vi.stubGlobal("ResizeObserver", ResizeObserverMock);

    renderLyrics({ progressRef: { current: 1.5 } });
    await screen.findByTestId("cinema-stage");
    const video = await screen.findByTestId("lyrics-video");
    const panel = screen.getByTestId("lyrics-panel");

    expect(panel.style.width).toBe("0px");
    expect(panel).toHaveAttribute("aria-hidden", "true");
    const toggle = screen.getByRole("button", { name: "Mostrar portada" });
    expect(video.style.left).toBe("0px");

    fireEvent.click(toggle);
    expect(screen.getByRole("button", { name: "Ocultar portada" })).toBeInTheDocument();
    expect(panel.style.width).toBe("380px");
    expect(panel).not.toHaveAttribute("aria-hidden");

    const containerObserver = observers.find(
      (observer) => observer.element?.getAttribute("data-testid") === "lyrics-scroll",
    );
    expect(containerObserver).toBeTruthy();
    const column = screen.getByTestId("lyrics-scroll");
    column.getBoundingClientRect = () => ({
      left: 380,
      top: 0,
      right: 1920,
      bottom: 1080,
      width: 1540,
      height: 1080,
      x: 380,
      y: 0,
      toJSON: () => {},
    });
    act(() => containerObserver.callback());
    expect(video.style.left).toBe("380px");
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
});
