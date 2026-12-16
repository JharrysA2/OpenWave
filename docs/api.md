# API del backend

El backend escucha por defecto en `http://127.0.0.1:8765`.

### Sistema

| Método | Ruta | Descripción |
| --- | --- | --- |
| GET | `/health` | Salud y versión del backend |
| GET | `/thumbnail-proxy` | Proxy de miniaturas (CORS) |

### Búsqueda y home

| Método | Ruta | Descripción |
| --- | --- | --- |
| GET | `/search?q=&limit=` | Buscar canciones, artistas y álbumes |
| GET | `/search/videos?q=` | Buscar vídeos |
| GET | `/trending` | Tendencias |
| GET | `/home/quick-picks` | Reproducciones recientes |
| GET | `/home/for-you` | Mezcla personalizada |
| GET | `/home/albums` | Álbumes sugeridos |
| GET | `/home/trending-fixed` | Tendencias fijas |

### Canciones, reproducción y vídeo

| Método | Ruta | Descripción |
| --- | --- | --- |
| GET | `/stream-url/{video_id}` | URL de streaming |
| GET | `/stream/play/{video_id}` | Reproducción vía proxy |
| GET | `/stream/{video_id}` | Stream de archivo local |
| GET | `/stream/prefetch/{video_id}` | Precarga en caché |
| GET | `/stream/quality/{video_id}` | Calidad disponible |
| GET | `/stream/exists/{video_id}` | ¿Existe ya en la caché local? |
| GET | `/song/details/{video_id}` | Detalles de canción |
| GET | `/song/album/{video_id}` | Álbum de una canción |
| GET | `/album/{browse_id}` | Detalles de álbum |
| GET | `/artist/{browse_id}` | Detalles de artista |
| GET | `/artist/{browse_id}/albums` | Álbumes del artista |
| GET | `/artist/{browse_id}/songs` | Canciones del artista |
| GET | `/artist/related/{browse_id}` | Artistas relacionados |
| GET | `/queue/{video_id}` | Cola/radio de YouTube Music |
| POST | `/queue/feedback` | Feedback de reproducción |
| POST | `/video/prepare/{video_id}` | Prepara el vídeo de fondo |
| GET | `/video/progress/{video_id}` | Progreso de preparación |
| GET | `/video/status/{video_id}` | Estado de preparación |
| GET | `/video/file/{video_id}` | Fichero de vídeo preparado |
| GET | `/videos` | Vídeos preparados |
| DELETE | `/video/{video_id}` / `/videos` | Borra vídeo(s) de la caché |

### Descargas

| Método | Ruta | Descripción |
| --- | --- | --- |
| POST | `/download/{video_id}` | Iniciar descarga |
| GET | `/download/progress/{video_id}` | Progreso de descarga |
| GET | `/downloads` | Listar descargas |
| DELETE | `/downloads/{video_id}` | Eliminar descarga |
| DELETE | `/downloads/all` | Limpiar todas |
| POST | `/downloads/delete` | Eliminar selección |
| POST | `/downloads/album` | Descargar un álbum entero |
| GET | `/download/progress/album/{browse_id}` | Progreso de descarga de álbum |

### Playlists e historial

| Método | Ruta | Descripción |
| --- | --- | --- |
| GET / POST | `/playlists` | Listar / crear playlists |
| PUT / DELETE | `/playlists/{pid}` | Actualizar / eliminar playlist |
| POST | `/playlists/import` | Importar playlist (JSON) |
| GET / POST | `/playlists/{pid}/songs` | Listar / agregar canciones |
| DELETE | `/playlists/{pid}/songs/{video_id}` | Quitar canción |
| POST | `/playlists/{pid}/reorder` | Reordenar |
| GET / POST / DELETE | `/history` | Consultar / registrar / borrar entrada |
| DELETE | `/history/all` | Limpiar historial |
| POST | `/history/import` | Importar historial |

### Letras, caché, cookies e identidad

| Método | Ruta | Descripción |
| --- | --- | --- |
| GET | `/lyrics/{video_id}` | Letras automáticas |
| GET | `/lyrics/search` | Buscar letras |
| GET | `/lyrics/local/{video_id}` | Letras locales (`.lrc`) |
| GET | `/cache/stats` | Tamaño y entradas de la caché |
| POST | `/cache/clear` | Vaciar la caché |
| GET / PUT / DELETE | `/settings/cookies` | Leer / guardar / borrar cookies de YouTube |
| POST | `/settings/cookies/check` | Comprobar cookies guardadas |
| GET | `/settings/identity` | Estado de identidad local |
| POST | `/settings/identity/repair` | Reparar identidad local |
