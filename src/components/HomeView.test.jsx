import React from "react";
import { render, screen, fireEvent, waitFor, within, act } from "@testing-library/react";
import { describe, it, expect, vi, beforeEach } from "vitest";
import HomeView from "./HomeView";
import { api } from "../utils/api";

// Mock MusicCover
vi.mock("./MusicCover", () => ({
  MusicCover: ({ alt, style }) => <div data-testid="music-cover" aria-label={alt} style={style} />,
}));

// Mock api — el feed de la home (4 endpoints) nunca toca red en tests
vi.mock("../utils/api", () => ({
  api: { get: vi.fn() },
}));

const song = (id, overrides = {}) => ({
  videoId: id,
  title: `Song ${id}`,
  artist: `Artist ${id}`,
  thumbnails: [{ url: `https://example.com/${id}.jpg`, width: 200, height: 200 }],
  duration: 180,
  ...overrides,
});

const album = (id, overrides = {}) => ({
  browseId: `b${id}`,
  title: `Album ${id}`,
  artist: `Artist ${id}`,
  year: "2024",
  thumbnail: "",
  ...overrides,
});

const playlist = (id, overrides = {}) => ({
  id,
  name: `Playlist ${id}`,
  color: "#8b5cf6",
  song_count: 3,
  ...overrides,
});

const defaultProps = {
  currentSong: null,
  playSong: () => {},
  history: [],
};

function renderHome(props = {}) {
  return render(<HomeView {...defaultProps} {...props} />);
}

/** Responde cada endpoint con lo dado (prefijo de path → resultados). */
function mockFeed(map) {
  api.get.mockImplementation((path) => {
    const hit = Object.entries(map).find(([prefix]) => path.startsWith(prefix));
    return Promise.resolve({ results: hit ? hit[1] : [] });
  });
}

beforeEach(() => {
  vi.clearAllMocks();
  api.get.mockResolvedValue({ results: [] });
});

