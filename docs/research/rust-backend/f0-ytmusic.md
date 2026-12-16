# F0 — Cliente InnerTube anónimo de YouTube Music (P0B)

Investigación para el backend Rust de OpenWave. Se construyó una prueba de
concepto (PoC) en Rust fuera del repositorio (`/tmp/opencode/ytmusic-poc`) y se
contrastó su salida con `ytmusicapi==1.12.3` y con el contrato que consume el
frontend actual.

- Fecha de las pruebas en vivo: **2026-12-16**.
- Rama de trabajo: `rust-backend/p0-ytmusic`, base `0e56809` (`master`).
- Sin cookies, sin autenticación, sin tokens persistidos en este informe.
- No se tocaron versiones, `package.json`, CI ni otros worktrees.

## 1. Resumen ejecutivo

1. El cliente anónimo de InnerTube (`WEB_REMIX`, sin API key) responde para
   todos los métodos que usa OpenWave: `search`, `browse`, `next`, `player`,
   `like/*` y `feedback`. Los endpoints de lectura no necesitan sesión.
2. La cabecera `X-Goog-Visitor-Id` se obtiene de la portada de YouTube Music
   (`ytcfg.set(...)`). Es conveniente enviarla, aunque la petición de lectura
   básica funciona con el contexto correcto. El `clientVersion` debe ser la
   fecha UTC con formato `1.YYYYMMDD.01.00`; un valor con otro formato devuelve
   `HTTP 404: Requested entity was not found`.
3. **Búsqueda**: `POST /youtubei/v1/search` con `params` opacos para
   canciones, vídeos, álbumes y artistas. La respuesta son
   `musicResponsiveListItemRenderer` bajo `musicShelfRenderer`; la
   continuación usa query `ctoken`/`continuation`.
4. **Tendencias**: `browse` de `FEmusic_charts` ya no devuelve canciones
   inline. Devuelve **playlists de gráfico** (`videos`, `genres`, `artists`);
   para obtener las canciones hay que resolver la playlist elegida con
   `browse` de `VL<playlistId>`. `/home/trending-fixed` prueba
   `GT → MX → US → ZZ` y reutiliza la caché `trending`.
5. **Álbum, artista y relacionados**: `browse` con `MPREb_*` / `UC*`. El
   álbum usa el header 2024 (`musicResponsiveHeaderRenderer`) y la lista de
   pistas en `secondaryContents`. El artista mezcla un `musicShelfRenderer`
   de canciones con carruseles identificados por título traducido; la página
   de discografía usa `browseId=MPADU…` + `params`. Las canciones completas del
   artista salen de una playlist `VLOLAK5uy_…` con paginación moderna.
6. **Watch playlist / cola**: `POST /youtubei/v1/next`. Acepta `videoId` con
   playlist derivada `RDAMVM<videoId>`; `params=wAEB` activa radio.
   Devuelve hasta 50 pistas en la primera página aunque se pida
   `limit=1/5`; el PoC recorta al límite pedido. Las continuaciones usan
   `nextRadioContinuationData` (o `nextContinuationData` en playlists) y query
   `ctoken`/`continuation`, con respuesta
   `continuationContents.playlistPanelContinuation`.
7. **Feedback**: `like/like`, `like/dislike` y `like/removelike` son
   autenticados. En anónimo responden `HTTP 401: You must be signed in to
   perform this operation.` El feedback local de OpenWave debe seguir siendo
   la fuente principal; el envío remoto de like/unlike queda opcional tras
   cookies/OAuth. `POST feedback` con `feedbackTokens` exige tokens de una
   sesión válida.
8. **Letras**: el `browseId` `MPLYt…` sale de las pestañas de `next`; el
   `browse` devuelve el texto plano en
   `musicDescriptionShelfRenderer.description.runs[0].text` y el origen en
   `footer.runs[0].text` (`Source: Musixmatch`). OpenWave solo usa texto
   plano (`synced: false`).
9. **Videoclip**: `next` da la ficha (`title`, `artists`, `length`,
   `videoType`); si no es `MUSIC_VIDEO_TYPE_OMV`, `search` con
   `filter=videos` devuelve 20 candidatos con `videoId`, `videoType`, `views`,
   `duration` y canales. La puntuación del videoclip debe permanecer en la capa
   de aplicación; el cliente solo entrega los campos fiables.
10. **Hallazgos de contrato actual** (ver §5):
    - `/song/details` busca `plays`/`playCount`, pero `ytmusicapi` devuelve
      `views`: en tráfico real `plays` queda vacío. El PoC mapea `views` del
      resultado de búsqueda a `plays`.
    - `microformat.microformatDataRenderer` no trae `genre`; trae
      `category: "Music"`. `genre` queda vacío en el backend actual.
    - Los likes no vienen en `videoDetails` en anónimo.
    - `/artist/related` busca `name`/`artist`, pero `ytmusicapi` devuelve
      `title` en los artistas relacionados; el nombre llega vacío. El PoC lo
      mapea correctamente.
    - `/search` de artistas no trae `subscribers` en `ytmusicapi`; sí trae
      `monthlyListeners` en el texto de subtítulo.
    - `ytmusicapi` no recorta la página inicial: `limit=5` devuelve 20
      resultados y `limit=25` devuelve 40. El PoC define `limit` como máximo y
      recorta; conviene fijar esa semántica en el contrato Rust.

## 2. Protocolo InnerTube anónimo

Base: `https://music.youtube.com/youtubei/v1/{endpoint}?alt=json`. En anónimo
no se usa `&key=...` (ytmusicapi solo añade la key en modo navegador).

### Cabeceras observadas

| Cabecera | Valor / uso |
| --- | --- |
| `User-Agent` | UA de escritorio tipo Firefox (`Mozilla/5.0 ... Firefox/88.0` en ytmusicapi). |
| `Accept` | `*/*` |
| `Accept-Encoding` | `gzip` (ytmusicapi envía `gzip, deflate`; la respuesta llega comprimida). |
| `Content-Type` | `application/json` |
| `Origin` | `https://music.youtube.com` |
| `Cookie` | `SOCS=CAI` (consentimiento mínimo; no es sesión de usuario). |
| `X-Goog-Visitor-Id` | Se extrae de `GET https://music.youtube.com/` buscando `"VISITOR_DATA":"…"` dentro de `ytcfg.set({...})`. El valor real nunca se imprime ni se guarda en fixtures. |

ytmusicapi además añade `content-encoding: gzip` a la petición; el PoC no lo
necesita y funciona igual. La cabecera `X-Goog-Visitor-Id` se cachea una vez
por cliente.

### Contexto común

Se fusiona en el cuerpo de **todas** las peticiones:

```json
{
  "context": {
    "client": {
      "clientName": "WEB_REMIX",
      "clientVersion": "1.YYYYMMDD.01.00",
      "hl": "en"
    },
    "user": {}
  }
}
```

- `clientVersion` se calcula con la fecha UTC del día (`YYYYMMDD`), no con
  días desde epoch. Con `1.20802.01.00` la API devolvió 404.
- `hl` por defecto es `en` en `YTMusic()` de ytmusicapi; OpenWave hereda ese
  valor. Si se decide usar `hl=es` hay que adaptar los parsers que dependen de
  títulos de carruseles (ver §4.6).
- `gl` es opcional. El país de charts se envía en `formData.selectedValues`,
  no en `gl` (ytmusicapi usa `country` para charts y `location` para `gl`).

### Errores y particularidades

- `404 {"error":{"message":"Requested entity was not found."}}`: endpoint o
  `clientVersion` incorrecto, o `browseId` inexistente.
