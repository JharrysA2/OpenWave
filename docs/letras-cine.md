# Letras Cine

La pantalla de Letras ofrece dos estilos: **Lista**, el karaoke normal, y
**Cine**, un escenario tipográfico a pantalla completa. Se eligen en:

- **Ajustes → Apariencia → Letras → Estilo de letras**.
- **⋮ → Apariencia → Estilo → Lista/Cine**.

El valor se guarda con el resto de ajustes (`lyricsStyle`) y por defecto es
`list`.

## Cuándo se usa

Cine solo se monta cuando la letra cargada está **sincronizada** (`isSynced`) y
tiene líneas con tiempo. Si la fuente devuelve texto plano, si falla la carga o
si está vacía, la pantalla sigue mostrando la lista normal; nunca se inventan
tiempos para crear el escenario.

La lista karaoke no cambia: sigue siendo la vista para el estilo Lista y el
fallback de Cine sin sincronía.

## Contrato con LyricsView

`LyricsView` pasa al escenario el mismo reloj que usa el karaoke:

```jsx
<CinemaLyricsStage
  lyrics={lyrics}
  currentLine={currentLine}
  wordIdx={wordIdx}
  accentColor={accentColor}
  baseFontPx={parseFloat(lyricsFontSize) || 36}
  animate={settings.lyricsAnimate}
  clickSeek={settings.lyricsClickSeek}
  onSeek={handleLineClick}
  title={song?.title}
  artist={song?.artist}
  showTitle={showCinemaTitle}
  onTitleDone={handleCinemaTitleDone}
  lite={!animOn || solidOn}
/>
```

No lee ajustes, almacenamiento ni red. No usa `requestAnimationFrame` ni crea
`<style>` en runtime; su apariencia vive en `src/styles/cinema.css`.

## Título

La tarjeta de título se muestra una vez por canción cuando la reproducción
empieza cerca de cero. Se consume al comprobarse:

- al entrar a mitad de canción no aparece;
- volver al inicio con un seek tampoco la reabre;
- al encadenar otra canción con Letras abierto vuelve a comprobar el tiempo de
  la canción nueva.

## Panel de portada

En Cine el panel de portada y cola arranca oculto. El botón
**Mostrar portada/Ocultar portada** anima su ancho entre 380 y 0 px. La columna
de letras se observa con `ResizeObserver`, así que el vídeo de fondo actualiza
su borde izquierdo durante toda la animación y también al redimensionar la
ventana.

Volver a Lista o quedarse sin letra sincronizada restaura el panel visible. El
ojo de Letras oculta el escenario completo y conserva el vídeo o la portada de
fondo. El player bar queda fuera de este overlay y sigue visible.

## Rendimiento

- El modo `lite` se activa con las animaciones apagadas o el modo sólido de
  Rendimiento: elimina ecos, extrusiones, bloom, scanlines y grano.
- `prefers-reduced-motion: reduce` desactiva las animaciones CSS del escenario
  sin ocultar palabras ni alterar la sincronización.
- Las palabras futuras reservan su hueco pero son invisibles, también para
  tecnologías de asistencia.
