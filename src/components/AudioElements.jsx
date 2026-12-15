import React from "react";
import { api } from "../utils/api";

export function AudioElements({
  audioRef,
  nextAudioRef,
  progressRef,
  loggedSongRef,
  currentlyPlayingSongRef,
  loadingRef,
  setDuration,
  setIsPlaying,
  handleSongEnded,
  handleAudioError,
  pauseHistory = false,
  toast,
}) {
  const audioProps = {
    hidden: true,
    onTimeUpdate: (e) => {
      if (e.target !== audioRef.current) return;
      // Ignorar eventos del audio anterior mientras carga otra canción.
      if (loadingRef?.current) return;
      progressRef.current = e.target.currentTime;
      const song30 = currentlyPlayingSongRef.current;
      // Ajuste «Pausar historial de escuchas»: con él activo NO se registra
      // nada (ni se marca como logueado, para que al desactivarlo la canción
      // en curso se registre en el siguiente tick).
      if (
        !pauseHistory &&
        e.target.currentTime >= 30 &&
        song30 &&
        loggedSongRef.current !== song30.videoId
      ) {
        loggedSongRef.current = song30.videoId;
        api.logHistory(song30, toast);
      }
    },
    // El estado real del audio manda sobre las llamadas de usePlayer.
    onPlay: (e) => {
      if (e.target === audioRef.current) setIsPlaying?.(true);
    },
    onPlaying: (e) => {
      if (e.target === audioRef.current) setIsPlaying?.(true);
    },
    onPause: (e) => {
      if (e.target !== audioRef.current) return;
      if (loadingRef?.current) return; // pausa interna al cambiar de canción
      setIsPlaying?.(false);
    },
    onEnded: (e) => {
      // Solo el audio actual dispara el cambio de canción.
      if (e.target !== audioRef.current || loadingRef?.current) return;
      handleSongEnded?.();
    },
    onDurationChange: (e) => {
      // Fix barra de progreso en crossfade: SOLO el audio ACTUAL puede
      //    cambiar la duración visible. Sin este guard, la metadata del
      //    audio ENTRANTE (que ya cargó durante el fade) pisa `duration`
      //    con la duración de la SIGUIENTE canción → la barra y los
      //    rótulos se recalculan contra esa escala en medio del fade
      //    (posición/total inconsistentes hasta que termina el swap).
      //    También bloquea el NaN/0 que dispara el audio saliente cuando
      //    performCrossfade le hace src="".
      // Aceptar metadata durante la carga: canciones con duration 0 necesitan la real.
      if (e.target !== audioRef.current) return;
      if (Number.isFinite(e.target.duration) && e.target.duration > 0) {
        setDuration(e.target.duration);
      }
    },
    onError: handleAudioError,
  };

  return (
    <>
      <audio ref={audioRef} {...audioProps} />
      <audio ref={nextAudioRef} {...audioProps} />
    </>
  );
}