- `401 {"error":{"message":"You must be signed in to perform this operation."}}`:
  operaciones de cuenta (`like/*`, biblioteca).
- Algunas respuestas válidas devuelven estructuras vacías (`contents` sin
  `sectionListRenderer`, sin `musicShelfRenderer`, etc.); los parsers deben
  degradar a lista/objeto vacío y no asumir todas las claves.
- Los tokens de continuación y feedback se muestran aquí siempre como
  `<redacted>`; en el PoC la salida CLI redacta cualquier valor bajo
  `feedbackTokens`, `feedbackToken`, `continuation`, `ctoken` o `visitor`.

## 3. Endpoints y métodos usados por OpenWave

| Uso en OpenWave | Endpoint | Cuerpo clave | Respuesta clave |
| --- | --- | --- | --- |
| Buscar canciones/álbumes/artistas/vídeos | `POST search` | `query`, `params` | `musicResponsiveListItemRenderer` en `musicShelfRenderer` |
| Charts y tendencias | `POST browse` | `browseId: FEmusic_charts`, `formData.selectedValues` | carruseles de playlists/artistas |
| Playlist de tendencia / catálogo de artista | `POST browse` | `browseId: VL<id>` | `musicPlaylistShelfRenderer` |
| Canción (metadata/streaming) | `POST player` | `video_id`, `playbackContext.contentPlaybackContext.signatureTimestamp` | `videoDetails`, `microformat`, `playabilityStatus` |
| Álbum | `POST browse` | `browseId: MPREb_*` | `musicResponsiveHeaderRenderer`, `musicShelfRenderer` |
| Artista / relacionados | `POST browse` | `browseId: UC*` | `musicImmersiveHeaderRenderer`, shelf + carruseles |
| Todos los álbumes del artista | `POST browse` | `browseId: MPADU*`, `params` | `gridRenderer` / continuaciones |
| Watch playlist / cola / radio | `POST next` | `videoId`, `playlistId`, `params: wAEB`, flags | `playlistPanelRenderer`, pestañas lyrics/related |
| Like/unlike remoto | `POST like/like`, `like/removelike` | `target.videoId` | requiere auth (401 en anónimo) |
| Feedback de tokens | `POST feedback` | `feedbackTokens: [...]` | `feedbackResponses[].isProcessed` |
| Letras | `POST browse` | `browseId: MPLYt*` | `musicDescriptionShelfRenderer` |

### 3.1 Búsqueda (`search`)

```json
POST /youtubei/v1/search?alt=json
{
  "query": "Daft Punk Get Lucky",
  "params": "EgWKAQIIAWoMEA4QChADEAQQCRAF",
  "context": { "...": "contexto común" }
}
```

Parámetros confirmados en vivo (valor literal, copiar sin recalcular):

| `filter` ytmusicapi | `params` |
| --- | --- |
| `songs` | `EgWKAQIIAWoMEA4QChADEAQQCRAF` |
| `videos` | `EgWKAQIQAWoMEA4QChADEAQQCRAF` |
| `albums` | `EgWKAQIYAWoMEA4QChADEAQQCRAF` |
| `artists` | `EgWKAQIgAWoMEA4QChADEAQQCRAF` |

Rutas de respuesta:

- Raíz: `contents.tabbedSearchResultsRenderer.tabs[0].tabRenderer.content.sectionListRenderer.contents`.
  Cada sección suele ser `musicShelfRenderer` (búsqueda filtrada) o
  `musicCardShelfRenderer` + `musicShelfRenderer` (búsqueda sin filtro).
- Fila: `musicShelfRenderer.contents[].musicResponsiveListItemRenderer`.
- Columnas: `flexColumns[].musicResponsiveListItemFlexColumnRenderer.text.runs`.
  - Canciones/vídeos: flex 0 título (run 0 con
    `navigationEndpoint.watchEndpoint.videoId`), flex 1 artistas/álbum/duración
    separados por ` • `, flex 2 `plays`/`views`. También
    `overlay.musicItemThumbnailOverlayRenderer.content.musicPlayButtonRenderer.playNavigationEndpoint.watchEndpoint`
    da `videoId` y `musicVideoType`; `playlistItemData.videoId` suele repetir
    el id.
  - Álbumes: flex 0 título; flex 1 `tipo • artistas • año`; `browseId` en
    `navigationEndpoint.browseEndpoint.browseId`; `playlistId` en overlay si
    existe.
  - Artistas: flex 0 nombre; flex 1 `Artist • 74.8M monthly audience`
    (no `subscribers`); `browseId` en `navigationEndpoint.browseEndpoint.browseId`;
    `shuffleId`/`radioId` en ítems del menú con iconos `MUSIC_SHUFFLE`/`MIX`.
  - Vídeos: igual que canciones; `views` y `duration` en flex 1; `videoType`
    en `navigationEndpoint.watchEndpoint...musicVideoType` (OMV/ATV).
- Miniaturas: `thumbnail.musicThumbnailRenderer.thumbnail.thumbnails[]`
  (`{url,width,height}`).
- Continuación: `musicShelfRenderer.continuations[0].nextContinuationData.continuation`.
  La siguiente petición repite el mismo cuerpo y añade a la query
  `&ctoken=<token>&continuation=<token>` (el token se añade tal cual llega,
  sin doble-encode). La respuesta llega en
  `continuationContents.musicShelfContinuation.contents[]` con su propia
  `continuations`.
- Tamaño de página: 20 filas. ytmusicapi pide hasta alcanzar `limit` pero
  devuelve la página completa (20 con `limit=5`; 40 con `limit=25`). El PoC
  carga páginas solo mientras faltan ítems y trunca al máximo pedido.

Campos normalizados en el PoC (`SongItem` / `AlbumSummary`):

- Canción/vídeo: `videoId`, `title`, `artists[{name,id}]`, `album{name,id}`,
  `duration`, `durationSeconds`, `views`, `videoType`, `isAvailable`,
  `isExplicit`, `thumbnails[]`, `inLibrary`, `pinnedToListenAgain`,
  `creditBrowseId` y (si existen) tokens de feedback/biblioteca.
- Álbum: `browseId`, `title`, `artists`, `year`, `type`
  (`Album`/`Single`/`EP`), `playlistId`, `thumbnails`, `resultType: "album"`.
- Artista: `browseId`, `title` (= nombre), `monthlyListeners`,
  `shuffleId`, `radioId`, `thumbnails`, `resultType: "artist"`.

### 3.2 Charts, tendencias y `trending-fixed`

```json
POST /youtubei/v1/browse?alt=json
{
  "browseId": "FEmusic_charts",
  "formData": { "selectedValues": ["GT"] },
  "context": { "...": "..." }
}
```

`country` omitido en ytmusicapi equivale a `"ZZ"` (global); OpenWave llama
`get_charts()` en el último intento de `trending-fixed` y por tanto consulta
`ZZ`.

Respuesta actual (diciembre 2026):

- `contents.singleColumnBrowseResultsRenderer.tabs[0].tabRenderer.content.sectionListRenderer.contents[0].musicShelfRenderer.subheaders[0].musicSideAlignedItemRenderer.startItems[0].musicSortFilterButtonRenderer.title.runs[0].text`
  → país seleccionado (`United States`, `Guatemala`, …).
- `frameworkUpdates.entityBatchUpdate.mutations[].payload.musicFormBooleanChoice.opaqueToken`
  → códigos de país disponibles (69 códigos en la prueba; no son tokens de
  sesión, son el propio código ISO).
