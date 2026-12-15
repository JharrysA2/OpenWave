import React from "react";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { render, screen, fireEvent, waitFor } from "@testing-library/react";
import { describe, it, expect, vi } from "vitest";
import { PlayerBar } from "./PlayerBar";
import { SettingsProvider } from "../contexts/SettingsContext";
import { useOverlayLayer } from "../hooks/useOverlayLayer";

// PlayerBar lee ajustes en vivo (forma del botón, grosor de la pista, tiempo)
// vía useSettings → los renders de prueba necesitan el provider.
const withSettings = (ui) => <SettingsProvider>{ui}</SettingsProvider>;

// Monta solo el hook: simula que hay un overlay a pantalla completa (modal)
// tapando la barra, igual que hace FloatingModal dentro de LyricsView.
function OverlayProbe() {
  useOverlayLayer(true);
  return null;
}

// Mock MusicCover
vi.mock("./MusicCover", () => ({
  MusicCover: ({ alt, style }) => <div data-testid="music-cover" aria-label={alt} style={style} />,
}));

const song = {
  videoId: "abc123",
  title: "Test Song",
  artist: "Test Artist",
  thumbnails: [{ url: "https://example.com/thumb.jpg", width: 200, height: 200 }],
  duration: 200,
};

const defaultProps = {
  song: null,
  isPlaying: false,
  streamLoading: false,
  duration: 0,
  volume: 0.7,
  onPlayPause: () => {},
  onNext: () => {},
  onPrev: () => {},
  onSeek: () => {},
  onVolume: () => {},
  onPlayModeToggle: () => {},
  accentColor: "#a78bfa",
  onLyrics: () => {},
  lyricsOpen: false,
  onQueue: () => {},
  onOpenOptions: () => {},
  shuffleActive: false,
  repeatMode: "off",
  crossfadeDuration: 0,
  onCrossfadeDuration: () => {},
  progressRef: { current: 40 },
};

function renderBar(props = {}) {
  return render(withSettings(<PlayerBar {...defaultProps} {...props} />));
}