describe("HomeView", () => {
  // Empty / saludo / estados

  it("muestra el estado vacío cuando no hay nada (tras asentarse el feed)", async () => {
    renderHome();
    await waitFor(() => expect(screen.getByText("Busca tu primera canción")).toBeInTheDocument());
    expect(screen.getByText(/Encuentra cualquier canción/)).toBeInTheDocument();
  });

  it("no parpadea el estado vacío mientras el feed viaja (skeleton)", () => {
    api.get.mockImplementation(() => new Promise(() => {})); // nunca resuelve
    renderHome();
    expect(screen.queryByText("Busca tu primera canción")).not.toBeInTheDocument();
    expect(document.querySelectorAll(".skeleton").length).toBeGreaterThan(0);
  });

  it("should show greeting and headline", () => {
    renderHome();
    // Dynamic headline: "Descubre tu sonido" when no history
    expect(screen.getByText("Descubre tu sonido")).toBeInTheDocument();
  });

  it("should show skeletons while status is 'loading' (nunca contenido)", () => {
    renderHome({ status: "loading", history: [song("1")] });
    expect(screen.queryAllByText("Song 1")).toHaveLength(0);
    expect(screen.queryByText("Busca tu primera canción")).not.toBeInTheDocument();
    expect(document.querySelectorAll(".skeleton").length).toBeGreaterThan(0);
  });

  it("should show an error state with a reportable code when status is 'error'", () => {
    const onRetry = vi.fn();
    renderHome({ status: "error", errorCode: "E-CNX-01", onRetry });

    expect(screen.getByTestId("status-state")).toBeInTheDocument();
    expect(screen.getByTestId("error-code")).toHaveTextContent("E-CNX-01");
    expect(screen.queryByText("Busca tu primera canción")).not.toBeInTheDocument();
    expect(document.querySelectorAll(".skeleton")).toHaveLength(0);

    fireEvent.click(screen.getByTestId("status-retry"));
    expect(onRetry).toHaveBeenCalledTimes(1);
  });

  it("should default to 'ready' so the empty state renders without props", async () => {
    renderHome();
    await waitFor(() => expect(screen.getByText("Busca tu primera canción")).toBeInTheDocument());
    expect(screen.queryByTestId("status-state")).not.toBeInTheDocument();
  });

  // Sección 1: Recientes (cronológico, fallback = historial)

  it("muestra Recientes desde el historial como fallback", async () => {
    const history = Array.from({ length: 8 }, (_, i) => song(`${i}`));
    renderHome({ history });
    // Mientras quick-picks carga se muestra el esqueleto, no cards falsas
    expect(screen.getByTestId("skeleton-recents")).toBeInTheDocument();
    expect(screen.queryByText("Song 0")).not.toBeInTheDocument();
    // El feed vino vacío → fallback historial una sola vez
    expect(await screen.findByText("Recientes")).toBeInTheDocument();
    expect(screen.getAllByText("Song 0")).toHaveLength(1);
    expect(screen.getByText("Song 7")).toBeInTheDocument();
  });

  it("limita Recientes a 18 canciones (el resto cae en Para ti)", async () => {
    const history = Array.from({ length: 25 }, (_, i) => song(`${i}`));
    renderHome({ history });
    await waitFor(() => expect(screen.getByTestId("grid-recents")).toBeInTheDocument());
    const recents = within(await screen.findByTestId("grid-recents"));
    expect(recents.getByText("Song 17")).toBeInTheDocument();
    expect(recents.queryByText("Song 18")).not.toBeInTheDocument();
    expect(recents.queryByText("Song 24")).not.toBeInTheDocument();
    // El resto del historial sí aparece, pero en Para ti (fallback dedup)
    const forYou = within(await screen.findByTestId("grid-for-you"));
    expect(forYou.getByText("Song 18")).toBeInTheDocument();
    expect(forYou.getByText("Song 24")).toBeInTheDocument();
  });

  it("usa /home/quick-picks cuando responde (cronológico real)", async () => {
    mockFeed({ "/home/quick-picks": [song("qp1"), song("qp2")] });
    renderHome();
    expect(screen.queryByText("Song qp1")).not.toBeInTheDocument();
    await waitFor(() => expect(screen.getByText("Song qp1")).toBeInTheDocument());
    expect(screen.getByText("Song qp2")).toBeInTheDocument();
    // Con contenido, el titular cambia
    expect(screen.getByText("¿Qué quieres escuchar?")).toBeInTheDocument();
  });

  it("llama playSong al pulsar una canción de Recientes", async () => {
    const playSong = vi.fn();
    const history = Array.from({ length: 8 }, (_, i) => song(`${i}`));
    renderHome({ history, playSong });
    fireEvent.click((await screen.findAllByText("Song 5"))[0]);
    expect(playSong).toHaveBeenCalledWith(
      expect.objectContaining({ videoId: "5", title: "Song 5" }),
    );
  });

  // Sección 2: Para ti (feed del backend)

  it("muestra Para ti desde /home/for-you con su mix", async () => {
    mockFeed({ "/home/for-you": [song("fy1"), song("fy2"), song("fy3")] });
    renderHome();
    // Mientras carga se ve el esqueleto de la sección, nunca su fallback
    expect(screen.getByTestId("skeleton-for-you")).toBeInTheDocument();
    expect(screen.queryByText("Song fy1")).not.toBeInTheDocument();
    await waitFor(() => expect(screen.getByTestId("grid-for-you")).toBeInTheDocument());
    expect(screen.getByText("Para ti")).toBeInTheDocument();
    expect(screen.getByText("Song fy1")).toBeInTheDocument();
    expect(screen.getByText("Song fy3")).toBeInTheDocument();
    expect(screen.queryByTestId("skeleton-for-you")).not.toBeInTheDocument();
  });

  it("llama playSong al pulsar una canción de Para ti", async () => {
    const playSong = vi.fn();
    mockFeed({ "/home/for-you": [song("fy1"), song("fy6")] });
    renderHome({ playSong });
    await waitFor(() => expect(screen.getByText("Song fy6")).toBeInTheDocument());
    fireEvent.click(screen.getByText("Song fy6"));
    expect(playSong).toHaveBeenCalledWith(expect.objectContaining({ videoId: "fy6" }));
  });

  // Sección 3: Tendencias

  it("muestra Tendencias desde /trending y reproduce al pulsar", async () => {
    const playSong = vi.fn();
    mockFeed({ "/trending": [song("tr1"), song("tr2")] });
    renderHome({ playSong });
    await waitFor(() => expect(screen.getByText("Tendencias")).toBeInTheDocument());
    expect(screen.getByText("Song tr2")).toBeInTheDocument();
    fireEvent.click(screen.getByText("Song tr1"));
    expect(playSong).toHaveBeenCalledWith(expect.objectContaining({ videoId: "tr1" }));
  });

  // Sección 4: Álbumes

  it("muestra Álbumes desde /home/albums y navega al pulsar", async () => {
    const onSelectAlbum = vi.fn();
    mockFeed({ "/home/albums": [album("1"), album("2")] });
    renderHome({ onSelectAlbum });
    await waitFor(() => expect(screen.getByText("Álbumes")).toBeInTheDocument());
    expect(screen.getByText("Album 1")).toBeInTheDocument();
    expect(screen.getByText("Album 2")).toBeInTheDocument();
    fireEvent.click(screen.getByText("Album 1"));
    expect(onSelectAlbum).toHaveBeenCalledWith(expect.objectContaining({ browseId: "b1" }));
  });

  // Sección 5: Tus playlists

  it("muestra Tus playlists con nº de canciones y navega al pulsar", () => {
    const onSelectPlaylist = vi.fn();
    const pl = playlist(7);
    renderHome({ playlists: [pl], onSelectPlaylist });
    expect(screen.getByText("Tus playlists")).toBeInTheDocument();
    expect(screen.getByText("Playlist 7")).toBeInTheDocument();
    expect(screen.getByText("3 canciones")).toBeInTheDocument();
    fireEvent.click(screen.getByText("Playlist 7"));
    expect(onSelectPlaylist).toHaveBeenCalledWith(expect.objectContaining({ id: 7 }));
  });

  it("playlist vacía muestra «0 canciones» (singular 1 canción)", () => {
    renderHome({ playlists: [playlist("1", { song_count: 0 }), playlist("2", { song_count: 1 })] });
    expect(screen.getByText("0 canciones")).toBeInTheDocument();
    expect(screen.getByText("1 canción")).toBeInTheDocument();
  });

  // Fallback si un endpoint falla

  it("si los endpoints fallan, el respaldo local espera al fallo definitivo", async () => {
    vi.useFakeTimers();
    try {
      api.get.mockRejectedValue(new Error("backend caído"));
      const history = Array.from({ length: 5 }, (_, i) => song(`${i}`));
      renderHome({ history });
      await act(async () => {
        await Promise.resolve();
      });
      // Primer fallo (backend en frío): sigue el esqueleto, nada de fallback
      // que luego se sustituya.
      expect(screen.getByTestId("skeleton-recents")).toBeInTheDocument();
      expect(screen.queryByText("Recientes")).not.toBeInTheDocument();
      expect(screen.queryByText("Song 0")).not.toBeInTheDocument();
      expect(api.get).toHaveBeenCalledTimes(4);

      await act(async () => {
        await vi.advanceTimersByTimeAsync(5_000 + 10_000 + 20_000 + 1_000);
      });
      // Agotados los reintentos: respaldo local una sola vez; las secciones
      // sin fallback no se pintan.
      expect(screen.getByText("Recientes")).toBeInTheDocument();
      expect(screen.getByText("Song 0")).toBeInTheDocument();
      expect(screen.queryByTestId("skeleton-recents")).not.toBeInTheDocument();
      expect(api.get).toHaveBeenCalledTimes(16);
      expect(screen.queryByText("Tendencias")).not.toBeInTheDocument();
      expect(screen.queryByText("Álbumes")).not.toBeInTheDocument();
    } finally {
      vi.useRealTimers();
    }
  });

  it("Recientes usa el mismo orden cronológico que quick-picks en el fallback", async () => {
    const history = [
      song("vieja", { lastPlayedAt: "2026-01-01T10:00:00" }),
      song("nueva", { lastPlayedAt: "2026-03-01T10:00:00" }),
      song("media", { lastPlayedAt: "2026-02-01T10:00:00" }),
    ];
    renderHome({ history });
    const grid = await screen.findByTestId("grid-recents");
    const titles = within(grid)
      .getAllByTestId("feed-card")
      .map((card) => card.textContent);
    expect(titles[0]).toContain("Song nueva");
    expect(titles[1]).toContain("Song media");
    expect(titles[2]).toContain("Song vieja");
  });

  // Reintentos del feed (primer arranque con backend en frío)

  it("reintenta ante timeout y la sección aparece cuando el backend responde", async () => {
    vi.useFakeTimers();
    try {
      let trendingCalls = 0;
      api.get.mockImplementation((path) => {
        if (path.startsWith("/trending")) {
          trendingCalls += 1;
          if (trendingCalls === 1) return Promise.reject(new Error("timeout"));
          return Promise.resolve({ results: [song("t1", { title: "Caliente" })] });
        }
        return Promise.resolve({ results: [] });
      });
      renderHome();
      await act(async () => {
        await Promise.resolve();
      });
      // Tras el primer timeout sigue cargando (esqueleto), sin dar la sección
      // por fallida ni pintar un respaldo que luego cambiaría.
      expect(screen.queryByText("Tendencias")).not.toBeInTheDocument();
      expect(screen.getByTestId("skeleton-trending")).toBeInTheDocument();
      await act(async () => {
        await vi.advanceTimersByTimeAsync(5_100); // primer retry (5 s)
      });
      expect(screen.getByText("Tendencias")).toBeInTheDocument();
      expect(screen.queryByTestId("skeleton-trending")).not.toBeInTheDocument();
      expect(trendingCalls).toBe(2);
    } finally {
      vi.useRealTimers();
    }
  });

  it("no reintenta cuando el endpoint responde vacío (es definitivo)", async () => {
    vi.useFakeTimers();
    try {
      renderHome();
      await act(async () => {
        await vi.advanceTimersByTimeAsync(60_000);
      });
      expect(api.get).toHaveBeenCalledTimes(4);
    } finally {
      vi.useRealTimers();
    }
  });

  it("agota los reintentos sin romper la home ante un backend caído", async () => {
    vi.useFakeTimers();
    try {
      api.get.mockRejectedValue(new Error("timeout"));
      renderHome({ history: [song("0")] });
      await act(async () => {
        await vi.advanceTimersByTimeAsync(5_000 + 10_000 + 20_000 + 1_000);
      });
      // 4 endpoints × (1 intento inicial + 3 reintentos)
      expect(api.get).toHaveBeenCalledTimes(16);
      // el historial sigue vivo y las secciones sin fallback no aparecen
      expect(screen.getByText("Recientes")).toBeInTheDocument();
      expect(screen.queryByText("Tendencias")).not.toBeInTheDocument();
    } finally {
      vi.useRealTimers();
    }
  });

  // Highlight + pulso

  it("should highlight the current song", async () => {
    const history = Array.from({ length: 8 }, (_, i) => song(`${i}`));
    renderHome({ history, currentSong: song("6") });
    expect(await screen.findByText("Song 6")).toBeInTheDocument();
    expect(screen.getAllByText("Song 0")).toHaveLength(1);
  });

  it("el pulso 'suena ahora' usa --neon-fg y currentColor, nunca #000 fijo", async () => {
    const history = Array.from({ length: 8 }, (_, i) => song(`${i}`));
    renderHome({ history, currentSong: song("0"), isPlaying: true, accentColor: "#ffffff" });
    const pulse = await screen.findByTestId("now-playing-pulse");
    expect(pulse.style.color).toContain("var(--neon-fg)");
    const icon = pulse.querySelector("svg");
    expect(icon).toBeTruthy();
    expect(icon.getAttribute("fill")).toBe("currentColor");
  });

  it("las tarjetas son planas, sin blur ni degradado", async () => {
    renderHome({ history: [song("a")] });
    const card = (await screen.findAllByTestId("feed-card"))[0];
    expect(card).toBeTruthy();
    expect(card.style.background).not.toContain("gradient");
    expect(card.style.backdropFilter ?? "").toBe("");
  });

  it("las tarjetas blindan el scroll: sin content-visibility, transition ni transform", async () => {
    renderHome({ history: [song("a"), song("b")] });
    const card = (await screen.findAllByTestId("feed-card"))[0];
    expect(card).toHaveClass("ow-card");
    expect(card.style.contentVisibility ?? "").toBe("");
    expect(card.style.transition ?? "").toBe("");
    // Hover por CSS con variables (sin handlers JS que muten estilos)
    const baseBg = card.style.getPropertyValue("--ow-card-bg");
    const hoverBg = card.style.getPropertyValue("--ow-card-hover-bg");
    expect(baseBg).toBeTruthy();
    expect(hoverBg).not.toBe(baseBg);
    expect(card.style.transform ?? "").toBe("");
    expect(card.style.background ?? "").toBe("");
  });

  it("la banda desactiva el anclaje de scroll y las portadas cargan anticipadas", async () => {
    renderHome({ history: [song("a")] });
    const shelf = await screen.findByTestId("grid-recents");
    expect(shelf.style.overflowAnchor).toBe("none");
    const cover = shelf.querySelector('[data-testid="music-cover"]');
    expect(cover).toBeTruthy();
  });
});