- `contents[1..]` contiene `musicCarouselShelfRenderer`. Se distinguen dos
  tipos por el primer ítem:
  - Carrusel de playlists: `musicTwoRowItemRenderer`, título en
    `title.runs[0].text`, `playlistId = browseId` sin prefijo `VL` en
    `title.runs[0].navigationEndpoint.browseEndpoint.browseId`, miniaturas en
    `thumbnailRenderer.musicThumbnailRenderer.thumbnail.thumbnails`.
  - Carrusel de artistas: `musicResponsiveListItemRenderer` (título, browseId,
    suscriptores en flex 1, `customIndexColumn` con ranking/tendencia).
- Nombres de sección que usa ytmusicapi: `videos`; para `US` añade
  `genres`, para `IN` añade `languages`; si hay más carruseles de playlist que
  nombres (sesión premium), usa `daily`, `weekly`, `videos`, `genres`.
- En `charts US`: `videos` trae 4 playlists (`Top 100 Live Performances`,
  `Trending 20`, `Daily Top Music Videos`, `Top 100 Music Videos`) y `genres`
  trae 8 listas temáticas; `artists` trae 40 artistas. En `charts GT`:
  `videos` trae 3 playlists y `genres` está vacío.

OpenWave `extract_chart_items` ya contempla la forma antigua (canciones
inline en `songs`/`topSongs`/etc.) y la nueva (playlists). Cuando los valores
son listas de playlists, elige preferencia `trending → daily → top` (o la
primera) en `videos` y luego en `genres`, y llama `get_playlist(limit)`.
Resultado en vivo: en `GT` elige `Trending 20 Guatemala`; en `US` elige
`Trending 20 United States`. El PoC reproduce esa elección y devuelve las
canciones con la forma que consume la Home:
`{videoId,title,artist,thumbnail,duration}`.

`/home/trending-fixed` intenta `GT`, `MX`, `US` y `None/ZZ` en orden, para en
el primero con resultados y guarda bajo la misma clave de caché `trending` que
`/trending` (TTL `TRENDING_TTL`). El PoC probó `trending-fixed` y devolvió los
mismos ítems de `GT` en primer lugar.

### 3.3 Playlists (`browse` con `VL…`)

```json
POST /youtubei/v1/browse?alt=json
{ "browseId": "VLOLAK5uy_…", "context": { "...": "..." } }
```

- Pistas en
  `contents.twoColumnBrowseResultsRenderer.secondaryContents.sectionListRenderer.contents[0].musicPlaylistShelfRenderer.contents[]`
  (las playlists `OLAK` de audio no traen header `twoColumn` completo; ytmusicapi
  las detecta por prefijo y parsea solo `secondaryContents`).
- Fila: `musicResponsiveListItemRenderer`. El título suele estar en flex 0,
  artistas en la columna con `browseEndpoint` `MUSIC_PAGE_TYPE_ARTIST`, álbum
  en la columna `MUSIC_PAGE_TYPE_ALBUM`, duración en
  `fixedColumns[0].musicResponsiveListItemFixedColumnRenderer.text` o en un
  flex con formato `m:ss`. `videoId` en
  `overlay...playNavigationEndpoint.watchEndpoint.videoId` o en la run del
  título; `playlistSetVideoId`/`removedVideoId` en el menú para playlists
  editables. En listas de álbum (`is_album`) las columnas son posicionales:
  título 0, artistas 1, álbum 2 y `index` da `trackNumber`.
- **Dos formatos de continuación coexisten**:
  1. Legado: `musicPlaylistShelfRenderer.continuations[0].nextContinuationData.continuation`
     y nueva petición `browse` con el mismo cuerpo + query
     `&ctoken=…&continuation=…`; respuesta
     `continuationContents.musicPlaylistShelfContinuation.contents[]`.
  2. 2025: último ítem `continuationItemRenderer.continuationEndpoint.continuationCommand.token`
     (o dentro de `commandExecutorCommand.commands`); nueva petición con
     **cuerpo** `{"continuation": "<token>"}` y contexto; respuesta
     `onResponseReceivedActions[0].appendContinuationItemsAction.continuationItems[]`.
- Prueba en vivo con `Daft Punk` (`VLOLAK5uy_…` del shelf de canciones):
  primera respuesta 100 pistas + ítem de continuación; segunda respuesta
  (formato 2025) 47 pistas más → total **147**, igual que `ytmusicapi`.
  La playlist de gráfico `Trending 20` devolvió 20 pistas y no tenía
  continuación.
- El `limit` de ytmusicapi tampoco recorta aquí la página inicial; el PoC
  trunca al máximo solicitado. El contrato Rust debería documentar
  explícitamente ese máximo y poner un tope de páginas/tiempo para playlists
  enormes (catálogo de artista).

### 3.4 Canción (`player`), detalles y álbum de una canción

```json
POST /youtubei/v1/player?alt=json
{
  "video_id": "4D7u5KF7SP8",
  "playbackContext": {
    "contentPlaybackContext": { "signatureTimestamp": 20801 }
  },
  "context": { "...": "..." }
}
```

- Tal como hace `ytmusicapi.get_song`: `video_id` en snake_case y
  `signatureTimestamp = días_desde_epoch_UTC - 1`. Es suficiente para
  metadata; no se debe usar como fuente de URLs de streaming (eso queda en
  `yt-dlp`/streaming). El PoC guarda solo las claves útiles
  (`videoDetails`, `microformat`, `playabilityStatus`) en su modelo.
- `videoDetails`: `videoId`, `title`, `author`, `lengthSeconds` (string),
  `viewCount` (string numérica), `musicVideoType` (`MUSIC_VIDEO_TYPE_ATV`/`OMV`),
  `isLiveContent`. En anónimo **no** aparecen `likes`/`likeCount`.
- `microformat.microformatDataRenderer`: `category` = `"Music"`, `genre`
  ausente (el backend actual lee `genre`, por lo que devuelve vacío),
  `publishDate`, `viewCount`, thumbnails.
- `/song/details/{video_id}` compone tres llamadas:
  1. `player` para título/vistas/género/likes;
  2. `next` (`watch_playlist(limit=1)`) para artista/álbum/año y también
     `lyrics`/`related`;
  3. `search` canciones con `"<título> <artista>"` (limit 3) para
     reproducciones (`views` en la respuesta real; ver §5).
- `/song/album/{video_id}` usa `player` para título/autor, `search` canciones
  con el título (y si falla con título + autor) buscando el mismo `videoId`
  para leer `album.id`, y después `browse` del `MPREb_*`. Si no hay álbum
  devuelve `{"error":"no_album"}` / `get_song_failed`.

### 3.5 Álbum (`browse` con `MPREb_*`)

```json
POST /youtubei/v1/browse?alt=json
{ "browseId": "MPREb_K8qWMWVqXGi", "context": { "...": "..." } }
```

- Header 2024:
  `contents.twoColumnBrowseResultsRenderer.tabs[0].tabRenderer.content.sectionListRenderer.contents[0].musicResponsiveHeaderRenderer`.
  - `title.runs[0].text` → título.
  - `subtitle.runs[0].text` → tipo (`Album`, `Single`, `EP`).
  - `subtitle.runs[2:]` → año (4 dígitos).
  - `straplineTextOne.runs` → artistas (`name` + `browseId`).
  - `thumbnail.musicThumbnailRenderer.thumbnail.thumbnails[]`.
  - `secondSubtitle.runs[0].text` → `trackCount` (`"13 songs"`),
    `runs[2].text` → duración legible.
  - `buttons[].musicPlayButtonRenderer.playNavigationEndpoint` →
    `audioPlaylistId` (`OLAK5uy_…` o `PL…`).
