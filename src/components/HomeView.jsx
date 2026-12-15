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
 * Cada sección tiene su propio estado (loading → ready/failed): mientras
 * carga se muestra su esqueleto, y las cards definitivas se pintan una sola
 * vez cuando responde. Un fallo definitivo (reintentos agotados) o arrancar
 * sin conexión habilita el fallback local (historial/descargas) o la omite;
 * nunca se pintan cards de fallback que luego se sustituyan por las reales.
 * `settled` distingue "cargando" de "vacío de verdad" para no parpadear el
 * estado vacío mientras viajan las peticiones.
 *
 * Reintentos: en el primer arranque el backend está en frío y /trending,
 * /home/for-you y /home/albums tardan más de 10 s (timeout de api.get); sin
 * reintento la sección no llegaba a aparecer en toda la sesión. Solo se
 * reintenta ante error/timeout — una respuesta vacía es definitiva.
 */
const RETRY_DELAYS_MS = [5_000, 10_000, 20_000];

function initialFeedStatus() {
  const offline =
    typeof navigator !== "undefined" &&
    typeof navigator.onLine === "boolean" &&
    navigator.onLine === false;
  // Las secciones de red no existen sin internet: se dan por fallidas desde
  // el primer render para no mostrar esqueletos que nunca se van a llenar.
  return {
    recents: "loading",
    forYou: offline ? "failed" : "loading",
    trending: offline ? "failed" : "loading",
    albums: offline ? "failed" : "loading",
  };
}

