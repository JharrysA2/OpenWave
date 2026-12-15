import React from "react";
import { FONT } from "../constants";
import { Ic } from "../icons/Icons";
import { MusicCover } from "./MusicCover";
import { api } from "../utils/api";
import { useDragScroll } from "../hooks/useDragScroll";
import {
  COLORS,
  RADIUS,
  SPACING,
  TYPOGRAPHY,
  withAlpha,
  ANIMATIONS,
  safeAccentText,
} from "../utils/theme";
import { SkeletonGrid, SkeletonSongRow } from "./SkeletonLoader";
import { SearchBar } from "./SearchBar";
import { StatusState } from "./StatusState";

/** Límites por sección — home estilo YTM/Spotify: rejilla apilada, más items. */
const LIMITS = { recents: 18, forYou: 20, trending: 20, albums: 20 };

/** Devuelve un saludo según la hora del día */
const getGreeting = () => {
  const h = new Date().getHours();
  if (h < 6) return "Buenas noches";
  if (h < 12) return "Buenos días";
  if (h < 19) return "Buenas tardes";
  return "Buenas noches";
};

/** Devuelve un icono según la hora del día */
const getGreetingIcon = () => {
  const h = new Date().getHours();
  if (h < 6) return Ic.moon(22);
  if (h < 12) return Ic.sun(22);
  if (h < 19) return Ic.cloud(22);
  return Ic.moon(22);
};

/**
 * Feed de la home desde el backend (4 endpoints en paralelo).
 *
 * Cada sección se rellena cuando su endpoint responde; si falla, la sección
 * usa su fallback (historial) o directamente se omite — un endpoint caído
 * nunca rompe la home. `settled` distingue "cargando" de "vacío de verdad"
 * para no parpadear el estado vacío mientras viajan las peticiones.
 *
 * Reintentos: en el primer arranque el backend está en frío y /trending,
 * /home/for-you y /home/albums tardan más de 10 s (timeout de api.get); sin
 * reintento la sección no llegaba a aparecer en toda la sesión. Solo se
 * reintenta ante error/timeout — una respuesta vacía es definitiva.
 */
const RETRY_DELAYS_MS = [5_000, 10_000, 20_000];

function useHomeFeed() {
  const [feed, setFeed] = React.useState({});
  const [settled, setSettled] = React.useState(false);

  React.useEffect(() => {
    let alive = true;
    const timers = new Set();
    const wait = (ms) =>
      new Promise((resolve) => {
        const id = setTimeout(() => {
          timers.delete(id);
          resolve();
        }, ms);
        timers.add(id);
      });
    const country = (navigator.language || "es").split("-")[1] || "GT";
    const offline = () => typeof navigator !== "undefined" && navigator.onLine === false;
    const load = async (key, path, needsNet = false) => {
      // Sin conexión solo se pide lo local (/home/quick-picks): las fuentes
      // de YouTube (Para ti, Tendencias, Álbumes) se omiten al instante en vez
      // de encadenar timeouts/reintentos; el historial/descargas locales
      // cubren sus secciones.
      if (needsNet && offline()) return;
      for (let attempt = 0; attempt <= RETRY_DELAYS_MS.length; attempt++) {
        if (attempt > 0) {
          await wait(RETRY_DELAYS_MS[attempt - 1]);
          if (!alive) return;
        }
        if (needsNet && offline()) return;
        try {
          const data = await api.get(path);
          const items = Array.isArray(data?.results) ? data.results : [];
          if (alive && items.length > 0) {
            setFeed((prev) => ({ ...prev, [key]: items }));
          }
          return; // respuesta definitiva (con datos o vacía)
        } catch {
          // timeout (backend en frío) u error → reintenta
        }
      }
    };
    Promise.allSettled([
      load("recents", "/home/quick-picks"),
      load("forYou", "/home/for-you", true),
      load("trending", `/trending?country=${country}`, true),
      load("albums", "/home/albums", true),
    ]).then(() => {
      if (alive) setSettled(true);
    });
    return () => {
      alive = false;
      for (const id of timers) clearTimeout(id);
      timers.clear();
    };
  }, []);

  return { feed, settled };
}