- Pistas:
  `contents.twoColumnBrowseResultsRenderer.secondaryContents.sectionListRenderer.contents[0].musicShelfRenderer.contents[]`
  con `musicResponsiveListItemRenderer`:
  - título flex 0, `videoId` en overlay/título, `fixedColumns` duración,
    `index.runs[0].text` → `trackNumber`.
  - En el ejemplo observado flex 1 venía vacío y flex 2 era `"16K plays"`; los
    artistas de pista caen al artista del álbum (`straplineTextOne`) y el
    álbum de pista se rellena con el título del álbum. Hay que replicar ese
    fallback.
  - `menu` puede traer tokens de biblioteca (`BOOKMARK_BORDER`/`BOOKMARK`) y
    `creditBrowseId` `MPTC…`.
- Secciones extra: carruseles `other_versions` y
  `related_recommendations` según `itemSize`; no las consume la vista de álbum
  actual pero ytmusicapi las expone.

### 3.6 Artista, discografía y relacionados

```json
POST /youtubei/v1/browse?alt=json
{ "browseId": "UCRr1xG_2WIDs18a6cIiCxeA", "context": { "...": "..." } }
```

- Header:
  `header.musicImmersiveHeaderRenderer`: `title`, `thumbnail`, `description`,
  `subscriptionButton.subscribeButtonRenderer.subscriberCountText.runs[0].text`
  (suscriptores), `subscriptionButton...channelId`, `monthlyListenerCount.runs[0].text`
  (`"74.8M monthly audience"`), `playButton`/`startRadioButton` con
  `navigationEndpoint.watchEndpoint.playlistId` (`shuffleId`, `radioId`).
- Secciones en
  `contents.singleColumnBrowseResultsRenderer.tabs[0].tabRenderer.content.sectionListRenderer.contents`:
  - `musicShelfRenderer` → canciones top (5 en el ejemplo); el título
    `Top songs` lleva en `title.runs[0].navigationEndpoint.browseEndpoint.browseId`
    la playlist `VLOLAK5uy_…` del catálogo completo.
  - `musicCarouselShelfRenderer` → categorías por título traducido:
    `Albums`, `Singles & EPs`, `Videos`, `Fans might also like`
    (`youtube` en inglés; gettext de ytmusicapi traduce `related` a
    `fans might also like`), `Live performances`, `Featured on`, etc.
    El `title.runs[0].navigationEndpoint.browseEndpoint` del carrusel trae
    `browseId` (`MPADU…`) y `params` para la página de discografía.
  - `musicDescriptionShelfRenderer` → descripción larga y `views`
    (`subheader.runs[0].text` = `"6,128,496,727 views"`).
  - Artistas relacionados: ítems `musicTwoRowItemRenderer` con título,
    `browseId` y `subtitle.runs[0].text` (`"4.17K subscribers"`).
- **Todos los álbumes** (`/artist/{id}/albums`):
  `POST browse {"browseId":"MPADU…","params":"ggMIegYIARoCAQI%3D"}`.
  La respuesta trae `contents.singleColumnBrowseResultsRenderer.tabs[0].tabRenderer.content.sectionListRenderer.contents[0].gridRenderer.items[]`
  con `musicTwoRowItemRenderer` (título, `browseId` `MPREb_*`, subtítulo
  `tipo • año` o solo año, thumbnails). Continuaciones posibles:
  `gridRenderer.continuations[0].nextContinuationData.continuation` (query
  `ctoken`/`continuation`) o `continuationItemRenderer` (cuerpo
  `{"continuation"}` + `onResponseReceivedActions`). En las pruebas del
  16/12/2026 la respuesta ya traía el catálogo completo en una página:
  Daft Punk 11 álbumes y 25 singles; The Beatles 42 álbumes; Taylor Swift 32.
  Aun así el parser debe soportar paginación.
- **Todas las canciones** (`/artist/{id}/songs`):
  1. `get_artist(browseId)` para obtener `name` y `songs.browseId`
     (`VLOLAK5uy_…`);
  2. `get_playlist(id, limit=None)` sobre esa playlist (paginación moderna
     `{"continuation": token}`; 100 + 47 = 147 pistas en Daft Punk);
  3. fallback: `search(name, filter="songs", limit=100)`.
- **Relacionados** (`/artist/related/{browseId}`): OpenWave vuelve a llamar a
  `get_artist` y lee `related.results`. En una sola carga de `ArtistView` el
  backend actual hace `get_artist` cuatro veces (`/artist`, `/related`,
  `/albums`, `/songs`); en Rust conviene compartir/cachear la ficha del
  artista o exponer las secciones en una sola llamada de dominio.

### 3.7 Watch playlist / cola (`next`)

```json
POST /youtubei/v1/next?alt=json
{
  "enablePersistentPlaylistPanel": true,
  "isAudioOnly": true,
  "tunerSettingValue": "AUTOMIX_SETTING_NORMAL",
  "videoId": "4D7u5KF7SP8",
  "playlistId": "RDAMVM4D7u5KF7SP8",
  "watchEndpointMusicSupportedConfigs": {
    "watchEndpointMusicConfig": {
      "hasPersistentPlaylistPanel": true,
      "musicVideoType": "MUSIC_VIDEO_TYPE_ATV"
    }
  },
  "context": { "...": "..." }
}
```

- Radio: se añade `"params": "wAEB"` y se omite
  `watchEndpointMusicSupportedConfigs` (es lo que hace `get_watch_playlist(radio=True)`).
  Shuffle sobre playlist usa `params: "wAEB8gECKAE%3D"`. Si solo se pasa
  `playlistId`, ytmusicapi quita el prefijo `VL` para validar `PL`/`OLA`.
- Respuesta:
  - `contents.singleColumnMusicWatchNextResultsRenderer.tabbedRenderer.watchNextTabbedResultsRenderer.tabs[]`.
    Cada `tabRenderer` tiene `endpoint.browseEndpoint.browseEndpointContextSupportedConfigs.browseEndpointContextMusicConfig.pageType`.
    La pestaña `tab[0]` trae `content.musicQueueRenderer.content.playlistPanelRenderer`;
    las pestañas con `MUSIC_PAGE_TYPE_TRACK_LYRICS` (`MPLYt…`) y
    `MUSIC_PAGE_TYPE_TRACK_RELATED` (`MPTRt…`) dan los `browseId` de letras y
    relacionados.
  - `playlistPanelRenderer.contents[]`:
    `playlistPanelVideoRenderer` o
    `playlistPanelVideoWrapperRenderer` (`primaryRenderer.playlistPanelVideoRenderer`
    + `counterpart[0].counterpartRenderer.playlistPanelVideoRenderer`). Los
    ítems con `unplayableText` se descartan.
  - Campos de pista: `videoId`, `title.runs[0].text`, `lengthText.runs[0].text`,
    `thumbnail.thumbnails[]`, `navigationEndpoint.watchEndpoint...musicVideoType`,
    `longBylineText.runs` (artistas, ` • `, álbum, ` • `, año; se parsea con
    la misma lógica que los runs de búsqueda). `menu` puede aportar
    `likeStatus`, `inLibrary`, `pinnedToListenAgain` y tokens de feedback; en
    anónimo el menú es reducido y suele devolver `null`/`false` en like y
    tokens.
  - `playlistId` se obtiene del `navigationEndpoint.watchEndpoint.playlistId`
    de la primera pista (`RDAMVM…`) o de `playlistPanelRenderer.playlistId`.
- Tamaño: la primera página devolvió **50 pistas** en `watch normal` y
  `radio`, aunque se pidiera `limit=1` o `limit=5`. `ytmusicapi` devuelve esa
  página completa; el PoC recorta a `limit` (verificado `limit=3` → 3,
  `limit=50` → 50; con `limit=60` siguió continuación y devolvió 60).