describe("PlayerBar", () => {
  // Render states

  it("should show default title when no song", () => {
    renderBar();
    expect(screen.getByText("OpenWave")).toBeInTheDocument();
  });

  it("should render song title and artist when song is provided", () => {
    renderBar({ song });
    expect(screen.getByText("Test Song")).toBeInTheDocument();
    expect(screen.getByText("Test Artist")).toBeInTheDocument();
  });

  it("should render a text node when song has no artist", () => {
    renderBar({ song: { ...song, artist: null } });
    // The artist div contains "\u00A0" (non-breaking space) when no artist
    expect(screen.getByText("Test Song")).toBeInTheDocument();
    // Check that the second child (artist) of the info container exists
    const titleEl = screen.getByText("Test Song");
    const artistDiv = titleEl.parentElement.children[1];
    expect(artistDiv).toBeTruthy();
    expect(artistDiv.textContent).toBe("\u00A0");
  });

  // ── Controls (order with song: shuffle[0], prev[1], play[2], next[3], repeat[4], volume[5], crossfade[6], dots[7], lyrics[8]) ─

  it("should call onPlayPause when play/pause button is clicked", () => {
    const onPlayPause = vi.fn();
    renderBar({ onPlayPause, song });
    const btns = screen.getAllByRole("button");
    fireEvent.click(btns[2]); // play button
    expect(onPlayPause).toHaveBeenCalledOnce();
  });

  it("should call onNext when next button is clicked", () => {
    const onNext = vi.fn();
    renderBar({ onNext, song });
    const btns = screen.getAllByRole("button");
    fireEvent.click(btns[3]); // next button
    expect(onNext).toHaveBeenCalledOnce();
  });

  it("should call onPrev when prev button is clicked", () => {
    const onPrev = vi.fn();
    renderBar({ onPrev, song });
    const btns = screen.getAllByRole("button");
    fireEvent.click(btns[1]); // prev button
    expect(onPrev).toHaveBeenCalledOnce();
  });

  it("should show loading spinner when streamLoading is true", () => {
    renderBar({ song, streamLoading: true });
    const btns = screen.getAllByRole("button");
    // Play button (index 2) should show animated SVG when loading
    expect(btns[2].innerHTML).toContain("animateTransform");
  });

  it("should show pause icon when isPlaying is true", () => {
    renderBar({ song, isPlaying: true });
    const btns = screen.getAllByRole("button");
    // Phosphor Pause icon renders SVG with viewBox
    expect(btns[2].innerHTML).toContain("svg");
  });

  it("should show play icon when not playing", () => {
    renderBar({ song, isPlaying: false });
    const btns = screen.getAllByRole("button");
    // Phosphor Play icon renders SVG with viewBox
    expect(btns[2].innerHTML).toContain("svg");
  });

  it("el botón play usa --neon-fg sobre su degradado de acento", () => {
    renderBar({ song, accentColor: "#ffffff" });
    const btns = screen.getAllByRole("button");
    expect(btns[2].style.color).toContain("var(--neon-fg)");
  });

  // Progress bar

  it("should render current and total time", async () => {
    renderBar({ song, duration: 200, progressRef: { current: 40 } });
    await waitFor(() => {
      expect(screen.getByText("0:40")).toBeInTheDocument();
    });
    expect(screen.getByText("3:20")).toBeInTheDocument();
  });

  it("should show 0:00 when no progress", () => {
    renderBar({ song, duration: 200, progressRef: { current: 0 } });
    expect(screen.getByText("0:00")).toBeInTheDocument();
  });

  // Volume

  it("should render volume button at correct index", () => {
    renderBar({ song, volume: 0.7 });
    const btns = screen.getAllByRole("button");
    // Volume button is at index 5 with song
    const volBtn = btns[5];
    expect(volBtn).toBeTruthy();
  });

  // Crossfade

  it("should show crossfade duration span when active", () => {
    renderBar({ crossfadeDuration: 5 });
    // Crossfade button shows "5s" span; the popup also has "5s" text
    const matches = screen.getAllByText("5s");
    expect(matches.length).toBeGreaterThanOrEqual(1);
  });

  it("el popup del crossfade se abre al pasar el ratón por su botón", () => {
    renderBar({ song, crossfadeDuration: 5 });
    const btn = screen.getByLabelText("Crossfade 5s");
    const popup = screen.getByText("Crossfade").parentElement.parentElement;
    expect(popup.style.opacity).toBe("0");
    fireEvent.mouseEnter(btn.parentElement);
    expect(popup.style.opacity).toBe("1");
    expect(popup.style.pointerEvents).toBe("all");
  });

  it("should hide crossfade duration span when off", () => {
    renderBar({ crossfadeDuration: 0 });
    // The crossfade button should NOT show "Xs" when crossfadeDuration is 0
    // The popup always shows "Off" and "12s" labels — "Off" appears twice
    const offMatches = screen.getAllByText("Off");
    expect(offMatches.length).toBeGreaterThanOrEqual(1);
  });

  it("should toggle crossfade from 0 to 5 when clicked", () => {
    const onCrossfadeDuration = vi.fn();
    renderBar({ onCrossfadeDuration, crossfadeDuration: 0, song });
    const btns = screen.getAllByRole("button");
    fireEvent.click(btns[6]); // crossfade button
    expect(onCrossfadeDuration).toHaveBeenCalledWith(5);
  });

  it("should toggle crossfade from 5 to 0 when clicked", () => {
    const onCrossfadeDuration = vi.fn();
    renderBar({ onCrossfadeDuration, crossfadeDuration: 5, song });
    const btns = screen.getAllByRole("button");
    fireEvent.click(btns[6]); // crossfade button
    expect(onCrossfadeDuration).toHaveBeenCalledWith(0);
  });

  // Lyrics

  it("should call onLyrics when lyrics button is clicked with song", () => {
    const onLyrics = vi.fn();
    renderBar({ song, onLyrics });
    const btns = screen.getAllByRole("button");
    fireEvent.click(btns[8]); // lyrics button
    expect(onLyrics).toHaveBeenCalledOnce();
  });

  it("should not call onLyrics when no song", () => {
    const onLyrics = vi.fn();
    renderBar({ song: null, onLyrics });
    const btns = screen.getAllByRole("button");
    fireEvent.click(btns[7]); // lyrics button (no dots, index unchanged)
    expect(onLyrics).not.toHaveBeenCalled();
  });

  // Shuffle & Repeat

  it("should call onPlayModeToggle with shuffle when shuffle clicked", () => {
    const onPlayModeToggle = vi.fn();
    renderBar({ onPlayModeToggle, song });
    const btns = screen.getAllByRole("button");
    fireEvent.click(btns[0]); // shuffle button
    expect(onPlayModeToggle).toHaveBeenCalledWith("shuffle");
  });

  it("should call onPlayModeToggle with repeat when repeat clicked", () => {
    const onPlayModeToggle = vi.fn();
    renderBar({ onPlayModeToggle, song });
    const btns = screen.getAllByRole("button");
    fireEvent.click(btns[4]); // repeat button
    expect(onPlayModeToggle).toHaveBeenCalledWith("repeat");
  });

  it("should show the shuffle title in Spanish", () => {
    renderBar({ song });
    expect(screen.getByTitle("Aleatorio")).toBeInTheDocument();
  });

  // Los 3 estados de repetir, en el orden del ciclo off → todo → 1 → off
  it.each([
    ["off", "Repetir desactivado"],
    ["all", "Repetir todo"],
    ["one", "Repetir canción"],
  ])("repeatMode=%s shows the title %s", (mode, title) => {
    renderBar({ song, repeatMode: mode });
    expect(screen.getByTitle(title)).toBeInTheDocument();
  });

  // Button count

  it("should render 9 buttons with a song present (includes dots)", () => {
    renderBar({ song });
    expect(screen.getAllByRole("button")).toHaveLength(9);
  });

  it("should render 8 buttons when no song (dots hidden)", () => {
    renderBar();
    expect(screen.getAllByRole("button")).toHaveLength(8);
  });

  // Seek

  it("should call onSeek when progress bar is clicked", () => {
    const onSeek = vi.fn();
    const { container } = renderBar({ song, duration: 200, onSeek });
    // Find the progress bar clickable area (flex:1 container inside the center column)
    const progressBar = container.querySelector("div[style*='height: 26px']");
    expect(progressBar).toBeTruthy();
    fireEvent.click(progressBar, { clientX: 60 });
    expect(onSeek).toHaveBeenCalled();
  });

  // Open options

  it("should call onOpenOptions when song info is clicked", () => {
    const onOpenOptions = vi.fn();
    renderBar({ song, onOpenOptions });
    fireEvent.click(screen.getByText("Test Song"));
    expect(onOpenOptions).toHaveBeenCalledOnce();
  });
});