/** Cabecera de sección (h3) con la misma cadencia de animación de siempre. */
function SectionHeader({ children, delay = 120 }) {
  return (
    <div
      style={{
        ...ANIMATIONS.fadeSlideUp(delay),
        display: "flex",
        alignItems: "center",
        justifyContent: "space-between",
        marginBottom: SPACING.gap.wide,
      }}
    >
      <h3 style={{ ...TYPOGRAPHY.h3, color: COLORS.iconActive, margin: 0 }}>{children}</h3>
    </div>
  );
}

/** Ancho fijo de tarjeta dentro de una banda (fila única con scroll-x). */
const SHELF_CARD = "0 0 180px";

/**
 * Firma estable del contenido de una banda.
 *
 * WebKitGTK 2.54 tiene una regresión con los scrollers anidados: cuando una
 * banda ya montada cambia su lista (por ejemplo, el fallback de 2 canciones se
 * sustituye por las 20 del feed), el scroller conserva la capa vieja y las
 * tarjetas nuevas se quedan sin pintar hasta un scroll de la página. Al cambiar
 * la key, React desmonta la banda y crea un scroller nuevo con el tamaño
 * definitivo, que WebKit pinta entero.
 */
function firmaBanda(items) {
  return items
    .map((item) => item.videoId || item.browseId || item.id || item.title || "")
    .join("|");
}

/**
 * Banda horizontal de una sección: fila única con scroll horizontal y
 * arrastre con el ratón (useDragScroll) en lugar de rejilla apilada — el
 * inicio deja de verse amontonado y el resto de la fila se ve arrastrando
 * (shift+rueda y trackpad, en horizontal, ya funcionan nativos).
 *
 * El aire de padding (compensado arriba con margen negativo para no separar
 * el header) da sitio al glow/float de las tarjetas y a la barra de scroll
 * horizontal sin que se recorten ni cambie el ritmo entre secciones.
 */
function Shelf({ testid, children }) {
  const { ref, onMouseDown, onClickCapture, onDragStart } = useDragScroll();
  return (
    <div
      data-testid={testid}
      ref={ref}
      className="home-shelf"
      onMouseDown={onMouseDown}
      onClickCapture={onClickCapture}
      onDragStart={onDragStart}
      style={{
        display: "flex",
        gap: SPACING.card.gap,
        overflowX: "auto",
        overflowY: "hidden",
        // WebKitGTK ancla el scroll al último elemento hover/medido: en
        // bandas horizontales con hover eso provoca saltos al desplazar.
        overflowAnchor: "none",
        padding: "20px 6px 16px 0",
        marginTop: "-20px",
        marginBottom: "12px",
      }}
    >
      {children}
    </div>
  );
}

/**
 * Tarjeta de la rejilla: canción, álbum o cualquier entidad con cover.
 * Estilo congelado: sin backdrop-filter por tarjeta (regresión de GPU),
 * glow 16px de acento solo cuando está sonando.
 */