- Continuación:
  `playlistPanelRenderer.continuations[0].nextRadioContinuationData.continuation`
  en modo vídeo/radio (o `nextContinuationData` en playlist); siguiente
  petición `next` con mismo cuerpo + `&ctoken=…&continuation=…`; respuesta
  `continuationContents.playlistPanelContinuation.contents[]`. También se
  contempla el formato moderno de cuerpo `{"continuation": token}`.
- `GET /queue/{video_id}` encadena:
  1. `next` radio (`params=wAEB`);
  2. `next` normal excluyendo el `video_id` actual;
  3. `player` (autor/título) + `search` canciones.
  Después el backend local rota y reordena por artista/feedback; eso no es
  responsabilidad del cliente InnerTube.
- `POST /queue/feedback` en OpenWave guarda siempre en SQLite local
  (`skip/complete/like/unlike`). Solo para `like`/`unlike` intenta
  `rate_song` (`like/like` o `like/removelike`). Igual que ytmusicapi,
  `rate_song` requiere autenticación: en anónimo la petición devolvió 401 y el
  backend la ignora con `except`. El endpoint `feedback` con
  `{"feedbackTokens":[...]}` devolvió 200 con `isProcessed: false` usando un
  token ficticio; sin sesión no tiene efecto real.

### 3.8 Letras YTMusic

1. `watch_playlist(video_id, limit=1)` → `lyrics` = `browseId` de la pestaña
   `MUSIC_PAGE_TYPE_TRACK_LYRICS` (`MPLYt…`).
2. `POST browse {"browseId":"MPLYt…"}`.
3. Texto en
   `contents.sectionListRenderer.contents[0].musicDescriptionShelfRenderer.description.runs[0].text`.
   `runs[]` puede concatenarse para robustez.
4. Origen en `musicDescriptionShelfRenderer.footer.runs[0].text`
   (`"Source: Musixmatch"`); ytmusicapi 1.12.3 no lo mapea (`source: None`),
   OpenWave no lo usa.
5. `MUSIC_PAGE_TYPE_TRACK_LYRICS` no aparece si la canción no tiene letra:
   devolver `None` sin error.
6. Timestamps: ytmusicapi los pide cambiando el contexto a `ANDROID_MUSIC`
   (`clientVersion: 7.21.50`) y leyendo `timedLyricsModel.lyricsData`; OpenWave
   solo muestra texto plano (`synced: false`), así que no es necesario en F0.
7. `/lyrics/search?source=ytmusic`: `search` canciones con
   `"<artist> <title>"` (limit 5), primeras 3 con `videoId`, `next` limit 1
   para `lyrics`, `browse` de letras; devuelve el primer texto no vacío como
   `{source:"YTMusic",title,artist,synced:false,text}`. En vivo devolvió 1
   resultado con 112 líneas.

### 3.9 Búsqueda de vídeos / videoclip

- `search filter=videos` con `params=EgWKAQIQAWoMEA4QChADEAQQCRAF`.
  Campos necesarios para la app: `videoId`, `title`, `videoType`, `views`
  (cadena formateada `"889M"`; la app la parsea con `_vistas`), `duration`
  (`"4:09"`), `durationSeconds` (`249`), `artists[{name,id}]` (canales; la
  puntuación usa los nombres para detectar canal del artista / canal
  repetido / `- Topic`), `thumbnails`.
- OpenWave `videoclip.py` obtiene la ficha con `watch_playlist(video_id,
  limit=1)` (título, artistas, duración, `videoType`). Si es
  `MUSIC_VIDEO_TYPE_OMV`, ya hay videoclip; si no, busca vídeos con
  `"<título> <primer artista>"` (limit 20) y aplica en la app:
  normalización de título, rechazo de ATV/`- Topic`, palabras de ruido
  (`lyric`, `cover`, `live`, …), canal del artista/canal repetido, umbral de
  vistas y desfase de duración. El cliente InnerTube solo debe entregar los
  campos crudos anteriores; no debe mover ese scoring al parser.
- `/search/videos` de la pestaña Vídeos de la UI **aún usa `yt-dlp`
  `ytsearch`**, no InnerTube. La forma que consume el frontend es
  `{videoId,title,artist,duration,thumbnail,thumbnails,views,isVideo:true}`.
  Si se migra a InnerTube, el adaptador debe mapear `artists[0].name` →
  `artist`, `durationSeconds` → `duration` y conservar `views`/`videoType`.

## 4. Forma JSON observada y parsers

Rutas de renderers y observaciones por sección (los datos de ejemplo se
tomaron de respuestas reales del 2026-12-16, sin credenciales):

- `musicResponsiveListItemRenderer` (búsqueda, playlist, álbum, artista):
  - `trackingParams`, `thumbnail.musicThumbnailRenderer.thumbnail.thumbnails`,
    `overlay.musicItemThumbnailOverlayRenderer.content.musicPlayButtonRenderer.playNavigationEndpoint`,
    `flexColumns[]`, `fixedColumns[]` (opcional), `menu.menuRenderer.items[]`,
    `playlistItemData` (a veces), `navigationEndpoint` (en álbumes/artistas),
    `index` (en pistas de álbum).
  - `menu` puede incluir `menuNavigationItemRenderer` (mix/shuffle/créditos),
    `menuServiceItemRenderer` (cola/playlist), `toggleMenuServiceItemRenderer`
    (like/biblioteca/listen again) con `defaultServiceEndpoint` /
    `toggledServiceEndpoint` → `feedbackEndpoint.feedbackToken`. En anónimo
    muchos endpoints son `modalEndpoint` de login o no traen tokens.
- `musicShelfRenderer`: `contents[]`, `title.runs`, `continuations[]`
  (`nextContinuationData.continuation`).
- `musicTwoRowItemRenderer` (álbumes, singles, relacionados, vídeos de
  artista): `thumbnailRenderer.musicThumbnailRenderer.thumbnail.thumbnails`,
  `title.runs[0].text` + `title.runs[0].navigationEndpoint.browseEndpoint.browseId`,
  `subtitle.runs` (`tipo • año` o `suscriptores`), `navigationEndpoint`.
- `musicPlaylistShelfRenderer`: `contents[]` con
  `musicResponsiveListItemRenderer` + `continuationItemRenderer` final
  (`continuationEndpoint.continuationCommand.token` o
  `commandExecutorCommand.commands[]`).
- `musicDescriptionShelfRenderer`: `description.runs[].text`,
  `subheader.runs[0].text` (views de artista), `footer.runs[0].text`
  (origen de letras).
- `playlistPanelVideoRenderer`: `videoId`, `title.runs`, `longBylineText.runs`,
  `shortBylineText`, `lengthText`, `thumbnail.thumbnails`,
  `navigationEndpoint.watchEndpoint`, `menu.menuRenderer.items`,
  `playlistSetVideoId`, `queueNavigationEndpoint`.
- `musicImmersiveHeaderRenderer` (artista): `title`, `thumbnail`,
  `description`, `subscriptionButton.subscribeButtonRenderer`,
  `monthlyListenerCount`, `playButton`, `startRadioButton`.

Notas de parsing importantes:

1. Los runs de texto alternan valor y separadores (`" • "`, `", "`, `" & "`);
   hay que recorrer índices pares igual que `parse_song_runs` de ytmusicapi.
2. En `musicResponsiveListItemRenderer`, una columna puede existir pero tener
   `runs: []` (visto en pistas de álbum). No hay que hacer `?`/`unwrap` sobre
   la primera run sin comprobar.
3. `duration` puede venir en `fixedColumns[0].text.simpleText` o en
   `text.runs[0].text`; los segundos se calculan en el parser/adaptador.