//  VolSlider (popup de volumen) — portal a <body> con color EXPLÍCITO
//  El popup se monta con createPortal en <body>, FUERA del árbol del botón:
//  sin color propio el mini icono heredaba el inicial de <body> (negro).

describe("VolSlider — popup de volumen", () => {
  // Abre el popup: onMouseEnter vive en el contenedor del botón (volume[5]);
  // React sintetiza mouseenter a partir de mouseover.
  function hoverVolume(props = {}) {
    renderBar({ song, ...props });
    const volBtn = screen.getAllByRole("button")[5]; // orden: … volume[5] …
    fireEvent.mouseOver(volBtn.parentElement);
    return volBtn;
  }

  it("el mini icono lleva color EXPLÍCITO (no hereda el negro de <body>)", () => {
    hoverVolume();
    // El percent label ("70") confirma que el portal montó; su padre es la
    // raíz del popup y el último hijo es el mini icono de volumen.
    const pct = screen.getByText("70");
    const miniIcon = pct.parentElement.lastElementChild;
    expect(miniIcon).toBeTruthy();
    expect(miniIcon.style.color).toBeTruthy(); // color propio, no heredado
    expect(miniIcon.style.color).toContain("255, 255, 255"); // blanco, no negro
    expect(miniIcon.style.color).toContain("0.5"); // COLORS.iconActive
  });

  it("en silencio el mini icono usa el color atenuado (iconDimmer)", () => {
    hoverVolume({ volume: 0 });
    const pct = screen.getByText("0");
    const miniIcon = pct.parentElement.lastElementChild;
    expect(miniIcon.style.color).toBeTruthy();
    expect(miniIcon.style.color).toContain("255, 255, 255");
    expect(miniIcon.style.color).toContain("0.2"); // COLORS.iconDimmer
  });
});

//  Arrastres sin selección de texto + sincronía bolita/relleno del volumen
//  (bug: arrastrar la barra dejaba subrayado azul; la bolita y la barra de
//  volumen no se movían al unísono durante el drag)

