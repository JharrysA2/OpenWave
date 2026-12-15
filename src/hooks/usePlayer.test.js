import { renderHook, act, waitFor } from "@testing-library/react";
import { describe, it, expect, vi, beforeEach } from "vitest";
import { usePlayer, pickNextIdx } from "./usePlayer";
import { mockApiResponse } from "../test-utils";

beforeEach(() => {
  localStorage.clear();
  // Mock HTMLAudioElement
  window.HTMLAudioElement.prototype.play = vi.fn(() => Promise.resolve());
  window.HTMLAudioElement.prototype.pause = vi.fn();
});

/**
 * Crea un elemento de audio mock con las propiedades que usePlayer necesita.
 * @param {number} duration - duración en segundos del stream
 * @param {boolean} playSucceeds - si play() resuelve o rechaza
 */
function createMockAudio(duration = 200, playSucceeds = true) {
  const audio = new Audio();
  Object.defineProperty(audio, "duration", { value: duration, writable: true });
  audio.play = vi.fn(() =>
    playSucceeds ? Promise.resolve() : Promise.reject(new Error("play failed")),
  );
  audio.pause = vi.fn();
  audio.src = "";
  audio.currentTime = 0;
  audio.volume = 0.7;
  return audio;
}

/**
 * Mockea fetch para que /stream-url/* devuelva una URL reproducible.
 * Sin esto, el crossfade aborta al no poder obtener el stream de la
 * siguiente canción. Devuelve el spy para poder restaurarlo.
 * `queueTracks` (opcional) es lo que responde GET /queue/{id}: las
 * canciones relacionadas que appendRecommendations añade bajo la cola.
 */
function mockStreamFetch(queueTracks = []) {
  return vi.spyOn(globalThis, "fetch").mockImplementation((url) => {
    const u = String(url);
    if (u.includes("/stream-url/")) {
      return Promise.resolve({
        ok: true,
        status: 200,
        headers: { get: () => "application/json" },
        json: () =>
          Promise.resolve({
            url: "https://stream.example.com/audio.mp4",
            headers: {},
            duration: 200,
          }),
        text: () => Promise.resolve(""),
      });
    }
    if (u.includes("/queue/feedback")) {
      return Promise.resolve({
        ok: true,
        status: 200,
        headers: { get: () => "application/json" },
        json: () => Promise.resolve({}),
        text: () => Promise.resolve("{}"),
      });
    }
    if (u.includes("/queue/")) {
      return Promise.resolve({
        ok: true,
        status: 200,
        headers: { get: () => "application/json" },
        json: () => Promise.resolve({ tracks: queueTracks }),
        text: () => Promise.resolve(""),
      });
    }
    // Resto de endpoints (lyrics, feedback) → respuesta vacía válida
    return Promise.resolve({
      ok: true,
      status: 200,
      headers: { get: () => "application/json" },
      json: () => Promise.resolve({}),
      text: () => Promise.resolve("{}"),
    });
  });
}

/**
 * Como mockStreamFetch pero CAPTURA los bodies de POST /queue/feedback,
 * para verificar a qué canción se le envía el feedback "complete" (B7).
 */
function mockFetchCaptureFeedback() {
  const feedbackBodies = [];
  const spy = vi.spyOn(globalThis, "fetch").mockImplementation((url, init) => {
    const u = String(url);
    if (u.includes("/queue/feedback")) {
      try {
        feedbackBodies.push(JSON.parse(init.body));
      } catch {}
    }
    if (u.includes("/stream-url/")) {
      return Promise.resolve({
        ok: true,
        status: 200,
        headers: { get: () => "application/json" },
        json: () =>
          Promise.resolve({
            url: "https://stream.example.com/audio.mp4",
            headers: {},
            duration: 200,
          }),
        text: () => Promise.resolve(""),
      });
    }
    return Promise.resolve({
      ok: true,
      status: 200,
      headers: { get: () => "application/json" },
      json: () => Promise.resolve({}),
      text: () => Promise.resolve("{}"),
    });
  });
  return { feedbackBodies, spy };
}