4. Las URLs `googleusercontent.com` traen tamaños `=wNN-hNN-l90-rj`. El
   backend actual (`fmt_thumbs`) reescribe/expande a 120/226/576/1200/2048 y
   para `ytimg.com` genera `maxresdefault/sddefault/hqdefault/mqdefault`. El
   cliente Rust puede conservar las miniaturas crudas y dejar esa expansión en
   el adaptador de contrato.
5. Los `videoType` relevantes son `MUSIC_VIDEO_TYPE_ATV` (audio con portada) y
   `MUSIC_VIDEO_TYPE_OMV` (videoclip oficial); el resto (podcasts, subidas)
   se puede tratar como vídeo genérico.

## 5. Comparativa: `ytmusicapi 1.12.3` vs backend/frontend actual

| Endpoint OpenWave | Respuesta que espera el frontend | Lo que da InnerTube / ytmusicapi | Riesgo / diferencia observada |
| --- | --- | --- | --- |
| `GET /search` canciones | `fmt_song`: `videoId,title,artist,album,albumBrowseId,artistBrowseId,thumbnail,thumbnails,duration,downloaded,coverLocal` | `SongItem`: `videoId,title,artists[],album{name,id},duration_seconds,views,videoType,thumbnails[],inLibrary,...` | Compatible con `fmt_song`. `views` no se muestra en la tarjeta de búsqueda; se usa en `/song/details`. |
| `GET /search` artistas | `{browseId,name,subscribers,thumbnail,thumbnails}` (`ArtistCardPill` usa `name,thumbnail,browseId`) | `browseId,artist,shuffleId,radioId,thumbnails`; sin `subscribers` (sí `monthlyListeners` en subtítulo) | `subscribers` llega vacío en backend actual. `ytmusicapi` usa `artist` (no `name`); nuestro parser usa `title` y el adaptador debe mapear a `name`. |
| `GET /search` álbumes | `{browseId,title,artist,year,type,thumbnail,thumbnails}` | `browseId,title,artists[],year,type,playlistId,thumbnails` | `resultType` es `album` incluso para `Single`/`EP`; el tipo real está en `type`. `ytmusicapi` sobre-pide: `limit=10` devuelve 20. |
| `GET /search/videos` | `{videoId,title,artist,duration,thumbnail,thumbnails,views,isVideo}` | Si se migra de yt-dlp: `artists[]`, `duration_seconds`, `views`, `videoType`, `thumbnails` | Hoy la ruta UI usa yt-dlp. El adaptador InnerTube debe mapear artista único y duración. `views` de InnerTube ya viene compactado (`889M`), igual que espera la UI. |
| `GET /trending` y `/home/trending-fixed` | `{results:[{videoId,title,artist,thumbnail,duration}]}` | `browse FEmusic_charts` → playlists; `browse VL…` → pistas | API cambió a playlists (ytmusicapi ≥1.12). Si no se resuelve la playlist, `extract_chart_items` devuelve vacío. `trending-fixed` comparte caché `trending`. |
| `GET /album/{id}` | `{title,artist,artistBrowseId,year,type,thumbnail,thumbnails,tracks:[{videoId,title,artist,thumbnail,thumbnails,duration,trackNumber,downloaded,coverLocal}]}` | `Album` con header 2024 + tracks | Header cambió de `musicDetailHeaderRenderer` a `musicResponsiveHeaderRenderer`; pistas sin artistas propias usan artistas del álbum. La portada de cada pista es la del álbum. |
| `GET /artist/{id}` | `{browseId,name,subscribers,views,description,thumbnail,thumbnails,songs,albums,singles}` | `ArtistInfo` completo (además `monthlyListeners,channelId,shuffleId,radioId,videos,related`) | El backend actual omite `monthlyListeners`/videos/relacionados en `/artist`; `/related` hace otra llamada `get_artist`. `songs` top 5; `albums`/`singles` 10 y ordenación por año en backend. |
| `GET /artist/{id}/albums` | `{albums:[...],singles:[...]}` con `{browseId,title,year,type,thumbnail,thumbnails}` | `gridRenderer` de `browse MPADU… + params` | `type` puede faltar en álbumes (default `Album`) y venir `Single` en sencillos. El catálogo puede llegar en una página (42/32) o con continuación; soportar ambos. |
| `GET /artist/{id}/songs` | `{name,songs:[fmt_song]}` | playlist `VLOLAK5uy_…` paginada | Primera página 100 + continuación 47 en Daft Punk. `limit=None` puede recorrer catálogos enormes; poner tope. Fallback búsqueda `limit=100`. |
| `GET /artist/related/{id}` | `{results:[{browseId,name,subscribers,thumbnail}]}` | Carrusel `Fans might also like` con `title,browseId,subscribers,thumbnails` | **Bug actual**: backend busca `name`/`artist` pero ytmusicapi devuelve `title`; los nombres salen vacíos. El PoC mapea `title → name`. |
| `GET /song/details/{id}` | `{videoId,title,views,likes,genre,artist,album,year,plays}` | `player` + `watch_playlist(limit=1)` + `search(songs,limit=3)` | `likes` no existe en anónimo; `genre` ausente (`category: "Music"`); `plays`: búsqueda devuelve `views` y el backend busca `plays`/`playCount` → vacío. El PoC mapea `views→plays` y conserva `category` como extra. |
| `GET /song/album/{id}` | `{browseId,title,artist,artistBrowseId,year,type,thumbnail,thumbnails}` o `{error}` | `player` + `search` + `browse MPREb` | Si la búsqueda no devuelve el mismo `videoId` o no trae álbum, devuelve `no_album`; es un flujo con 2-3 llamadas y búsqueda por texto. Cachear por `video_id`. |
| `GET /queue/{id}` | `{tracks:[fmt_song]}` | `next` radio → normal → `search` fallback | Anónimo: `likeStatus=null`, tokens null; no afecta a la reproducción. Primera página de `next` trae 50 pistas aunque `limit=25`; el backend actual no recorta. El PoC sí. La rotación/rerank por artista y feedback local son de aplicación. |
| `POST /queue/feedback` | `{ok:true}` | `like/like`, `like/removelike` requieren auth | En anónimo 401; el backend lo ignora y conserva el feedback local. El cliente Rust debe modelar feedback remoto como capacidad autenticada opcional. |
| `GET /lyrics/{id}` y `/lyrics/search` | `{lyrics:[líneas],source:"ytmusic"}` / `{results:[{source:"YTMusic",title,artist,synced:false,text}],source}` | `browse MPLYt` → texto plano; `next` tabs da `lyrics` | `source` del proveedor está en `footer` (`Source: Musixmatch`) y ytmusicapi no lo expone; OpenWave devuelve `source:"ytmusic"` fijo. Sin `MPLYt` → `lyrics: null`. El flujo actual repite `watch_playlist` para metadata y para id de letras. |
| Videoclip | No es endpoint propio; lo consume `/video/*` | `next` ficha + `search videos` | El scoring (ruido, canal, vistas, duración) debe quedarse en Rust de aplicación; probar candidatos con fixtures de búsquedas reales. |

Resumen de discrepancias que conviene corregir en la migración Rust:

1. Mapear explícitamente `views` de búsqueda a `plays` en detalles (o usar
   `views` como campo único en el contrato interno).
2. No prometer `genre`/`likes` en anónimo; si se quiere género usar
   `category` o dejarlo vacío; likes solo con auth.
3. Mapear `title` de artistas relacionados a `name`.
4. Normalizar nombre de artista de búsqueda (`title`/`artist`) a `name`.
5. Definir `limit` como máximo real (recortar) y evitar páginas de 20/50
   sobrantes; documentar que `ytmusicapi` devuelve la página completa.