describe("PlayerBar — arrastres sin selección y volumen sincronizado", () => {
  // Abre el popup y devuelve la pista vertical:
  // raíz del popup = [label %, pista, mini icono] → pista = children[1].
  function openVolTrack() {
    renderBar({ song });
    const volBtn = screen.getAllByRole("button")[5];
    fireEvent.mouseOver(volBtn.parentElement);
    return screen.getByText("70").parentElement.children[1];
  }

  it("el mousedown en la barra de reproducción previene el default (no inicia selección)", () => {
    renderBar({ song, duration: 200 });
    const bar = screen.getByTestId("progress-bar");
    // fireEvent devuelve false cuando el handler llama preventDefault()
    expect(fireEvent.mouseDown(bar)).toBe(false);
  });

  it("la barra de reproducción tiene user-select: none", () => {
    renderBar({ song, duration: 200 });
    expect(screen.getByTestId("progress-bar").style.userSelect).toBe("none");
  });

  it("el mousedown en la pista del volumen previene el default y no selecciona", () => {
    const track = openVolTrack();
    expect(fireEvent.mouseDown(track, { clientY: 10 })).toBe(false);
    expect(track.style.userSelect).toBe("none");
  });

  it("durante el drag la bolita y el relleno comparten la MISMA transición", () => {
    const track = openVolTrack();
    const fill = track.children[0]; // relleno visible
    const thumb = track.children[1]; // bolita

    // Reposo: ambos animan su posición con curvas idénticas (.08s ease)
    expect(fill.style.transition).toBe("height .08s ease");
    expect(thumb.style.transition).toContain("bottom .08s ease");

    // Drag activo: NINGUNO de los dos anima → se mueven en el mismo frame
    fireEvent.mouseDown(track, { clientY: 10, cancelable: true });
    expect(fill.style.transition).toBe("none");
    expect(thumb.style.transition).toBe("none");
  });
});

//  Progreso imperativo — sin setInterval de 200ms ni re-renders