function FeedCard({
  item,
  index,
  accentColor,
  currentSong,
  isActuallyPlaying,
  onClick,
  subtitle,
  openOptions,
}) {
  const isPlaying = Boolean(item.videoId) && currentSong?.videoId === item.videoId;
  // Superficie plana; la tarjeta en reproducción se distingue por el tinte.
  const cardShadow = "none";
  return (
    <div
      data-testid="feed-card"
      className="ow-card"
      onClick={onClick}
      style={{
        ...ANIMATIONS.fadeSlideUp(160 + Math.min(index, 10) * 45),
        // Sin backdrop-filter por tarjeta (regresión de rendimiento, mismo
        // criterio que LibraryCard): sobre la rejilla plana era imperceptible.
        backdropFilter: undefined,
        WebkitBackdropFilter: undefined,
        // Sin contorno: cristal del player bar y las esquinas redondeadas de
        // siempre. Sin transition ni transform en hover: durante el scroll de
        // las bandas WebKitGTK 2.54 creaba capas por tarjeta y dejaba frames
        // viejos/cortados; el hover cambia solo el fondo, sin capa nueva.
        background: isPlaying ? withAlpha(accentColor, "22") : COLORS.surfaceCard,
        borderRadius: RADIUS.default,
        cursor: "pointer",
        border: `1px solid ${COLORS.borderSubtle}`,
        boxShadow: cardShadow,
        position: "relative",
        // Banda horizontal: ancho fijo por tarjeta (la fila hace scroll-x).
        width: "180px",
        flex: SHELF_CARD,
      }}
      onMouseEnter={(e) => {
        e.currentTarget.style.background = isPlaying
          ? withAlpha(accentColor, "2e")
          : COLORS.surfaceCardHover;
      }}
      onMouseLeave={(e) => {
        e.currentTarget.style.background = isPlaying
          ? withAlpha(accentColor, "22")
          : COLORS.surfaceCard;
      }}
    >
      <div
        style={{
          position: "relative",
          overflow: "hidden",
          borderRadius: `${RADIUS.default} ${RADIUS.default} 0 0`,
        }}
      >
        <MusicCover
          thumbnails={item.thumbnails}
          src={item.thumbnail}
          displaySize={200}
          alt={item.title}
          eager
          style={{ width: "100%", aspectRatio: "1" }}
        />
        {/* Indicador de reproducción en esquina inferior derecha (canciones) */}
        {isPlaying && (
          <div
            style={{
              position: "absolute",
              bottom: "8px",
              right: "8px",
              width: "28px",
              height: "28px",
              borderRadius: "50%",
              background: accentColor,
              color: "var(--neon-fg)",
              display: "flex",
              alignItems: "center",
              justifyContent: "center",
            }}
            className="now-playing-pulse"
            data-testid="now-playing-pulse"
          >
            {isActuallyPlaying ? (
              <svg width="12" height="12" viewBox="0 0 24 24" fill="currentColor">
                <rect x="6" y="4" width="4" height="16" rx="1" />
                <rect x="14" y="4" width="4" height="16" rx="1" />
              </svg>
            ) : (
              <svg width="12" height="12" viewBox="0 0 24 24" fill="currentColor">
                <path d="M8 5v14l11-7z" />
              </svg>
            )}
          </div>
        )}
      </div>
      {/* 3-dot menu — solo para canciones, fuera del contenedor con overflow */}
      {openOptions && item.videoId && (
        <button
          onClick={(e) => {
            e.stopPropagation();
            openOptions(item);
          }}
          style={{
            position: "absolute",
            top: "6px",
            right: "6px",
            width: "26px",
            height: "26px",
            borderRadius: "50%",
            background: "rgba(0,0,0,.5)",
            border: "none",
            cursor: "pointer",
            display: "flex",
            alignItems: "center",
            justifyContent: "center",
            color: "rgba(255,255,255,.8)",
            opacity: 0,
            transition: "opacity .15s",
            zIndex: 10,
          }}
          onMouseEnter={(e) => {
            e.currentTarget.style.opacity = "1";
          }}
          onMouseLeave={(e) => {
            e.currentTarget.style.opacity = "0";
          }}
        >
          {Ic.dots}
        </button>
      )}
      <div style={{ padding: "10px 12px 12px" }}>
        <div
          style={{
            fontSize: "13px",
            fontWeight: "700",
            overflow: "hidden",
            textOverflow: "ellipsis",
            whiteSpace: "nowrap",
            color: isPlaying ? safeAccentText(accentColor) : COLORS.textPrimary,
            lineHeight: 1.3,
          }}
        >
          {item.title}
        </div>
        <div
          style={{
            fontSize: "11.5px",
            color: COLORS.textTertiary,
            fontWeight: "500",
            marginTop: "3px",
            overflow: "hidden",
            textOverflow: "ellipsis",
            whiteSpace: "nowrap",
          }}
        >
          {subtitle}
        </div>
      </div>
    </div>
  );
}