6. Evitar llamadas duplicadas a `get_artist` y `watch_playlist` en una misma
   vista/fetch, compartiendo caché/resultado en la capa de servicio.

## 6. Riesgos de cambio de API

- **Renderers no documentados**: cualquier cambio de YouTube puede mover
  `musicResponsiveHeaderRenderer`, `secondaryContents`, `musicShelfRenderer`,
  `playlistPanelVideoWrapperRenderer` o `musicTwoRowItemRenderer`. Los parsers
  deben tolerar campos ausentes y devolver resultado parcial/vacío, no entrar
  en pánico. Mantener fixtures de regresión ayuda a detectar cambios.
- **`clientVersion` obligatorio y fecha UTC**: un formato incorrecto rompe
  todas las llamadas (404). Debe calcularse dinámicamente con la fecha actual.
- **`X-Goog-Visitor-Id`**: el parseo de la portada puede fallar si cambia el
  HTML/`ytcfg`; conviene degradar sin cabecera y refrescar si la API rechaza.
- **Idioma/localización**: los parsers de artista dependen de títulos como
  `Albums`, `Singles & EPs`, `Videos`, `Fans might also like` con `hl=en`.
  Si se usa `hl=es`, adaptar categorías por estructura o mantener un mapa de
  traducciones; no asumir inglés si se cambia el idioma.
- **Dos formatos de continuación**: query `ctoken`/`continuation` (búsqueda,
  watch, búsqueda antigua) y cuerpo `{"continuation": token}` con
  `onResponseReceivedActions` (playlist 2025). Un cambio puede migrar un
  endpoint al otro formato; implementar detección por token presente en la
  respuesta, no fijar solo uno.
- **Charts cambió de canciones inline a playlists** en ytmusicapi 1.12.x;
  cualquier código que lea `charts.songs` directamente se queda vacío. Hay que
  resolver `videos`/`genres` y luego la playlist.
- **Límites y paginación**: páginas iniciales de 20 (search), 50 (next) y
  100 (playlist OLAK) hacen que `limit` sea mínimo en ytmusicapi. Sin recorte,
  `next`/`playlist` pueden devolver cientos de ítems y consumir memoria/rate
  limit. Poner timeout, tope de páginas y cancelación.
- **Auth vs anónimo**: `like/*`, biblioteca, tokens de feedback y posibles
  resultados personalizados dependen de cookies/OAuth; no mezclar en el
  cliente anónimo ni registrar cookies/tokens. OpenWave ya maneja feedback
  local; mantenerlo offline-first.
- **Tokens en logs/fixtures**: `feedbackToken`, `continuation`, `ctoken` y
  `VISITOR_DATA` no deben aparecer en logs, fixtures commitadas ni informes.
  Redactar en debug/CLI; sanitizar fixtures antes de versionarlas.
- **CDN de miniaturas**: URLs firmadas/formatos de tamaño (`w60-h60`, etc.)
  pueden variar; no romper si faltan `width`/`height`.
- **Streaming no incluido**: `player` con `signatureTimestamp` puede devolver
  `streamingData`, pero OpenWave sigue usando `yt-dlp` para URLs de audio; no
  asumir que el cliente InnerTube sustituye el streaming sin PoC adicional.

## 7. Recomendación de aislamiento y pruebas sin red

### Contrato interno

Separar en tres capas dentro del backend Rust:

1. **Transporte InnerTube** (`InnerTubeClient`):
   - Construye headers/contexto/visitor ID, timeout, reintentos acotados y
     rate limit; expone métodos crudos por endpoint (`search_raw`,
     `browse_raw`, `next_raw`, `player_raw`, `like_raw`, `feedback_raw`) con
     el cuerpo `serde_json::Value`/tipos mínimos y query de continuación.
   - No conoce el contrato del frontend ni la base de datos.
   - Pruebas de transporte con un `Transport` inyectable (trait `HttpTransport`
     o servidor local de replay) para comprobar cabeceras, contexto,
     `clientVersion`, `alt=json`, query `ctoken`/`continuation` y redacción.
2. **Parsers puros y modelos de dominio**:
   - Funciones puras `parse_search_row`, `parse_charts`, `parse_playlist`,
     `parse_album`, `parse_artist`, `parse_watch_playlist`, `parse_lyrics`,
     `parse_song_player`, etc., que reciben `Value` y devuelven structs
     (`SearchResults`, `Charts`, `Playlist`, `Album`, `ArtistInfo`,
     `WatchPlaylist`, `Lyrics`, `PlayerMeta`, `VideoCandidate`).
   - Sin red, sin I/O, sin `unwrap` sobre campos opcionales. Cada parser
     devuelve vacío/parcial ante forma inesperada.
   - Aquí viven las rutas de renderers, los parámetros de filtro y la lógica
     de continuaciones; el resto del backend no ve `Value`.
3. **Servicio de dominio + adaptadores de contrato**:
   - `YtMusicCatalog` (trait o struct de servicio) con operaciones de negocio:
     `search(filter, query, limit)`, `charts(country)`, `trending(country, limit)`,
     `album(browse_id)`, `artist(browse_id)`, `artist_albums`, `artist_songs`,
     `artist_related`, `song_details`, `song_album`, `queue`, `lyrics_for_video`,
     `search_lyrics`, `videoclip_candidates`.
   - El servicio aplica semántica de `limit` máximo, caché (TTL por endpoint),
     fusión de llamadas (p. ej. `player`+`next`+`search` para detalles) y
     fallbacks (radio→normal→search; playlist→search).
   - Adaptadores `frontend_*` devuelven exactamente los JSON actuales del
     backend Python (incluidos `downloaded`/`coverLocal` que son de disco y no
     de InnerTube; esos flags los añade la capa de aplicación).
   - `FeedbackService` local separado; `rate_song` remoto detrás de una
     capacidad `AuthenticatedYtMusic` opcional con cookies/OAuth, nunca en el
     cliente anónimo.

Recomendaciones concretas de contrato:

- `limit: usize` con semántica de máximo y truncado explícito; `Option<usize>`
  solo donde se pida “todo” con tope duro configurable.
- Errores tipados: `YtError::{Transport, HttpStatus, Api, Parse, NotFound,
  Unauthenticated, RateLimited}`; los adaptadores deciden degradar a forma
  vacía como hacen hoy las rutas (sin envenenar caché con fallos transitorios).
- Cachear `visitor_id`, resultados de `get_artist` (compartido por
  artista/relacionados/álbumes/canciones), `watch_playlist` corto y letras.
- No exponer tokens/feedback/cookies en `Debug`/logs; redacción explícita.
- Pin de `hl=en` por defecto en parsers basados en etiquetas, o parser
  estructural + mapa de locales si se decide localizar.

### Pruebas con fixtures JSON sin red

1. Guardar respuestas crudas sanitizadas en
   `tests/fixtures/ytmusic/<caso>.json` (en el PoC se usan 15 fixtures en
   `/tmp/opencode/ytmusic-poc/tests/fixtures`):
   - `search_songs/albums/artists/videos` (4),
   - `charts_us` (1),
   - `playlist_chart` y `playlist_ola` + `playlist_ola_cont` (3),
   - `player_song` (1), `next_watch` y `next_radio` (2),
   - `album`, `artist`, `artist_albums` (3),
   - `lyrics` (1).
2. Sanitizar antes de versionar: eliminar `VISITOR_DATA`, cookies, headers,
   `feedbackToken`/`feedbackTokens`, `continuation`/`ctoken` (dejar
   `<redacted>` o `REDACTED_TOKEN`), y cualquier dato de cuenta. Conservar
   renderers, textos y campos de estructura necesarios para los asserts.