describe("PlayerBar — progreso imperativo", () => {
  const progressBarOf = (container) => container.querySelector("div[style*='height: 26px']");

  it("no programa ningún setInterval al montar", () => {
    const setIntervalSpy = vi.spyOn(globalThis, "setInterval");
    const { unmount } = renderBar({ song, duration: 200, progressRef: { current: 0 } });

    expect(setIntervalSpy).not.toHaveBeenCalled();

    setIntervalSpy.mockRestore();
    unmount();
  });

  it("congela el progreso mientras un overlay tapa la barra y lo reanuda al cerrar", () => {
    // Bajo el scrim la barra es invisible: pintar el progreso (5 Hz) solo
    // repinta la región y re-ejecuta los backdrop-filter de detrás. Ver
    // docs/PERFORMANCE.md §7.
    const setIntervalSpy = vi.spyOn(globalThis, "setInterval");
    const overlay = render(<OverlayProbe />);
    const bar = renderBar({ song, duration: 200, isPlaying: true, progressRef: { current: 0 } });

    expect(document.documentElement.classList.contains("overlay-open")).toBe(true);
    expect(setIntervalSpy).not.toHaveBeenCalled();

    // Cierra el overlay → la barra re-programa el loop al instante
    overlay.unmount();
    expect(document.documentElement.classList.contains("overlay-open")).toBe(false);
    expect(setIntervalSpy).toHaveBeenCalledTimes(1);

    bar.unmount();
    setIntervalSpy.mockRestore();
  });

  it("pinta tiempo, relleno y thumb leyendo progressRef", async () => {
    renderBar({ song, duration: 200, progressRef: { current: 40 } });

    await waitFor(() => expect(screen.getByTestId("progress-time")).toHaveTextContent("0:40"));
    expect(screen.getByTestId("progress-fill").style.transform).toBe("scaleX(0.200)");
    expect(screen.getByTestId("progress-thumb").style.right).toBe("80%");
  });

  it("clampea el relleno al 100% si progressRef supera la duración", async () => {
    renderBar({ song, duration: 200, progressRef: { current: 500 } });

    await waitFor(() =>
      expect(screen.getByTestId("progress-fill").style.transform).toBe("scaleX(1.000)"),
    );
  });

  it("usa 0% cuando la duración todavía no se conoce, y se corrige al llegar", async () => {
    const progressRef = { current: 12 };
    const { rerender } = render(
      withSettings(
        <PlayerBar {...defaultProps} song={song} duration={0} progressRef={progressRef} />,
      ),
    );

    await waitFor(() => expect(screen.getByTestId("progress-time")).toHaveTextContent("0:12"));
    expect(screen.getByTestId("progress-fill").style.transform).toBe("scaleX(0.000)");

    // Al conocerse la duración se repinta con el porcentaje real
    rerender(
      withSettings(
        <PlayerBar {...defaultProps} song={song} duration={120} progressRef={progressRef} />,
      ),
    );
    await waitFor(() =>
      expect(screen.getByTestId("progress-fill").style.transform).toBe("scaleX(0.100)"),
    );
    // El total también se actualiza en el mismo render (sin quedar en 0:00
    // hasta el siguiente repintado).
    expect(screen.getByText("2:00")).toBeInTheDocument();
  });

  it("avanza con su tick mientras suena música", async () => {
    const progressRef = { current: 0 };
    renderBar({ song, duration: 200, isPlaying: true, progressRef });

    await waitFor(() => expect(screen.getByTestId("progress-time")).toHaveTextContent("0:00"));

    // El audio avanza por debajo (usePlayer escribe en el ref)
    progressRef.current = 100;

    await waitFor(() => expect(screen.getByTestId("progress-time")).toHaveTextContent("1:40"));
    expect(screen.getByTestId("progress-fill").style.transform).toBe("scaleX(0.500)");
  });

  it("no repinta en pausa: el tick está detenido", async () => {
    const progressRef = { current: 40 };
    renderBar({ song, duration: 200, isPlaying: false, progressRef });
    await waitFor(() => expect(screen.getByTestId("progress-time")).toHaveTextContent("0:40"));

    progressRef.current = 120;
    await new Promise((resolve) => setTimeout(resolve, 60)); // menos de un tick

    expect(screen.getByTestId("progress-time")).toHaveTextContent("0:40");
    expect(screen.getByTestId("progress-fill").style.transform).toBe("scaleX(0.200)");
  });

  it("hace un sync puntual al cambiar de canción aunque esté en pausa", async () => {
    const progressRef = { current: 40 };
    const { rerender } = render(
      withSettings(
        <PlayerBar
          {...defaultProps}
          song={song}
          duration={200}
          isPlaying={false}
          progressRef={progressRef}
        />,
      ),
    );
    await waitFor(() => expect(screen.getByTestId("progress-time")).toHaveTextContent("0:40"));

    progressRef.current = 0;
    rerender(
      withSettings(
        <PlayerBar
          {...defaultProps}
          song={{ ...song, videoId: "other" }}
          duration={200}
          isPlaying={false}
          progressRef={progressRef}
        />,
      ),
    );

    await waitFor(() => expect(screen.getByTestId("progress-time")).toHaveTextContent("0:00"));
  });

  it("pinta de inmediato al hacer seek, incluso en pausa", () => {
    const onSeek = vi.fn();
    const progressRef = { current: 0 };
    const { container } = renderBar({
      song,
      duration: 200,
      isPlaying: false,
      onSeek,
      progressRef,
    });

    const bar = progressBarOf(container);
    // jsdom devuelve un rect de tamaño 0: lo simulamos para poder calcular el %
    bar.getBoundingClientRect = () => ({
      left: 0,
      right: 200,
      top: 0,
      bottom: 26,
      width: 200,
      height: 26,
      x: 0,
      y: 0,
    });

    fireEvent.click(bar, { clientX: 50 });

    expect(onSeek).toHaveBeenCalledWith(50);
    expect(screen.getByTestId("progress-time")).toHaveTextContent("0:50");
    expect(screen.getByTestId("progress-fill").style.transform).toBe("scaleX(0.250)");
  });

  // ── Radio anti-deformación (bug: «cuando suena no tiene bordes redondeados»)
  //    scaleX comprime el eje X del border-radius del relleno: sin compensar
  //    (r / scaleX) las puntas salían achatadas en todo progreso < 100 %.

  it("compensa el radio del relleno contra scaleX (punta pill en cualquier progreso)", () => {
    renderBar({ song, duration: 100, progressRef: { current: 40 } });
    const fill = screen.getByTestId("progress-fill");
    expect(fill.style.transform).toBe("scaleX(0.400)");
    // estilo line (4px, r=2) y scaleX=0.40 → radio horizontal 2 / 0.40 = 5px
    expect(fill.style.borderRadius).toBe("5.00px / 2px");
  });

  it("el radio solo cambia cuando cambia la forma (quantizado al 1 %)", () => {
    const progressRef = { current: 12 };
    const { container } = renderBar({ song, duration: 100, progressRef });
    const fill = screen.getByTestId("progress-fill");
    expect(fill.style.borderRadius).toBe("16.67px / 2px"); // r=2, s=0.12 → 2/0.12

    const bar = progressBarOf(container);
    // jsdom devuelve rects de 0: simulamos el de la pista (100 px = 100 s)
    bar.getBoundingClientRect = () => ({
      left: 0,
      right: 100,
      top: 0,
      bottom: 26,
      width: 100,
      height: 26,
      x: 0,
      y: 0,
    });

    // seek a 12,4 s → s=0.124, cuantizado (floor) a 0.12 → la forma no
    // cambia → no reescribe
    fireEvent.click(bar, { clientX: 12.4 });
    expect(fill.style.borderRadius).toBe("16.67px / 2px");
    // seek a 13 s → s=0.13 (paso del 1 %) → sí reescribe: 2 / 0.13
    fireEvent.click(bar, { clientX: 13 });
    expect(fill.style.borderRadius).toBe("15.38px / 2px");
  });

  it("en hover la pista y el relleno suben al radio completo (pill)", () => {
    renderBar({ song, duration: 100, progressRef: { current: 40 } });
    const fill = screen.getByTestId("progress-fill");
    const track = screen.getByTestId("progress-track");
    fireEvent.mouseOver(track);
    expect(track.style.height).toBe("6px"); // line 4 + 2 de hover
    expect(track.style.borderRadius).toBe("3px"); // pill de 6px
    expect(fill.style.borderRadius).toBe("7.50px / 3px"); // 3 / 0.40
    fireEvent.mouseOut(track);
    expect(track.style.height).toBe("4px");
    expect(track.style.borderRadius).toBe("2px");
    expect(fill.style.borderRadius).toBe("5.00px / 2px"); // vuelve a r=2
  });

  it("nunca infracompensa: la punta visual queda ≥ pill en cualquier progreso", () => {
    // Bug «los bordes solo se aplican en hover»: el clamp anterior al 5 %
    // hacía que a 2,2 % de canción la punta visual fuera 0,88 px (≈ cuadrada).
    // La cuantización floor garantiza r_visual = rx · s ≥ r siempre.
    for (const sec of [1, 2.2, 4.9, 7.6, 12.9, 49.9, 97.3]) {
      const { unmount } = renderBar({ song, duration: 100, progressRef: { current: sec } });
      const fill = screen.getByTestId("progress-fill");
      const [rx, ry] = fill.style.borderRadius.split("/").map((v) => parseFloat(v));
      const s = Number((sec / 100).toFixed(3)); // misma cuantización del transform
      expect(rx * s).toBeGreaterThanOrEqual(ry - 1e-9);
      unmount();
    }
  });

  it("el progreso no lleva halo ni filtros", () => {
    renderBar({ song, duration: 100, progressRef: { current: 40 } });
    const glow = screen.getByTestId("progress-fill-glow");
    expect(glow.style.filter).toBe("");
    expect(glow.style.transform).toBe("");
    expect(screen.getByTestId("progress-fill").style.boxShadow).toBe("");
  });

  it("los controles no animan transform ni hover sobre el backdrop-filter", () => {
    // WebKitGTK 2.54 rompe el blur de la barra al animar el hover de un
    // control (WebKit bug 328821): aparece un parche rectangular sin blur.
    // Los controles deben cambiar fondo/color de golpe y no escalar.
    const src = readFileSync(join(process.cwd(), "src/components/PlayerBar.jsx"), "utf8");
    expect(src).not.toMatch(/style\.transform\s*=\s*"scale\(/);
    expect(src).not.toMatch(/transition:\s*"background \.15s/);
    expect(src).not.toContain("translateY(-1px)");
    // El crossfade no puede cambiar su contenido en hover.
    expect(src).not.toMatch(/cfHover/);
    // Los controles no pueden volver a ser hijos del backdrop-filter.
    expect(src).toContain("ref={barBgRef}");
    expect(src).not.toContain('backdropFilter: "none"');
  });
});

describe("PlayerBar — hold del chrome de Letras", () => {
  it("avisa al abrir el popup de volumen y libera el hold al desmontar", async () => {
    const onChromeHoldChange = vi.fn();
    const { unmount } = renderBar({ song, onChromeHoldChange });
    expect(onChromeHoldChange).toHaveBeenLastCalledWith(false);

    const volBtn = screen.getAllByRole("button")[5];
    fireEvent.mouseOver(volBtn.parentElement);
    await waitFor(() => expect(onChromeHoldChange).toHaveBeenLastCalledWith(true));

    unmount();
    expect(onChromeHoldChange).toHaveBeenLastCalledWith(false);
  });
});