/** Tarjeta de playlist local (cover = dataURL del backend, no thumbnails YT). */
function PlaylistCard({ playlist, index, accentColor, onClick }) {
  const cover = playlist.cover || playlist.first_cover;
  const count = Number(playlist.song_count || 0);
  const cardShadow = "none";
  return (
    <div
      className="ow-card"
      onClick={onClick}
      style={{
        ...ANIMATIONS.fadeSlideUp(160 + Math.min(index, 10) * 45),
        backdropFilter: undefined,
        WebkitBackdropFilter: undefined,
        background: COLORS.surfaceCard,
        border: `1px solid ${COLORS.borderSubtle}`,
        boxShadow: cardShadow,
        borderRadius: RADIUS.default,
        cursor: "pointer",
        position: "relative",
        // Mismo ancho fijo que FeedCard: caben en la banda con scroll-x.
        width: "180px",
        flex: SHELF_CARD,
      }}
      onMouseEnter={(e) => {
        e.currentTarget.style.background = COLORS.surfaceCardHover;
      }}
      onMouseLeave={(e) => {
        e.currentTarget.style.background = COLORS.surfaceCard;
      }}
    >
      <div
        style={{
          position: "relative",
          overflow: "hidden",
          borderRadius: `${RADIUS.default} ${RADIUS.default} 0 0`,
          background: COLORS.surfaceCoverBg,
          aspectRatio: "1",
        }}
      >
        {cover ? (
          <img
            src={cover}
            alt=""
            loading="eager"
            decoding="async"
            style={{ width: "100%", height: "100%", objectFit: "cover" }}
          />
        ) : (
          /* Fallback: acento de la playlist (o el de la app) sobre el fondo */
          <div
            style={{
              width: "100%",
              height: "100%",
              display: "flex",
              alignItems: "center",
              justifyContent: "center",
              background: withAlpha(playlist.color || accentColor, "22"),
              color: safeAccentText(playlist.color || accentColor),
            }}
          >
            {Ic.music}
          </div>
        )}
      </div>
      <div style={{ padding: "10px 12px 12px" }}>
        <div
          style={{
            fontSize: "13px",
            fontWeight: "700",
            overflow: "hidden",
            textOverflow: "ellipsis",
            whiteSpace: "nowrap",
            color: COLORS.textPrimary,
            lineHeight: 1.3,
          }}
        >
          {playlist.name}
        </div>
        <div
          style={{
            fontSize: "11.5px",
            color: COLORS.textTertiary,
            fontWeight: "500",
            marginTop: "3px",
            overflow: "hidden",
            textOverflow: "ellipsis",
            whiteSpace: "nowrap",
          }}
        >
          {count === 1 ? "1 canción" : `${count} canciones`}
        </div>
      </div>
    </div>
  );
}