3. Tests unitarios de parsers puros (`cargo test --offline`): comprobar
   campos, recuentos, continuaciones y tolerancia a `{}`/campos ausentes.
   En el PoC son 7 tests, todos en verde en 0,11 s.
4. Tests de adaptadores: golden/snapshot del JSON que espera el frontend
   (`frontend_song`, `frontend_album`, `frontend_artist`, etc.), incluyendo
   `downloaded`/`coverLocal` simulados.
5. Tests de transporte sin red: mock de `HttpTransport` o servidor local de
   replay que verifique cabeceras, `context.client.clientVersion` con fecha
   UTC, `alt=json`, `params` de filtros y concatenación cruda de
   `ctoken`/`continuation`; probar caso 401 de feedback.
6. Pruebas de regresión/contrato en vivo opcionales, marcadas `#[ignore]` o
   tras variable de entorno, nunca en CI normal ni con cookies. Registrar
   fecha y commit de captura de cada fixture para saber cuándo caduca.

## 8. Evidencia de la PoC

Ubicación (fuera del repo, prototipo): `/tmp/opencode/ytmusic-poc`.

- `Cargo.toml`: `ureq 2.12` (`json`, `gzip`), `serde`, `serde_json`.
- `src/lib.rs`: ~3370 líneas; cliente `Client`, parsers puros, modelos,
  mapeos `frontend_*` y 7 tests unitarios.
- `src/main.rs`: ~400 líneas; CLI con los métodos investigados y redacción de
  tokens.
- `tests/fixtures/`: 15 respuestas JSON reales sanitizadas (~3,7 MB) para
  pruebas offline.
- Compilación offline: `cargo test --offline` → **7 passed, 0 failed**
  (`test_search_songs_fixture`,
  `test_search_albums_artists_videos_fixtures`,
  `test_charts_and_playlist_fixtures`, `test_playlist_ola_continuations`,
  `test_player_and_watch_fixtures`, `test_lyrics_album_artist_albums_fixtures`,
  `test_frontend_mappings_and_edge_cases`).
- Pruebas en vivo (2026-12-16, anónimo, salida CLI redactada; valores públicos
  de catálogo):
  - `search "Daft Punk Get Lucky" songs|albums|artists|videos 5` → 5 ítems
    en cada filtro. Canción: `4D7u5KF7SP8`, `MUSIC_VIDEO_TYPE_ATV`,
    370 s, `views: 1.9B`, álbum `MPREb_K8qWMWVqXGi`; vídeo:
    `5NV6Rdv1a3I`, `MUSIC_VIDEO_TYPE_OMV`, `views: 889M`, 249 s.
    Artista: `UCRr1xG_2WIDs18a6cIiCxeA`, `monthlyListeners: 74.8M`,
    `shuffleId`/`radioId` presentes.
  - `charts GT` → `selectedCountry: Guatemala`, 69 países, 3 playlists en
    `videos` (`Trending 20 Guatemala`, `Daily Top Music Videos - Guatemala`,
    `Top 100 Music Videos Guatemala`), 40 artistas; `charts US` → 4 playlists
    en `videos`, 8 en `genres`, 40 artistas.
  - `trending GT 5` → 5 ítems; primero `Suzuki` / `Fuerza Regida` (114 s).
    `trending-fixed 5` → mismo primer resultado desde `GT`.
  - `watch 4D7u5KF7SP8 3 normal|radio` → 3 pistas, `playlistId`
    `RDAMVM4D7u5KF7SP8`, `lyrics` `MPLYt_K8qWMWVqXGi-8`, `related`
    `MPTRt_K8qWMWVqXGi-8`, pista 0 con 3 artistas, álbum
    `Random Access Memories`, año 2013, `MUSIC_VIDEO_TYPE_ATV`, 370 s.
    `watch ... 50 normal` → 50; `watch ... 60 normal` → 60 (continuación
    ejercitada).
  - `queue 4D7u5KF7SP8 5 auto` → 5 pistas, `source: radio`.
  - `feedback 4D7u5KF7SP8 like` → `{ok:false, status:401, error:"You must be
    signed in to perform this operation."}`.
  - `song-details 4D7u5KF7SP8` → vistas `362.7M`, `plays: 1.9B`, álbum
    `Random Access Memories`, año `2013`, artista `Daft Punk, Pharrell
    Williams, Nile Rodgers`, `genre` vacío, `likes` vacío, `category: Music`.
  - `song-album 4D7u5KF7SP8` → álbum `Random Access Memories`
    (`MPREb_K8qWMWVqXGi`), `Album`, 2013, artista Daft Punk.
  - `album MPREb_K8qWMWVqXGi` → 13 pistas; primera `Give Life Back to Music`,
    `trackNumber: 1`, 276 s, artista Daft Punk.
  - `artist UCRr1xG_2WIDs18a6cIiCxeA` → Daft Punk, subscribers `7.24M`,
    views `6,128,496,727 views`, descripción de 1325 caracteres, 5 canciones,
    10 álbumes, 10 singles. `artist-raw` → `monthlyListeners: 74.8M`,
    `channelId`, `shuffleId`, `radioId`, `songs.browseId: VLOLAK5uy_…`,
    `albums/singles.browseId: MPADU…` con `params`.
  - `artist-related UCRr1xG_2WIDs18a6cIiCxeA` → 10 artistas; primero
    `Miho Hatori`, `4.17K` suscriptores (nombre correcto mapeado desde
    `title`).
  - `artist-albums UCRr1xG_2WIDs18a6cIiCxeA` → 11 álbumes y 25 singles.
  - `artist-songs UCRr1xG_2WIDs18a6cIiCxeA` → 147 canciones (100 + 47 por
    continuación moderna).
  - `lyrics 4D7u5KF7SP8` → 112 líneas; primera `Like the legend of the
    phoenix`; `source: ytmusic`; `provider: Source: Musixmatch`.
    `lyrics-search "Get Lucky" "Daft Punk"` → 1 resultado `YTMusic`,
    `title: Get Lucky (feat. Pharrell Williams and Nile Rodgers)`,
    3432 caracteres de texto.
  - `videoclip 4D7u5KF7SP8` → `needsSearch: true` (ATV), ficha con duración
    370 s; 20 candidatos; primero `Get Lucky (Live-Version)` (OMV, 14K
    vistas, 252 s), que la capa de scoring descartaría por `live`.
- Comparativa ytmusicapi 1.12.3 en la misma fecha:
  - `search` con `limit=5/25/100` devolvió 20/40/100 para songs/videos,
    20/40/100 para albums y 17/17/17 para artists (página completa, no
    máximo).
  - `get_charts` devolvió playlists en `videos`/`genres` y no canciones
    inline.
  - `get_artist_albums` devolvió 42 (The Beatles) y 32 (Taylor Swift) en una
    sola respuesta `browse` con `params`.
  - `get_playlist(VLOLAK5uy_…, limit=None)` devolvió 147 pistas tras
    continuación.

## 9. Conclusión

La PoC confirma que un cliente Rust anónimo de InnerTube cubre con fiabilidad
las necesidades de catálogo, tendencias, cola/radio, letras y búsqueda de
videoclip de OpenWave, sin cookies ni dependencias de `ytmusicapi`. La
recomendación es integrarlo detrás de un contrato de dominio tipado con
transporte/parsers/adaptadores separados, semántica explícita de `limit`,
caché compartida para llamadas repetidas y una batería de fixtures JSON sin
red que cubra los formatos de continuación antiguos y modernos. El feedback
local y el streaming (`yt-dlp`) permanecen fuera del cliente anónimo; las
operaciones de like/biblioteca quedan como capacidades autenticadas opcionales.
