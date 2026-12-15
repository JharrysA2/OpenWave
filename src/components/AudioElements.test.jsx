import React, { createRef } from "react";
import { render, fireEvent } from "@testing-library/react";
import { describe, it, expect, vi, beforeEach } from "vitest";
import { AudioElements } from "./AudioElements";
import { api } from "../utils/api";

vi.mock("../utils/api", () => ({
  api: { logHistory: vi.fn(() => Promise.resolve()) },
}));

const SONG = { videoId: "ae_v1", title: "Canción" };

function setup({ pauseHistory = false, loadingRef } = {}) {
  const audioRef = createRef();
  const nextAudioRef = createRef();
  const progressRef = { current: 0 };
  const loggedSongRef = { current: null };
  const currentlyPlayingSongRef = { current: SONG };
  const setDuration = vi.fn();
  const setIsPlaying = vi.fn();
  const handleSongEnded = vi.fn();
  const toast = vi.fn();

  const utils = render(
    <AudioElements
      audioRef={audioRef}
      nextAudioRef={nextAudioRef}
      progressRef={progressRef}
      loggedSongRef={loggedSongRef}
      currentlyPlayingSongRef={currentlyPlayingSongRef}
      loadingRef={loadingRef}
      setDuration={setDuration}
      setIsPlaying={setIsPlaying}
      handleSongEnded={handleSongEnded}
      handleAudioError={() => {}}
      pauseHistory={pauseHistory}
      toast={toast}
    />,
  );

  return {
    utils,
    audioRef,
    nextAudioRef,
    progressRef,
    loggedSongRef,
    setDuration,
    setIsPlaying,
    handleSongEnded,
  };
}

function setTime(audio, seconds) {
  Object.defineProperty(audio, "currentTime", {
    value: seconds,
    writable: true,
    configurable: true,
  });
}

describe("AudioElements", () => {
  beforeEach(() => {
    vi.clearAllMocks();
  });

  it("renderiza los dos elementos de audio ocultos", () => {
    const { utils } = setup();
    expect(utils.container.querySelectorAll("audio").length).toBe(2);
  });

  it("registra la escucha a los 30 s (una sola vez por canción)", () => {
    const { audioRef, loggedSongRef } = setup();

    setTime(audioRef.current, 31);
    fireEvent.timeUpdate(audioRef.current);

    expect(api.logHistory).toHaveBeenCalledTimes(1);
    expect(api.logHistory).toHaveBeenCalledWith(SONG, expect.any(Function));

    // Segundo tick no duplica
    fireEvent.timeUpdate(audioRef.current);
    expect(api.logHistory).toHaveBeenCalledTimes(1);
    expect(loggedSongRef.current).toBe("ae_v1");
  });

  it("con «Pausar historial» activo NO registra la escucha", () => {
    const { audioRef, loggedSongRef } = setup({ pauseHistory: true });

    setTime(audioRef.current, 45);
    fireEvent.timeUpdate(audioRef.current);

    expect(api.logHistory).not.toHaveBeenCalled();
    // Tampoco se marca como logueado: al desactivarlo, la canción en curso
    // se registraría en el siguiente tick.
    expect(loggedSongRef.current).toBeNull();
  });

  it("actualiza progressRef en cada timeupdate", () => {
    const { audioRef, progressRef } = setup();

    setTime(audioRef.current, 12.5);
    fireEvent.timeUpdate(audioRef.current);

    expect(progressRef.current).toBe(12.5);
  });

  it("sincroniza isPlaying con los eventos reales del audio actual", () => {
    const { audioRef, nextAudioRef, setIsPlaying, handleSongEnded } = setup();

    fireEvent.playing(audioRef.current);
    expect(setIsPlaying).toHaveBeenLastCalledWith(true);

    fireEvent.pause(audioRef.current);
    expect(setIsPlaying).toHaveBeenLastCalledWith(false);

    // El audio entrante de un crossfade no puede pisar el estado del actual.
    setIsPlaying.mockClear();
    fireEvent.playing(nextAudioRef.current);
    fireEvent.pause(nextAudioRef.current);
    expect(setIsPlaying).not.toHaveBeenCalled();

    // Igual con ended: el audio entrante del crossfade no salta la canción.
    handleSongEnded.mockClear();
    fireEvent.ended(nextAudioRef.current);
    expect(handleSongEnded).not.toHaveBeenCalled();
    fireEvent.ended(audioRef.current);
    expect(handleSongEnded).toHaveBeenCalledTimes(1);
  });

  it("adopta la duración real del audio actual aunque loadingRef esté activo", () => {
    const { audioRef, nextAudioRef, setDuration } = setup({ loadingRef: { current: true } });
    const setDurationOf = (el, value) => {
      Object.defineProperty(el, "duration", { value, configurable: true });
      fireEvent.durationChange(el);
    };

    // La metadata de la canción nueva llega mientras loadingRef es true
    // (historial/quick-picks/descargas pueden traer duration 0): la barra
    // necesita la duración real para avanzar.
    setDurationOf(audioRef.current, 187.5);
    expect(setDuration).toHaveBeenLastCalledWith(187.5);

    // NaN/0 no pisan la duración válida y el audio entrante no la cambia.
    setDuration.mockClear();
    setDurationOf(audioRef.current, Number.NaN);
    setDurationOf(audioRef.current, 0);
    setDurationOf(nextAudioRef.current, 90);
    expect(setDuration).not.toHaveBeenCalled();
  });
});