// Bandas horizontales (shelves) — el inicio en filas con scroll-x

describe("HomeView — bandas horizontales", () => {
  it("cada sección es una banda con scroll-x, sin wrap (fila única)", async () => {
    const history = Array.from({ length: 12 }, (_, i) => song(`${i}`));
    renderHome({ history });
    const shelf = await screen.findByTestId("grid-recents");
    expect(shelf.style.display).toBe("flex");
    expect(shelf.style.overflowX).toBe("auto");
    expect(shelf.style.overflowY).toBe("hidden");
    expect(shelf.style.flexWrap).toBe(""); // fila única: sin envoltorio
    expect(shelf).toHaveClass("home-shelf");
    // Las 12 van como hijos directos de la MISMA fila (no en rejilla)
    expect(shelf.children).toHaveLength(12);
  });

  it("no pinta cards de respaldo mientras /home/for-you carga (sin recarga)", async () => {
    let resolver;
    const pendiente = new Promise((resolve) => {
      resolver = resolve;
    });
    api.get.mockImplementation((path) =>
      path.startsWith("/home/for-you") ? pendiente : Promise.resolve({ results: [] }),
    );

    const history = Array.from({ length: 20 }, (_, i) => song(`${i}`));
    renderHome({ history });

    // Para ti está cargando: esqueleto, ninguna card que luego se sustituya
    expect(screen.getByTestId("skeleton-for-you")).toBeInTheDocument();
    expect(screen.queryByTestId("grid-for-you")).not.toBeInTheDocument();
    expect(screen.queryByText("Song 18")).not.toBeInTheDocument();

    await act(async () => {
      resolver({ results: [song("n1"), song("n2"), song("n3")] });
      await pendiente;
    });

    await waitFor(() =>
      expect(within(screen.getByTestId("grid-for-you")).getByText("Song n1")).toBeInTheDocument(),
    );
    const grid = screen.getByTestId("grid-for-you");
    expect(grid.children).toHaveLength(3);
    expect(screen.queryByTestId("skeleton-for-you")).not.toBeInTheDocument();
  });

  it("resolver una sección no remonta las bandas ya montadas", async () => {
    let resolver;
    const pendiente = new Promise((resolve) => {
      resolver = resolve;
    });
    api.get.mockImplementation((path) =>
      path.startsWith("/home/for-you") ? pendiente : Promise.resolve({ results: [] }),
    );
    const history = [song("a"), song("b")];
    renderHome({ history });

    const recentsAntes = await screen.findByTestId("grid-recents");
    expect(within(recentsAntes).getByText("Song a")).toBeInTheDocument();

    await act(async () => {
      resolver({ results: [song("fy1")] });
      await pendiente;
    });
    await waitFor(() =>
      expect(within(screen.getByTestId("grid-for-you")).getByText("Song fy1")).toBeInTheDocument(),
    );
    // La banda de Recientes conserva exactamente el mismo nodo (sin key que
    // cambie ni desmontaje/remontaje por la llegada de otra sección).
    expect(screen.getByTestId("grid-recents")).toBe(recentsAntes);
  });

  it("las tarjetas llevan ancho fijo para que la fila haga scroll", async () => {
    renderHome({ history: [song("a"), song("b")] });
    const shelf = await screen.findByTestId("grid-recents");
    expect(shelf.children.length).toBeGreaterThan(0);
    for (const card of shelf.children) {
      expect(card.style.width).toBe("180px");
      expect(card.style.flex).toBe("0 0 180px");
    }
  });

  it("sin internet usa las descargas locales sin pedir secciones de red", async () => {
    const onLineSpy = vi.spyOn(navigator, "onLine", "get").mockReturnValue(false);
    const downloads = [song("dl1", { downloaded: true, coverLocal: "/music/covers/dl1.jpg" })];
    renderHome({ downloads });

    await waitFor(() => expect(screen.getByText("Song dl1")).toBeInTheDocument());
    const paths = api.get.mock.calls.map((c) => String(c[0]));
    expect(paths.some((p) => p.startsWith("/home/quick-picks"))).toBe(true);
    expect(
      paths.some(
        (p) =>
          p.startsWith("/home/for-you") ||
          p.startsWith("/trending") ||
          p.startsWith("/home/albums"),
      ),
    ).toBe(false);
    onLineSpy.mockRestore();
  });

  it("arrastrar la banda la scrollea y el gesto NO dispara la canción", async () => {
    const playSong = vi.fn();
    const history = Array.from({ length: 8 }, (_, i) => song(`${i}`));
    renderHome({ history, playSong });
    const shelf = await screen.findByTestId("grid-recents");

    fireEvent.mouseDown(shelf, { button: 0, clientX: 500 });
    fireEvent.mouseMove(window, { clientX: 300, buttons: 1 }); // dx = -200
    await waitFor(() => expect(shelf.scrollLeft).toBe(200));
    fireEvent.mouseUp(window);

    // El click que cierra el arrastre queda suprimido (no reproduce)
    fireEvent.click(screen.getByText("Song 0"));
    expect(playSong).not.toHaveBeenCalled();

    // Un click normal, en cambio, sí reproduce
    fireEvent.click(screen.getByText("Song 0"));
    expect(playSong).toHaveBeenCalledTimes(1);
  });
});