describe("usePlayer", () => {
  // Estado inicial

  it("should start with default state", () => {
    const { result } = renderHook(() => usePlayer());
    expect(result.current.currentSong).toBeNull();
    expect(result.current.queue).toEqual([]);
    expect(result.current.isPlaying).toBe(false);
    expect(result.current.streamLoading).toBe(false);
    expect(result.current.duration).toBe(0);
    expect(result.current.volume).toBe(0.7);
    expect(result.current.crossfadeDuration).toBe(0);
    expect(result.current.shuffleActive).toBe(false);
    expect(result.current.repeatMode).toBe("off");
    expect(result.current.lyricsOpen).toBe(false);
  });

  it("should use initialCrossfade parameter", () => {
    const { result } = renderHook(() => usePlayer(null, [], 7));
    expect(result.current.crossfadeDuration).toBe(7);
  });

  // Volumen

  it("should clamp volume between 0 and 1", () => {
    const { result } = renderHook(() => usePlayer());
    act(() => result.current.handleVolume(1.5));
    expect(result.current.volume).toBe(1);
    act(() => result.current.handleVolume(-1));
    expect(result.current.volume).toBe(0);
  });

  it("should persist volume to localStorage", () => {
    const { result } = renderHook(() => usePlayer());
    act(() => result.current.handleVolume(0.5));
    expect(localStorage.getItem("sw_volume")).toBe("0.5");
  });

  it("should apply the volume set via handleVolume", () => {
    const { result } = renderHook(() => usePlayer());
    act(() => result.current.handleVolume(0.3));
    expect(result.current.volume).toBe(0.3);
    expect(localStorage.getItem("sw_volume")).toBe("0.3");
  });

  // Cola

  it("should add songs to queue", () => {
    const { result } = renderHook(() => usePlayer());
    const song = { videoId: "abc", title: "Test" };
    act(() => result.current.addToQueue(song));
    expect(result.current.queue).toEqual([song]);
  });

  it("should add multiple songs to queue", () => {
    const { result } = renderHook(() => usePlayer());
    act(() => result.current.addToQueue({ videoId: "a" }));
    act(() => result.current.addToQueue({ videoId: "b" }));
    expect(result.current.queue).toHaveLength(2);
  });

  it("should not add duplicate songs to queue", () => {
    const { result } = renderHook(() => usePlayer());
    const song = { videoId: "abc", title: "Test" };
    act(() => result.current.addToQueue(song));
    act(() => result.current.addToQueue(song));
    expect(result.current.queue).toEqual([song]);
    expect(result.current.queue).toHaveLength(1);
  });

  it("should not duplicate songs via playNext", () => {
    const { result } = renderHook(() => usePlayer());
    const song = { videoId: "abc", title: "Test" };
    act(() => result.current.setQueue([{ videoId: "first" }, song]));
    act(() => result.current.setQueueIndex(0));
    act(() => result.current.playNext(song));
    // Song should still be in the queue once (moved to next position)
    const matches = result.current.queue.filter((s) => s.videoId === "abc");
    expect(matches).toHaveLength(1);
  });

  // Repeat mode

  it("should cycle repeatMode: off → all → one → off", () => {
    const { result } = renderHook(() => usePlayer());
    expect(result.current.repeatMode).toBe("off");
    act(() => result.current.toggleRepeatMode());
    expect(result.current.repeatMode).toBe("all");
    act(() => result.current.toggleRepeatMode());
    expect(result.current.repeatMode).toBe("one");
    act(() => result.current.toggleRepeatMode());
    expect(result.current.repeatMode).toBe("off");
  });

  // Toggle play

  it("should do nothing on togglePlay when no song is loaded", () => {
    const { result } = renderHook(() => usePlayer());
    act(() => result.current.togglePlay());
    expect(result.current.isPlaying).toBe(false);
  });

  it("should pause when currently playing", () => {
    const audio = createMockAudio();
    const { result } = renderHook(() => usePlayer());
    result.current.audioRef.current = audio;
    act(() => {
      result.current.setCurrentSong({ videoId: "test" });
      result.current.setIsPlaying(true);
    });
    act(() => result.current.togglePlay());
    expect(audio.pause).toHaveBeenCalled();
    expect(result.current.isPlaying).toBe(false);
  });

  it("should play when paused", () => {
    const audio = createMockAudio();
    const { result } = renderHook(() => usePlayer());
    result.current.audioRef.current = audio;
    act(() => {
      result.current.setCurrentSong({ videoId: "test" });
      result.current.setIsPlaying(false);
    });
    act(() => result.current.togglePlay());
    expect(audio.play).toHaveBeenCalled();
    expect(result.current.isPlaying).toBe(true);
  });

  // Seek

  it("should update audio currentTime on seek", () => {
    const audio = createMockAudio();
    const { result } = renderHook(() => usePlayer());
    result.current.audioRef.current = audio;
    act(() => result.current.handleSeek(42));
    expect(audio.currentTime).toBe(42);
    expect(result.current.progressRef.current).toBe(42);
  });

  it("reanuda si el motor pausa el audio al buscar (stream sin rangos)", () => {
    const audio = createMockAudio();
    Object.defineProperty(audio, "paused", { value: false, writable: true, configurable: true });
    const { result } = renderHook(() => usePlayer());
    result.current.audioRef.current = audio;

    act(() => result.current.handleSeek(42));
    // El fallback de yt-dlp no soporta rangos y deja el elemento en pausa.
    audio.paused = true;
    act(() => audio.dispatchEvent(new Event("seeked")));

    expect(audio.play).toHaveBeenCalled();
  });

  // Next / Prev con cola

  it("should advance queueIndex on handleNext (queue stays intact)", async () => {
    const mockFetch = vi
      .spyOn(globalThis, "fetch")
      .mockResolvedValue(
        mockApiResponse({ url: "https://stream.example.com/audio", headers: {}, duration: 200 }),
      );
    const audio = createMockAudio();

    const { result } = renderHook(() => usePlayer());
    result.current.audioRef.current = audio;

    act(() => {
      result.current.setQueue([
        { videoId: "song1", title: "Song 1" },
        { videoId: "song2", title: "Song 2" },
        { videoId: "song3", title: "Song 3" },
      ]);
      result.current.setQueueIndex(0);
      result.current.setCurrentSong({ videoId: "song1", title: "Song 1" });
    });
    expect(result.current.queue).toHaveLength(3);

    await act(async () => {
      await result.current.handleNext();
    });

    // Queue stays intact (3 songs), only queueIndex advances
    expect(result.current.queue).toHaveLength(3);
    expect(result.current.currentSong?.videoId).toBe("song2");
    mockFetch.mockRestore();
  });

  it("should restart current song on prev if > 3 seconds in", () => {
    const audio = createMockAudio();
    audio.currentTime = 10;
    const { result } = renderHook(() => usePlayer());
    result.current.audioRef.current = audio;

    act(() => result.current.handlePrev());
    expect(audio.currentTime).toBe(0);
  });

  it("should play previous result on prev if < 3 seconds in", () => {
    const audio = createMockAudio();
    audio.currentTime = 1;

    const results = [
      { videoId: "first", title: "First" },
      { videoId: "second", title: "Second" },
    ];

    const { result } = renderHook(() => usePlayer(null, results));
    result.current.audioRef.current = audio;

    act(() => {
      result.current.setCurrentSong(results[1]);
    });

    act(() => result.current.handlePrev());
    // Should try to play the previous result (playSong is async but calls fetch)
    expect(result.current.streamLoading).toBe(true);
  });

  // playSong

  it("playSong should return early if no videoId", async () => {
    const { result } = renderHook(() => usePlayer());
    await act(async () => {
      await result.current.playSong({ title: "No ID" });
    });
    expect(result.current.streamLoading).toBe(false);
  });

  it("playSong should return early if no audio element", async () => {
    const { result } = renderHook(() => usePlayer());
    result.current.audioRef.current = null;
    await act(async () => {
      await result.current.playSong({ videoId: "test123" });
    });
    expect(result.current.streamLoading).toBe(false);
  });

  //  B2: el crossfade debe usar la canción REAL, no un closure stale

  it("crossfade should advance to the next song (B2)", async () => {
    // Verifica que el crossfade completa la transición a la siguiente
    // canción de la cola y limpia el flag de crossfade activo.
    // crossfadeDuration = 1s → el fade completo tarda ~1s (observable en test).
    const mockFetch = mockStreamFetch();
    const { result } = renderHook(() => usePlayer(null, [], 1));

    const songA = { videoId: "songA", title: "Song A", artist: "Artist A" };
    const songB = { videoId: "songB", title: "Song B", artist: "Artist B" };

    result.current.audioRef.current = createMockAudio(200);
    result.current.nextAudioRef.current = createMockAudio(200);

    // Reproducir songA y configurar la cola con songB a continuación
    await act(async () => {
      await result.current.playSong(songA);
      result.current.setQueue([songA, songB]);
      result.current.setQueueIndex(0);
      result.current.setCurrentSong(songA);
      result.current.currentlyPlayingSongRef.current = songA;
    });
    expect(result.current.currentSong?.videoId).toBe("songA");

    // Colocar el progreso en el rango de disparo: timeLeft ∈ (0.5, 1.2]
    act(() => {
      result.current.progressRef.current = 199.2; // timeLeft = 0.8s
      result.current.setDuration(200);
      result.current.setIsPlaying(true);
    });

    // Esperar al tick de 300ms + el fade de 1s
    await act(async () => {
      await new Promise((r) => setTimeout(r, 1700));
    });

    // El crossfade completó la transición a la siguiente canción
    expect(result.current.currentSong?.videoId).toBe("songB");
    expect(result.current.streamLoading).toBe(false);

    // El flag de crossfade activo se limpia al completar.
    // Usamos waitFor porque, con progressRef congelado en el test, el
    // intervalo puede re-disparar transitoriamente antes de que el
    // queueIndex actualizado haga que el siguiente spawn sea no-op.
    await waitFor(() => {
      expect(result.current.crossfadeActiveRef.current).toBe(false);
    });
    mockFetch.mockRestore();
  });

  it("crossfade completa aunque requestAnimationFrame esté pausado (ventana oculta)", async () => {
    // En segundo plano WebKitGTK pausa rAF: el fade debe avanzar por el
    // setTimeout de respaldo y no quedarse con nextAudio.volume = 0.
    const rafOriginal = globalThis.requestAnimationFrame;
    const cafOriginal = globalThis.cancelAnimationFrame;
    globalThis.requestAnimationFrame = () => 1;
    globalThis.cancelAnimationFrame = () => {};
    const mockFetch = mockStreamFetch();
    try {
      const { result } = renderHook(() => usePlayer(null, [], 0.4));
      const songA = { videoId: "cfBgA", title: "Song A", duration: 200 };
      const songB = { videoId: "cfBgB", title: "Song B", duration: 200 };
      result.current.audioRef.current = createMockAudio(200);
      result.current.nextAudioRef.current = createMockAudio(200);

      await act(async () => {
        await result.current.playSong(songA);
        result.current.setQueue([songA, songB]);
        result.current.setQueueIndex(0);
        result.current.setCurrentSong(songA);
        result.current.setDuration(200);
        result.current.progressRef.current = 199.45; // timeLeft 0.55
        result.current.setIsPlaying(true);
      });

      await act(async () => {
        await new Promise((r) => setTimeout(r, 1600));
      });

      expect(result.current.currentSong?.videoId).toBe("cfBgB");
      expect(result.current.crossfadeActiveRef.current).toBe(false);
      // El audio actual (ya B) quedó con volumen audible, no en 0.
      expect(result.current.audioRef.current.volume).toBeCloseTo(0.7);
    } finally {
      globalThis.requestAnimationFrame = rafOriginal;
      globalThis.cancelAnimationFrame = cafOriginal;
      mockFetch.mockRestore();
    }
  });

  it("no adelanta el crossfade con la página oculta (otro escritorio)", async () => {
    Object.defineProperty(document, "visibilityState", {
      value: "hidden",
      configurable: true,
    });
    const mockFetch = mockStreamFetch();
    try {
      const { result } = renderHook(() => usePlayer(null, [], 1));
      const songA = { videoId: "cfHidA", title: "Song A", duration: 200 };
      const songB = { videoId: "cfHidB", title: "Song B", duration: 200 };
      result.current.audioRef.current = createMockAudio(200);
      result.current.nextAudioRef.current = createMockAudio(200);

      await act(async () => {
        await result.current.playSong(songA);
        result.current.setQueue([songA, songB]);
        result.current.setQueueIndex(0);
        result.current.setCurrentSong(songA);
        result.current.setDuration(200);
        result.current.progressRef.current = 199.2;
        result.current.setIsPlaying(true);
      });

      await act(async () => {
        await new Promise((r) => setTimeout(r, 700));
      });

      expect(result.current.crossfadeActiveRef.current).toBe(false);
      expect(result.current.currentSong?.videoId).toBe("cfHidA");
    } finally {
      delete document.visibilityState;
      mockFetch.mockRestore();
    }
  });

  it("crossfade should NOT start when playSong is running (B3 mutex)", async () => {
    // Verifica el mutex de B3: spawnCrossfade no inicia un crossfade si
    // crossfadePendingRef está activo (es decir, si playSong está corriendo).
    //
    // Se mockea el stream fetch para que, SI el mutex fallara, el crossfade
    // sí pudiera arrancar — así el test es significativo y no pasa por accidente.
    // crossfadeDuration = 10s → si el mutex fallara, el crossfade seguiría
    // activo tras 600ms y el assert lo detectaría.
    const mockFetch = mockStreamFetch();
    const { result } = renderHook(() => usePlayer(null, [], 10));

    const songA = { videoId: "songA", title: "Song A" };
    const songB = { videoId: "songB", title: "Song B" };

    result.current.audioRef.current = createMockAudio(200);
    result.current.nextAudioRef.current = createMockAudio(200);

    await act(async () => {
      await result.current.playSong(songA);
      result.current.setQueue([songA, songB]);
      result.current.setQueueIndex(0);
      result.current.setCurrentSong(songA);
    });

    // Simular que playSong está en ejecución
    result.current.crossfadePendingRef.current = true;

    result.current.progressRef.current = 199.2; // timeLeft = 0.8s
    result.current.setDuration(200);
    result.current.setIsPlaying(true);

    await act(async () => {
      await new Promise((r) => setTimeout(r, 600));
    });

    // El crossfade NO debe haberse iniciado (mutex bloqueó el spawn)
    expect(result.current.crossfadeActiveRef.current).toBe(false);
    // La canción actual sigue siendo songA
    expect(result.current.currentSong?.videoId).toBe("songA");

    // Limpiar para no afectar a otros tests
    result.current.crossfadePendingRef.current = false;
    mockFetch.mockRestore();
  });

  //  B3: abortar crossfade al saltar manualmente

  it("handleNext should abort an active crossfade and play the next song (B3)", async () => {
    // Con un crossfade de duración larga (12s) el fade no termina dentro
    // de la ventana del test, así que podemos observar el abort.
    // crossfadeDuration = 10s → el fade sigue en curso cuando saltamos.
    const mockFetch = mockStreamFetch();
    const { result } = renderHook(() => usePlayer(null, [], 10));

    const song1 = { videoId: "s1", title: "Song 1" };
    const song2 = { videoId: "s2", title: "Song 2" };
    const song3 = { videoId: "s3", title: "Song 3" };

    result.current.audioRef.current = createMockAudio(200);
    result.current.nextAudioRef.current = createMockAudio(200);

    await act(async () => {
      await result.current.playSong(song1);
      result.current.setQueue([song1, song2, song3]);
      result.current.setQueueIndex(0);
      result.current.setCurrentSong(song1);
    });

    // Disparar el crossfade: timeLeft ∈ (0.5, 10.2]
    act(() => {
      result.current.progressRef.current = 199.2; // timeLeft = 0.8s
      result.current.setDuration(200);
      result.current.setIsPlaying(true);
    });

    // Esperar a que el intervalo de 300ms lo dispare
    await act(async () => {
      await new Promise((r) => setTimeout(r, 400));
    });

    // El crossfade debe estar en curso (10s de duración, no ha terminado)
    expect(result.current.crossfadeActiveRef.current).toBe(true);
    const audio2 = result.current.nextAudioRef.current;

    // Saltar manualmente durante el crossfade
    await act(async () => {
      await result.current.handleNext();
    });

    // El crossfade fue abortado y la siguiente canción se reproduce
    expect(result.current.crossfadeActiveRef.current).toBe(false);
    expect(result.current.currentSong?.videoId).toBe("s2");
    expect(result.current.queueIndex).toBe(1);
    expect(result.current.streamLoading).toBe(false);
    // El fade-in llegó a ARRANCAR (play llamado sobre el audio siguiente)
    expect(audio2.play).toHaveBeenCalled();
    mockFetch.mockRestore();
  });

  //  Correcciones del crossfade: cancelación, volumen, repeat-one y feedback

  it("cancelCrossfade should restore volume and clear the fade-in audio", async () => {
    // Antes: al saltar en medio de un crossfade, el audio quedaba a mitad del
    // fade (ej: 0.3) y el src del audio actual se borraba. Ahora el volumen se
    // restaura y solo el audio del fade-in se detiene/vacía.
    const mockFetch = mockStreamFetch();
    const { result } = renderHook(() => usePlayer(null, [], 10));

    const songA = { videoId: "songA", title: "Song A" };
    const songB = { videoId: "songB", title: "Song B" };

    result.current.audioRef.current = createMockAudio(200);
    result.current.nextAudioRef.current = createMockAudio(200);

    await act(async () => {
      await result.current.playSong(songA);
      result.current.setQueue([songA, songB]);
      result.current.setQueueIndex(0);
      result.current.setCurrentSong(songA);
      result.current.progressRef.current = 199.2;
      result.current.setDuration(200);
      result.current.setIsPlaying(true);
    });

    await act(async () => {
      await new Promise((r) => setTimeout(r, 400));
    });
    expect(result.current.crossfadeActiveRef.current).toBe(true);

    const audio1 = result.current.audioRef.current;
    const audio2 = result.current.nextAudioRef.current;
    // El fade-in arrancó: el elemento siguiente usa el proxy con Range
    expect(audio2.getAttribute("src")).toContain("/stream/play/songB");

    act(() => result.current.cancelCrossfade());

    // Crossfade cancelado, volumen restaurado y audio del fade-in vaciado
    expect(result.current.crossfadeActiveRef.current).toBe(false);
    expect(audio1.volume).toBe(0.7);
    expect(audio2.getAttribute("src")).toBe("");
    mockFetch.mockRestore();
  });

  it("togglePlay should pause and cancel an active crossfade", async () => {
    // Antes: pausar en medio de un crossfade solo pausaba el audio actual;
    // el fade seguía y la música continuaba pese a la pausa.
    const mockFetch = mockStreamFetch();
    const { result } = renderHook(() => usePlayer(null, [], 10));

    const songA = { videoId: "songA", title: "Song A" };
    const songB = { videoId: "songB", title: "Song B" };

    result.current.audioRef.current = createMockAudio(200);
    result.current.nextAudioRef.current = createMockAudio(200);

    await act(async () => {
      await result.current.playSong(songA);
      result.current.setQueue([songA, songB]);
      result.current.setQueueIndex(0);
      result.current.setCurrentSong(songA);
      result.current.progressRef.current = 199.2;
      result.current.setDuration(200);
      result.current.setIsPlaying(true);
    });

    await act(async () => {
      await new Promise((r) => setTimeout(r, 400));
    });
    expect(result.current.crossfadeActiveRef.current).toBe(true);

    const audio2 = result.current.nextAudioRef.current;
    act(() => result.current.togglePlay());

    expect(result.current.isPlaying).toBe(false);
    expect(result.current.crossfadeActiveRef.current).toBe(false);
    // El audio del fade-in quedó detenido y sin src
    expect(audio2.getAttribute("src")).toBe("");
    mockFetch.mockRestore();
  });

  it("playSong on the same song should pause and cancel an active crossfade", async () => {
    const mockFetch = mockStreamFetch();
    const { result } = renderHook(() => usePlayer(null, [], 10));

    const songA = { videoId: "songA", title: "Song A" };
    const songB = { videoId: "songB", title: "Song B" };

    result.current.audioRef.current = createMockAudio(200);
    result.current.nextAudioRef.current = createMockAudio(200);

    await act(async () => {
      await result.current.playSong(songA);
      result.current.setQueue([songA, songB]);
      result.current.setQueueIndex(0);
      result.current.setCurrentSong(songA);
      result.current.progressRef.current = 199.2;
      result.current.setDuration(200);
      result.current.setIsPlaying(true);
    });

    await act(async () => {
      await new Promise((r) => setTimeout(r, 400));
    });
    expect(result.current.crossfadeActiveRef.current).toBe(true);

    // Click en la misma canción (toggle pause) → también cancela el crossfade
    await act(async () => {
      await result.current.playSong(songA);
    });

    expect(result.current.isPlaying).toBe(false);
    expect(result.current.crossfadeActiveRef.current).toBe(false);
    expect(result.current.currentSong?.videoId).toBe("songA");
    mockFetch.mockRestore();
  });

  it("la misma canción CON contexto (initialQueue) pausa, no reinicia", async () => {
    // Regresión: el toggle era solo sin contexto — un clic en la misma
    // pista desde un álbum/playlist/favoritos REINICIABA desde 0.
    const mockFetch = mockStreamFetch();
    const { result } = renderHook(() => usePlayer(null, [], 10));

    const songA = { videoId: "songA", title: "Song A" };
    const songB = { videoId: "songB", title: "Song B" };
    const list = [songA, songB];

    result.current.audioRef.current = createMockAudio(200);

    await act(async () => {
      await result.current.playSong(songA, 0, false, list);
    });
    const audio = result.current.audioRef.current;
    expect(result.current.isPlaying).toBe(true);
    const srcAfterFirst = audio.getAttribute("src");
    expect(srcAfterFirst).toBeTruthy();
    const playCalls = audio.play.mock.calls.length;

    // Clic en la MISMA canción con la misma lista de contexto
    await act(async () => {
      await result.current.playSong(songA, 0, false, list);
    });

    expect(result.current.isPlaying).toBe(false); // pausó
    expect(audio.getAttribute("src")).toBe(srcAfterFirst); // sin recarga
    expect(audio.currentTime).toBe(0); // el reloj no se reinició
    expect(audio.play.mock.calls.length).toBe(playCalls); // sin play() nuevo
    expect(result.current.queueIndex).toBe(0);
    mockFetch.mockRestore();
  });

  it("tras la pausa, el segundo clic en la misma canción REANUDA", async () => {
    const mockFetch = mockStreamFetch();
    const { result } = renderHook(() => usePlayer(null, [], 10));

    const songA = { videoId: "songA", title: "Song A" };
    const songB = { videoId: "songB", title: "Song B" };
    const list = [songA, songB];

    result.current.audioRef.current = createMockAudio(200);

    await act(async () => {
      await result.current.playSong(songA, 0, false, list);
    });
    const audio = result.current.audioRef.current;
    const playCalls = audio.play.mock.calls.length;

    await act(async () => {
      await result.current.playSong(songA, 0, false, list); // pausa
    });
    expect(result.current.isPlaying).toBe(false);

    await act(async () => {
      await result.current.playSong(songA, 0, false, list); // reanuda
    });
    expect(result.current.isPlaying).toBe(true);
    expect(audio.play.mock.calls.length).toBe(playCalls + 1); // sí un play() nuevo
    expect(audio.getAttribute("src")).toBeTruthy(); // sin recarga
    mockFetch.mockRestore();
  });

  it("con contexto de OTRA lista, re-ancla la cola sin recargar el audio", async () => {
    // Canción sonando desde radio (cola = [songA]); el usuario abre una
    // playlist [songB, songA] y clica songA (la que suena): pausa Y la
    // cola pasa a ser la playlist con el índice en songA.
    const mockFetch = mockStreamFetch();
    const { result } = renderHook(() => usePlayer(null, [], 10));

    const songA = { videoId: "songA", title: "Song A" };
    const songB = { videoId: "songB", title: "Song B" };
    const playlist = [songB, songA];

    result.current.audioRef.current = createMockAudio(200);

    await act(async () => {
      await result.current.playSong(songA); // radio: cola [songA]
    });
    const audio = result.current.audioRef.current;
    const srcAfterFirst = audio.getAttribute("src");

    await act(async () => {
      await result.current.playSong(songA, 0, false, playlist);
    });

    expect(result.current.isPlaying).toBe(false);
    expect(result.current.queue.map((s) => s.videoId)).toEqual(["songB", "songA"]);
    expect(result.current.queueIndex).toBe(1);
    expect(audio.getAttribute("src")).toBe(srcAfterFirst); // sin recarga
    mockFetch.mockRestore();
  });

  it("startFrom explícito en la misma canción hace seek, no toggle", async () => {
    // Fallback del clic en la letra (onSeek ausente): playSong(song, time)
    // debe posicionar el reloj, no pausar.
    const mockFetch = mockStreamFetch();
    const { result } = renderHook(() => usePlayer(null, [], 10));

    const songA = { videoId: "songA", title: "Song A" };
    result.current.audioRef.current = createMockAudio(200);

    await act(async () => {
      await result.current.playSong(songA); // empieza en 0
    });

    await act(async () => {
      await result.current.playSong(songA, 30); // mismo vídeo + startFrom
    });

    expect(result.current.isPlaying).toBe(true);
    expect(result.current.audioRef.current.currentTime).toBe(30);
    mockFetch.mockRestore();
  });

  it("crossfade should NOT trigger in repeat-one mode", async () => {
    // Con repeat-one activo no hay "siguiente" que mezclar: el replay lo
    // maneja handleSongEnded al terminar de forma natural.
    const mockFetch = mockStreamFetch();
    const { result } = renderHook(() => usePlayer(null, [], 2));

    const songA = { videoId: "songA", title: "Song A" };
    const songB = { videoId: "songB", title: "Song B" };

    result.current.audioRef.current = createMockAudio(200);
    result.current.nextAudioRef.current = createMockAudio(200);

    await act(async () => {
      await result.current.playSong(songA);
      result.current.setQueue([songA, songB]);
      result.current.setQueueIndex(0);
      result.current.setCurrentSong(songA);
      result.current.toggleRepeatMode(); // repeatMode = "all"
      result.current.toggleRepeatMode(); // repeatMode = "one"
      result.current.progressRef.current = 199.2;
      result.current.setDuration(200);
      result.current.setIsPlaying(true);
    });

    await act(async () => {
      await new Promise((r) => setTimeout(r, 700));
    });

    // El crossfade no se disparó: la canción no cambió y el siguiente audio
    // nunca arrancó el fade-in.
    expect(result.current.currentSong?.videoId).toBe("songA");
    expect(result.current.crossfadeActiveRef.current).toBe(false);
    expect(result.current.nextAudioRef.current.play).not.toHaveBeenCalled();
    mockFetch.mockRestore();
  });

  it("crossfade complete feedback should go to the song that ENDED (B7)", async () => {
    // Antes: el feedback "complete" se enviaba con la canción NUEVA porque
    // currentlyPlayingSongRef ya había sido sobreescrita. Ahora se captura
    // la canción que sonaba ANTES del swap.
    const { feedbackBodies, spy } = mockFetchCaptureFeedback();
    const { result } = renderHook(() => usePlayer(null, [], 1));

    const songA = { videoId: "songA", title: "Song A", artist: "Artist A" };
    const songB = { videoId: "songB", title: "Song B", artist: "Artist B" };

    result.current.audioRef.current = createMockAudio(200);
    result.current.nextAudioRef.current = createMockAudio(200);

    await act(async () => {
      await result.current.playSong(songA);
      result.current.setQueue([songA, songB]);
      result.current.setQueueIndex(0);
      result.current.setCurrentSong(songA);
      result.current.currentlyPlayingSongRef.current = songA;
      result.current.progressRef.current = 199.2;
      result.current.setDuration(200);
      result.current.setIsPlaying(true);
    });

    // Esperar el disparo (300ms) + el fade (1s) + margen
    await act(async () => {
      await new Promise((r) => setTimeout(r, 1800));
    });

    expect(result.current.currentSong?.videoId).toBe("songB");

    const complete = feedbackBodies.filter((b) => b.action === "complete");
    expect(complete.length).toBeGreaterThan(0);
    // El feedback es para la canción que TERMINÓ, no para la nueva
    expect(complete[0].videoId).toBe("songA");
    expect(complete.some((b) => b.videoId === "songB")).toBe(false);

    spy.mockRestore();
  });

  it("crossfade honors shuffle: picks a random upcoming song (not only the next)", async () => {
    // Regresión: antes performCrossfade leía siempre queue[idx+1] → con
    // crossfade activo el aleatorio no hacía nada.
    const mockFetch = mockStreamFetch();
    const { result } = renderHook(() => usePlayer(null, [], 1)); // crossfade 1s

    const songA = { videoId: "cfA", title: "A" };
    const songB = { videoId: "cfB", title: "B" };
    const songC = { videoId: "cfC", title: "C" };
    const songD = { videoId: "cfD", title: "D" };

    result.current.audioRef.current = createMockAudio(200);
    result.current.nextAudioRef.current = createMockAudio(200);

    await act(async () => {
      await result.current.playSong(songA);
      result.current.setQueue([songA, songB, songC, songD]);
      result.current.setQueueIndex(0);
      result.current.setCurrentSong(songA);
      result.current.currentlyPlayingSongRef.current = songA;
      result.current.setShuffleActive(true);
      result.current.progressRef.current = 199.2;
      result.current.setDuration(200);
      result.current.setIsPlaying(true);
    });

    // Primera elección → última de las que quedan (cfD), no la siguiente
    // (cfB); cualquier spawn posterior (el monitor puede re-dispararse con
    // mocks que no emiten eventos) usa valores que no reordenan la cola.
    const rand = vi.spyOn(Math, "random").mockReturnValueOnce(0.999).mockReturnValue(0);
    await act(async () => {
      await new Promise((r) => setTimeout(r, 1800));
    });
    rand.mockRestore();

    // El crossfade eligió con shuffle: cfD, no cfB
    expect(result.current.currentSong?.videoId).toBe("cfD");
    // La elegida ocupa el hueco "siguiente" y la cola sigue intacta
    expect(result.current.queue).toHaveLength(4);
    expect(result.current.queue[1]?.videoId).toBe("cfD");
    expect(result.current.queueIndex).toBe(1);
    mockFetch.mockRestore();
  });

  //  handleSongEnded + repeat mode

  it("handleSongEnded should replay the same song in repeat-one mode", async () => {
    const { result } = renderHook(() => usePlayer());

    const song = { videoId: "loop", title: "Loop Song" };
    result.current.audioRef.current = createMockAudio(200);

    await act(async () => {
      await result.current.playSong(song);
      result.current.setQueue([song]);
      result.current.setQueueIndex(0);
      result.current.setCurrentSong(song);
      result.current.currentlyPlayingSongRef.current = song;
      // repeatMode = "one" (ciclo: off → all → one)
      result.current.toggleRepeatMode();
      result.current.toggleRepeatMode();
    });
    expect(result.current.repeatMode).toBe("one");

    // ended natural: ended=true e isPlaying sigue en true (nadie lo cambia).
    // Medir SOLO las llamadas de ESTE handleSongEnded (antes pasaba porque
    // play() ya se había llamado en el playSong inicial — test no-ops).
    const audio = result.current.audioRef.current;
    audio.currentTime = 200;
    result.current.progressRef.current = 200;
    Object.defineProperty(audio, "ended", { value: true, writable: true, configurable: true });
    const playMock = audio.play.mockClear();
    const pauseMock = audio.pause.mockClear();

    await act(async () => {
      await result.current.handleSongEnded();
    });

    // Debe REINICIAR desde 0 y seguir sonando — no pausar (bug del toggle
    // muerto: isPlaying=true tras el ended hacía pause() y nunca repetía).
    expect(result.current.currentSong?.videoId).toBe("loop");
    expect(playMock).toHaveBeenCalledTimes(1);
    expect(pauseMock).not.toHaveBeenCalled();
    expect(audio.currentTime).toBe(0);
    expect(result.current.progressRef.current).toBe(0);
    expect(result.current.isPlaying).toBe(true);
  });

  it("playSong same song with audio ended restarts from 0 instead of pausing", async () => {
    // Raíz del bug de repetir: el guard de "misma canción -> toggle" debe
    // distinguir "terminó" de "sonando" — tras ended, reanudar = repetir.
    const { result } = renderHook(() => usePlayer());
    const song = { videoId: "restart", title: "Restart" };
    result.current.audioRef.current = createMockAudio(200);

    await act(async () => {
      await result.current.playSong(song);
    });
    expect(result.current.isPlaying).toBe(true);

    const audio = result.current.audioRef.current;
    audio.currentTime = 199.9;
    result.current.progressRef.current = 199.9;
    Object.defineProperty(audio, "ended", { value: true, writable: true, configurable: true });
    const playMock = audio.play.mockClear();
    const pauseMock = audio.pause.mockClear();

    await act(async () => {
      await result.current.playSong(song, 0, true);
    });

    expect(playMock).toHaveBeenCalledTimes(1);
    expect(pauseMock).not.toHaveBeenCalled();
    expect(audio.currentTime).toBe(0);
    expect(result.current.progressRef.current).toBe(0);
    expect(result.current.isPlaying).toBe(true);
    // La cola no se toca (fromQueue) y no se dispara radio nueva
    expect(result.current.currentSong?.videoId).toBe("restart");
  });

  it("playSong usa el proxy del backend en el primer intento (sin pedir /stream-url)", async () => {
    let streamUrlCalls = 0;
    const fetchSpy = vi.spyOn(globalThis, "fetch").mockImplementation((url) => {
      const u = String(url);
      if (u.includes("/stream-url/")) streamUrlCalls += 1;
      if (u.includes("/queue/")) return jsonResponse({ tracks: [] });
      return jsonResponse({});
    });
    const audio = createMockAudio(200);
    const { result } = renderHook(() => usePlayer());
    result.current.audioRef.current = audio;

    await act(async () => {
      await result.current.playSong({ videoId: "proxyfirst", title: "Proxy" });
    });

    expect(audio.src).toContain("/stream/play/proxyfirst?quality=standard");
    expect(audio.src).not.toContain("stream.example.com");
    expect(streamUrlCalls).toBe(0);
    expect(audio.play).toHaveBeenCalledTimes(1);
    expect(result.current.streamLoading).toBe(false);
    fetchSpy.mockRestore();
  });

  it("playSong reintenta con la URL directa si el proxy falla", async () => {
    let playCalls = 0;
    const audio = createMockAudio(200);
    audio.play = vi.fn(() => {
      playCalls += 1;
      return playCalls === 1 ? Promise.reject(new Error("proxy caído")) : Promise.resolve();
    });
    const fetchSpy = vi.spyOn(globalThis, "fetch").mockImplementation((url) => {
      const u = String(url);
      if (u.includes("/stream-url/fallback")) {
        return jsonResponse({
          url: "https://stream.example.com/fallback.mp4",
          headers: {},
          duration: 200,
        });
      }
      if (u.includes("/queue/")) return jsonResponse({ tracks: [] });
      return jsonResponse({});
    });
    const { result } = renderHook(() => usePlayer());
    result.current.audioRef.current = audio;

    await act(async () => {
      await result.current.playSong({ videoId: "fallback", title: "Fallback" });
    });

    expect(audio.play).toHaveBeenCalledTimes(2);
    expect(audio.src).toBe("https://stream.example.com/fallback.mp4");
    expect(result.current.streamLoading).toBe(false);
    expect(result.current.isPlaying).toBe(true);
    fetchSpy.mockRestore();
  });

  it("playSong avisa con toast cuando fallan ambos intentos y no queda «sonando»", async () => {
    // Política de errores de reproducción (v1): ambos intentos fallidos →
    // mensaje flotante (variant "error") + isPlaying revertido a false.
    mockStreamFetch();
    const toast = vi.fn();
    const { result } = renderHook(() => usePlayer(toast));

    const song = { videoId: "dead-src-v1", title: "Src muerto" };
    result.current.audioRef.current = createMockAudio(200, false); // play() rechaza

    await act(async () => {
      await result.current.playSong(song);
    });

    expect(result.current.isPlaying).toBe(false);
    expect(toast).toHaveBeenCalledWith("No se pudo reproducir la canción", "error");
    expect(result.current.streamLoading).toBe(false);
  });

  it("togglePlay revierte a pausado si play() rechaza (no deja la UI «sonando»)", async () => {
    const { result } = renderHook(() => usePlayer());
    const song = { videoId: "resume-dead", title: "Reanudar muerta" };
    const audio = createMockAudio(200, false);
    Object.defineProperty(audio, "ended", { value: false, writable: true, configurable: true });
    result.current.audioRef.current = audio;

    await act(async () => {
      result.current.setCurrentSong(song);
    });
    await act(async () => {
      result.current.togglePlay();
    });

    await waitFor(() => expect(result.current.isPlaying).toBe(false));
    expect(audio.play).toHaveBeenCalledTimes(1);
  });

  /** Respuesta JSON válida para api.get en los tests de carrera de playSong. */
  function jsonResponse(data) {
    return Promise.resolve({
      ok: true,
      status: 200,
      headers: {
        get: (h) => (String(h).toLowerCase() === "content-type" ? "application/json" : null),
      },
      json: () => Promise.resolve(data),
      text: () => Promise.resolve(JSON.stringify(data)),
    });
  }

  it("playSong viejo no pisa ni pausa a la canción nueva cuando llega tarde", async () => {
    let resolveSlowPlay;
    const slowPlay = new Promise((r) => {
      resolveSlowPlay = r;
    });
    const fetchSpy = vi.spyOn(globalThis, "fetch").mockImplementation((url) => {
      const u = String(url);
      if (u.includes("/queue/")) return jsonResponse({ tracks: [] });
      return jsonResponse({});
    });
    const audio = createMockAudio(200);
    audio.play = vi
      .fn()
      .mockImplementationOnce(() => slowPlay)
      .mockResolvedValue(undefined);
    const { result } = renderHook(() => usePlayer());
    result.current.audioRef.current = audio;
    const slowSong = { videoId: "slow", title: "Lenta" };
    const fastSong = { videoId: "fast", title: "Nueva" };

    let pendingSlow;
    act(() => {
      pendingSlow = result.current.playSong(slowSong);
    });
    // El primer intento (proxy) ya arrancó play() y quedó pendiente.
    await waitFor(() => expect(audio.play).toHaveBeenCalledTimes(1));
    expect(result.current.currentSong?.videoId).toBe("slow");

    await act(async () => {
      await result.current.playSong(fastSong);
    });
    expect(result.current.currentSong?.videoId).toBe("fast");
    expect(audio.src).toContain("/stream/play/fast");
    expect(audio.play).toHaveBeenCalledTimes(2);

    await act(async () => {
      resolveSlowPlay();
      await pendingSlow;
    });

    expect(result.current.currentSong?.videoId).toBe("fast");
    expect(audio.src).toContain("/stream/play/fast");
    expect(audio.play).toHaveBeenCalledTimes(2);
    expect(result.current.isPlaying).toBe(true);
    expect(result.current.streamLoading).toBe(false);
    fetchSpy.mockRestore();
  });

  it("pausa el audio anterior mientras carga la canción nueva", async () => {
    let resolveNueva;
    const nuevaStream = new Promise((r) => {
      resolveNueva = r;
    });
    const fetchSpy = vi.spyOn(globalThis, "fetch").mockImplementation((url) => {
      const u = String(url);
      if (u.includes("/stream-url/nueva-slow")) {
        return nuevaStream.then(() =>
          jsonResponse({
            url: "https://stream.example.com/nueva-slow.mp4",
            headers: {},
            duration: 200,
          }),
        );
      }
      if (u.includes("/stream-url/vieja")) {
        return jsonResponse({
          url: "https://stream.example.com/vieja.mp4",
          headers: {},
          duration: 200,
        });
      }
      if (u.includes("/queue/")) return jsonResponse({ tracks: [] });
      return jsonResponse({});
    });
    const { result } = renderHook(() => usePlayer());
    const audio = createMockAudio(200);
    result.current.audioRef.current = audio;

    await act(async () => {
      await result.current.playSong({ videoId: "vieja", title: "Vieja" });
    });
    const pausas = audio.pause.mock.calls.length;

    let pending;
    act(() => {
      pending = result.current.playSong({ videoId: "nueva-slow", title: "Nueva" });
    });
    // La anterior deja de sonar de inmediato, antes de resolver el stream.
    expect(audio.pause.mock.calls.length).toBe(pausas + 1);
    expect(result.current.currentSong?.videoId).toBe("nueva-slow");
    expect(result.current.streamLoading).toBe(true);

    await act(async () => {
      resolveNueva();
      await pending;
    });
    expect(audio.src).toContain("nueva-slow");
    expect(result.current.isPlaying).toBe(true);
    expect(result.current.streamLoading).toBe(false);
    fetchSpy.mockRestore();
  });

  it("handleNext al final de la cola deja de reproducir (no queda en pausa falsa)", async () => {
    mockStreamFetch();
    const { result } = renderHook(() => usePlayer());
    const song = { videoId: "ultima", title: "Última" };
    result.current.audioRef.current = createMockAudio(200);

    await act(async () => {
      await result.current.playSong(song, 0, false, [song]);
    });
    expect(result.current.isPlaying).toBe(true);

    // Siguiente manual en la última: la canción sigue sonando, no se pausa.
    await act(async () => {
      await result.current.handleNext();
    });
    expect(result.current.isPlaying).toBe(true);

    // Fin natural: ya no suena nada y el botón debe volver a play.
    Object.defineProperty(result.current.audioRef.current, "ended", {
      value: true,
      configurable: true,
    });
    await act(async () => {
      await result.current.handleNext();
    });
    expect(result.current.isPlaying).toBe(false);
  });

  it("pausar mientras carga cancela el playSong pendiente", async () => {
    let resolvePlay;
    const pendingPlay = new Promise((r) => {
      resolvePlay = r;
    });
    const audio = createMockAudio(200);
    audio.play = vi.fn(() => pendingPlay);
    const { result } = renderHook(() => usePlayer());
    result.current.audioRef.current = audio;

    let pending;
    act(() => {
      pending = result.current.playSong({ videoId: "pausedload", title: "Lenta" });
    });
    await waitFor(() => expect(audio.play).toHaveBeenCalledTimes(1));
    expect(result.current.streamLoading).toBe(true);

    await act(async () => {
      result.current.togglePlay();
    });
    expect(result.current.isPlaying).toBe(false);
    expect(result.current.streamLoading).toBe(false);

    await act(async () => {
      resolvePlay();
      await pending;
    });

    // El playSong cancelado no reintenta ni reactiva la reproducción.
    expect(result.current.isPlaying).toBe(false);
    expect(result.current.streamLoading).toBe(false);
    expect(audio.play).toHaveBeenCalledTimes(1);
  });

  it("handleSongEnded should ignore the event while a crossfade is active", async () => {
    // crossfadeDuration = 10s → el fade sigue en curso al llamar handleSongEnded.
    const mockFetch = mockStreamFetch();
    const { result } = renderHook(() => usePlayer(null, [], 10));

    const song1 = { videoId: "s1", title: "Song 1" };
    const song2 = { videoId: "s2", title: "Song 2" };

    result.current.audioRef.current = createMockAudio(200);
    result.current.nextAudioRef.current = createMockAudio(200);

    await act(async () => {
      await result.current.playSong(song1);
      result.current.setQueue([song1, song2]);
      result.current.setQueueIndex(0);
      result.current.setCurrentSong(song1);
    });

    // Iniciar crossfade: timeLeft ∈ (0.5, 10.2]
    act(() => {
      result.current.progressRef.current = 199.2;
      result.current.setDuration(200);
      result.current.setIsPlaying(true);
    });

    await act(async () => {
      await new Promise((r) => setTimeout(r, 400));
    });
    expect(result.current.crossfadeActiveRef.current).toBe(true);

    // handleSongEnded debe retornar temprano (no abortar el crossfade)
    await act(async () => {
      await result.current.handleSongEnded();
    });

    // El crossfade sigue en curso
    expect(result.current.crossfadeActiveRef.current).toBe(true);
    expect(result.current.currentSong?.videoId).toBe("s1");
    mockFetch.mockRestore();
  });

  //  Manejo de cola: reorder / remove

  it("moveInQueue should reorder the queue and keep queueIndex in sync", () => {
    const { result } = renderHook(() => usePlayer());
    act(() => {
      result.current.setQueue([{ videoId: "a" }, { videoId: "b" }, { videoId: "c" }]);
      result.current.setQueueIndex(0);
    });

    // Mover "b" (index 1) al final
    act(() => result.current.moveInQueue(1, 2));

    expect(result.current.queue.map((s) => s.videoId)).toEqual(["a", "c", "b"]);
    // La canción actual (index 0) no se movió
    expect(result.current.queueIndex).toBe(0);
  });

  it("removeFromQueue should drop the song and adjust queueIndex", () => {
    const { result } = renderHook(() => usePlayer());
    act(() => {
      result.current.setQueue([{ videoId: "a" }, { videoId: "b" }, { videoId: "c" }]);
      result.current.setQueueIndex(2);
    });

    // Eliminar una canción ANTES de la actual → el índice baja a 1
    act(() => result.current.removeFromQueue(0));

    expect(result.current.queue.map((s) => s.videoId)).toEqual(["b", "c"]);
    expect(result.current.queueIndex).toBe(1);
  });

  //  Shuffle

  it("should toggle shuffleActive", () => {
    const { result } = renderHook(() => usePlayer());
    expect(result.current.shuffleActive).toBe(false);
    act(() => result.current.setShuffleActive(true));
    expect(result.current.shuffleActive).toBe(true);
    act(() => result.current.setShuffleActive(false));
    expect(result.current.shuffleActive).toBe(false);
  });

  it("shuffle should keep the queue length intact on next", async () => {
    const mockFetch = vi
      .spyOn(globalThis, "fetch")
      .mockResolvedValue(
        mockApiResponse({ url: "https://stream.example.com/audio", headers: {}, duration: 200 }),
      );
    const { result } = renderHook(() => usePlayer());

    result.current.audioRef.current = createMockAudio(200);

    act(() => {
      result.current.setQueue([
        { videoId: "s0" },
        { videoId: "s1" },
        { videoId: "s2" },
        { videoId: "s3" },
      ]);
      result.current.setQueueIndex(0);
      result.current.setCurrentSong({ videoId: "s0" });
      result.current.setShuffleActive(true);
    });

    await act(async () => {
      await result.current.handleNext();
    });

    // Pese al shuffle, no se pierden ni duplican canciones
    expect(result.current.queue).toHaveLength(4);
    expect(result.current.queueIndex).toBe(1);
    mockFetch.mockRestore();
  });

  // ── pickNextIdx: la elección de la próxima canción (compartida por        ─
  //    handleNext Y el crossfade — antes el crossfade la bypaseaba)          ─

  it("pickNextIdx: sequential when shuffle is off (-1 at the end)", () => {
    const q = [{ videoId: "a" }, { videoId: "b" }, { videoId: "c" }];
    expect(pickNextIdx(q, 0, false)).toBe(1);
    expect(pickNextIdx(q, -1, false)).toBe(0); // fuera de cola → la primera
    expect(pickNextIdx(q, 1, false)).toBe(2);
    expect(pickNextIdx(q, 2, false)).toBe(-1); // última: no hay siguiente
    expect(pickNextIdx([], 0, false)).toBe(-1);
  });

  it("pickNextIdx: with shuffle picks among the remaining of the SAME queue", () => {
    const q = [{ videoId: "a" }, { videoId: "b" }, { videoId: "c" }, { videoId: "d" }];
    const rand = vi.spyOn(Math, "random").mockReturnValue(0);
    expect(pickNextIdx(q, 0, true)).toBe(1); // 0 → primera de las que quedan
    rand.mockReturnValue(0.999);
    expect(pickNextIdx(q, 0, true)).toBe(3); // última de las que quedan
    expect(pickNextIdx(q, -1, true)).toBe(3); // fuera de cola → toda la cola
    rand.mockRestore();
    expect(pickNextIdx(q, 2, true)).toBe(3); // solo queda una
    expect(pickNextIdx(q, 3, true)).toBe(-1); // última: nada por reproducir
  });

  //  Regresión UI: la barra de progreso NO debe retroceder durante el crossfade
  //  Simula los eventos REALES del DOM (timeupdate/durationchange) con los
  //  dos <audio> del DOM y rAF real, como en la app.

  it("crossfade progress: display holds A during the fade and snaps to B's real time at swap", async () => {
    vi.useRealTimers();
    const mockFetch = mockStreamFetch();

    // Duraciones reales de la app: A=201s, B=200s, crossfade=3s
    const DUR_A = 201;
    const DUR_B = 200;
    const { result } = renderHook(() => usePlayer(null, [], 3));

    const songA = { videoId: "songA", title: "Song A", duration: DUR_A };
    const songB = { videoId: "songB", title: "Song B", duration: DUR_B };

    // Usar los <audio> REALES que App montaría (jsdom) — con rAF real.
    const audioA = new Audio();
    const audioB = new Audio();
    result.current.audioRef.current = audioA;
    result.current.nextAudioRef.current = audioB;

    const onTimeUpdateA = (e) => {
      const outgoing = e.target !== result.current.audioRef.current;
      if (outgoing && result.current.crossfadeActiveRef.current) return;
      result.current.progressRef.current = e.target.currentTime;
    };
    audioA.addEventListener("timeupdate", onTimeUpdateA);
    audioB.addEventListener("timeupdate", onTimeUpdateA);

    await act(async () => {
      await result.current.playSong(songA);
      result.current.setQueue([songA, songB]);
      result.current.setQueueIndex(0);
      result.current.setCurrentSong(songA);
      result.current.setDuration(DUR_A);
      result.current.setIsPlaying(true);
    });

    // Estado React de PlayerBar: se mantiene en otro array fuera de React
    // (simula los renders de PlayerBar con sus refs de pintado)
    const state = { duration: DUR_A, paintedDuration: null, paintedProgress: null, display: null };
    const paintProgress = () => {
      const raw = result.current.progressRef.current ?? 0;
      const stableDuration = state.paintedDuration ?? state.duration;
      let display = raw;
      if (display > stableDuration) display = stableDuration;
      state.display = display;
      state.paintedProgress = display;
      state.paintedDuration = state.duration;
    };
    paintProgress();
    const rafLoop = () => {
      paintProgress();
      rafId = requestAnimationFrame(rafLoop);
    };
    let rafId = requestAnimationFrame(rafLoop);

    // Simulación en tiempo real
    // t=0: A suena a 198 (le quedan 3.0s ≤ crossfade+0.2 = 3.2 → dispara)
    audioA.src = "https://stream.example.com/audio.mp4";
    audioA.currentTime = 198;
    audioA.dispatchEvent(new Event("timeupdate"));

    await act(async () => {
      await new Promise((r) => setTimeout(r, 500)); // el monitor dispara el crossfade (0.3s de intervalo)
    });
    expect(result.current.crossfadeActiveRef.current).toBe(true);

    // t=0.5s: B entra; su metadata llega — con el fix, audioA (SALIENTE) no
    // pisa duration con NaN
    audioB.src = "https://stream.example.com/audioB.mp4";
    audioB.dispatchEvent(new Event("loadedmetadata"));
    Object.defineProperty(audioB, "duration", { value: DUR_B, configurable: true });
    audioB.dispatchEvent(new Event("durationchange"));
    audioB.currentTime = 0.5;
    audioB.dispatchEvent(new Event("timeupdate")); // progressRef = 0.5
    const displayMidFade = state.display;
    const totalMidFade = state.paintedDuration;

    // t=1.0s: B en 1.0s — antes del fix, A también disparaba timeupdate y
    // (en el DOM real) el navegador habría seteado duration=NaN en A
    audioB.currentTime = 1.0;
    audioB.dispatchEvent(new Event("timeupdate"));
    const displayJustBeforeSwap = state.display;

    // t=3.5s: crossfade completado — performCrossfade hace el swap de refs.
    // Margen extra: fade de 3s que arranca a ~0.3-0.5s → termina a ~3.5s.
    await act(async () => {
      await new Promise((r) => setTimeout(r, 4200));
    });
    cancelAnimationFrame(rafId);

    // El swap ocurrió: el audio actual ahora es B
    expect(result.current.audioRef.current).toBe(audioB);
    expect(result.current.currentSong?.videoId).toBe("songB");
    expect(result.current.queueIndex).toBe(1);

    // Barra tras el swap: t≈1.5s de B
    result.current.progressRef.current = 1.5;
    state.duration = DUR_B;
    paintProgress();

    // ASSERTIONS CLAVE
    // 1. DURANTE el fade la barra NO retrocede: el display se mantiene en la
    //    posición de A (≈198s, sin saltar a la escala de B que recién entra).
    expect(displayMidFade).toBeGreaterThan(0);
    expect(displayMidFade).toBeLessThanOrEqual(displayJustBeforeSwap);
    // 2. EN el swap la barra adopta la posición REAL de B (≈1.5s): ni 0 ni el
    //    valor stale de A (198). Esto es DESEADO — usePlayer sincroniza
    //    progressRef con el currentTime real del nuevo audio tras el fade
    //    (evita mostrar ~180s stale hasta el próximo timeupdate).
    expect(state.display).toBe(1.5);
    expect(displayJustBeforeSwap).not.toBe(state.display);
    // 3. El rótulo de duración total NO cambió durante el fade (sigue A)
    expect(totalMidFade).toBe(DUR_A);
    // 4. ProgressRef no contiene NaN
    expect(Number.isNaN(result.current.progressRef.current)).toBe(false);

    audioA.removeEventListener("timeupdate", onTimeUpdateA);
    audioB.removeEventListener("timeupdate", onTimeUpdateA);
    mockFetch.mockRestore();
  });

  // Reglas de cola: contexto vs canción dentro/fuera de la cola

  it("browse click on a song already in the queue REBUILDS a fresh radio queue", async () => {
    const mockFetch = mockStreamFetch([
      { videoId: "rA", title: "RA" },
      { videoId: "rB", title: "RB" },
    ]);
    const audio = createMockAudio();

    const { result } = renderHook(() => usePlayer());
    result.current.audioRef.current = audio;

    act(() => {
      result.current.setQueue([
        { videoId: "s1", title: "S1" },
        { videoId: "s2", title: "S2" },
        { videoId: "s3", title: "S3" },
      ]);
      result.current.setQueueIndex(0);
      result.current.setCurrentSong({ videoId: "s1", title: "S1" });
    });

    await act(async () => {
      await result.current.playSong({ videoId: "s2", title: "S2" });
    });

    // La cola anterior NO se reutiliza: nueva radio alrededor de s2 con
    // relacionadas frescas (s1 y s3 desaparecen — refresco tipo YTM).
    await waitFor(() => expect(result.current.queue).toHaveLength(3));
    expect(result.current.queue.map((s) => s.videoId)).toEqual(["s2", "rA", "rB"]);
    expect(result.current.queueIndex).toBe(0);
    expect(result.current.currentSong?.videoId).toBe("s2");
    mockFetch.mockRestore();
  });

  it("queue panel click (fromQueue=true) keeps the queue and jumps in place", async () => {
    const mockFetch = mockStreamFetch();
    const audio = createMockAudio();

    const { result } = renderHook(() => usePlayer());
    result.current.audioRef.current = audio;

    act(() => {
      result.current.setQueue([
        { videoId: "s1", title: "S1" },
        { videoId: "s2", title: "S2" },
        { videoId: "s3", title: "S3" },
      ]);
      result.current.setQueueIndex(0);
      result.current.setCurrentSong({ videoId: "s1", title: "S1" });
    });

    await act(async () => {
      // El wrapper del panel pone el índice y marca fromQueue
      // (ver LyricsView: onPlaySong → setQueueIndex + playSong(s, 0, true))
      result.current.setQueueIndex(1);
      await result.current.playSong({ videoId: "s2", title: "S2" }, 0, true);
    });

    // La cola NO cambia: mismas canciones, mismo orden (en su lugar)
    expect(result.current.queue.map((s) => s.videoId)).toEqual(["s1", "s2", "s3"]);
    expect(result.current.queueIndex).toBe(1);
    expect(result.current.currentSong?.videoId).toBe("s2");

    // Sin fetch de recomendaciones (ajuste apagado por defecto)
    const recsCalls = mockFetch.mock.calls.filter(
      ([u]) => String(u).includes("/queue/") && !String(u).includes("feedback"),
    );
    expect(recsCalls).toHaveLength(0);
    mockFetch.mockRestore();
  });

  it("playSong outside the current queue rebuilds it as a new context", async () => {
    const mockFetch = mockStreamFetch();
    const audio = createMockAudio();

    const { result } = renderHook(() => usePlayer());
    result.current.audioRef.current = audio;

    act(() => {
      result.current.setQueue([
        { videoId: "s1", title: "S1" },
        { videoId: "s2", title: "S2" },
      ]);
      result.current.setQueueIndex(1);
      result.current.setCurrentSong({ videoId: "s2", title: "S2" });
    });

    await act(async () => {
      await result.current.playSong({ videoId: "outside1", title: "O" });
    });

    // Fuera de la cola → radio; si el backend no devuelve nada, queda la
    // cola mínima con la canción
    expect(result.current.queue.map((s) => s.videoId)).toEqual(["outside1"]);
    expect(result.current.queueIndex).toBe(0);
    mockFetch.mockRestore();
  });

  it("initialQueue: queueIndex points at the clicked track, not 0", async () => {
    const mockFetch = mockStreamFetch();
    const audio = createMockAudio();
    const ctx = [
      { videoId: "t0", title: "T0" },
      { videoId: "t1", title: "T1" },
      { videoId: "t2", title: "T2" },
    ];

    const { result } = renderHook(() => usePlayer());
    result.current.audioRef.current = audio;

    await act(async () => {
      await result.current.playSong(ctx[1], 0, false, ctx);
    });

    // La cola es solo el álbum y el índice apunta a la pista clickeada
    expect(result.current.queue.map((s) => s.videoId)).toEqual(["t0", "t1", "t2"]);
    expect(result.current.queueIndex).toBe(1);
    mockFetch.mockRestore();
  });

  it("re-selecting from the same album keeps the user's queue edits", async () => {
    const mockFetch = mockStreamFetch();
    const audio = createMockAudio();
    const ctx = [
      { videoId: "t0", title: "T0" },
      { videoId: "t1", title: "T1" },
      { videoId: "t2", title: "T2" },
    ];

    const { result } = renderHook(() => usePlayer());
    result.current.audioRef.current = audio;

    // 1) Monta el contexto del álbum
    await act(async () => {
      await result.current.playSong(ctx[0], 0, false, ctx);
    });
    expect(result.current.queue).toHaveLength(3);

    // 2) El usuario quita t1 de la cola (edición manual)
    act(() => {
      result.current.setQueue([ctx[0], ctx[2]]);
    });

    // 3) Clic en t2 desde la pantalla del álbum → la cola NO se resetea
    await act(async () => {
      await result.current.playSong(ctx[2], 0, false, ctx);
    });
    expect(result.current.queue.map((s) => s.videoId)).toEqual(["t0", "t2"]);
    expect(result.current.queueIndex).toBe(1);

    // 4) Clic en t1 (fuera de la cola viva) → sí reconstruye el contexto
    await act(async () => {
      await result.current.playSong(ctx[1], 0, false, ctx);
    });
    expect(result.current.queue.map((s) => s.videoId)).toEqual(["t0", "t1", "t2"]);
    expect(result.current.queueIndex).toBe(1);
    mockFetch.mockRestore();
  });

  it("queueRecommendations ON appends related songs below the queue", async () => {
    const mockFetch = mockStreamFetch([
      { videoId: "rec1", title: "R1" },
      { videoId: "rec2", title: "R2" },
      { videoId: "outside1", title: "dup" }, // duplicado de la actual → se filtra
    ]);
    const audio = createMockAudio();

    const { result } = renderHook(() => usePlayer(null, [], 0, "standard", "192", true));
    result.current.audioRef.current = audio;

    await act(async () => {
      await result.current.playSong({ videoId: "outside1", title: "O" });
    });
    await waitFor(() => expect(result.current.queue).toHaveLength(3));

    // Añadidas DEBAJO, sin mover la canción actual de su sitio
    expect(result.current.queue.map((s) => s.videoId)).toEqual(["outside1", "rec1", "rec2"]);
    expect(result.current.queueIndex).toBe(0);
    mockFetch.mockRestore();
  });

  it("queueRecommendations ON appends below an album context without moving the index", async () => {
    const mockFetch = mockStreamFetch([{ videoId: "recX", title: "RX" }]);
    const audio = createMockAudio();
    const ctx = [
      { videoId: "t0", title: "T0" },
      { videoId: "t1", title: "T1" },
      { videoId: "t2", title: "T2" },
    ];

    const { result } = renderHook(() => usePlayer(null, [], 0, "standard", "192", true));
    result.current.audioRef.current = audio;

    await act(async () => {
      await result.current.playSong(ctx[1], 0, false, ctx);
    });
    await waitFor(() => expect(result.current.queue).toHaveLength(4));

    // Cola = álbum + recomendaciones por debajo; índice intacto en la pista
    expect(result.current.queue.map((s) => s.videoId)).toEqual(["t0", "t1", "t2", "recX"]);
    expect(result.current.queueIndex).toBe(1);
    mockFetch.mockRestore();
  });

  it("queueRecommendations ON: elegir en la cola con ≤5 por debajo rellena el final sin tocar las existentes", async () => {
    const mockFetch = mockStreamFetch([
      { videoId: "rec1", title: "R1" },
      { videoId: "rec2", title: "R2" },
    ]);
    const audio = createMockAudio();
    const ctx = [
      { videoId: "t0", title: "T0" },
      { videoId: "t1", title: "T1" },
      { videoId: "t2", title: "T2" },
    ];

    const { result } = renderHook(() => usePlayer(null, [], 0, "standard", "192", true));
    result.current.audioRef.current = audio;
    act(() => {
      result.current.setQueue(ctx);
      result.current.setQueueIndex(2);
    });

    // Canción YA en la cola viva (clic en el panel: fromQueue) → solo
    // índice + relleno por debajo (0 por debajo)
    await act(async () => {
      await result.current.playSong(ctx[2], 0, true);
    });
    await waitFor(() => expect(result.current.queue).toHaveLength(5));

    // Invariante: la cola principal queda COMPLETA y en su orden;
    // lo nuevo entra SOLO por debajo.
    expect(result.current.queue.map((s) => s.videoId)).toEqual(["t0", "t1", "t2", "rec1", "rec2"]);
    expect(result.current.queueIndex).toBe(2);
    mockFetch.mockRestore();
  });

  it("queueRecommendations OFF: elegir en la cola no pide relleno (cola intacta)", async () => {
    const mockFetch = mockStreamFetch([{ videoId: "rec1", title: "R1" }]);
    const audio = createMockAudio();
    const ctx = [
      { videoId: "t0", title: "T0" },
      { videoId: "t1", title: "T1" },
      { videoId: "t2", title: "T2" },
    ];

    const { result } = renderHook(() => usePlayer(null, [], 0, "standard", "192", false));
    result.current.audioRef.current = audio;
    act(() => {
      result.current.setQueue(ctx);
      result.current.setQueueIndex(2);
    });

    await act(async () => {
      await result.current.playSong(ctx[2], 0, true);
    });

    expect(result.current.queue.map((s) => s.videoId)).toEqual(["t0", "t1", "t2"]);
    expect(result.current.queueIndex).toBe(2);
    const urls = mockFetch.mock.calls.map((c) => String(c[0])).join(" ");
    expect(urls).not.toContain("/queue/");
    mockFetch.mockRestore();
  });

  it("queueRecommendations ON: al avanzar desde el final sigue con la cola extra (no se para)", async () => {
    // IDs únicos: la caché del cliente api.get(/queue/...) es por URL y
    // los tests anteriores ya cachearon otros seeds.
    const mockFetch = mockStreamFetch([{ videoId: "rec1", title: "R1" }]);
    const audio = createMockAudio();
    const ctx = [
      { videoId: "a0", title: "A0" },
      { videoId: "a1", title: "A1" },
    ];

    const { result } = renderHook(() => usePlayer(null, [], 0, "standard", "192", true));
    result.current.audioRef.current = audio;
    act(() => {
      result.current.setQueue(ctx);
      result.current.setQueueIndex(1);
    });

    // Última canción de la cola (clic en la cola: fromQueue) → el relleno
    // entra por debajo
    await act(async () => {
      await result.current.playSong(ctx[1], 0, true);
    });
    await waitFor(() => expect(result.current.queue).toHaveLength(3));

    // Avanzar continúa en la extra en lugar de cortar
    await act(async () => {
      await result.current.handleNext();
    });
    expect(result.current.queueIndex).toBe(2);
    expect(result.current.currentSong.videoId).toBe("rec1");
    mockFetch.mockRestore();
  });

  it("queueRecommendations ON: handleNext en la última pide el relleno pendiente y sigue", async () => {
    let queueCalls = 0;
    const okJson = (data) =>
      Promise.resolve({
        ok: true,
        status: 200,
        headers: { get: () => "application/json" },
        json: () => Promise.resolve(data),
        text: () => Promise.resolve(""),
      });
    const mockFetch = vi.spyOn(globalThis, "fetch").mockImplementation((url) => {
      const u = String(url);
      if (u.includes("/stream-url/")) {
        return okJson({ url: "https://stream.example.com/audio.mp4", headers: {}, duration: 200 });
      }
      if (u.includes("/queue/feedback")) return okJson({});
      if (u.includes("/queue/")) {
        queueCalls += 1;
        // 1ª llamada (al empezar la última): aún sin relleno disponible;
        // 2ª (handleNext al final de la cola): sí → entra por debajo.
        return okJson({ tracks: queueCalls === 1 ? [] : [{ videoId: "rec1", title: "R1" }] });
      }
      return okJson({});
    });
    const audio = createMockAudio();
    // IDs únicos (la caché de api.get es por URL y otros tests ya usaron t*/ctx)
    const ctx = [
      { videoId: "b0", title: "B0" },
      { videoId: "b1", title: "B1" },
    ];

    const { result } = renderHook(() => usePlayer(null, [], 0, "standard", "192", true));
    result.current.audioRef.current = audio;
    act(() => {
      result.current.setQueue(ctx);
      result.current.setQueueIndex(1);
    });

    await act(async () => {
      await result.current.playSong(ctx[1], 0, true);
    });
    // La 1ª respuesta vino vacía → la cola sigue en su sitio
    expect(result.current.queue.map((s) => s.videoId)).toEqual(["b0", "b1"]);

    await act(async () => {
      await result.current.handleNext();
    });
    // El relleno pedido desde handleNext entra por debajo y se reproduce
    expect(queueCalls).toBeGreaterThanOrEqual(2);
    expect(result.current.queue.map((s) => s.videoId)).toEqual(["b0", "b1", "rec1"]);
    expect(result.current.queueIndex).toBe(2);
    expect(result.current.currentSong.videoId).toBe("rec1");
    mockFetch.mockRestore();
  });

  // RADIO: canción jugada fuera de la cola → [canción] + relacionadas

  it("fuera de la cola → RADIO siempre: [canción] + relacionadas aunque el ajuste esté OFF", async () => {
    const mockFetch = mockStreamFetch([
      { videoId: "rl1", title: "RL1" },
      { videoId: "rl2", title: "RL2" },
    ]);
    const audio = createMockAudio();

    const { result } = renderHook(() => usePlayer(null, [], 0, "standard", "192", false));
    result.current.audioRef.current = audio;

    await act(async () => {
      await result.current.playSong({ videoId: "seedradio", title: "Seed" });
    });

    await waitFor(() => expect(result.current.queue).toHaveLength(3));
    // Ni la lista de origen ni resultados de búsqueda: solo relacionadas
    expect(result.current.queue.map((s) => s.videoId)).toEqual(["seedradio", "rl1", "rl2"]);
    expect(result.current.queueIndex).toBe(0);
    expect(result.current.currentSong.videoId).toBe("seedradio");
    mockFetch.mockRestore();
  });

  it("la radio nunca se acaba: al final añade +5 sin borrar nada (sucesivo)", async () => {
    let queueCalls = 0;
    const okJson = (data) =>
      Promise.resolve({
        ok: true,
        status: 200,
        headers: { get: () => "application/json" },
        json: () => Promise.resolve(data),
        text: () => Promise.resolve(""),
      });
    const mockFetch = vi.spyOn(globalThis, "fetch").mockImplementation((url) => {
      const u = String(url);
      if (u.includes("/stream-url/")) {
        return okJson({ url: "https://stream.example.com/audio.mp4", headers: {}, duration: 200 });
      }
      if (u.includes("/queue/feedback")) return okJson({});
      if (u.includes("/queue/")) {
        queueCalls += 1;
        // 1ª llamada → radio inicial (2 relacionadas); después → lotes de +5
        if (queueCalls === 1) {
          return okJson({ tracks: [{ videoId: "r1" }, { videoId: "r2" }] });
        }
        const batch = queueCalls - 1; // 2 → b1*, 3 → b2*...
        return okJson({
          tracks: Array.from({ length: 5 }, (_, i) => ({ videoId: `b${batch}x${i}` })),
        });
      }
      return okJson({});
    });
    const audio = createMockAudio();

    const { result } = renderHook(() => usePlayer(null, [], 0, "standard", "192", false));
    result.current.audioRef.current = audio;

    // Radio inicial (con el ajuste OFF: la radio no depende de él)
    await act(async () => {
      await result.current.playSong({ videoId: "rs", title: "RS" });
    });
    await waitFor(() =>
      expect(result.current.queue.map((s) => s.videoId)).toEqual(["rs", "r1", "r2"]),
    );

    // Al final de la cola → "siguiente" extiende +5 por debajo
    act(() => {
      const last = result.current.queue.length - 1;
      result.current.setQueueIndex(last);
      result.current.setCurrentSong(result.current.queue[last]);
    });
    await act(async () => {
      await result.current.handleNext();
    });
    const afterFirst = result.current.queue.map((s) => s.videoId);
    expect(afterFirst).toEqual(["rs", "r1", "r2", "b1x0", "b1x1", "b1x2", "b1x3", "b1x4"]);
    expect(result.current.queueIndex).toBe(3);
    expect(result.current.currentSong.videoId).toBe("b1x0");

    // Segunda extensión → +5 más; los8 anteriores INTACTOS (nunca se borra)
    act(() => {
      const last = result.current.queue.length - 1;
      result.current.setQueueIndex(last);
      result.current.setCurrentSong(result.current.queue[last]);
    });
    await act(async () => {
      await result.current.handleNext();
    });
    const afterSecond = result.current.queue.map((s) => s.videoId);
    expect(afterSecond).toHaveLength(13);
    expect(afterSecond.slice(0, 8)).toEqual(afterFirst);
    expect(queueCalls).toBe(3);
    mockFetch.mockRestore();
  });

  it("elegir una canción de una lista navegable SIEMPRE reconstruye la radio (cola fresca)", async () => {
    const mockFetch = mockStreamFetch([
      { videoId: "pr1", title: "PR1" },
      { videoId: "pr2", title: "PR2" },
    ]);
    const audio = createMockAudio();

    const { result } = renderHook(() => usePlayer(null, [], 0, "standard", "192", false));
    result.current.audioRef.current = audio;

    await act(async () => {
      await result.current.playSong({ videoId: "pseed", title: "PS" });
    });
    await waitFor(() => expect(result.current.queue).toHaveLength(3));
    const before = result.current.queue.map((s) => s.videoId);

    // pr2 YA estaba en la cola vieja → aun así se reconstruye
    await act(async () => {
      await result.current.playSong({ videoId: "pr2", title: "PR2" });
    });

    // La cola vieja desaparece (pseed fuera) y la nueva empieza en pr2
    await waitFor(() => expect(result.current.queue.map((s) => s.videoId)).not.toEqual(before));
    expect(result.current.queue[0].videoId).toBe("pr2");
    expect(result.current.queue.map((s) => s.videoId)).not.toContain("pseed");
    expect(result.current.queueIndex).toBe(0);
    expect(result.current.currentSong?.videoId).toBe("pr2");
    mockFetch.mockRestore();
  });

  it("colección con el ajuste OFF: al final de la cola NO se radiada (se para)", async () => {
    const mockFetch = mockStreamFetch([{ videoId: "cr1", title: "CR1" }]);
    const audio = createMockAudio();
    const ctx = [
      { videoId: "c0", title: "C0" },
      { videoId: "c1", title: "C1" },
    ];

    const { result } = renderHook(() => usePlayer(null, [], 0, "standard", "192", false));
    result.current.audioRef.current = audio;

    await act(async () => {
      await result.current.playSong(ctx[1], 0, false, ctx);
    });
    expect(result.current.queue.map((s) => s.videoId)).toEqual(["c0", "c1"]);
    expect(result.current.queueIndex).toBe(1);

    await act(async () => {
      await result.current.handleNext();
    });

    // Sin radio ni recomendaciones: nada se añade ni se cambia
    expect(result.current.queue.map((s) => s.videoId)).toEqual(["c0", "c1"]);
    expect(result.current.queueIndex).toBe(1);
    expect(result.current.currentSong.videoId).toBe("c1");
    const relatedGets = mockFetch.mock.calls
      .map((c) => String(c[0]))
      .filter((u) => u.includes("/queue/") && !u.includes("/queue/feedback"));
    expect(relatedGets).toHaveLength(0);
    mockFetch.mockRestore();
  });

  it("local-first: suena el MP3 local aunque la canción tenga downloaded=false", async () => {
    const fetchSpy = vi.spyOn(globalThis, "fetch").mockImplementation((url) => {
      const u = String(url);
      if (u.includes("/stream/exists/localstale")) {
        return jsonResponse({ exists: true, coverLocal: "/music/covers/localstale.jpg" });
      }
      if (u.includes("/stream-url/")) {
        return jsonResponse({ url: "https://stream.example.com/remote.mp4", headers: {} });
      }
      if (u.includes("/queue/")) return jsonResponse({ tracks: [] });
      return jsonResponse({});
    });
    const audio = createMockAudio();
    const { result } = renderHook(() => usePlayer());
    result.current.audioRef.current = audio;

    await act(async () => {
      await result.current.playSong({ videoId: "localstale", title: "Local", downloaded: false });
    });

    expect(audio.src).toContain("/stream/localstale");
    expect(audio.src).not.toContain("stream.example.com");
    expect(result.current.currentSong.downloaded).toBe(true);
    expect(result.current.currentSong.coverLocal).toBe("/music/covers/localstale.jpg");
    expect(fetchSpy.mock.calls.some(([u]) => String(u).includes("/stream/exists/localstale"))).toBe(
      true,
    );
    fetchSpy.mockRestore();
  });

  it("descarga automática: baja en segundo plano la canción que suena y avisa", async () => {
    let exists = false;
    let posts = 0;
    const fetchSpy = vi.spyOn(globalThis, "fetch").mockImplementation((url, init) => {
      const u = String(url);
      if (u.includes("/stream/exists/autovid")) {
        return Promise.resolve({
          ok: true,
          status: 200,
          headers: { get: () => "application/json" },
          json: () =>
            Promise.resolve({ exists, coverLocal: exists ? "/music/covers/autovid.jpg" : "" }),
          text: () => Promise.resolve(""),
        });
      }
      if (u.includes("/download/autovid") && init?.method === "POST") {
        posts += 1;
        exists = true;
        return jsonResponse({ ok: true });
      }
      if (u.includes("/stream-url/")) {
        return jsonResponse({ url: "https://stream.example.com/auto.mp4", headers: {} });
      }
      if (u.includes("/queue/")) return jsonResponse({ tracks: [] });
      return jsonResponse({});
    });
    const onAutoDownloaded = vi.fn();
    const audio = createMockAudio();
    const { result } = renderHook(() =>
      usePlayer(null, [], 0, "standard", "192", false, true, onAutoDownloaded),
    );
    result.current.audioRef.current = audio;

    await act(async () => {
      await result.current.playSong({ videoId: "autovid", title: "Auto" });
    });
    expect(posts).toBe(0); // no compite con el arranque de la reproducción

    await act(async () => {
      await new Promise((r) => setTimeout(r, 1650)); // dispara el POST /download
    });
    await act(async () => {
      await new Promise((r) => setTimeout(r, 1400)); // polling de /stream/exists
    });

    expect(posts).toBe(1);
    expect(onAutoDownloaded).toHaveBeenCalledTimes(1);
    expect(result.current.currentSong.downloaded).toBe(true);
    expect(result.current.currentSong.coverLocal).toBe("/music/covers/autovid.jpg");
    fetchSpy.mockRestore();
  });

  it("descarga automática desactivada: no pide ninguna descarga", async () => {
    let posts = 0;
    const fetchSpy = vi.spyOn(globalThis, "fetch").mockImplementation((url, init) => {
      const u = String(url);
      if (u.includes("/download/") && init?.method === "POST") {
        posts += 1;
        return jsonResponse({ ok: true });
      }
      if (u.includes("/stream/exists/")) return jsonResponse({ exists: false });
      if (u.includes("/stream-url/")) {
        return jsonResponse({ url: "https://stream.example.com/noauto.mp4", headers: {} });
      }
      if (u.includes("/queue/")) return jsonResponse({ tracks: [] });
      return jsonResponse({});
    });
    const audio = createMockAudio();
    const { result } = renderHook(() =>
      usePlayer(null, [], 0, "standard", "192", false, false, vi.fn()),
    );
    result.current.audioRef.current = audio;

    await act(async () => {
      await result.current.playSong({ videoId: "noauto", title: "NoAuto" });
    });
    await act(async () => {
      await new Promise((r) => setTimeout(r, 1700));
    });

    expect(posts).toBe(0);
    fetchSpy.mockRestore();
  });

  it("recoverPlayback vuelve a cargar en la posición actual por el proxy", async () => {
    const fetchSpy = vi.spyOn(globalThis, "fetch").mockImplementation((url) => {
      const u = String(url);
      if (u.includes("/stream/exists/recov")) return jsonResponse({ exists: false });
      if (u.includes("/stream-url/")) {
        return jsonResponse({ url: "https://stream.example.com/recov.mp4", headers: {} });
      }
      if (u.includes("/queue/")) return jsonResponse({ tracks: [] });
      return jsonResponse({});
    });
    const audio = createMockAudio();
    const { result } = renderHook(() => usePlayer());
    result.current.audioRef.current = audio;

    await act(async () => {
      await result.current.playSong({ videoId: "recov", title: "Recuperar" });
    });
    audio.currentTime = 42;
    let ok = false;
    await act(async () => {
      ok = await result.current.recoverPlayback();
    });

    expect(ok).toBe(true);
    expect(audio.src).toContain("/stream/play/recov");
    expect(audio.src).toContain("quality=standard");
    expect(audio.currentTime).toBe(42);
    expect(audio.play).toHaveBeenCalledTimes(2);
    fetchSpy.mockRestore();
  });
});
