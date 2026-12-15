# Changelog

Todo los cambios notables de OpenWave se documentan en este archivo.
El formato sigue [Keep a Changelog](https://keepachangelog.com/es/1.1.0/) y el
proyecto adhiere a [Versionado Semántico](https://semver.org/lang/es/spec/v2.0.0.html).

## [Unreleased]

### Añadido

- **Estilo de letras «Cine» con panel de portada opcional.** El nuevo estilo monta el escenario tipográfico solo cuando la letra trae tiempos; sin sincronía se mantiene la lista normal. Se elige entre Lista y Cine en Ajustes → Apariencia → Letras y en ⋮ → Apariencia, usa el acento, tamaño, animación, clic y modo `lite` de Letras, muestra el título al empezar la canción y no al entrar a mitad ni al buscar. En Cine y Lista el panel de portada arranca oculto y se abre o cierra con el botón chevron de la esquina superior izquierda, encima de la portada (mismo diseño que el de ocultar la barra lateral de Inicio) con la retracción de la sidebar; el vídeo sigue el borde mediante `ResizeObserver`, el ojo oculta toda la letra en Cine y conserva el fondo, y el player bar se desvanece con los botones superiores a los 3 s sin mover el cursor.
- **Rebote al ritmo en Cine.** Nueva opción «Rebote al ritmo», visible solo con Cine y activada por defecto, en ⋮ → Apariencia y en Ajustes → Apariencia → Letras. Con ella la línea activa entra con un rebote y pulsa con el beat; la fuerza del grave modula el movimiento. Con ella apagada la línea entra con el movimiento normal, sin rebote ni pulso. La detección es local: analiza una copia oculta del audio con `crossOrigin` para no pasar el audio principal por Web Audio (las fuentes cross-origin silenciarían el reproductor); si el CORS falla se pierde el beat, nunca el sonido. El detector usa una ventana corta y umbral adaptativo para seguir secuencias constantes de bombos, y el rebote tiene amplitud visible. Se apaga con Animación, `lite`, movimiento reducido o ventana oculta, y funciona sin red con canciones descargadas. El CORS del backend expone `Content-Range`, `Accept-Ranges` y `Content-Length` para que la copia pueda buscar.
- **Opción «Letra visible» en la pantalla de Letras.** Permite ocultar el texto sin quitar el videoclip ni la portada de fondo. Se controla con el botón de ojo junto a ⋮, desde ⋮ → Apariencia y desde Ajustes → Apariencia → Letras; el ajuste se guarda entre sesiones y por defecto está activo. Al ocultarla, el panel conserva su tamaño (el vídeo no se recoloca) y el auto-scroll se pausa hasta volver a mostrarla.
- **Descarga automática en segundo plano (Ajustes → Reproductor y sonido).** Al reproducir una canción que aún no está descargada, se descarga su MP3 local tras 1,5 s de reproducción real (si se salta antes no compite con el arranque ni gasta red). Solo hay una descarga automática a la vez; si se salta de canción queda pendiente la última. La opción está activada por defecto y se puede desactivar desde Ajustes («Descarga automática»). Al completarse, la canción actual y la cola se marcan como descargadas con su portada local y la lista de Descargas se refresca al momento, de modo que las siguientes reproducciones son instantáneas y sin internet.
- **Reproducción más rápida y canciones en caché instantáneas.** El backend intenta primero el cliente `tv_embedded` (evita el fallo previo de `android` que sumaba ~1 s a cada canción), el pre-caché de la siguiente canción arranca a los 200 ms en vez de 500 ms + 1 s de idle, y el reproductor comprueba el MP3 local antes de pedir stream aunque la cola o el historial tengan el flag `downloaded` obsoleto (también en el crossfade). Las canciones ya descargadas suenan al instante desde el archivo local.
- **Reproducción que no se para en seco a mitad de canción.** Si el `<audio>` falla en mitad de la reproducción se recupera la canción en la misma posición desde el MP3 local o a través del proxy del backend, y un vigilante detecta atascos de red sin avance en `currentTime`. El proxy invalida una URL cacheada caducada/rechazada (401/403/404/410) y reintenta una vez con URL fresca; si sigue fallando, el fallback por subproceso usa `tv_embedded` en vez del cliente `android` que ya no devuelve formatos.
- **100 % sin conexión con canciones descargadas.** Inicio omite al instante las secciones de YouTube cuando `navigator.onLine` es falso y usa historial o descargas locales como respaldo; `api.get` inyecta la portada local como primera fuente en todas las listas (historial, playlists, Me gusta, descargas), y Descargas conserva `coverLocal` al reproducir. El MP3, la portada local, las letras `.lrc` y la cola siguen funcionando con la red apagada.
- **Ajustes: nueva opción «Descarga automática».** Traducida en español e inglés, activada por defecto, alternativa a la descarga manual del menú de opciones; el backend hace idempotente `/download/{id}` si ya existe el MP3 o hay una descarga en curso y sube el límite a 30/min para no bloquear las descargas automáticas.

### Corregido

- **El ojo oculta toda la letra también en Cine, no solo el efecto VHS.** Las palabras reveladas de `CinemaTextCopy` llevaban `visibility: visible` inline, que ganaba al `visibility: hidden` del panel: las scanlines/grain/grade sí desaparecían pero el texto seguía pintado. Se quitó el override inline y las palabras heredan la visibilidad del contenedor; además el panel oculto baja su opacidad a 0. Al volver a mostrar la letra reaparecen texto y efectos.
- **Panel de portada y chrome de Letras.** La portada/cola arranca oculta en Lista y Cine y se abre o cierra con un botón chevron en la esquina superior izquierda, arriba de la portada —mismo diseño y transiciones que el botón de ocultar la barra lateral de Inicio— disponible en ambos modos. El panel replica la retracción de la sidebar: contenedor con `width` `.28s cubic-bezier(.16,1,.3,1)` y núcleo fijo de 380px con `translateX(-16px)`, opacidad y visibilidad animadas. El player bar y los botones superiores de Letras se desvanecen a los 3 s sin mover el cursor y vuelven al moverlo; no se ocultan mientras se arrastra o hay un modal/popup abierto.
- **La siguiente canción ya suena al cambiar de ventana o escritorio con crossfade activo.** El fade-in/fade-out del crossfade dependía solo de `requestAnimationFrame`, que WebKitGTK pausa cuando la ventana queda oculta; la canción siguiente arrancaba así con `volume = 0`, avanzaba muda y solo se oía al volver a la app (ya avanzada). El fade programa cada paso con `requestAnimationFrame` más un `setTimeout` de respaldo de 50 ms, y el monitor no inicia el crossfade con la ventana/página oculta: en segundo plano la canción termina y `handleSongEnded` lanza la siguiente a volumen normal.
- **Las tarjetas de Inicio vuelven a reproducir al hacer clic.** `useDragScroll` añadía `.is-dragging` en `mousedown`; el CSS de esa clase desactiva `pointer-events` en `.ow-card`, así que el `mouseup` caía en la banda y el `click` nunca llegaba a la tarjeta. Ahora la clase se aplica solo cuando el movimiento supera el umbral de arrastre de 5 px; un clic normal reproduce y un arrastre sigue suprimiendo el clic de cierre.
- **La barra de reproducción adopta la duración real y avanza.** El backend enviaba `Content-Encoding: identity` en audio y vídeo para esquivar `GZipMiddleware`; WebKitGTK/GStreamer interpretaba esas respuestas como un stream sin duración acotada (la duración crecía con lo buffereado y la barra se quedaba en 0 %). Se excluyen `/stream/` y `/video/file/` del GZip con `MediaAwareGZipMiddleware` y se deja de enviar `identity`; además `AudioElements` acepta `durationchange` del audio actual aunque `loadingRef` esté activo, así el total y el relleno se actualizan también en canciones con `duration: 0` en historial, quick-picks o descargas.
- **La reproducción arranca ya: el proxy inyecta `Range: bytes=0-` y se usa como primer intento.** WebKitGTK no manda `Range` en la petición inicial del `<audio>`; googlevideo respondía 200 y estrangulaba la entrega, tardando ~7-9 s en `canplay` (el spinner del vídeo). El backend añade `Range: bytes=0-` cuando el navegador no manda rango (y respeta el suyo si lo manda), y el reproductor usa `/stream/play` primero tanto en `playSong` como en el crossfade, dejando la URL directa como fallback si el proxy falla. Medido en WebKitGTK: `canplay` en ~0,5 s con la URL caliente y ~2,8 s en frío frente a ~7,8 s directo.
- **Inicio estable: las tarjetas aparecen una sola vez y las portadas ya no quedan en negro.** Cada sección del feed (Recientes, Para ti, Tendencias, Álbumes) lleva su propio estado `loading/ready/failed`: mientras carga se ve un esqueleto con la geometría de la banda y el respaldo local (historial/descargas) solo aparece tras un fallo definitivo o sin conexión, nunca como cards que luego se sustituyen; el respaldo de Recientes se ordena por `lastPlayedAt` como `/home/quick-picks`, las bandas ya no se remontan con `key` y los derivados se memoizan. `MusicCover` elimina el `useEffect` de montaje que reseteaba `loaded` tras un `onLoad` en caché (dejaba la portada en `opacity:0` para siempre), no condiciona la visibilidad a estado de React y elige una única URL según el tamaño visible y la densidad (226/576, nunca 2048 por defecto), sin `srcset`/`sizes` (WebKitGTK 2.54.3 aplicaba `srcset` antes que `sizes` y empezaba bajando la variante 2048); las canciones descargadas usan su portada local prioritaria, solo las 8 primeras cards de cada banda cargan `eager` (el resto `lazy`) y el placeholder es la miniatura pequeña sin `filter: blur()` en Linux.
- **Portadas negras en Linux con GPU AMD (WebKitGTK 2.54.3 + Mesa).** En equipos AMD el pintado GPU de Skia dejaba sin pintar en negro la mayoría de imágenes raster hasta hacer scroll. Se activa `WEBKIT_SKIA_ENABLE_CPU_RENDERING=1` cuando hay una GPU AMD (respetando la variable si el usuario ya la fijó); el rasterizado de tiles pasa a CPU multihilo mientras el compositor sigue acelerado, y las portadas se pintan completas.
- **El scroll de las tarjetas queda blindado contra los glitches de WebKitGTK 2.54.** Se apagan las dos mitades de la composición por daños (`UseDamagingInformationForCompositing` y `PropagateDamagingInformation`), se fuerza el transporte de buffers por memoria compartida (`WEBKIT_DMABUF_RENDERER_FORCE_SHM=1`) manteniendo Skia y el compositor acelerados, y se retira `WEBKIT_DISABLE_DMABUF_RENDERER=1` (que en 2.54 tiraba a pintado CPU completo). En las cards y filas se elimina `content-visibility: auto` (WebKit dejaba bloques sin pintar al revelarlos con scroll), se quitan hover con `transform`, transiciones y animaciones por tarjeta en Linux, el hover de las cards pasa a CSS con variables (sin handlers JS que muten estilos), se desactiva el anclaje de scroll (`overflow-anchor: none`), las portadas usan la resolución adecuada a su tamaño y el placeholder ligero sin `filter: blur()`/fundido de opacidad en Linux. Se retiran `useScrollPaintGuard`, `html.ow-scrolling`, el bloqueo de `pointer-events` durante el scroll y el `queue_draw` periódico (`refrescar_webview`), que provocaban saltos de frames; `useDragScroll` agrupa `scrollLeft` por frame con `requestAnimationFrame` y `scroll-fix` solo vigila el scroll raíz. El player bar conserva su blur normal en capa separada y `reactivar_webview` sigue como recuperación excepcional.
- **Vuelve el blur normal del player bar, con el acento sin transición global.** Se retira la instantánea móvil experimental del player bar: vuelve la capa de fondo separada con `blur(10px)` de siempre, sin texturas que pudieran desincronizarse al hacer scroll. Se elimina la transición de `--neon` en `:root` para no recalcular el estilo de todo el árbol en cada cambio de canción y se conserva `reactivar_webview` como recuperación excepcional si el documento queda `hidden` con la ventana visible. La composición por daños se apaga de nuevo en el arreglo del scroll de tarjetas (arriba).
- **Auditoría de robustez del reproductor y la cola.** Al elegir otra canción se pausa de inmediato la anterior (sin que sus eventos `timeupdate`/`ended` pisen la carga nueva), los seeks durante la carga se guardan y aplican al asignar el `src`, y tras una carga fallida o pausada el botón play reintenta pedir el stream en vez de reproducir el audio viejo. El final natural de la cola ya no deja el botón en «pausa» con el audio parado (el `pause` no dispara tras `ended`), mientras que un «Siguiente» manual sin próxima canción no pausa la que suena. `handleNext` ignora respuestas viejas de recomendaciones si el usuario ya eligió otra canción; el seek se acota a la duración real y limpia sus listeners/timeout; `handlePrev` resincroniza la barra; `ensureDownloaded` se cancela al pausar o cambiar de canción; el reintento proxy y el crossfade abortado no dejan timers/avances colgados; `AudioElements` solo atiende `ended` del audio actual y duraciones finitas; el popup de crossfade de la barra vuelve a abrirse al pasar el ratón, su valor se persiste y sincroniza con Ajustes, y la barra muestra la duración nueva en el mismo render y limpia sus timers/arrastre de volumen. También se corrigen `playNext`/`moveUp`/`moveDown`/`moveInQueue` con índices fuera de rango o sobre la canción actual, la caché de cola/volumen corrupta y el `thumbnail` local en canciones cacheadas.
- **Visibilidad, heartbeat y rendimiento sin estados clavados.** El watchdog de `useVisibility` no lanza consultas IPC solapadas (un IPC lento ya no invalida el resultado bueno ni deja `app-hidden`/`app-sleep` fijos) y no fuerza un falso congelado si WebKitGTK mantiene el documento en `hidden` con la ventana visible. El heartbeat usa la visibilidad real de Tauri, comparte el chequeo en vuelo, aísla el arranque/parada con generación para no duplicar cadenas de timers y aísla errores de listeners. `PerformanceContext` deriva el sueño efectivo en el mismo render al despertar; los overlays aíslan sus notificaciones.
- **Búsqueda, biblioteca y ajustes consistentes.** Las búsquedas de canciones/videos descartan respuestas viejas, cancelan el debounce al desmontar y limpian loading/error al vaciar el campo. «Eliminar de biblioteca» persiste el borrado también en `Me gusta` y metadatos (`removeLike`); la carga de biblioteca tiene token contra carreras; los toggles de álbumes/artistas usan refs espejo; el tema dinámico invalida portadas viejas y limpia fallbacks; ajustes tolera JSON corrupto; `Esc` ya navega aunque el foco quede en un slider/checkbox; se limpian timers de toasts, reintentos de Inicio, foco de Crear playlist, SSE de descargas de álbum y listeners de scroll.
- **Letras, vídeo y Cine más estables.** Los SSE de progreso de vídeo y descargas salen con `Content-Encoding: identity` para que `GZipMiddleware` no retenga los frames (la píldora se quedaba en 0 %); un SSE de vídeo sin preparación cierra con `not_started` en vez de fingir «downloading 0 %» 15 minutos; `/video/status` no se sirve de la caché de 5 min, el atajo `already` incluye el desfase medido y un 429 consulta el estado real antes de abrir el SSE; `calidad_suficiente` y el vaciado de caché corren fuera del event loop para no bloquear el stream del reproductor. Al cambiar de canción el estado del vídeo queda ligado a su `videoId` (sin heredar READY/desfase anterior), un fallo de `/video/status` muestra error con reintento, y sus listeners se reenganchan al cambiar de audio. La búsqueda de letras ignora respuestas viejas, al cambiar de canción no arrastra `source` ni resultados y aplicar/editar letras invalida el fetch en vuelo y su caché; Editar letras se sincroniza con la canción/letra actual; «Auto-scroll off» (`0`) ya no vuelve a activarse a los 3 s; el título de Cine se reevalúa al remontar el escenario; con la letra oculta se pausan reloj y beat; el vídeo no repite seeks redundantes; el fondo cancela su idle callback; el arrastre de la cola tolera `over` nulo y el swipe quita `pointercancel`, protege `releasePointerCapture` y borra por `videoId`; el análisis del beat se detiene en pausa/fallo/carga y no reintenta en bucle; la tarjeta de medios del SO sincroniza también los eventos discretos (pausa/seek) y captura rechazos async.
- **Arranque en Windows y Linux.** La migración de datos antiguos ya no escribe el marcador si falla la fase de BD/ficheros, así que se reintenta en el siguiente arranque en vez de perder la migración para siempre. Los workarounds de WebKit comprueban solo la variable relevante del backend gráfico real (X11 vs Wayland). La poda de vídeos tolera ficheros desaparecidos y `calidad_suficiente` devuelve `false` si ya no existe el clip; el desfase no medible no se congela como 0.
- **La barra y el botón de play vuelven a seguir al audio real tras cambiar de canción mientras carga.** `playSong` no cancelaba las peticiones anteriores: al elegir otra canción mientras la primera cargaba, el intento viejo podía abortar, reintentar con el proxy y dejar `isPlaying` en pausa aunque la canción nueva ya sonara. Cada carga lleva ahora un token que descarta respuestas y reintentos viejos, pausar durante la carga cancela el arranque pendiente y `AudioElements` sincroniza el estado con los eventos reales `play`/`playing`/`pause` del `<audio>` actual.
- **La app despierta aunque WebKitGTK deje el documento oculto al volver de otro espacio.** `useVisibility` consulta ahora `isVisible()` de la ventana Tauri además de `isMinimized()`: en Linux el documento podía quedarse en `hidden` al cambiar de workspace y la app permanecía con `app-hidden`/`app-sleep` clavados (barra y letras paradas, audio sonando). El watchdog sigue reconciliando cada segundo mientras esté congelada, sin depender de que llegue `visibilitychange`.
- **Letras: el vídeo de fondo se reanuda al despertar del sueño profundo.** Al montarse de nuevo el `<video>` tras 15 s oculto, el sincronizador no se reenganchaba porque `sleeping`/`solidOn` no estaban entre sus dependencias; ahora vuelve a engancharse y sigue al audio sin tener que tocar play/pausa.
- **Letras: el vídeo vuelve fuera del escenario Cine para no congelarse.** Con el clip dentro del escenario, el grupo de composición de Cine (blend modes, `contain`, grade) se quedaba congelado en WebKitGTK/Skia mientras el resto de la UI seguía: el vídeo y la letra dejaban de refrescarse. El `<video>` vuelve a la capa de fondo; con vídeo el escenario usa `has-video` (`isolation: auto`, `contain: layout`, blend modes normales) y el velo baja a `.34` para que el clip se vea. La copia del beat se monta fuera de pantalla y dentro del DOM, que algunos motores tratan mejor.
- **Letras: el vídeo de fondo ya no arranca antes que el audio.** El `play()` del `<audio>` deja `paused=false` mientras todavía carga; el vídeo tomaba eso como «sonando» y se adelantaba, y al empezar el sonido la corrección de deriva lo hacía retroceder. Ahora el vídeo espera a que el audio haya empezado de verdad (`playing` o `timeupdate` con datos) antes de reproducirse; en aperturas a mitad de canción se detecta por la posición ya avanzada. También se quitó el vídeo preparado de la copia de análisis del beat para no cargarlo dos veces mientras se reproduce el clip.
- **Rebote al ritmo: el interruptor apaga también el rebote de entrada.** Antes la línea seguía rebotando al aparecer aunque el ajuste estuviera apagado, y parecía que funcionaba al revés. Ahora con el interruptor apagado la línea entra con el movimiento normal. Además se subió la amplitud del pulso y se hizo más sensible el detector (ventana más corta, umbral adaptativo y ataque) para que siga secuencias constantes de bombos; la copia de análisis usa el MP3 descargado o el proxy de audio (no el vídeo, para no cargarlo dos veces).
- **Letras: abrir y cerrar la pantalla rápido ya no agota la preparación del vídeo.** `/video/status` informa ahora si el backend ya está descargando/muxando y `/video/prepare` es idempotente mientras dura; la app se engancha al SSE en vez de repetir el POST. Un 429 ya no se muestra como «No se pudo preparar el vídeo» (significa que la preparación sigue en marcha). El límite del preparador sube de 5 a 30 peticiones por minuto.
- **Letras: el vídeo de fondo se ve también en Cine.** El clip se monta dentro del escenario Cine, debajo de su grade, viñeta y blend modes; antes quedaba detrás de la capa aislada del escenario y podía no pintarse. El panel y la cola siguen fuera del área del vídeo, la letra conserva su composición y el ojo de «Letra visible» puede ocultar el texto sin quitar el clip.
- **Letras: el vídeo de fondo ya no se reinicia al reabrir la pantalla ni al buscar.** El `<video>` ya no arranca solo en 0: el sincronizador coloca primero la posición del audio y después llama a `play()`, reintenta cuando llega el metadata (el fichero es local y el evento podía adelantarse al efecto) y, si un stream sin rangos pausa el audio al buscar, lo reanuda en `seeked`/`canplay`. Antes el clip aparecía desde el principio y el seek posterior se veía como un reinicio o una pausa.
- **Letras: Cine ya no se queda sin texto por una respuesta vieja de letras.** Al cambiar de canción, la petición lenta de la anterior se ignora (token por petición) en vez de vaciar `lyrics`/`isSynced`; además, si el reloj aún no ha escrito la palabra (`wordIdx -1`), la línea activa enseña la primera palabra en lugar de quedarse en blanco.
- **Inicio: soltar un arrastre fuera de la ventana ya no deja la banda enganchada.** `useDragScroll` cierra el gesto cuando el botón izquierdo ya no está pulsado o la ventana pierde el foco, en vez de seguir scrolleando con solo mover el ratón y mantener el cursor en `grabbing`.
- **Integración de Cine.** El escenario se memoiza sin bloquear el reloj por palabra, conserva su identidad al avanzar y recibe `lite` también cuando blur está desactivado. El vídeo o la portada siguen visibles con el escenario transparente, el panel alterna 380↔0 sin bucles de `ResizeObserver` y se verifican cambio de canción, seek, ojo, título y fallback a lista.
- **Parpadeo al abrir Letras con Skia.** El fondo grande hacía un fundido de opacidad al montar y Skia colaba un frame de la pantalla anterior. En Linux el fondo se monta sin ese fundido y los overlays no ejecutan animaciones de entrada. El resto de animaciones sigue.
- **Compositor Skia en Linux.** TextureMapper dejaba parches al recomponer el blur. La app vuelve a Skia por defecto; el flash de apertura se evita montando los overlays de Linux sin animación de entrada y sin el fundido de opacidad del fondo de Letras.
- **Las descargas usan las cookies y la mejor fuente de audio.** yt-dlp sube a 2026.11.23. El cliente `android` ya no recibe los formatos de audio y yt-dlp lo descarta cuando hay cookies; ahora se intenta primero `bestaudio` con `cookies.txt` y los clientes por defecto, luego sin sesión, cookies del navegador, `android` y el itag 18 como último recurso. Se habilitan todos los runtimes de JS y el JSON de cada descarga guarda `sourceFormat` y `sourceAbr`.
- **`nodejs` como dependencia opcional** del paquete Arch para resolver los retos de YouTube y bajar por encima del itag 18.

## [1.3.2] - 2026-11-19

### Corregido

- **El player bar ya no muestra un parche rectangular ni un doble blur al pasar el cursor por sus botones.** WebKitGTK 2.54 recompone el `backdrop-filter` cuando se repinta un hijo suyo: cualquier hover dentro de la barra dejaba una caja sin blur alrededor del botón. El blur vive ahora en una **capa de fondo separada** (`barBgRef`) y los controles están encima, fuera de esa capa. Además, los controles ya no escalan ni tienen transición de hover (el cambio es instantáneo, acorde con las superficies planas), el play usa solo sombra, la barra dejó de desplazarse 1 px al entrar, el crossfade no sustituye el icono por «5s» y se quitaron los tooltips nativos de la barra (la información pasa a `aria-label`). Se añade una regresión en `PlayerBar.test`.

## [1.3.1] - 2026-11-19

### Corregido

- **El AppImage vuelve a arrancar el backend.** El `AppRun` que genera linuxdeploy exporta `PYTHONHOME`/`PYTHONPATH` apuntando a `usr/`; el intérprete empaquetado buscaba su stdlib en esa ruta y moría con «Failed to import encodings». Al lanzar el backend se eliminan esas dos variables del hijo: el runtime es autocontenido y ya no hereda el entorno del AppImage.

## [1.3.0] - 2026-11-19

### Corregido

- **Cerrar y abrir la app rápidamente ya no deja el backend sin arrancar.** Antes, al cerrar se mataba Python sin esperar y, al reabrir, la app abandonaba el arranque si el puerto 8765 seguía ocupado (o reutilizaba un backend que estaba muriendo): la ventana salía con «sin conexión». Ahora la app avisa al backend por stdin, espera su salida ordenada, espera a que el puerto quede libre y, si encuentra un OpenWave huérfano, lo termina por PID antes de lanzar el suyo. El bind usa `SO_REUSEADDR` tras comprobar que no haya un listener activo, así las conexiones en `TIME_WAIT` ya no bloquean una reapertura inmediata.
- **Una segunda apertura enfoca la ventana existente** en vez de crear otra ventana que compartía backend y lo mataba al cerrarse (instancia única con el plugin oficial de Tauri). Al cerrar, el candado de instancia se libera antes de apagar el backend, para que una reapertura inmediata no se quede sin ventana.
- **El cierre deja de poder colgarse con descargas o SSE abiertos:** uvicorn usa `timeout_graceful_shutdown=2` y, en Unix, el backend corre en su propio grupo de procesos para que un ffmpeg de una descarga no quede huérfano.

### Cambiado

- **Arranque del backend más rápido.** `httpx` y `yt-dlp` se importan en el primer uso (y se precargan en segundo plano cuando el servidor ya escucha): el import de `main` baja de ~1,55 s a ~0,91 s. Además se registran los tiempos de import, primer `/health` y cierre en `openwave.log`, y los de lanzamiento/espera en `openwave-app.log`.
- **La migración inicial de datos ya no bloquea la ventana.** La base de datos y la caché de URLs se copian antes de arrancar; `downloads` y `lyrics` se copian en un hilo y `stream_cache` (caché derivada) ya no se copia.
- **`/health` informa de la versión, el PID, el instante de arranque y el uptime**, útil para diagnosticar qué instancia responde.

## [1.2.2] - 2026-11-18

### Cambiado

- **Fase 1 del rediseño visual: superficies planas y Liquid Glass reservado a la reproducción y los overlays.** Fuera todos los degradados decorativos, incluidos Inicio, biblioteca, álbumes, artistas, playlists, modales y la pantalla de Letras; también se retiran glows, halos de texto y sombras de tarjetas. El acento dinámico deja de teñir el fondo y se limita a progreso, Play, pestañas y estados activos. La tipografía se reduce a cuatro tamaños base (28, 18, 14 y 12 px), los controles principales ganan altura de 44 px y los textos secundarios suben de contraste. El cristal se conserva únicamente donde hay contenido en movimiento detrás o una capa flotante real, lo que reduce el ruido visual y el número de superficies que la GPU debe repintar. Solo permanecen los degradados funcionales del selector de color.

- **Fase 2: jerarquía de pantallas y ajustes divididos.** La cabecera de playlist coloca «Volver» como navegación independiente, compacta la portada y agrupa reproducción, aleatorio, selección y borrado en una sola barra, con Reproducir como única acción sólida y Eliminar playlist al final como acción terciaria. El player conserva su posición centrada y su pastilla flotante, pero sus controles secundarios pierden el relleno para dejar a Play como único foco visual. Apariencia se divide en tres páginas: Tema, Estilo del reproductor y Letras, evitando una única pantalla monolítica.

- **Fase 3: panel opcional «Ahora suena» y shell adaptable.** En ventanas de 1280 px o más aparece un panel lateral plano con la portada, la reproducción actual y las próximas canciones de la cola; su visibilidad se controla desde la sidebar y se desactiva automáticamente en ventanas estrechas. El player bar mantiene intacta su pastilla centrada y flotante.

- **Ventana nativa en instalaciones Linux.** En paquetes Linux se detecta el escritorio y la app deja de pintar su barra de título personalizada. Con Hyprland la ventana queda sin marco, gestionada por el compositor; en GNOME, KDE u otros escritorios se activa la barra nativa con minimizar, maximizar y cerrar. El desarrollo local y Windows conservan la barra personalizada actual. Letras ajusta su altura al espacio realmente ocupado por la ventana.

- **«Ahora suena» sin botón de reproducción y scroll más limpio.** El panel lateral deja de duplicar el Play del player bar, que ya queda siempre visible encima de cualquier pantalla. Las barras de desplazamiento son propias, finas y siempre visibles: el pulgar es blanco semitransparente, sin filo ni borde claro, y la pista queda transparente. Se evita la barra nativa del sistema, que se desvanecía al dejar de interactuar.

## [1.2.1] - 2026-10-27

### Corregido
- Parpadeo al abrir Letras o un modal en Linux («Inicio se superpone un instante»): era una regresión del compositor Skia de WebKitGTK 2.54 (bug upstream 327524) y no de la app; el binario fija `WEBKIT_USE_SKIA_FOR_COMPOSITION=0` para cualquier GPU, lo que elimina el parpadeo sin perder aceleración por hardware. Además, con GPU NVIDIA en Wayland aplica `__NV_DISABLE_EXPLICIT_SYNC=1` (frames negros o con basura al cambiar de pantalla, 311 → 0) y en X11 `WEBKIT_DISABLE_DMABUF_RENDERER=1` (ventana en blanco). Si el usuario ya fijó alguna variable, se respeta. Documentado en `docs/linux.md` (§13).

## Interno

### Limpieza
- Comentarios revisados en el código, tests y configuración tocados por la rama: sin notas internas ni emojis, solo explicaciones breves de lógica no obvia. Sin cambios funcionales.

### Empaquetado
- Paquete Arch `openwave 1.3.2-38` (`packaging/arch/openwave-1.3.2-38-x86_64.pkg.tar.zst`, 146,18 MiB, 9990 ficheros). SHA-256: `2a46e13ddae603b78862d545aa5562408e5eea30c2989fe251d405d7fc4fad17`. Mueve el botón de ocultar/mostrar portada de Letras a la esquina superior izquierda, encima de la portada (misma posición/esquina que la sidebar), fuera del grupo de botones superiores derechos; no cambia la versión de la app.
- Paquete Arch `openwave 1.3.2-37` (`packaging/arch/openwave-1.3.2-37-x86_64.pkg.tar.zst`, 146,17 MiB, 9990 ficheros). SHA-256: `3c8239db00a9f9e236a18780d97276b3259eb136d661183672f009eab0643298`. Letras: el ojo oculta toda la letra en Cine (sin `visibility` inline en palabras reveladas), panel de portada retráctil con botón chevron de la sidebar en Lista/Cine y oculto por defecto, y player bar/botones superiores se desvanecen a los 3 s de inactividad con hold en modales/popups; no cambia la versión de la app.
- Paquete Arch `openwave 1.3.2-36` (`packaging/arch/openwave-1.3.2-36-x86_64.pkg.tar.zst`, 146,18 MiB, 9990 ficheros). SHA-256: `8632489663867578899cca52ccf2ae94bc1d77f1ef93ec988e88b78313908c9c`. Crossfade con `setTimeout` de respaldo si rAF está pausado y sin iniciarlo con ventana/página oculta (la siguiente canción suena al cambiar de escritorio); no cambia la versión de la app.
- Paquete Arch `openwave 1.3.2-35` (`packaging/arch/openwave-1.3.2-35-x86_64.pkg.tar.zst`, 146,18 MiB, 9990 ficheros). SHA-256: `2e007b8ab83bcadf11ce9d6d8f5270d01562b3dd22f7303989971978aa20bad2`. Clic en tarjetas de Inicio (`.is-dragging` solo tras el umbral de 5 px), barra de progreso con duración real (sin `Content-Encoding: identity` en audio/vídeo; `MediaAwareGZipMiddleware` excluye `/stream/` y `/video/file/`; `durationchange` aceptado durante la carga); no cambia la versión de la app.
- Paquete Arch `openwave 1.3.2-34` (`packaging/arch/openwave-1.3.2-34-x86_64.pkg.tar.zst`, 146,17 MiB, 9990 ficheros). SHA-256: `32326e5fef2af1a5fb9bf2c01711da1c93d3a2321c306c9934be7081d822ea56`. Audio por el proxy primero con `Range: bytes=0-` inyectado upstream (canplay rápido en WebKitGTK), URL directa como fallback; no cambia la versión de la app.
- Paquete Arch `openwave 1.3.2-33` (`packaging/arch/openwave-1.3.2-33-x86_64.pkg.tar.zst`, 146,17 MiB, 9990 ficheros). SHA-256: `716bbfd5dd6da6da875960fb114f63ef701a043c4bed4be651b887f135bb7950`. Portadas: sin `srcset`/`sizes`, resolución 226/576 según tamaño y densidad, y rasterizado Skia por CPU en GPU AMD para evitar las portadas negras de WebKitGTK 2.54.3; no cambia la versión de la app.
- Paquete Arch `openwave 1.3.2-32` (`packaging/arch/openwave-1.3.2-32-x86_64.pkg.tar.zst`, 146,18 MiB, 9990 ficheros). SHA-256: `fcffdf49428163cf81ffb0d89f71f031d6bcd729d42dead6c742e8295226ee0b`. Inicio por secciones con esqueleto y fallback solo definitivo, `MusicCover` sin carrera de `loaded`/opacidad y con resolución según tamaño visible (portada local prioritaria), hover de cards por CSS, `useDragScroll` con `requestAnimationFrame` y retirada de `useScrollPaintGuard`/`refrescar_webview`/`html.ow-scrolling`; no cambia la versión de la app.
- Paquete Arch `openwave 1.3.2-31` (`packaging/arch/openwave-1.3.2-31-x86_64.pkg.tar.zst`, 146,17 MiB, 9990 ficheros). SHA-256: `2e581387f6ca39c83260ba8b5f5c91647a85d3d57b203fc5fd57e920359dfead`. Blindaje completo del scroll de tarjetas: `WEBKIT_DMABUF_RENDERER_FORCE_SHM=1`, sin `content-visibility`/hover con transform/transiciones ni anclaje de scroll en cards y filas, portadas anticipadas sin blur de placeholder, guardia de pintado con `queue_draw` durante y al soltar el scroll, y `scroll-fix` limitado al scroll raíz; no cambia la versión de la app.
- Paquete Arch `openwave 1.3.2-30` (`packaging/arch/openwave-1.3.2-30-x86_64.pkg.tar.zst`, 146,18 MiB, 9990 ficheros). SHA-256: `ce77d15114de3a1da745bff2545e70c726c41a2be2e06da81804bcc090343800`. Arranque más rápido (`tv_embedded` primero), canciones descargadas instantáneas, descarga automática desactivable en Ajustes, recuperación de reproducción cortada, modo sin conexión con portadas/descargas/letras locales y apagado de la composición por daños de WebKit para que el scroll de tarjetas no se trabe; no cambia la versión de la app.
- Paquete Arch `openwave 1.3.2-29` (`packaging/arch/openwave-1.3.2-29-x86_64.pkg.tar.zst`, 146,17 MiB, 9990 ficheros). SHA-256: `e215ce2be495d29ee2edbcc64638af2105666d4cadb63f28a5b9a90c149ccd3b`. Devuelve el blur normal del player bar, retira la instantánea móvil experimental, mantiene la composición por daños de WebKit activa, elimina la transición global de acento y conserva la reactivación excepcional del WebView; no cambia la versión de la app.
- Paquete Arch `openwave 1.3.2-28` (`packaging/arch/openwave-1.3.2-28-x86_64.pkg.tar.zst`, 146,17 MiB, 9990 ficheros). SHA-256: `76651f0f4397009edd18b3362137541c19b238d81a11f078cda5207cb4d4b3d5`. Aplica la instantánea móvil pre-difuminada en el player bar, reactiva la composición por daños de WebKit, quita la transición global de acento y conserva la reactivación excepcional del WebView; no cambia la versión de la app.
- Paquete Arch `openwave 1.3.2-27` (`packaging/arch/openwave-1.3.2-27-x86_64.pkg.tar.zst`, 146,15 MiB, 9990 ficheros). SHA-256: `af5d776fa9e818bc193922ccea773ded291bd2d107d791ddff005db001483b55`. Recompone cada frame completo en WebKitGTK (sin composición por daños) y reactiva el WebView si el documento se queda oculto con la ventana visible; no cambia la versión de la app.
- Paquete Arch `openwave 1.3.2-26` (`packaging/arch/openwave-1.3.2-26-x86_64.pkg.tar.zst`, 146,17 MiB, 9990 ficheros). SHA-256: `2b7bfb19d129a6d8cf953fd94fbefb28083eae78cef1deb14d83a316777b64e1`. Auditoría de robustez: reproductor/cola, visibilidad y heartbeat, búsqueda/biblioteca, letras/vídeo/beat, SSE sin gzip, migración de datos y workarounds WebKit; no cambia la versión de la app.
- Paquete Arch `openwave 1.3.2-25` (`packaging/arch/openwave-1.3.2-25-x86_64.pkg.tar.zst`, 146,19 MiB, 9991 ficheros). SHA-256: `cb5c861339fed0bd0f5db76cf9b6eb29f0e806f1f57e8068c99e8ee4f6a9d67b`. Sincroniza play/barra con el audio real, cancela cargas viejas al cambiar de canción y despierta la app aunque WebKitGTK deje el documento oculto; no cambia la versión de la app.
- Paquete Arch `openwave 1.3.2-24` (`packaging/arch/openwave-1.3.2-24-x86_64.pkg.tar.zst`, 146,17 MiB, 9990 ficheros). SHA-256: `55565125e8ec24a6116aabc3d125c1d35ea05f0071c252a78f8b477241f761c7`. Saca el vídeo del grupo aislado de Cine y aligera el escenario con vídeo; no cambia la versión de la app.
- Paquete Arch `openwave 1.3.2-23` (`packaging/arch/openwave-1.3.2-23-x86_64.pkg.tar.zst`, 146,17 MiB, 9990 ficheros). SHA-256: `93cb04c159d4773653829449a40189e7c8d47e3486b5f8ecf8ddf7db3e39568b`. Corrige el arranque temprano del vídeo y libera la copia de análisis del beat del vídeo; no cambia la versión de la app.
- Paquete Arch `openwave 1.3.2-22` (`packaging/arch/openwave-1.3.2-22-x86_64.pkg.tar.zst`, 146,17 MiB, 9990 ficheros). SHA-256: `50113c1eb7d0f24a6a66d8a3cbaa74e4eea300f00932499b3d631af36a16255e`. Corrige el interruptor del rebote, la amplitud y la fuente de análisis; no cambia la versión de la app.
- Paquete Arch `openwave 1.3.2-21` (`packaging/arch/openwave-1.3.2-21-x86_64.pkg.tar.zst`, 146,17 MiB, 9990 ficheros). SHA-256: `1e9bd52762f51f8f5869f3b7c81647ef78a15740e40280b6c6e64e52f786ee98`. Añade el rebote al ritmo de Cine y el CORS para la copia de análisis; no cambia la versión de la app.
- Paquete Arch `openwave 1.3.2-20` (`packaging/arch/openwave-1.3.2-20-x86_64.pkg.tar.zst`, 146,17 MiB, 9990 ficheros). SHA-256: `f52d3672464a635cf120732473ec9aa0cbc886174c566b1e515eae017aef53a1`. Añade el vídeo dentro del escenario Cine y su visibilidad con el ojo; no cambia la versión de la app.
- Paquete Arch `openwave 1.3.2-19` (`packaging/arch/openwave-1.3.2-19-x86_64.pkg.tar.zst`, 146,17 MiB, 9990 ficheros). SHA-256: `5f50c4fedcf13f60e6dbebfe34ce300f1c6e1e45c4e7c66bc070dc7e864088a7`. Incluye la preparación de vídeo idempotente y el vídeo dentro del escenario Cine; no cambia la versión de la app.
- Paquete Arch `openwave 1.3.2-18` (`packaging/arch/openwave-1.3.2-18-x86_64.pkg.tar.zst`, 146,17 MiB, 9991 ficheros). SHA-256: `c10d1d426d196f471e1d67635cc4c68eb74c088cce4772008aba0ea790afe644`. Trae los arreglos de vídeo y letras de esta ronda; no cambia la versión de la app.
- Paquete Arch `openwave 1.3.2-17` (`packaging/arch/openwave-1.3.2-17-x86_64.pkg.tar.zst`, 146,17 MiB, 9991 ficheros). SHA-256: `14b546fcacc065a38866a6072dbd28da7275947583a73aae26e987ab530633b6`. Retira el workaround de daños de WebKit y añade el remontaje de las bandas; no cambia la versión de la app.
- Paquete Arch `openwave 1.3.2-16` (`packaging/arch/openwave-1.3.2-16-x86_64.pkg.tar.zst`, 146,17 MiB, 9991 ficheros). SHA-256: `dbaeef665be6807fa4b12d24d09d9c036e5e90be2651fcc1bc3ab464eec08e6f`. Añade también el apagado de `PropagateDamagingInformation`; no cambia la versión de la app.
- Paquete Arch `openwave 1.3.2-15` (`packaging/arch/openwave-1.3.2-15-x86_64.pkg.tar.zst`, 146,17 MiB, 9991 ficheros). SHA-256: `2e7b5362c98606aaa8206bcb3a7a844f6242c9cca6235b053ce2da311a6df240`. Trae el arreglo de repintado de Inicio; no cambia la versión de la app.
- Paquete Arch `openwave 1.3.2-14` (`packaging/arch/openwave-1.3.2-14-x86_64.pkg.tar.zst`, 146,17 MiB, 9991 ficheros). SHA-256: `adef970836dd2f4057cabb41d05e9a9e870f1fb81a40fef91d92dd0613ba7406`. No cambia la versión de la app.

### Corregido
- Los paquetes de Linux de una release ya no dependen de la memoria: `scripts/package-linux.sh` construye `.deb`, `.AppImage` y `.pkg.tar.zst` de una vez (con el workaround del `strip` embebido en linuxdeploy, que no sabe tratar las secciones `.relr.dyn` de las libs actuales y abortaba el AppImage), y `AGENTS.md`, `docs/release.md` y la skill de release incluyen el paso de `gh release upload` — el workflow solo sube el MSI.
- Tests en verde con Node ≥ 25: el `localStorage` nativo experimental de Node devolvía `undefined` y tapaba el de jsdom en vitest (300 tests fallaban con «Cannot read properties of undefined»). `src/test-setup.js` instala un almacén equivalente cuando el nativo no está disponible.

## [1.2.0] - 2026-10-25

### Added

- **Primer paquete nativo de Linux (`.deb`), desde el mismo repo y el mismo
  código.** `tauri.linux.conf.json` declara `targets`, el mapa de `resources` y
  las dependencias de GStreamer; `scripts/prepare-runtime.sh` arma
  `build/staging-linux` con CPython 3.14.9 portable (hash pineado),
  `requirements-runtime.txt` y ffmpeg estático, cumpliendo el mismo contrato de
  layout que Windows (`backend/`, `runtime/`, `ffmpeg/`). El paquete arranca el
  backend con `runtime/bin/python3`, descarga y convierte MP3 con el ffmpeg
  empaquetado, y guarda los datos en XDG. Los arrays de plataforma salieron del
  config base a `tauri.windows.conf.json`: la configuración resuelta de Windows
  es idéntica a la anterior.
- **En Linux aparece en el buscador de aplicaciones y se lanza con `openwave`.**
  `packaging/linux/openwave.desktop` (categorías `Audio`/`Music`, keywords y
  textos en español) es ahora el `desktopTemplate` del `.deb`, y el paquete
  instala `packaging/linux/openwave` como `/usr/bin/openwave`: se escribe
  `openwave`, la app arranca con `setsid` en su propia sesión y **la terminal
  se cierra sola** al ver que el proceso existe (no se cierra nada si arranca
  mal: salen las últimas líneas de `<datos>/app.err.log`). Si la app ya está
  abierta no abre una segunda ventana (compartirían backend y cerrar una
  mataría la otra), solo trae la existente al frente con `hyprctl`; `--keep`
  deja la terminal abierta. Para Arch y derivadas hay además
  `packaging/arch/PKGBUILD` con `scripts/package-arch.sh`, que genera
  `openwave-<versión>-x86_64.pkg.tar.zst` (132 MB, mismo payload que el
  `.deb`) para instalar con `pacman -U`.

### Changed

- **Datos fuera del directorio del código también en Linux**: `_es_instalado`
  solo reconocía instalaciones de Windows, así que un AppImage extraído o una
  instalación escribible habrían dejado base de datos y descargas junto al
  binario. Ahora la marca `runtime/` hermano de `backend/` vale en las dos
  plataformas (`backend/config.py`, `src-tauri/src/lib.rs`), con tests.
- **Higiene de comentarios en todo el código** (frontend, backend y Tauri):
  fuera los banners decorativos (`// ─── Título ───`, bloques `═══`) y los
  emoji de adorno (⭐, ⚠️, ⚡, 🔄), y los comentarios que contaban la historia
  de un bug en 12 líneas quedan en 2-4 con la restricción que importa
  (radio/scaleX, CSP con nonce, lock por vídeo, escritura atómica del MP3,
  AUMID, presupuesto de GPU). No cambia ninguna línea de código ni el
  comportamiento de la app.
- **Un solo `clamp01` y un solo formateador de duración**: `AppColorModal` y
  `useDynamicTheme` repetían la misma función de recorte, y `TrackList` y
  `SongOptionsSheet` reimplementaban `fmtTime` a mano. Ahora se importan de
  `utils/colorTheme` y `utils/formatTime`; el resultado en pantalla es el
  mismo.

### Fixed

- **El fondo de la pantalla de letras vuelve a salir difuminado con el vídeo
  de fondo apagado.** En Linux, WebKitGTK acepta `ctx.filter` y lo devuelve
  intacto al leerlo, pero lo ignora al rasterizar: la portada pre-difuminada
  en canvas salía NÍTIDA y, al tener valor `bgBlurUrl`, la capa retiraba su
  `filter` CSS de respaldo. Ahora `filtroCanvasSoportado()` mide si el motor
  aplica el filtro de verdad (dibuja un borde duro con blur y comprueba si el
  píxel del borde queda entremezclado); si no lo hace, el pre-difuminado
  resuelve `null` —sin ni siquiera descargar la miniatura— y la capa vuelve a
  la cadena `blur(12px) saturate(1.2) brightness(0.7)`, que sí se desenfoca en
  ese motor. Donde la medición no es posible se sigue usando el camino rápido
  de siempre.

## [1.1.9] - 2026-10-22

### Changed

- **Los mensajes temporales llevan el mismo Liquid Glass real del player
  bar: vidrio translúcido que se ve a través, letras blancas y sin
  contorno.** Nuevo token `GLASS.mensaje` con el material exacto de la
  barra de reproducción (`rgba(10,10,18,.18)` + `blur(10px)` + su brillo
  interior superior). El «blanco o negro» es para las LETRAS — sobre vidrio
  translúcido van siempre en blanco (el negro no se leería) — y no para el
  vidrio. Color de estado prohibido en los avisos: ni verdes, ni rojos, ni
  ámbar; el `type` solo conserva su papel semántico (dedup/registro).
  Heredan el material:
  - **Toasts** (info/éxito/error): idénticos entre sí, translúcidos y con
    letras blancas — el éxito estaba pintado de verde (`rgba(5,46,22,.88)`
    + texto `#86efac`) y cada tipo llevaba su borde.
  - **Banner «Servidor sin conexión»**: estaba en **ámbar** total (fondo,
    texto, punto y dos bordes); ahora vidrio del player con blur(10px) —
    detrás suyo pasan las vistas al hacer scroll — punto y badge del código
    en blanco y sin borde.
  - **Píldoras del videoclip** (progreso, «sin videoclip», error): base
    translúcida algo mayor (a .24: detrás hay vídeo brillante y la letra
    debe leerse siempre) sobre su difuminado de 12px; fuera la línea de
    contorno y el teñido del punto y del botón «Reintentar» con el acento
    de la vista.
  - **Estados de error** (`StatusState`): el círculo del icono, el badge
    del código y el «Reintentar» usaban el acento con bordes; van con el
    material del player y letras blancas. `accentColor` se acepta por
    compatibilidad pero ya no pinta nada.
  - **ErrorBoundary**: sobre su fondo sólido no hay nada que difuminar, el
    blur queda apagado — y fuera el borde blanco fino de la tarjeta y del
    círculo del icono.
  Quedan fuera por no ser mensajes: badges persistentes («Sincronizado»,
  «Pre-cargada», «OFFLINE», héroe de Descargas), affordances interactivas
  (corazón, hover de borrar, botón de peligro) y la paleta de acento del
  usuario.

## [1.1.8] - 2026-10-21

### Fixed

- **El streaming de audio también salta a IPv4 contra el bloqueo de bots.**
  El mismo bot-check («Sign in to confirm you're not a bot») que dejaba el
  videoclip sin descargarse con la IPv6 del equipo tumbaba la reproducción
  de canciones: el intento principal del stream (yt-dlp pipeado), los
  clients de la extracción de URL (default/tv_embedded) y la construcción
  del audio bajo contestaban con el bloqueo y la escalera quedaba sin
  oído. Cada intento que choca con él se repite ahora una vez forzado a
  IPv4 — el mismo salto que la 1.1.6 aplicó a la descarga del videoclip —
  y la escalera sigue al siguiente método si la IPv4 también viene
  bloqueada.

## [1.1.7] - 2026-10-21

### Fixed

- **Segunda pasada de búsqueda antes de cachear «sin videoclip».** La
  respuesta de la búsqueda de YouTube Music varía entre llamadas: el canal
  del catálogo puede no llegar a repetirse en una respuesta y la canción
  quedaba cacheada como «sin videoclip» una hora (portada) aunque una
  búsqueda posterior lo encontrara — el caso que solo arreglaba el botón
  «Reintentar». Si la primera pasada no encuentra nada se vuelve a buscar
  (~1.5 s después) y el negativo solo se cachea cuando las dos quedan
  vacías; un acierto directo no hace la segunda llamada.

## [1.1.6] - 2026-10-21

### Fixed

- **La escalera de descargas salta a IPv4 cuando YouTube bloquea los bots.**
  Con la IPv6 del equipo marcada como sospechosa, YouTube contesta «Sign in
  to confirm you're not a bot» a todos los intentos anónimos y el clip (el
  de MDBCrew de «Aquella Noche», por ejemplo) nunca bajaba. Cuando un
  intento choca con ese bloqueo se repiten ahora —forzados a IPv4— los dos
  que pueden dar 1080p; la misma descarga por IPv4 pasa.

## [1.1.5] - 2026-10-21

### Fixed

- **El videoclip vuelve a encontrarse en catálogos de crews sin marca OMV.** La
  regla de solo-OMV/canal-del-artista de la 1.1.4 dejaba en portada canciones
  cuyo clip lo sube el canal de la crew o del sello (Bardero$ → MDBCrew)
  porque YouTube Music no lo declara oficial. Ahora una subida de un canal
  que se repite dentro de la misma búsqueda —señal de que es el canal del
  catálogo— vale si sus vistas delatan el clip de verdad (a partir de 100 mil;
  del millón si el título anuncia «(Video Lyric)», porque la propia banda
  cuelga sus videoclips con ese rótulo), y el artista encabezado tiene que
  salir en el título. Las re-subidas ajenas —cinco, cientos de vistas, o
  canales de letra que aparecen una sola vez aunque pasen del millón— siguen
  fuera.
- **La búsqueda del videoclip va con el título y el PRIMER artista.** Con la
  lista entera de colaboraciones («Bardero$, C.R.O, Homer el Mero Mero») la
  query se llena de ruido y el clip quedaba fuera de los 20 resultados; solo
  se busca con el que encabeza la canción.
- **Al actualizar se olvidan los «sin videoclip» de la regla anterior.** El
  esquema de la caché sube de versión y las filas «no tiene videoclip»
  guardadas por la 1.1.4 se descartan una vez: con el criterio nuevo se
  vuelven a resolver en cuanto se abre la canción, sin esperar a que la
  comprobación negativa caduque. Los aciertos no se tocan.

## [1.1.4] - 2026-10-21

### Changed

- **El videoclip de fondo solo se busca entre vídeos del propio artista.** La
  búsqueda ya no acepta re-subidas de canales ajenos aunque copien el título
  exacto: así se colaban «vídeos letra» de otras personas («TU RECUERDO -
  C.R.O», «C.R.O - Tu Recuerdo» subidos a canales de letras) cuando el clip
  oficial no aparecía en la búsqueda. Ahora hace falta que YouTube Music
  marque el vídeo como clip oficial (OMV) o que lo cuelgue el canal del
  artista; un OMV de un canal ajeno —un sello— vale si el artista aparece en
  el título. Si no hay nada seguro, la pantalla se queda con la portada.

## [1.1.3] - 2026-10-21

### Fixed

- **La identidad de Windows se registra sola al instalar el MSI.** El
  certificado de la build se importa en `LocalMachine\TrustedPeople` desde una
  acción diferida y elevada, antes de registrar el paquete como el usuario que
  instala. Así el Administrador de tareas agrupa OpenWave y sus WebView2 sin el
  paso extra de reparar la identidad después de instalar.
- **Un fallo al medir el desfase ya no borra el videoclip.** Si la comparación
  de pistas no encuentra un encaje claro, el vídeo se reproduce a la par en vez
  de eliminarse y cachear «sin videoclip». Era lo que dejaba «Tu Recuerdo» de
  C.R.O sin fondo: en la 1.1.2 falló la descarga sin sesión y el descarte
  posterior bloqueó la canción durante 24 h. Al actualizar se olvidan los «sin
  videoclip» que dejó ese fallo y la comprobación negativa caduca en una hora.
- **Almacenamiento muestra la clase real del clip.** Un videoclip panorámico
  (1920x1038, letterbox) se lista como «1080p» —que es lo que es por ancho— en
  lugar del «1038p» que daba la altura fotograma a fotograma.

## [1.1.2] - 2026-10-21

### Added

- **Sesión de YouTube desde Ajustes → Contenido.** Se puede cargar o pegar un
  `cookies.txt` en formato Netscape. Antes de guardarlo, la app comprueba con
  yt-dlp que la sesión abre «Ver más tarde» en YouTube: si no la reconoce, no
  se guarda nada y se explica el motivo. Con una sesión válida las descargas de
  vídeo pueden llegar a 1080p (y más en pantallas 4K) en vez de quedarse en la
  calidad limitada de las peticiones anónimas. El fichero se guarda con
  permisos de propietario en el directorio de datos y no se sube a ningún
  sitio.
- **Los vídeos ya cacheados se reintentan al añadir cookies.** Si un clip se
  descargó antes de configurar la sesión, al abrirlo se vuelve a descargar una
  vez para aprovechar la resolución extra, sin esperar las 2 h del reintento
  normal.

### Fixed

- **El Administrador de tareas vuelve a agrupar OpenWave y sus WebView2.** El
  diagnóstico del registro del paquete sparse se escribe ahora en
  `%PROGRAMDATA%\OpenWave\openwave-identity.log`, se comprueba al arrancar y
  Ajustes → Acerca de avisa si falta, con un botón «Reparar» que vuelve a
  registrar la identidad con UAC sin reinstalar la app (hay que reiniciar
  OpenWave para que el proceso actual la tome). El script del MSI verifica
  además que el paquete quedó registrado antes de dar el alta por buena.
- **La versión de «Acerca de» sale del `package.json`** en vez de un valor
  fijo que se había quedado en 1.0.0.

## [1.1.1] - 2026-10-20

### Added

- **La pantalla de letras puede llevar el videoclip de la canción de fondo.**
  Se elige el clip oficial de la canción, se descarga con la mejor calidad
  disponible de la sesión (1080p; hasta 4K cuando la pantalla lo admite), llena
  el área de letras completa y arranca al tempo de la música: el desfase entre
  clip y canción se mide al preparar el vídeo y se compensa al reproducirlo. Si
  la canción no tiene clip o la preparación falla, se avisa en pantalla con
  botón de reintento.
- **La caché de vídeos se administra desde Ajustes → Almacenamiento.** Se
  lista cada clip con su tamaño y resolución, y se puede borrar uno a uno o
  vaciarla entera; el espacio queda libre en el momento.

### Changed

- **El consumo de GPU de la pantalla de Letras baja notablemente.** Con
  videoclip o con la portada difuminada, la pantalla compone menos capas y
  texturas por fotograma y el karaoke hace menos trabajo por palabra; la
  interfaz, además, deja de pedir fotogramas mientras no hay nada que cambiar.
- **La jerarquía visual la da el material, no los contornos.** Tarjetas de
  Inicio, biblioteca, hojas de opciones, Ajustes y la pantalla de letras
  prescinden de los bordes de 1 px: separan superficies, sombras suaves y el
  acento de la canción, igual que el player bar.
- **La barra de título se integra con el estilo de la aplicación.** Botones
  cuadrados con el radio de la interfaz y los tres controles de ventana
  dibujados a trazo; nada de desenfoque en una zona donde no se mueve nada.
- **Sesiones restringidas de YouTube mejor atendidas.** Las descargas y el
  streaming admiten un `cookies.txt` opcional en el directorio de datos y
  recurren a las cookies del navegador como respaldo, de modo que las peticiones
  disponen de una sesión real y suelen conseguir más calidad.

## [1.0.1] - 2026-10-12

### Added

- **«Para ti» ahora es un mix real, estilo YouTube Music**. El home elige una
  **Canción Ancla** —la que más has repetido en las últimas 72 h— la coloca en
  el puesto #1 y pide su **radio** a YouTube (`get_watch_playlist`) para traer
  las canciones que de verdad se relacionan con ella. Se apoya en una tabla
  nueva `play_events` que registra cada reproducción con marca de tiempo, para
  poder medir repeticiones recientes (antes solo existía un contador total).

### Changed

- **Motor de recomendaciones reescrito.** Antes «Para ti» se armaba buscando
  por **nombre de artista**, así que la sección acababa copada por el cantante
  más escuchado (p. ej. C.R.O / CRO) y apenas aparecía el resto del historial.
  Ahora el orden lo deciden YouTube y tu afinidad real, **sin repartir por
  artista**: las canciones que ya disfrutas (más reproducidas de siempre o con
  «Me gusta») van justo después del ancla y el descubrimiento completa el mix.
- **El orden varía en cada armado.** Las canciones pueden repetirse entre
  visitas, pero ya no salen siempre en la misma secuencia: conocidas y
  descubrimiento se barajan, y cada reproducción invalida la caché para
  recalcular el ancla al momento.
- **Menos espera.** El mix hace una sola llamada a la radio (antes encadenaba
  varias): pasa de ~8 s a ~2 s la primera vez y es instantáneo después.

## [1.0.0] - 2026-10-11

Primera versión pública y completa de OpenWave.

### Added

- **Reproducción**: streaming en tres calidades (Baja / Estándar / Alta), cola
  con rotación de YouTube Music, aleatorio con crossfade, repetición
  off→todas→una, recomendaciones opcionales de cola y palanca de
  «Pausar historial de escuchas» que ahora SÍ corta el registro de escuchas.
- **Descargas MP3** (128/192/320 kbps) con conversión **atómica**
  (`ffmpeg` a `.part` + `os.replace`): un archivo en disco siempre está
  completo; reproducción completa en modo Alta esperando la descarga.
- **Letras karaoke** sincronizadas con selector de fuente, y **tema dinámico**
  generado desde la portada del álbum.
- **Interfaz**: sidebar retráctil con botón Liquid Glass, home en bandas
  horizontales arrastrables, escalera tonal M3 en superficies planas, tarjeta
  de la taskbar con portada/nombre (Media Session/SMTC), estados de
  error con código reportable + «Reintentar» (`StatusState`) y
  error boundary amigable con «Recargar app» (Liquid Glass, blanco y negro).
- **Copias de seguridad completas**: la exportación incluye ahora las
  canciones de cada playlist y la importación es REAL —
  `POST /history/import` y `POST /playlists/import` restauran en SQLite con
  fusión idempotente (reimportar no duplica nada) y la UI se refresca sola.
- **Mensajes de error visibles**: los fallos de reproducción aparecen como
  mensaje flotante con estilo Liquid Glass en blanco y negro (sin rojos), con
  deduplicación de toasts; las promesas rechazadas sin `catch` quedan
  registradas en consola.
- Interfaz en español e inglés (selector de idioma), códigos de error
  reportables en todos los estados de fallo, e2e con Playwright.


- **Pantalla «Todas las canciones del artista»**: nuevo botón en la página
  del artista que abre una vista dedicada con el catálogo COMPLETO
  (`GET /artist/{id}/songs`: la playlist VL entera con fallback de
  búsqueda, sin recorte de 5-10 canciones) y navegación ESC/atrás que
  vuelve al artista.
- **Álbumes completos del artista**: el scroll horizontal de la página del
  artista ahora carga TODOS los álbumes y singles en segundo plano
  (`GET /artist/{id}/albums` paginado con `get_artist_albums(limit=None)`,
  deduplicado y cacheado) — antes solo aparecía el primer carrusel.
- **Descargas con máxima calidad**: la fuente de audio pasa a `bestaudio`
  (m4a/opus de mayor bitrate, con reintento automático al itag 18 si
  falla), la portada se guarda en la resolución más alta disponible
  (maxres/w2048, con candidatas de fallback) y el MP3 lleva tags ID3 con
  título/artista/álbum/año y la portada embebida (`attached_pic`).
- **Offline-first**: las canciones descargadas se reproducen desde el MP3
  local en TODAS las vistas (historial, playlists, tendencia, álbum,
  búsquedas — antes solo en playlists), sus portadas se sirven desde
  disco (`/music/covers/{id}.jpg`, primera fuente del srcset) y la letra
  se lee del `.lrc` guardado sin ir a la red.
- **Letras persistidas**: las letras automáticas quedan en localStorage
  por canción y sobreviven a recargas/reinicios sin internet («Recargar
  letras» las limpia y vuelve a la fuente).
- **Biblioteca navegable sin backend**: si una petición GET falla por red,
  `api.js` sirve la última respuesta conocida (aunque haya expirado) en
  vez de lanzar error.
- **Buscador local en «Me gusta», «Historial», «Descargas» y
  Playlist**: una barra glass (la misma de Inicio/Búsqueda) filtra en
  memoria las canciones de esa pantalla mientras escribes — título,
  artista(s) y álbum, sin red y sin tocar el catálogo global. La
  comparación es insensible a mayúsculas y acentos («musica» encuentra
  «Música»); sin coincidencias muestra un aviso con la consulta. En
  Playlist, mientras hay consulta activa se desactiva el
  arrastrar-reordenar porque los índices no corresponden a la lista
  completa; al cambiar de playlist la consulta se limpia.

### Changed

- **Ajustes → Contenido**: se eliminaron los toggles «LrcLib» y «KuGou» de
  proveedor de letras (no tenían ningún consumidor; las fuentes se eligen
  desde el reproductor de letras).
- Errores de reproducción: la política de silencio total se sustituye por
  aviso discreto cuando ambos intentos de reproducción fallan, y la UI
  revierte a «pausado» si `play()` rechaza (antes se quedaba «sonando» sin
  sonar).
- `ErrorBoundary` muestra una tarjeta amigable con botón «Recargar app» en
  vez del stack trace crudo.
- README y documentación actualizados con las cifras reales de la suite
  (970 Vitest + 444 Pytest, verify-msi 75 checks).

- **Álbumes del artista en orden cronológico inverso**: la sección
  «Álbumes» (y el endpoint `/artist/{id}/albums`) ahora muestra todo de
  lo más reciente a lo más viejo; los álbumes sin año se quedan al
  final. Antes seguían el orden arbitrario de YouTube Music.

- **Pool de hilos dedicado para la transcodificación**: la re-codificación
  a baja calidad (ffmpeg, minutos por canción) ya no compite con el
  executor por defecto del event loop, que sirve las llamadas a
  ytmusicapi y SQLite de casi todos los endpoints — con builds
  concurrentas, búsqueda y descargas se encolaban detrás. Ahora corre en
  un pool propio de 4 hilos.

### Fixed

- **CI en rojo desde hacía días**: `ruff format` sobre 8 archivos backend
  (el gate local solo corría pytest); ahora el gate local incluye
  `ruff check` + `ruff format --check`.
- **«0 %» sin salida al descargar** desde el menú de opciones: el POST y el
  SSE de progreso ahora capturan errores, reinician el botón y avisan
  (incluye el rate limit de 5/min y la caída del backend).
- **Error pintado como «vacío»**: `fetchPlaylistSongs` propaga el fallo y
  Playlists/Historial/Descargas muestran estado de error con «Reintentar»
  en vez de «Esta playlist está vacía» / «No hay historial aún».
- **`GET /song/details` envenenaba la caché**: un fallo puntual se cacheaba
  1 h y dejaba el panel «Detalles» vacío; ahora los fallos no se cachean.
- **Copias de seguridad**: la importación de historia y playlists se escribía
  a claves `localStorage` que nadie leía y aun así decía «Datos importados».

- **Botón «Ver todas las canciones» que no hacía nada**: la rama de
  `MainRouter` para la pantalla dedicada estaba DESPUÉS de la del
  artista; como `artistBrowseId` sigue activo al apilar, la página del
  artista volvía a ganar y la vista nueva nunca se renderizaba. Ahora
  `artistSongs` tiene prioridad (y hay test de integración que cubre el
  orden de ramas).

- **MSI con backend obsoleto**: empaquetar con `-SkipRuntime` reutilizaba
  `build\staging` sin refrescar la copia de `backend\`, así el instalador
  podía llevar un backend viejo junto a un exe nuevo. `verify-msi.ps1`
  ahora exige que el hash de código del staging coincida con el del
  repositorio (nueva comprobación 75/75), y el build se relanzó sin
  `-SkipRuntime` para que el payload lleve el código real de esta ronda.

- **Tipografía inconsistente en botones, inputs y varios modales**: el
  navegador NO hereda la fuente en los controles de formulario
  (`button`/`input`/`select`/`textarea` usaban la del sistema —Segoe/Arial—
  en vez de DM Sans: «Reproducir todo», «Aleatorio», «Limpiar», los
  botones de ConfirmModal/CreatePlaylistModal…). Regla global
  `font-family: inherit` en `dynamic-theme.css` (más `body` como red de
  seguridad para contenido montado en `<body>` por portales); los
  estilos inline con familia propia siguen mandando.

- **Pantalla principal en blanco con una pestaña corrupta**: si la clave
  de pestaña de `localStorage` estaba dañada (o venía de una versión
  futura), el `switch` de `MainRouter` caía a `default: null` y el
  contenido quedaba VACÍO sin ningún error. Cualquier clave desconocida
  ahora renderiza Inicio.

- **«Eliminar descarga» sin aviso si fallaba**: la acción del menú de
  canciones no tenía `try/catch`; un fallo (backend caído, red) moría
  como promesa rechazada sin toast y con la hoja quieta sin explicación.
  Ahora avisa del error y deja la hoja abierta para reintentar.

- **500 cuando YouTube Music cambia** en `/artist`, `/artist/{id}/albums`,
  `/artist/{id}/songs`, `/artist/related/{id}`, `/search` y
  `/home/quick-picks`: estos endpoints no tenían manejo de fallo (el
  resto ya degradaba). Ahora devuelven la forma vacía correspondiente
  y registran el aviso, sin cachear el fallo.

- **Dos descargas concurrentes del mismo vídeo corrompían el MP3**: no
  había lock por `video_id`, así que la individual y la pista de un
  álbum (o dos álbumes) pasaban ambas el check `exists()` y dos ffmpeg
  escribían el mismo `.mp3.part`; el `os.replace` de uno publicaba un
  archivo mientras el otro seguía escribiendo. Lock por vídeo: la
  segunda hebra espera y al entrar ve el MP3 completo.

- **Spinner de progreso infinito si yt-dlp se colgaba**: el SSE de
  progreso (individual y de álbum) no tenía tope de tiempo y emitía
  `{"status": "downloading"}` para siempre. Ahora cierra con un evento
  `{"status": "error", "error": "timeout"}` a los 10 minutos.

- **Resultados de la búsqueda anterior visibles bajo el skeleton de la
  nueva**: al buscar por segunda vez, el bloque de resultados no se
  gateaba con el estado «buscando» y los resultados viejos aparecían
  DEBAJO del skeleton de la consulta nueva. Ahora, mientras hay una
  búsqueda en vuelo solo se pinta el skeleton.

- **La vista de letras no se reiniciaba al cambiar de canción**: el
  contenedor de scroll es el mismo y conservaba el `scrollTop` de la
  anterior, así que la letra nueva arrancaba a media altura o abajo.
  Ahora cada canción empieza en el inicio de su letra.

- **Clic en la canción que ya suena reiniciaba en vez de
  pausar/reanudar**: el toggle existía pero solo SIN contexto — desde
  álbum, playlist, favoritos o descargas (que pasan su lista), el clic
  en la misma pista volvía a cargar el audio desde el segundo 0. Ahora
  la pausa/reanuda funciona desde cualquier vista (el clic con lista
  re-ancla además la cola a ese contexto sin recargar el audio, para que
  «Reproducir todo» siga montando la cola de la lista); la única
  excepción es un `startFrom` explícito (seek desde la letra), que
  posiciona el reloj como antes.

### Removed

- **`TrackPickerModal` y `SelectionModal` (UI muerta)**: ninguno de los
  dos podía abrirse — ningún flujo les pasaba `open=true` y sus setters
  de datos ni se usaban (~600 líneas inalcanzables en el bundle). Las
  funciones que representaban ya existen por otra vía: añadir canciones
  a playlists (PlaylistPickerModal) y borrado múltiple de descargas
  (multi-select propio de Descargas).

### Security

- **`/thumbnail-proxy` exfiltraba datos del usuario a cualquier web
  (SSRF + CORS)**: la validación era un `re.match` por prefijo, pero
  httpx normaliza `..` al hacer la petición —
  `.../music/covers/../../history` pasaba el check y el proxy servía
  historial, descargas, playlists y MP3s con `Access-Control-Allow-Origin:
  *` (legible desde cualquier origen, sin que la app tuviese el foco).
  Ahora el path se valida YA NORMALIZADO y con puerto exacto del
  backend, la URL final tras redirects vuelve a pasar las mismas reglas
  (sin SSRF por redirect), las respuestas 404/HTML ya no se sirven como
  imagen ni se cachean 7 días, y se quitaron los `*` de ACAO (el
  middleware CORS pone el origen real de la app).

- **CSRF sobre la API local y DNS rebinding**: el middleware CORS solo
  decide si el navegador puede LEER la respuesta; las peticiones
  «simple» (POST JSON) de una web maliciosa llegaban igual y ejecutaban
  efectos (borrar descargas, limpiar caché, forzar descargas, crear
  playlists…). Nueva guardia ASGI `LocalOnlyGuard`: rechaza con 403
  cualquier `Origin` que no sea la webview de Tauri o el dev server, y
  cualquier `Host` no local (una web rebindada llegaría same-origin pero
  con Host de su dominio). Sin cabecera Origin = cliente nativo, se
  permite.

[Unreleased]: https://github.com/JharrysA2/OpenWave/compare/v1.3.2...HEAD
[1.3.2]: https://github.com/JharrysA2/OpenWave/releases/tag/v1.3.2
[1.3.1]: https://github.com/JharrysA2/OpenWave/releases/tag/v1.3.1
[1.3.0]: https://github.com/JharrysA2/OpenWave/releases/tag/v1.3.0
[1.2.2]: https://github.com/JharrysA2/OpenWave/releases/tag/v1.2.2
[1.2.1]: https://github.com/JharrysA2/OpenWave/releases/tag/v1.2.1
[1.2.0]: https://github.com/JharrysA2/OpenWave/releases/tag/v1.2.0
[1.1.9]: https://github.com/JharrysA2/OpenWave/releases/tag/v1.1.9
[1.1.8]: https://github.com/JharrysA2/OpenWave/releases/tag/v1.1.8
[1.1.7]: https://github.com/JharrysA2/OpenWave/releases/tag/v1.1.7
[1.1.6]: https://github.com/JharrysA2/OpenWave/releases/tag/v1.1.6
[1.1.5]: https://github.com/JharrysA2/OpenWave/releases/tag/v1.1.5
[1.1.4]: https://github.com/JharrysA2/OpenWave/releases/tag/v1.1.4
[1.1.3]: https://github.com/JharrysA2/OpenWave/releases/tag/v1.1.3
[1.1.2]: https://github.com/JharrysA2/OpenWave/releases/tag/v1.1.2
[1.1.1]: https://github.com/JharrysA2/OpenWave/releases/tag/v1.1.1
[1.1.0]: https://github.com/JharrysA2/OpenWave/releases/tag/v1.1.0
[1.0.1]: https://github.com/JharrysA2/OpenWave/releases/tag/v1.0.1
[1.0.0]: https://github.com/JharrysA2/OpenWave/releases/tag/v1.0.0

## Interno (CI y herramientas)

Cambios de infraestructura, empaquetado y publicación. Son para el flujo de
trabajo del proyecto y **no forman parte de las notas de una versión de la app**
(esas van en las secciones `## [X.Y.Z]`).

### Added

- **`scripts/bump-version.py` sube la versión en un fichero más**:
  `packaging/arch/PKGBUILD` (`pkgver`), que ahora es el séptimo sitio donde
  vive la versión, y de paso deja `pkgrel=1` en cada versión nueva (el `r2`
  solo lo toca el empaquetado). El resto del flujo de release no cambia.
- **Plan de soporte nativo de Linux** (`docs/linux.md`): cómo repartir la
  separación entre configuración por plataforma, staging del runtime y CI sin
  bifurcar el código, con cinco fases, un gate por fase y los riesgos de
  WebKitGTK. Incluye una grieta ya localizada: `_es_instalado` devuelve
  `False` fuera de Windows (`backend/config.py:39`, `src-tauri/src/lib.rs:204`),
  así que en una instalación Linux la decisión de dónde viven los datos queda
  en manos de si el directorio del código es escribible. El arreglo es aceptar
  la marca `runtime/` (ya presente en el layout empaquetado) también en Linux,
  en los dos sitios.

### Changed

- **`scripts/prepare-runtime.sh` recorta el Tcl/Tk completo**: además de
  `libtcl*`/`libtk*` y el paquete `tkinter`, se van `_tkinter.so` y las
  extensiones Tcl (`tcl9*`, `tk9.0`, `itcl*`, `thread3*`). Ese módulo enlaza
  contra `libtcl9tk9.0.so`, que el Python portátil no trae, y `linuxdeploy`
  persigue la dependencia al construir el `.AppImage` →
  `Could not find dependency: libtcl9tk9.0.so`. El staging queda en 264 MB y
  el `.deb`/`.pkg.tar.zst` bajan unos 1000 ficheros.
- **`docs/linux.md` documenta los dos escollos del AppImage en Arch/CachyOS**:
  `NO_STRIP=1` (el `strip` de 2024 que trae linuxdeploy no lee las secciones
  `.relr.dyn` de las librerías actuales y aborta) y el `AppDir` y la copia
  `target/release/_up_/` que no se limpian entre pasadas y arrastran staging
  obsoleto. Con esto el `.AppImage` se genera en local: `OpenWave_1.2.0_amd64
  .AppImage` (241 MB).
- **`packaging/arch/PKGBUILD` sube a `pkgrel=3`**: el frontend va embebido en
  el binario, así que el paquete `1.1.9` se vuelve a generar con el arreglo
  del fondo de Letras; sin ese incremento pacman no distingue el artefacto
  nuevo del `openwave-1.1.9-2` anterior.

### Fixed

- **El barrido de CSP de `LyricsView.test.jsx` volvía a la carga**: el comentario
  de `LyricsView.jsx` citaba literalmente `<style`, que el test detecta como
  inyección de estilos en runtime (2 tests en rojo desde `89e6fd9`). El
  comentario habla ahora de «hoja de estilos que React inyecta».
- **Verificación de la regla de videoclips de la 1.1.5 y del reintento IPv4 de
  la 1.1.6** en `docs/PERFORMANCE.md`: resolver por canal del catálogo con el
  catálogo real (3/3 clips de MDBCrew), migración de la caché («sin videoclip»
  olvidadas al actualizar) y `POST /video/prepare` end-to-end con el
  bot-check de IPv6 visible en el log y la bajada final por IPv4.
- **Verificación de la regla de videoclips en la 1.1.4** en `docs/PERFORMANCE.md`:
  resolver con la regla nueva (solo el OMV sobrevive de 20 candidatos reales),
  `POST /video/prepare` end-to-end (30 s, 1080p, desfase medido) y la nota de
  diagnóstico de `video/status` / el SSE `video/progress`.
- **Los tests de versión no van más con el número pegado en duro.** «Acerca
  de» y «Ajustes → Acerca de» leen el `__APP_VERSION__` que inyecta vite desde
  `package.json`; al subir versión el workflow no rompía la suite.
- **La identidad del paquete (Task Manager en un grupo) ya no se pierde al
  instalar un MSI construido en CI.** El certificado de una build de CI es
  nuevo en cada build y la SAC solo lo importaba como de confianza en el
  almacén por usuario, mientras que `Add-AppxPackage` valida la firma contra
  el almacén del equipo: el alta fallaba con `0x800B0109` después de quitar
  el paquete previo y la app quedaba agrupada como «Administrador de
  WebView2». Ahora la SAC importa la confianza por thumbprint también en el
  almacén del equipo (con reintento si el alta vuelve a rechazar la firma) y
  `install-msi.ps1` repara en caliente si el paquete quedó sin registrar.
- **Instalar con `install-msi.ps1 -Launch` ya no puede dejar dos OpenWave
  abiertos.** La instalación usa `msiexec /qb` y el MSI puede autolanzar la app
  al registrar la identidad (acción AUTOLAUNCHAPP), así que el `-Launch` añadía
  una segunda instancia: dos ventanas con su vídeo de fondo y su cristal sobre
  la misma iGPU → la GPU al doble y la delante a tirones (parece que la app va a
  2 fps). Ahora, si ya hay una instancia arrancada, el script no abre otra y se
  limita a verificar `/health`. (`/qn` se probó para no depender del autolanzado
  y msiexec devolvía 1603: esta instalación necesita la secuencia de UI.)
- **`verify-msi.ps1` contempla la nueva clave de registro del MSI**: la tabla
  Registry pasa de 8 a 9 filas (la preferencia de gráficas `GpuPreference=2`
  que escribe `main.wxs`) y hay una comprobación [OK] específica para esa
  clave, para que nadie la quite sin que el verificador lo note.

### Added

- **Publicación automática** (`release.yml` + `build-msi.yml`): al empujar un
  tag `vX.Y.Z`, o a mano (`gh workflow run release.yml -f bump=patch|minor|major`,
  o `-f version=X.Y.Z`), un workflow sube la versión, compila el MSI en un runner
  Windows con la misma receta que en local (`prepare-runtime` + `package-appx` +
  `tauri` + `verify-msi`) y publica la release con el MSI, el sha256 y las notas
  del `CHANGELOG`. Con `-f dry_run=true` solo compila, sin tocar la versión ni
  crear la release.
- **`scripts/bump-version.py`**: sube la versión en los seis ficheros que la
  declaran y mueve `[Unreleased]` a `## [X.Y.Z] - fecha` con sus enlaces.
- **`scripts/install-msi.ps1`**: descarga el MSI de una release, lo instala en
  silencio y verifica `/health` y `/home/for-you`.
- **Memoria y skill del proyecto**: `AGENTS.md` (se carga en cada conversación)
  y la skill `.opencode/skills/openwave-release`, con la política de versionado
  y el flujo de publicación.

### Changed

- **`scripts/package-appx.ps1`**: ya **no** importa el certificado autofirmado
  en `Cert:\CurrentUser\Root` (esa operación se queda colgada en un runner
  headless, sin diálogo de consentimiento) y la comprobación de firma del
  `.msix` tolera una cadena sin raíz de confianza: la firma se valida
  criptográficamente y el instalador es quien confía el `.cer`. Así el build
  funciona igual en una máquina limpia y en CI.
- **Política de versionado explícita** (SemVer): la versión refleja la **app**;
  MINOR para mejoras o arreglos grandes, PATCH para pequeños y MAJOR para
  cambios incompatibles (en la duda, PATCH). Los cambios de CI/herramientas **no**
  suben versión. Documentada en `AGENTS.md`, `docs/release.md` y la skill.
- **`docs/release.md`** reescrito: distingue la vía automática (Actions) de la
  local (fallback) manteniendo los gates.
- **`build-msi.yml`** desglosado en pasos atómicos numerados (licencia, gráficos,
  runtime, identidad, `tauri build`, post-proceso, `verify-msi`), con
  `timeout-minutes` por paso y por job y modo no interactivo
  (`$ConfirmPreference='None'`): si algo falla o se cuelga, el paso concreto lo
  delata de inmediato en vez de un bloque gigante.

### Fixed

- **Pasos de CI que quedaban en rojo sin motivo**: `prepare-runtime.ps1` y
  `package-appx.ps1` heredaban un `$LASTEXITCODE` distinto de cero de comandos
  nativos (una comprobación de `pip`, un `signtool verify` sin raíz de
  confianza); el wrapper de `shell: pwsh` termina con `exit $LASTEXITCODE`, así
  que el paso fallaba aunque hubiera ido bien. Ahora lo resetean en el scope
  global.
- **`scripts/verify-msi.ps1`**: las dos comprobaciones de los gráficos del
  asistente fallaban en CI. `dark.exe` se buscaba en una ruta fija y, sobre
  todo, el `-MsiPath` que pasa el workflow llega **relativo** y el descompilador
  se ejecuta tras un `Push-Location`, así que `dark.exe` ya no encontraba el MSI
  (salía con código 103 y sin extraer nada). Ahora la ruta del MSI se normaliza a
  **absoluta** y `dark.exe` se localiza en los sitios habituales
  (`%LOCALAPPDATA%`/`%APPDATA%\tauri`, `PATH`, WiX del sistema), con diagnóstico
  si falla.
- **`scripts/install-msi.ps1`**: sustituido un guion largo (UTF-8) por uno
  ASCII; Windows PowerShell 5.1 lee los `.ps1` como ANSI si no llevan BOM y
  rompía el parseo.
- **`build-msi.yml` (paso 8)**: `Write-Host "MSI $version: …"` se parseaba como
  la variable `$version:` (inválida); se cambió a `${version}`. Era el último
  fallo del `dry_run` una vez arreglado `verify-msi`.

### Empaquetado

- **El staging incluye el bytecode del backend.** `prepare-runtime.ps1` y
  `prepare-runtime.sh` ejecutan `compileall --invalidation-mode unchecked-hash`
  y conservan `__pycache__`; antes PowerShell los borraba a propósito. En
  Program Files y `/usr/lib` el código no es escribible, así que sin los `.pyc`
  Python recompilaba el backend en cada arranque (y Defender volvía a leer cada
  `.py`). Un `layoutVersion` en el marcador fuerza a reconstruir staggings
  antiguos.
