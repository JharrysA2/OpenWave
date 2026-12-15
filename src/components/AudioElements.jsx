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
      // Mientras playSong carga otra canción, los eventos del audio anterior
      // no deben actualizar el reloj ni registrar la canción nueva.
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
    // El estado de reproducción lo manda el elemento REAL, no solo las
    // llamadas de usePlayer: si un play() queda pendiente mientras la
    // ventana está oculta (o el navegador lo reanuda solo), la barra y el
    // botón se quedaban en pausa aunque la canción sonara.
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
      // Solo el audio actual decide el fin de canción: el siguiente del
      // crossfade puede terminar/limpiarse sin disparar un salto doble.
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
      //    No se ignora por loadingRef: al cargar una canción nueva su
      //    metadata llega mientras loadingRef es true, y si la canción traía
      //    duration 0 (historial/quick-picks/descargas) la barra se quedaba
      //    en 0 % para siempre aunque el audio avanzara.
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