export default function HomeView({
  currentSong,
  isPlaying: isActuallyPlaying,
  playSong,
  history = [],
  downloads = [],
  accentColor = "#a78bfa",
  onSearch,
  openOptions,
  playlists = [],
  onSelectPlaylist,
  onSelectAlbum,
  // Estado de la biblioteca (useLibrary)
  // "loading" → skeleton; "error" → estado con código + Reintentar; "ready" →
  // contenido. Antes se deducía de "history vacío" y el skeleton convivía con
  // el estado vacío (y quedaba eterno con el backend caído).
  status = "ready",
  errorCode,
  onRetry,
}) {
  const { feed, settled } = useHomeFeed();

  // Secciones (rejilla apilada): endpoints con fallback a historial/descargas
  const baseRecents = history.length > 0 ? history : downloads;
  const recentsItems = (feed.recents || baseRecents.slice(0, LIMITS.recents)).slice(
    0,
    LIMITS.recents,
  );
  // Fallback de "Para ti": historial que no se ve ya en Recientes.
  const recentsIds = new Set(recentsItems.map((s) => s.videoId).filter(Boolean));
  const forYouFallback = baseRecents
    .filter((s) => !recentsIds.has(s.videoId))
    .slice(0, LIMITS.forYou);
  const forYouItems = (feed.forYou || forYouFallback).slice(0, LIMITS.forYou);
  // Tendencias y Álbumes: sin fallback de historial — si el endpoint falla,
  // la sección no se pinta (nada de mezclar señas ajenas).
  const trendingItems = (feed.trending || []).slice(0, LIMITS.trending);
  const albumItems = (feed.albums || []).slice(0, LIMITS.albums);

  const hasAnyContent =
    recentsItems.length +
      forYouItems.length +
      trendingItems.length +
      albumItems.length +
      playlists.length >
    0;

  // Search bar state
  const [searchValue, setSearchValue] = React.useState("");
  const searchInputRef = React.useRef(null);

  return (
    <div
      style={{
        padding: SPACING.content.pad,
        fontFamily: FONT,
        overflowY: "auto",
        height: "100%",
        paddingBottom: "90px",
      }}
    >
      {/* Hero: Saludo + Search — la personalidad de la página */}
      <div
        style={{
          marginBottom: SPACING.section.marginBottom,
          paddingTop: "8px",
        }}
      >
        {/* Greeting — la primera cosa que ve el usuario */}
        <div
          style={{
            ...ANIMATIONS.fadeSlideUp(0),
            marginBottom: SPACING.gap.xwide,
          }}
        >
          <div
            style={{
              fontSize: "13px",
              fontWeight: "600",
              color: COLORS.textTertiary,
              marginBottom: "4px",
              letterSpacing: ".3px",
            }}
          >
            <span style={{ display: "flex", alignItems: "center", gap: "8px" }}>
              {getGreetingIcon()} {getGreeting()}
            </span>
          </div>
          <h1
            style={{
              fontSize: "28px",
              fontWeight: "800",
              color: COLORS.textPrimary,
              letterSpacing: "-.5px",
              lineHeight: 1.2,
              margin: 0,
            }}
          >
            {recentsItems.length > 0 ? "¿Qué quieres escuchar?" : "Descubre tu sonido"}
          </h1>
        </div>

        {/* Search bar — glassmorphism */}
        <SearchBar
          value={searchValue}
          onChange={setSearchValue}
          onSearch={(v) => {
            const trimmed = v.trim();
            if (trimmed) onSearch(trimmed);
          }}
          inputRef={searchInputRef}
          placeholder="Buscar canciones, artistas, álbumes…"
          accentColor={accentColor}
          glowOnFocus
          clearCircle
          height="44px"
          padding="0 16px"
          borderRadius="14px"
          containerStyle={{ ...ANIMATIONS.fadeSlideUp(60) }}
        />
      </div>

      {/* Estado de error: código reportable + Reintentar */}
      {status === "error" && (
        <StatusState code={errorCode} onRetry={onRetry} accentColor={accentColor} />
      )}

      {/* Skeleton — SOLO mientras la biblioteca carga (nunca con datos) */}
      {status === "loading" && (
        <div style={{ ...ANIMATIONS.fadeIn(100) }}>
          <div style={{ ...ANIMATIONS.fadeSlideUp(120), marginBottom: SPACING.gap.wide }}>
            <div
              className="skeleton"
              style={{ width: "100px", height: "14px", borderRadius: "6px" }}
            />
          </div>
          <SkeletonGrid count={6} />
          <div style={{ marginTop: SPACING.section.marginBottom }}>
            <div
              className="skeleton"
              style={{ width: "80px", height: "14px", borderRadius: "6px", marginBottom: "12px" }}
            />
            {Array.from({ length: 4 }).map((_, i) => (
              <SkeletonSongRow key={i} />
            ))}
          </div>
        </div>
      )}

      {/* Skeleton — home vacía pero el feed todavía viaja (sin parpadeos) */}
      {status === "ready" && !hasAnyContent && !settled && (
        <div style={{ ...ANIMATIONS.fadeIn(100) }}>
          <SkeletonGrid count={6} />
        </div>
      )}

      {/* ── 1) Recientes — cronológico real (quick-picks), fallback historial */}
      {status === "ready" && recentsItems.length > 0 && (
        <>
          <SectionHeader delay={120}>Recientes</SectionHeader>
          <Shelf testid="grid-recents" key={firmaBanda(recentsItems)}>
            {recentsItems.map((song, i) => (
              <FeedCard
                key={song.videoId || `r-${i}`}
                item={song}
                index={i}
                accentColor={accentColor}
                currentSong={currentSong}
                isActuallyPlaying={isActuallyPlaying}
                onClick={() => playSong(song)}
                subtitle={song.artist}
                openOptions={openOptions}
              />
            ))}
          </Shelf>
        </>
      )}

      {/* 2) Para ti — mix del backend, fallback historial */}
      {status === "ready" && forYouItems.length > 0 && (
        <>
          <SectionHeader delay={300}>Para ti</SectionHeader>
          <Shelf testid="grid-for-you" key={firmaBanda(forYouItems)}>
            {forYouItems.map((song, i) => (
              <FeedCard
                key={song.videoId || `f-${i}`}
                item={song}
                index={i}
                accentColor={accentColor}
                currentSong={currentSong}
                isActuallyPlaying={isActuallyPlaying}
                onClick={() => playSong(song)}
                subtitle={song.artist}
                openOptions={openOptions}
              />
            ))}
          </Shelf>
        </>
      )}

      {/* 3) Tendencias — charts del país del sistema */}
      {status === "ready" && trendingItems.length > 0 && (
        <>
          <SectionHeader delay={360}>Tendencias</SectionHeader>
          <Shelf testid="grid-trending" key={firmaBanda(trendingItems)}>
            {trendingItems.map((song, i) => (
              <FeedCard
                key={song.videoId || `t-${i}`}
                item={song}
                index={i}
                accentColor={accentColor}
                currentSong={currentSong}
                isActuallyPlaying={isActuallyPlaying}
                onClick={() => playSong(song)}
                subtitle={song.artist}
                openOptions={openOptions}
              />
            ))}
          </Shelf>
        </>
      )}

      {/* 4) Álbumes — de tus artistas más escuchados */}
      {status === "ready" && albumItems.length > 0 && (
        <>
          <SectionHeader delay={420}>Álbumes</SectionHeader>
          <Shelf testid="grid-albums" key={firmaBanda(albumItems)}>
            {albumItems.map((album, i) => (
              <FeedCard
                key={album.browseId || `a-${i}`}
                item={album}
                index={i}
                accentColor={accentColor}
                currentSong={currentSong}
                isActuallyPlaying={isActuallyPlaying}
                onClick={() => onSelectAlbum?.(album)}
                subtitle={
                  album.year ? `${album.artist} · ${album.year}` : album.artist || album.type
                }
              />
            ))}
          </Shelf>
        </>
      )}

      {/* 5) Tus playlists — librería local */}
      {status === "ready" && playlists.length > 0 && (
        <>
          <SectionHeader delay={480}>Tus playlists</SectionHeader>
          <Shelf testid="grid-playlists" key={firmaBanda(playlists)}>
            {playlists.map((pl, i) => (
              <PlaylistCard
                key={pl.id || `p-${i}`}
                playlist={pl}
                index={i}
                accentColor={accentColor}
                onClick={() => onSelectPlaylist?.(pl)}
              />
            ))}
          </Shelf>
        </>
      )}

      {/* Estado vacío — cuando ya llegó todo y sigue sin haber nada */}
      {status === "ready" && !hasAnyContent && settled && (
        <div
          style={{
            ...ANIMATIONS.fadeIn(200),
            padding: "80px 20px",
            textAlign: "center",
          }}
        >
          {/* Icono con glow sutil del accent color */}
          <div
            style={{
              width: "72px",
              height: "72px",
              borderRadius: "50%",
              background: withAlpha(accentColor, "16"),
              border: `1px solid ${withAlpha(accentColor, "24")}`,
              display: "flex",
              alignItems: "center",
              justifyContent: "center",
              margin: "0 auto 20px",
            }}
          >
            <svg
              width="32"
              height="32"
              viewBox="0 0 24 24"
              fill="none"
              stroke={safeAccentText(accentColor)}
              strokeWidth="1.5"
              strokeLinecap="round"
              strokeLinejoin="round"
              style={{ opacity: 0.7 }}
            >
              <path d="M9 18 C9 19.66 7.66 21 6 21 C4.34 21 3 19.66 3 18 C3 16.34 4.34 15 6 15 C7.66 15 9 16.34 9 18 Z" />
              <path d="M21 16 C21 17.66 19.66 19 18 19 C16.34 19 15 17.66 15 16 C15 14.34 16.34 13 18 13 C19.66 13 21 14.34 21 16 Z" />
              <path d="M9 18 L9 5 L21 3 L21 16" />
            </svg>
          </div>
          <div
            style={{
              fontSize: "18px",
              fontWeight: "700",
              color: COLORS.textSecondary,
              marginBottom: "8px",
            }}
          >
            Busca tu primera canción
          </div>
          <div
            style={{
              fontSize: "13px",
              fontWeight: "500",
              color: COLORS.textMuted,
              lineHeight: 1.5,
              maxWidth: "280px",
              margin: "0 auto",
            }}
          >
            Encuentra cualquier canción, artista o álbum y comienza a disfrutar
          </div>
        </div>
      )}
    </div>
  );
}