function useHomeFeed() {
  const [feed, setFeed] = React.useState({});
  const [feedStatus, setFeedStatus] = React.useState(initialFeedStatus);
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
    const marcar = (key, estado) => {
      if (!alive) return;
      setFeedStatus((prev) => (prev[key] === estado ? prev : { ...prev, [key]: estado }));
    };
    const load = async (key, path, needsNet = false) => {
      // Sin conexión solo se pide lo local (/home/quick-picks): las fuentes
      // de YouTube (Para ti, Tendencias, Álbumes) se omiten al instante en vez
      // de encadenar timeouts/reintentos; el historial/descargas locales
      // cubren sus secciones.
      if (needsNet && offline()) {
        marcar(key, "failed");
        return;
      }
      for (let attempt = 0; attempt <= RETRY_DELAYS_MS.length; attempt++) {
        if (attempt > 0) {
          await wait(RETRY_DELAYS_MS[attempt - 1]);
          if (!alive) return;
        }
        if (needsNet && offline()) {
          marcar(key, "failed");
          return;
        }
        try {
          const data = await api.get(path);
          const items = Array.isArray(data?.results) ? data.results : [];
          if (alive && items.length > 0) {
            setFeed((prev) => ({ ...prev, [key]: items }));
          }
          // Respuesta definitiva (con datos o vacía): la sección ya no está
          // cargando; si vino vacía, Home usa el respaldo local UNA vez.
          marcar(key, "ready");
          return;
        } catch {
          // Sin conexión no tiene sentido encadenar reintentos del endpoint
          // local: se pasa al respaldo (descargas/historial) de inmediato.
          if (offline()) {
            marcar(key, "failed");
            return;
          }
          // Error/timeout: puede ser el backend en frío. Se mantiene el
          // esqueleto y se reintenta; el fallback local solo entra cuando se
          // agotan los reintentos (fallo definitivo) o no hay conexión.
        }
      }
      marcar(key, "failed");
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

  // Todas las claves siempre presentes: evita que un render intermedio deje
  // una sección «undefined» y provoque parpadeos de esqueleto/contenido.
  const sections = {
    recents: feedStatus.recents || "loading",
    forYou: feedStatus.forYou || "loading",
    trending: feedStatus.trending || "loading",
    albums: feedStatus.albums || "loading",
  };
  return { feed, sections, settled };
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
 * Ordena el respaldo local por `lastPlayedAt` descendente, igual que
 * /home/quick-picks. El historial de /history llega por reproducciones
 * (`play_count DESC`); sin este orden, Recientes cambiaba de criterio al caer
 * al fallback. Si no hay fechas, conserva el orden recibido.
 */
function ordenarPorReciente(items) {
  if (!Array.isArray(items) || items.length < 2) return Array.isArray(items) ? items : [];
  return items
    .map((item, index) => {
      const raw = item?.lastPlayedAt ?? item?.last_played_at ?? "";
      const t = typeof raw === "number" ? raw : Date.parse(raw || "");
      return { item, index, t: Number.isFinite(t) ? t : -Infinity };
    })
    .sort((a, b) => {
      if (a.t !== b.t) return b.t > a.t ? 1 : -1;
      return a.index - b.index;
    })
    .map(({ item }) => item);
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

/** Sección en carga: hueso de cabecera + banda de esqueletos con la
 *  misma geometría que Shelf. No pinta títulos que luego cambien/desaparezcan. */
function SkeletonShelf({ testid }) {
  return (
    <div data-testid={testid}>
      <div style={{ marginBottom: SPACING.gap.wide }}>
        <div className="skeleton" style={{ width: "96px", height: "12px", borderRadius: "6px" }} />
      </div>
      <div
        className="home-shelf"
        style={{
          display: "flex",
          gap: SPACING.card.gap,
          overflowX: "hidden",
          overflowY: "hidden",
          overflowAnchor: "none",
          padding: "20px 6px 16px 0",
          marginTop: "-20px",
          marginBottom: "12px",
        }}
      >
        {Array.from({ length: 7 }).map((_, i) => (
          <div
            key={i}
            style={{
              width: "180px",
              flex: SHELF_CARD,
              borderRadius: RADIUS.default,
              overflow: "hidden",
              background: COLORS.surfaceCard,
              border: `1px solid ${COLORS.borderSubtle}`,
            }}
          >
            <div
              className="skeleton"
              style={{ width: "100%", aspectRatio: "1", borderRadius: 0 }}
            />
            <div
              style={{
                padding: "10px 12px 12px",
                display: "flex",
                flexDirection: "column",
                gap: "6px",
              }}
            >
              <div
                className="skeleton"
                style={{ width: "72%", height: "12px", borderRadius: "6px" }}
              />
              <div
                className="skeleton"
                style={{ width: "48%", height: "10px", borderRadius: "6px" }}
              />
            </div>
          </div>
        ))}
      </div>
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
        // Hover por CSS (:hover en index.html) con variables: sin handlers JS,
        // sin transition ni transform por tarjeta durante el scroll.
        "--ow-card-bg": isPlaying ? withAlpha(accentColor, "22") : COLORS.surfaceCard,
        "--ow-card-hover-bg": isPlaying ? withAlpha(accentColor, "2e") : COLORS.surfaceCardHover,
        "--ow-card-border": COLORS.borderSubtle,
        "--ow-card-hover-border": COLORS.borderSubtle,
        borderRadius: RADIUS.default,
        cursor: "pointer",
        boxShadow: cardShadow,
        position: "relative",
        // Banda horizontal: ancho fijo por tarjeta (la fila hace scroll-x).
        width: "180px",
        flex: SHELF_CARD,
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
          eager={index < 8}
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
        "--ow-card-bg": COLORS.surfaceCard,
        "--ow-card-hover-bg": COLORS.surfaceCardHover,
        "--ow-card-border": COLORS.borderSubtle,
        "--ow-card-hover-border": COLORS.borderSubtle,
        boxShadow: cardShadow,
        borderRadius: RADIUS.default,
        cursor: "pointer",
        position: "relative",
        // Mismo ancho fijo que FeedCard: caben en la banda con scroll-x.
        width: "180px",
        flex: SHELF_CARD,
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
            loading={index < 8 ? "eager" : "lazy"}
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
  const { feed, sections, settled } = useHomeFeed();

  // Mientras una sección carga NO se pintan cards de respaldo que luego se
  // sustituirían: se muestra su esqueleto y las cards aparecen una sola vez.
  const recentsLoading = sections.recents === "loading";
  const forYouLoading = sections.forYou === "loading";
  const trendingLoading = sections.trending === "loading";
  const albumsLoading = sections.albums === "loading";

  // Secciones (rejilla apilada): datos reales o respaldo local solo cuando el
  // endpoint ya terminó (vacío o fallo definitivo/offline).
  const baseRecents = React.useMemo(
    () => ordenarPorReciente(history.length > 0 ? history : downloads),
    [history, downloads],
  );
  const recentsItems = React.useMemo(
    () =>
      (feed.recents || (recentsLoading ? [] : baseRecents.slice(0, LIMITS.recents))).slice(
        0,
        LIMITS.recents,
      ),
    [feed.recents, recentsLoading, baseRecents],
  );
  // Fallback de "Para ti": historial/descargas que no se ven ya en Recientes.
  const forYouItems = React.useMemo(() => {
    if (feed.forYou) return feed.forYou.slice(0, LIMITS.forYou);
    if (forYouLoading) return [];
    const recentsIds = new Set(recentsItems.map((s) => s.videoId).filter(Boolean));
    return baseRecents.filter((s) => !recentsIds.has(s.videoId)).slice(0, LIMITS.forYou);
  }, [feed.forYou, forYouLoading, recentsItems, baseRecents]);
  // Tendencias y Álbumes: sin fallback de historial — si el endpoint falla,
  // la sección no se pinta (nada de mezclar señas ajenas).
  const trendingItems = React.useMemo(
    () => (feed.trending || []).slice(0, LIMITS.trending),
    [feed.trending],
  );
  const albumItems = React.useMemo(
    () => (feed.albums || []).slice(0, LIMITS.albums),
    [feed.albums],
  );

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

      {/* ── 1) Recientes — cronológico real (quick-picks), fallback historial */}
      {status === "ready" && recentsLoading && <SkeletonShelf testid="skeleton-recents" />}
      {status === "ready" && !recentsLoading && recentsItems.length > 0 && (
        <>
          <SectionHeader delay={120}>Recientes</SectionHeader>
          <Shelf testid="grid-recents">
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
      {status === "ready" && forYouLoading && <SkeletonShelf testid="skeleton-for-you" />}
      {status === "ready" && !forYouLoading && forYouItems.length > 0 && (
        <>
          <SectionHeader delay={300}>Para ti</SectionHeader>
          <Shelf testid="grid-for-you">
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
      {status === "ready" && trendingLoading && <SkeletonShelf testid="skeleton-trending" />}
      {status === "ready" && !trendingLoading && trendingItems.length > 0 && (
        <>
          <SectionHeader delay={360}>Tendencias</SectionHeader>
          <Shelf testid="grid-trending">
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
      {status === "ready" && albumsLoading && <SkeletonShelf testid="skeleton-albums" />}
      {status === "ready" && !albumsLoading && albumItems.length > 0 && (
        <>
          <SectionHeader delay={420}>Álbumes</SectionHeader>
          <Shelf testid="grid-albums">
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
                openOptions={openOptions}
              />
            ))}
          </Shelf>
        </>
      )}

      {/* 5) Tus playlists — librería local */}
      {status === "ready" && playlists.length > 0 && (
        <>
          <SectionHeader delay={480}>Tus playlists</SectionHeader>
          <Shelf testid="grid-playlists">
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
