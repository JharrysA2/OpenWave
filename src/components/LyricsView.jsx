import React, { useState, useEffect, useLayoutEffect, useRef, useCallback, useMemo } from "react";
import { FONT } from "../constants";
import {
  COLORS,
  RADIUS,
  SPACING,
  SHADOWS,
  TYPOGRAPHY,
  GLASS,
  safeAccentText,
  mutedAccent,
} from "../utils/theme";
import { api } from "../utils/api";
import { Ic } from "../icons/Icons";
import { MusicCover } from "./MusicCover";
import { SkeletonLyrics } from "./SkeletonLoader";
import { fmtTime } from "../utils/formatTime";
import { parseLrc } from "../utils/lrc";
import {
  getLyricsOverride,
  setLyricsOverride,
  clearLyricsOverride,
} from "../utils/lyricsOverrides";
import { getStoredLyrics, storeLyrics, clearStoredLyrics } from "../utils/lyricsCache";
import {
  VIDEO_PREP,
  VIDEO_PREP_INITIAL,
  altoPantalla,
  isVideoReady,
  normalizePrepareFrame,
  normalizeStatus,
  planVideoSync,
  videoFileUrl,
} from "../utils/lyricsVideo";
import { preblurUrlToDataUrl } from "../utils/imageBlur";
import { codeFromReason } from "../utils/errorCodes";
import { StatusState } from "./StatusState";
import { CollapseToggleButton } from "./CollapseToggleButton";
import { KaraokeWords } from "./lyrics/KaraokeWords";
import { CinemaLyricsStage } from "./lyrics/CinemaLyricsStage";

const MemoCinemaLyricsStage = React.memo(CinemaLyricsStage);
import { useSettings } from "../contexts/useSettings";
import { useOverlayLayer, useOverlayActive } from "../hooks/useOverlayLayer";
import { useEscClose } from "../hooks/useEscape";
import { usePerformance } from "../contexts/PerformanceContext";
import { useBeatPulse } from "../hooks/useBeatPulse";

// dnd-kit: Drag & Drop para reordenar cola
import {
  DndContext,
  closestCenter,
  PointerSensor,
  TouchSensor,
  useSensor,
  useSensors,
} from "@dnd-kit/core";
import { SortableContext, verticalListSortingStrategy, useSortable } from "@dnd-kit/sortable";
import { CSS } from "@dnd-kit/utilities";

//  DragHandleSensor — PointerSensor personalizado que SOLO se activa
//  cuando el target del evento es el drag handle (.sw-drag-handle).
//  Esto evita que dnd-kit secuestre el gesture de swipe-to-delete.
class DragHandleSensor extends PointerSensor {
  static activators = [
    {
      eventName: "onPointerDown",
      handler: ({ nativeEvent: event }) => {
        // Solo activar si el click fue en el drag handle
        return event?.target?.closest(".sw-drag-handle") != null;
      },
    },
  ];
}

//  SortableQueueItem — Componente individual para drag & drop en la cola
function SortableQueueItem({
  song,
  _index,
  isCurrent,
  isPast,
  isUpcoming,
  isPrecached,
  editMode,
  accentColor,
  onPlaySong,
}) {
  const { attributes, listeners, setNodeRef, transform, transition, isDragging } = useSortable({
    id: song.videoId,
    disabled: !editMode,
  });

  // Estado hover local — NO mutamos el DOM directamente
  //    para no interferir con el transform de dnd-kit.
  const [hovered, setHovered] = useState(false);

  // CSS base: el transform SOLO viene de dnd-kit,
  //    nunca lo tocamos con onMouseEnter/onLeave.
  // Transform SOLO durante arrastre activo.
  //    Cuando se elimina un item, dnd-kit devuelve transforms para reacomodar
  //    los items restantes (x !== 0), lo que los mueve horizontalmente.
  //    Solo queremos transform durante drag para evitar ese efecto.
  const baseTransform = isDragging ? CSS.Transform.toString(transform) : "none";

  // Colores hover en edit mode: los manejamos vía estado, no vía DOM
  const bgColor = isDragging
    ? `${accentColor}30`
    : hovered && editMode
      ? `${accentColor}38`
      : isCurrent
        ? `${accentColor}45`
        : isPast
          ? `${accentColor}12`
          : `${accentColor}18`;

  // Sin borde de contorno: la jerarquía la da el material del player bar
  // (brillo superior interior + sombra suave). La pista actual lleva el glow
  // del acento en la sombra, nunca un aro de 1px.
  const rowShadow = isDragging
    ? `inset 0 1px 0 rgba(255,255,255,.08), 0 8px 20px rgba(0,0,0,.4)`
    : isCurrent
      ? `inset 0 1px 0 rgba(255,255,255,.08), 0 4px 16px ${accentColor}33`
      : hovered
        ? "inset 0 1px 0 rgba(255,255,255,.08), 0 6px 18px rgba(0,0,0,.35)"
        : "inset 0 1px 0 rgba(255,255,255,.06), 0 3px 10px rgba(0,0,0,.22)";

  return (
    <div
      ref={setNodeRef}
      className="queue-row"
      style={{
        display: "flex",
        alignItems: "center",
        gap: "8px",
        padding: "8px 10px",
        borderRadius: "12px",
        cursor: editMode ? "grab" : "pointer",
        transition: `${transition || "background .12s, box-shadow .12s"}, transform 200ms ease`,
        transform: baseTransform,
        background: bgColor,
        opacity: isDragging ? 0.5 : isPast ? 0.65 : 1,
        position: "relative",
        boxShadow: rowShadow,
      }}
      onClick={() => {
        if (!editMode) onPlaySong(song);
      }}
      onMouseEnter={() => setHovered(true)}
      onMouseLeave={() => setHovered(false)}
    >
      {/* Drag handle (≡) — SOLO en edit mode */}
      {editMode && (
        <div
          className="sw-drag-handle"
          {...attributes}
          {...listeners}
          style={{
            cursor: "grab",
            padding: "6px 6px",
            borderRadius: "6px",
            // Sin contorno: el asa se marca con el tinte del acento.
            background: `${accentColor}15`,
            display: "flex",
            flexDirection: "column",
            alignItems: "center",
            justifyContent: "center",
            gap: "3px",
            flexShrink: 0,
            userSelect: "none",
            touchAction: "none",
            opacity: hovered ? 1 : 0.5,
            transition: "opacity .12s, background .12s",
          }}
        >
          {/* 3 barras SVG con puntas redondeadas, más gruesas */}
          <svg width="14" height="14" viewBox="0 0 14 14" fill="none">
            <line
              x1="2"
              y1="3"
              x2="12"
              y2="3"
              stroke={safeAccentText(accentColor)}
              strokeWidth="2.5"
              strokeLinecap="round"
            />
            <line
              x1="2"
              y1="7"
              x2="12"
              y2="7"
              stroke={safeAccentText(accentColor)}
              strokeWidth="2.5"
              strokeLinecap="round"
            />
            <line
              x1="2"
              y1="11"
              x2="12"
              y2="11"
              stroke={safeAccentText(accentColor)}
              strokeWidth="2.5"
              strokeLinecap="round"
            />
          </svg>
        </div>
      )}

      {/* Pre-cache indicator */}
      {isPrecached && isUpcoming && (
        <div
          title="Precargada"
          style={{
            width: "6px",
            height: "6px",
            borderRadius: "50%",
            background: "#22c55e",
            flexShrink: 0,
          }}
        />
      )}

      <div
        style={{
          width: "40px",
          height: "40px",
          flexShrink: 0,
          borderRadius: "8px",
          overflow: "hidden",
          background: "rgba(0,0,0,.3)",
        }}
      >
        <MusicCover
          thumbnails={song.thumbnails}
          src={song.thumbnail}
          displaySize={40}
          alt=""
          style={{ width: "100%", height: "100%" }}
        />
      </div>

      <div style={{ flex: 1, minWidth: 0 }}>
        <div
          style={{
            fontSize: "13px",
            fontWeight: "700",
            overflow: "hidden",
            textOverflow: "ellipsis",
            whiteSpace: "nowrap",
            color: "rgba(255,255,255,.9)",
          }}
        >
          {song.title}
        </div>
        <div
          style={{
            fontSize: "11px",
            fontWeight: "600",
            color: "rgba(255,255,255,.5)",
            overflow: "hidden",
            textOverflow: "ellipsis",
            whiteSpace: "nowrap",
          }}
        >
          {song.artist}
        </div>
      </div>

      {song.duration > 0 && (
        <span
          style={{
            fontSize: "10px",
            fontWeight: "700",
            color: "rgba(255,255,255,.35)",
            flexShrink: 0,
          }}
        >
          {fmtTime(song.duration)}
        </span>
      )}
    </div>
  );
}

//  FloatingModal — Base compartida para modales flotantes centrados.
//  Liquid glass + backdrop overlay + cierre con click afuera o ESC.
function FloatingModal({ title, icon, accentColor, onClose, children, width = "480px" }) {
  // Overlay a pantalla completa: pausa las animaciones infinitas de detrás
  // (ver useOverlayLayer y html.overlay-open en index.html).
  useOverlayLayer(true);
  // ESC cierra este modal, y SOLO si es la capa de encima (la pila de
  // useEscape resuelve si hay algo aún más arriba).
  useEscClose(true, onClose);

  return (
    <div
      style={{
        position: "fixed",
        inset: 0,
        zIndex: 9999,
        display: "flex",
        alignItems: "center",
        justifyContent: "center",
        // Sin velo oscuro y sin animar la opacidad: mientras el scrim está
        // por debajo de opacidad 1 es la backdrop root de la tarjeta y ésta
        // muestrea vacío — el blur(40px) no se ve hasta que algo invalida la
        // muestra (p. ej. un cambio de foco). El scrim solo gestiona el clic.
        background: "transparent",
      }}
      onClick={onClose}
    >
      <div
        style={{
          width,
          maxHeight: "calc(100vh - 80px)",
          borderRadius: "20px",
          ...GLASS.sheet,
          // Sin contorno (el cristal de hoja trae un borde blanco de 1px): la
          // jerarquía la dan el cristal (blur(40px)) y la sombra, con el mismo
          // brillo interior que el material del player bar.
          border: "none",
          boxShadow: "inset 0 1px 0 rgba(255,255,255,.10), 0 24px 64px rgba(0,0,0,.5)",
          display: "flex",
          flexDirection: "column",
          overflow: "hidden",
          animation: "sw-modal-in .3s cubic-bezier(.16,1,.3,1) both",
          position: "relative",
        }}
        onClick={(e) => e.stopPropagation()}
      >
        {/* Header */}
        <div
          style={{
            display: "flex",
            alignItems: "center",
            justifyContent: "space-between",
            padding: "18px 22px 14px",
            // Sin sombra separadora entre cabecera y contenido: la jerarquía
            // la da el propio material.
            flexShrink: 0,
            position: "relative",
            zIndex: 1,
          }}
        >
          <div style={{ display: "flex", alignItems: "center", gap: "10px" }}>
            <span style={{ color: safeAccentText(accentColor), display: "flex" }}>{icon}</span>
            <span
              style={{
                fontSize: "16px",
                fontWeight: "800",
                color: safeAccentText(accentColor),
                letterSpacing: ".3px",
              }}
            >
              {title}
            </span>
          </div>
          <button
            onClick={onClose}
            style={{
              width: "30px",
              height: "30px",
              borderRadius: "50%",
              // Sin contorno: mismo cristal que los botones del player bar.
              ...BAR_BTN_GLASS,
              color: safeAccentText(accentColor),
              cursor: "pointer",
              display: "flex",
              alignItems: "center",
              justifyContent: "center",
              transition: "background .15s, transform .15s",
              fontSize: "14px",
              fontWeight: "700",
            }}
            onMouseEnter={(e) => {
              e.currentTarget.style.background = GLASS.btnHoverSoft.background;
              e.currentTarget.style.transform = "scale(1.1)";
            }}
            onMouseLeave={(e) => {
              e.currentTarget.style.background = GLASS.btn.background;
              e.currentTarget.style.transform = "scale(1)";
            }}
          >
            {Ic.close}
          </button>
        </div>
        {/* Content */}
        <div
          style={{
            padding: "18px 22px 22px",
            overflowY: "auto",
            flex: 1,
            minHeight: 0,
            position: "relative",
            zIndex: 1,
          }}
        >
          {children}
        </div>
      </div>
    </div>
  );
}

// Material de botón del player bar (referencia de estilo)
// Los botones de la barra usan el cristal de `GLASS.btn` —degradado, brillo
// interior y sombra— con el contorno anulado (`BAR_BTN` + `border: "none"`
// en PlayerBar). Los botones y filas de la pantalla de letras (hoja de
// configuración y sus modales) replican ese material, sin ningún contorno.
const BAR_BTN_GLASS = {
  background: GLASS.btn.background,
  border: "none",
  boxShadow: SHADOWS.closeBtn,
};

//  SearchLyricsModal — Modal flotante para buscar letras por título/artista.
function SearchLyricsModal({
  accentColor,
  song,
  settings,
  onSearch,
  onApplyResult,
  searchResults,
  searchLoading,
  onClose,
}) {
  const [title, setTitle] = useState(song?.title || "");
  const [artist, setArtist] = useState(song?.artist || "");

  const selectedSources = settings?.lyricsSources || ["lrclib", "ytmusic"];
  const fallbackEnabled = settings?.lyricsFallback !== false;
  const hasSources = selectedSources.length > 0;

  React.useEffect(() => {
    setTitle(song?.title || "");
    setArtist(song?.artist || "");
  }, [song?.title, song?.artist]);

  const inputSt = {
    width: "100%",
    padding: "12px 14px",
    borderRadius: "12px",
    // Sin contorno: mismo material que el resto de botones —cristal, brillo
    // interior y sombra del player bar—; al enfocarlo se realza el cristal en
    // vez de encenderse un aro de acento.
    border: "none",
    background: GLASS.btn.background,
    boxShadow: SHADOWS.closeBtn,
    color: "rgba(255,255,255,.9)",
    fontSize: "14px",
    fontFamily: FONT,
    outline: "none",
    boxSizing: "border-box",
    transition: "background .2s",
  };

  return (
    <FloatingModal
      title="Buscar letras"
      icon={Ic.search}
      accentColor={accentColor}
      onClose={onClose}
    >
      <input
        type="text"
        value={title}
        onChange={(e) => setTitle(e.target.value)}
        placeholder="Título de la canción"
        style={inputSt}
        onFocus={(e) => {
          e.target.style.background = GLASS.btnHoverSoft.background;
        }}
        onBlur={(e) => {
          e.target.style.background = GLASS.btn.background;
        }}
      />
      <input
        type="text"
        value={artist}
        onChange={(e) => setArtist(e.target.value)}
        placeholder="Artista"
        style={{ ...inputSt, marginTop: "10px" }}
        onFocus={(e) => {
          e.target.style.background = GLASS.btnHoverSoft.background;
        }}
        onBlur={(e) => {
          e.target.style.background = GLASS.btn.background;
        }}
      />
      <button
        onClick={() => {
          const sources = fallbackEnabled
            ? selectedSources.join(",")
            : selectedSources[0] || "lrclib";
          onSearch(title, artist, sources);
        }}
        disabled={searchLoading || (!title && !artist) || !hasSources}
        style={{
          width: "100%",
          padding: "12px",
          marginTop: "14px",
          borderRadius: "12px",
          // Material del player bar: cristal, brillo interior y sombra, SIN
          // contorno y sin el halo glow del acento que se veía raro.
          border: "none",
          background: hasSources ? GLASS.btn.background : "rgba(255,255,255,.04)",
          color: hasSources ? safeAccentText(accentColor) : "rgba(255,255,255,.35)",
          fontWeight: "800",
          fontSize: "14px",
          fontFamily: FONT,
          cursor: hasSources ? "pointer" : "not-allowed",
          opacity: searchLoading || (!title && !artist) ? 0.5 : 1,
          transition: "background .15s, opacity .15s",
          boxShadow: hasSources ? SHADOWS.closeBtn : "none",
        }}
        onMouseEnter={
          hasSources
            ? (e) => {
                e.currentTarget.style.background = GLASS.btnHoverSoft.background;
              }
            : undefined
        }
        onMouseLeave={
          hasSources
            ? (e) => {
                e.currentTarget.style.background = GLASS.btn.background;
              }
            : undefined
        }
      >
        {searchLoading ? "Buscando..." : !hasSources ? "Sin fuentes configuradas" : "Buscar"}
      </button>
      {!hasSources && (
        <div
          style={{
            marginTop: "10px",
            padding: "10px 14px",
            borderRadius: "10px",
            background: "rgba(234,179,8,.1)",
            border: "1px solid rgba(234,179,8,.25)",
            fontSize: "12px",
            color: "rgba(234,179,8,.9)",
            textAlign: "center",
            lineHeight: "1.4",
          }}
        >
          Activa al menos una fuente en <strong>Fuente de letras</strong> para poder buscar.
        </div>
      )}
      {searchResults && searchResults.length > 0 && (
        <div style={{ marginTop: "16px", display: "flex", flexDirection: "column", gap: "8px" }}>
          {searchResults.map((r, i) => (
            <button
              key={i}
              onClick={() => {
                onApplyResult(r);
                onClose();
              }}
              style={{
                // Material del player bar: cristal, brillo interior y sombra,
                // sin contorno (el aro de acento sobraba aquí).
                background: GLASS.btn.background,
                border: "none",
                borderRadius: "12px",
                padding: "12px 14px",
                cursor: "pointer",
                textAlign: "left",
                color: "rgba(255,255,255,.7)",
                fontSize: "13px",
                fontFamily: FONT,
                transition: "background .15s, transform .15s",
                // Sin backdrop-filter: cada resultado creaba su propia capa
                // blur apilada sobre la de la hoja (N blurs encadenados que se
                // re-ejecutaban con cada repintado de detrás).
                boxShadow: SHADOWS.closeBtn,
              }}
              onMouseEnter={(e) => {
                e.currentTarget.style.background = GLASS.btnHoverSoft.background;
                e.currentTarget.style.transform = "translateY(-1px)";
              }}
              onMouseLeave={(e) => {
                e.currentTarget.style.background = GLASS.btn.background;
                e.currentTarget.style.transform = "translateY(0)";
              }}
            >
              <div
                style={{
                  fontWeight: "700",
                  color: "rgba(255,255,255,.9)",
                  marginBottom: "4px",
                  fontSize: "14px",
                }}
              >
                {r.title || "Sin título"}
              </div>
              <div style={{ fontSize: "12px", color: "rgba(255,255,255,.5)", marginBottom: "6px" }}>
                {r.artist || "Desconocido"}
              </div>
              <div style={{ display: "flex", gap: "6px" }}>
                <span
                  style={{
                    fontSize: "10px",
                    fontWeight: "700",
                    color: safeAccentText(accentColor),
                    background: `${accentColor}20`,
                    padding: "2px 8px",
                    borderRadius: "6px",
                  }}
                >
                  {r.source}
                </span>
                {r.synced && (
                  <span
                    style={{
                      fontSize: "10px",
                      fontWeight: "700",
                      color: "#4ade80",
                      background: "rgba(74,222,128,.15)",
                      padding: "2px 8px",
                      borderRadius: "6px",
                    }}
                  >
                    Sincronizado
                  </span>
                )}
              </div>
            </button>
          ))}
        </div>
      )}
      {searchResults && searchResults.length === 0 && !searchLoading && (
        <div
          style={{
            marginTop: "16px",
            fontSize: "13px",
            color: "rgba(255,255,255,.35)",
            textAlign: "center",
            padding: "20px",
          }}
        >
          Sin resultados — intenta con otro nombre
        </div>
      )}
    </FloatingModal>
  );
}

//  SourceModal — Modal flotante para elegir fuente de letras con fallback.
function SourceModal({ accentColor, settings, updateSetting, onClose }) {
  const SOURCES = [
    { key: "lrclib", label: "LRCLib", desc: "Sincronizado (LRC)", badge: "Sync" },
    { key: "ytmusic", label: "YTMusic", desc: "Texto plano", badge: null },
    { key: "genius", label: "Genius", desc: "Texto plano + URL", badge: null },
  ];

  const [selected, setSelected] = useState(settings.lyricsSources || ["lrclib", "ytmusic"]);
  const [fallback, setFallback] = useState(settings.lyricsFallback !== false);

  const toggleSource = (key) => {
    const next = selected.includes(key) ? selected.filter((s) => s !== key) : [...selected, key];
    setSelected(next);
    updateSetting("lyricsSources", next);
  };

  const toggleFallback = () => {
    const next = !fallback;
    setFallback(next);
    updateSetting("lyricsFallback", next);
  };

  return (
    <FloatingModal
      title="Fuente de letras"
      icon={Ic.music}
      accentColor={accentColor}
      onClose={onClose}
      width="400px"
    >
      <p
        style={{
          fontSize: "12px",
          color: "rgba(255,255,255,.45)",
          margin: "0 0 16px",
          lineHeight: "1.5",
        }}
      >
        Selecciona cuáles fuentes usar para buscar letras sincronizadas. El orden importa si el
        fallback está activado.
      </p>
      {SOURCES.map((s) => (
        <label
          key={s.key}
          style={{
            display: "flex",
            alignItems: "center",
            gap: "14px",
            padding: "14px",
            marginBottom: "8px",
            cursor: "pointer",
            borderRadius: "12px",
            // Sin contorno: material del player bar en las no seleccionadas
            // y tinte de acento en las activas.
            border: "none",
            background: selected.includes(s.key)
              ? `color-mix(in srgb, ${accentColor} 18%, transparent)`
              : GLASS.control.background,
            transition: "background .16s ease",
          }}
        >
          <input
            type="checkbox"
            checked={selected.includes(s.key)}
            onChange={() => toggleSource(s.key)}
            style={{ display: "none" }}
          />
          <div
            style={{
              width: "22px",
              height: "22px",
              borderRadius: "6px",
              border: `2px solid ${selected.includes(s.key) ? accentColor : "rgba(255,255,255,.2)"}`,
              background: selected.includes(s.key) ? accentColor : "transparent",
              display: "flex",
              alignItems: "center",
              justifyContent: "center",
              transition: "background .15s, border-color .15s",
              flexShrink: 0,
            }}
          >
            {selected.includes(s.key) && (
              <span style={{ color: "var(--neon-fg)", fontSize: "12px", fontWeight: "900" }}>
                ✓
              </span>
            )}
          </div>
          <div style={{ flex: 1 }}>
            <div style={{ fontSize: "14px", fontWeight: "700", color: "rgba(255,255,255,.9)" }}>
              {s.label}
            </div>
            <div style={{ fontSize: "11px", color: "rgba(255,255,255,.4)", marginTop: "1px" }}>
              {s.desc}
            </div>
          </div>
          {s.badge && (
            <span
              style={{
                fontSize: "10px",
                fontWeight: "700",
                color: "#4ade80",
                background: "rgba(74,222,128,.12)",
                padding: "3px 8px",
                borderRadius: "6px",
              }}
            >
              {s.badge}
            </span>
          )}
        </label>
      ))}
      <div
        style={{
          display: "flex",
          alignItems: "center",
          justifyContent: "space-between",
          padding: "16px 14px",
          marginTop: "12px",
          borderRadius: "12px",
          border: "none",
          background: GLASS.btn.background,
          boxShadow: SHADOWS.closeBtn,
        }}
      >
        <div>
          <div style={{ fontSize: "13px", fontWeight: "700", color: "rgba(255,255,255,.85)" }}>
            Fallback automático
          </div>
          <div style={{ fontSize: "11px", color: "rgba(255,255,255,.4)", marginTop: "2px" }}>
            Si una fuente falla, usa la siguiente en la lista
          </div>
        </div>
        <button
          onClick={toggleFallback}
          style={{
            width: "44px",
            height: "24px",
            borderRadius: "12px",
            border: "none",
            cursor: "pointer",
            background: fallback ? accentColor : "rgba(255,255,255,.15)",
            position: "relative",
            transition: "background .2s",
            flexShrink: 0,
          }}
        >
          <div
            style={{
              width: "18px",
              height: "18px",
              borderRadius: "50%",
              // Pista encendida = acento: knob con fg derivado (nunca blanco fijo)
              background: fallback ? "var(--neon-fg)" : "#fff",
              position: "absolute",
              top: "3px",
              left: fallback ? "24px" : "3px",
              transition: "left .2s cubic-bezier(.16,1,.3,1)",
              boxShadow: "0 1px 3px rgba(0,0,0,.3)",
            }}
          />
        </button>
      </div>
    </FloatingModal>
  );
}

//  EditLyricsModal — Modal flotante para editar letras manualmente.
function textoDesdeLetras(lyrics) {
  if (!Array.isArray(lyrics)) return "";
  return lyrics
    .map((l) => {
      if (typeof l === "object" && l.time !== undefined) {
        const m = Math.floor(l.time / 60);
        const s = (l.time % 60).toFixed(2).padStart(5, "0");
        return `[${m}:${s}]${l.text}`;
      }
      return typeof l === "string" ? l : l.text || "";
    })
    .join("\n");
}

function EditLyricsModal({ accentColor, lyrics, onEditLyrics, onClose }) {
  const [text, setText] = useState(() => textoDesdeLetras(lyrics));

  useEffect(() => {
    // Si cambia la canción o llega la letra mientras el modal sigue abierto,
    // no editar el texto viejo.
    setText(textoDesdeLetras(lyrics));
  }, [lyrics]);

  const handleSave = () => {
    const lines = text.split("\n").filter((l) => l.trim());
    onEditLyrics(lines);
    onClose();
  };

  return (
    <FloatingModal
      title="Editar letras"
      icon={Ic.edit}
      accentColor={accentColor}
      onClose={onClose}
      width="540px"
    >
      <p
        style={{
          fontSize: "12px",
          color: "rgba(255,255,255,.45)",
          margin: "0 0 12px",
          lineHeight: "1.5",
        }}
      >
        Edita las letras directamente. Formato LRC soportado:{" "}
        <code
          style={{
            color: safeAccentText(accentColor),
            background: `${accentColor}15`,
            padding: "1px 5px",
            borderRadius: "4px",
            fontSize: "11px",
          }}
        >
          [mm:ss.xx]Texto
        </code>
      </p>
      <textarea
        value={text}
        onChange={(e) => setText(e.target.value)}
        style={{
          width: "100%",
          minHeight: "300px",
          // Sin contorno: mismo material que los botones (cristal, brillo
          // interior y sombra del player bar); el foco realza el cristal.
          background: GLASS.btn.background,
          border: "none",
          boxShadow: SHADOWS.closeBtn,
          borderRadius: "12px",
          padding: "14px",
          color: "rgba(255,255,255,.9)",
          fontSize: "13px",
          fontFamily: "'JetBrains Mono', monospace",
          lineHeight: "1.8",
          resize: "vertical",
          outline: "none",
          boxSizing: "border-box",
          transition: "background .2s",
        }}
        onFocus={(e) => {
          e.target.style.background = GLASS.btnHoverSoft.background;
        }}
        onBlur={(e) => {
          e.target.style.background = GLASS.btn.background;
        }}
        placeholder="[00:12.00] Primera línea&#10;[00:16.50] Segunda línea"
      />
      <div style={{ display: "flex", gap: "10px", marginTop: "14px" }}>
        <button
          onClick={handleSave}
          style={{
            flex: 1,
            padding: "12px",
            borderRadius: "12px",
            // Material del player bar (cristal + brillo interior + sombra),
            // sin contorno y sin halo glow.
            ...BAR_BTN_GLASS,
            color: safeAccentText(accentColor),
            fontWeight: "800",
            fontSize: "14px",
            fontFamily: FONT,
            cursor: "pointer",
            transition: "background .15s",
          }}
          onMouseEnter={(e) => {
            e.currentTarget.style.background = GLASS.btnHoverSoft.background;
          }}
          onMouseLeave={(e) => {
            e.currentTarget.style.background = GLASS.btn.background;
          }}
        >
          Guardar cambios
        </button>
        <button
          onClick={onClose}
          style={{
            flex: 1,
            padding: "12px",
            borderRadius: "12px",
            ...BAR_BTN_GLASS,
            color: "rgba(255,255,255,.6)",
            fontWeight: "600",
            fontSize: "14px",
            fontFamily: FONT,
            cursor: "pointer",
            transition: "background .15s",
          }}
          onMouseEnter={(e) => {
            e.currentTarget.style.background = GLASS.btnHoverSoft.background;
          }}
          onMouseLeave={(e) => {
            e.currentTarget.style.background = GLASS.btn.background;
          }}
        >
          Cancelar
        </button>
      </div>
    </FloatingModal>
  );
}

//  LyricsSettingsModal — Modal de configuración de letras
//  Secciones: búsqueda, fuente, edición, recarga, ajustes visuales.
function LyricsSettingsModal({
  accentColor,
  settings,
  updateSetting,
  onReload,
  song,
  source,
  lyrics,
  onSearch,
  onApplyResult,
  onEditLyrics,
  searchResults,
  searchLoading,
  onOpenSearch,
  onOpenSource,
  onOpenEdit,
}) {
  const FONT_SIZES = [
    { key: "small", label: "Pequeño", px: "30px" },
    { key: "medium", label: "Mediano", px: "36px" },
    { key: "large", label: "Grande", px: "44px" },
  ];
  const ALIGN_OPTIONS = [
    { key: "left", label: "Izq" },
    { key: "center", label: "Centro" },
  ];

  const [expandedSection, setExpandedSection] = useState(null);

  // Filas-botón de la hoja con el material del player bar (BAR_BTN_GLASS):
  // cristal, brillo interior y sombra, SIN contorno. Antes llevaban solo la
  // sombra suelta de SHADOWS.sepRow, que sin material se veía rara. El hover
  // solo realza el cristal.
  const rowCard = {
    borderRadius: "12px",
    ...BAR_BTN_GLASS,
    transition: "background .15s",
  };
  const rowCardIn = (e) => {
    e.currentTarget.style.background = GLASS.btnHoverSoft.background;
  };
  const rowCardOut = (e) => {
    e.currentTarget.style.background = GLASS.btn.background;
  };

  const rowStyle = {
    display: "flex",
    alignItems: "center",
    justifyContent: "space-between",
    padding: "10px 12px",
    marginBottom: "6px",
    ...rowCard,
  };

  const labelStyle = { fontSize: "12px", fontWeight: "700", color: "rgba(255,255,255,.8)" };
  const descStyle = {
    fontSize: "10px",
    fontWeight: "500",
    color: "rgba(255,255,255,.35)",
    marginTop: "1px",
  };

  const toggleStyle = (on) => ({
    width: "38px",
    height: "22px",
    borderRadius: "11px",
    border: "none",
    cursor: "pointer",
    background: on ? accentColor : "rgba(255,255,255,.15)",
    position: "relative",
    transition: "background .2s",
    flexShrink: 0,
  });

  const toggleKnob = (on) => ({
    width: "16px",
    height: "16px",
    borderRadius: "50%",
    // Pista encendida = acento: knob con fg derivado (nunca blanco fijo)
    background: on ? "var(--neon-fg)" : "#fff",
    position: "absolute",
    top: "3px",
    left: on ? "20px" : "3px",
    transition: "left .2s cubic-bezier(.16,1,.3,1)",
    boxShadow: "0 1px 3px rgba(0,0,0,.3)",
  });

  const sectionBtnStyle = {
    display: "flex",
    alignItems: "center",
    justifyContent: "space-between",
    padding: "9px 12px",
    marginBottom: "6px",
    cursor: "pointer",
    userSelect: "none",
    ...rowCard,
  };

  // Chips de las opciones (tamaño, alineación): el mismo material que el
  // resto de botones —sin contorno— y el estado activo por relleno del acento
  // (texto con el fg derivado, nunca blanco fijo).
  const chipStyle = (on) => ({
    padding: "4px 9px",
    borderRadius: "6px",
    border: "none",
    background: on ? accentColor : BAR_BTN_GLASS.background,
    color: on ? "var(--neon-fg)" : "rgba(255,255,255,.5)",
    fontWeight: on ? "800" : "600",
    fontSize: "10px",
    cursor: "pointer",
    fontFamily: FONT,
    boxShadow: BAR_BTN_GLASS.boxShadow,
    transition: "background .15s, color .15s",
  });

  return (
    <div
      style={{
        position: "absolute",
        top: "72px",
        right: "22px",
        zIndex: 100,
        width: "320px",
        maxHeight: "calc(100vh - 100px)",
        borderRadius: "16px",
        ...GLASS.sheet,
        // Sin base opaca: el contraste lo da el propio cristal (blur(40px))
        // sobre el karaoke, como en los modales — con la capa oscura encima
        // el desenfoque no se veía. Sin contorno tampoco (el cristal de hoja
        // trae un borde blanco de 1px): la jerarquía la dan el material y la
        // sombra (nada de aros, como en el player bar).
        background: "rgba(18,18,24,.92)",
        border: "none",
        boxShadow: "inset 0 1px 0 rgba(255,255,255,.10), 0 16px 40px rgba(0,0,0,.45)",
        padding: "14px 16px",
        animation: "sw-fade-slide-up .2s cubic-bezier(.16,1,.3,1) both",
        overflow: "hidden",
        display: "flex",
        flexDirection: "column",
      }}
      onClick={(e) => e.stopPropagation()}
    >
      {/* Header */}
      <div
        style={{
          display: "flex",
          alignItems: "center",
          justifyContent: "space-between",
          marginBottom: "4px",
          flexShrink: 0,
        }}
      >
        <span
          style={{
            fontSize: "14px",
            fontWeight: "800",
            color: safeAccentText(accentColor),
            letterSpacing: ".3px",
            textTransform: "uppercase",
          }}
        >
          Letras
        </span>
        {source && (
          <span
            style={{
              fontSize: "9px",
              fontWeight: "600",
              color: `${accentColor}aa`,
              background: `${accentColor}15`,
              padding: "2px 7px",
              borderRadius: "5px",
              border: `1px solid ${accentColor}22`,
              textTransform: "uppercase",
            }}
          >
            {source}
          </span>
        )}
      </div>

      {/* Scrollable content */}
      <div
        style={{
          overflowY: "auto",
          overflowX: "hidden",
          flex: 1,
          minHeight: 0,
        }}
      >
        {/* Buscar letras */}
        <div
          onClick={onOpenSearch}
          style={sectionBtnStyle}
          onMouseEnter={rowCardIn}
          onMouseLeave={rowCardOut}
        >
          <div style={{ display: "flex", alignItems: "center", gap: "8px" }}>
            <span style={{ color: safeAccentText(accentColor), display: "flex" }}>{Ic.search}</span>
            <span style={labelStyle}>Buscar letras</span>
          </div>
          <span style={{ fontSize: "10px", color: "rgba(255,255,255,.3)" }}>▶</span>
        </div>

        {/* Fuente de letras */}
        <div
          onClick={onOpenSource}
          style={sectionBtnStyle}
          onMouseEnter={rowCardIn}
          onMouseLeave={rowCardOut}
        >
          <div style={{ display: "flex", alignItems: "center", gap: "8px" }}>
            <span style={{ color: safeAccentText(accentColor), display: "flex" }}>{Ic.music}</span>
            <span style={labelStyle}>Fuente de letras</span>
          </div>
          <span style={{ fontSize: "10px", color: "rgba(255,255,255,.3)" }}>▶</span>
        </div>

        {/* Editar letras */}
        <div
          onClick={onOpenEdit}
          style={sectionBtnStyle}
          onMouseEnter={rowCardIn}
          onMouseLeave={rowCardOut}
        >
          <div style={{ display: "flex", alignItems: "center", gap: "8px" }}>
            <span style={{ color: safeAccentText(accentColor), display: "flex" }}>{Ic.edit}</span>
            <span style={labelStyle}>Editar letras</span>
          </div>
          <span style={{ fontSize: "10px", color: "rgba(255,255,255,.3)" }}>▶</span>
        </div>

        {/* Recargar */}
        <div
          onClick={onReload}
          style={{ ...sectionBtnStyle, justifyContent: "flex-start", gap: "8px" }}
          onMouseEnter={rowCardIn}
          onMouseLeave={rowCardOut}
        >
          <span style={{ color: safeAccentText(accentColor), display: "flex" }}>{Ic.reload}</span>
          <div>
            <div style={labelStyle}>Recargar letras</div>
            <div style={descStyle}>Re-buscar desde fuentes seleccionadas</div>
          </div>
        </div>

        {/* Apariencia */}
        <div
          onClick={() => setExpandedSection(expandedSection === "visual" ? null : "visual")}
          style={sectionBtnStyle}
          onMouseEnter={rowCardIn}
          onMouseLeave={rowCardOut}
        >
          <div style={{ display: "flex", alignItems: "center", gap: "8px" }}>
            <span style={{ color: safeAccentText(accentColor), display: "flex" }}>{Ic.gear}</span>
            <span style={labelStyle}>Apariencia</span>
          </div>
          <span
            style={{
              fontSize: "10px",
              color: "rgba(255,255,255,.3)",
              transition: "transform .2s",
              transform: expandedSection === "visual" ? "rotate(180deg)" : "rotate(0)",
            }}
          >
            ▾
          </span>
        </div>
        {expandedSection === "visual" && (
          <div style={{ padding: "4px 0 4px" }}>
            <div style={rowStyle}>
              <div>
                <div style={labelStyle}>Karaoke</div>
                <div style={descStyle}>Resaltado palabra por palabra</div>
              </div>
              <button
                onClick={() => updateSetting("lyricsAnimate", !settings.lyricsAnimate)}
                style={toggleStyle(settings.lyricsAnimate)}
              >
                <div style={toggleKnob(settings.lyricsAnimate)} />
              </button>
            </div>
            <div style={rowStyle}>
              <div>
                <div style={labelStyle}>Girar fondo</div>
                <div style={descStyle}>Rotación lenta de la foto difuminada</div>
              </div>
              <button
                onClick={() => updateSetting("lyricsRotateBg", !settings.lyricsRotateBg)}
                style={toggleStyle(settings.lyricsRotateBg)}
              >
                <div style={toggleKnob(settings.lyricsRotateBg)} />
              </button>
            </div>
            <div style={rowStyle}>
              <div>
                <div style={labelStyle}>Vídeo de fondo</div>
                <div style={descStyle}>Videoclip oficial en vez de la portada</div>
              </div>
              <button
                onClick={() => updateSetting("lyricsVideoBg", !settings.lyricsVideoBg)}
                style={toggleStyle(settings.lyricsVideoBg)}
              >
                <div style={toggleKnob(settings.lyricsVideoBg)} />
              </button>
            </div>
            <div style={rowStyle}>
              <div>
                <div style={labelStyle}>Letra visible</div>
                <div style={descStyle}>Oculta el texto y deja el fondo o el vídeo</div>
              </div>
              <button
                type="button"
                role="switch"
                aria-checked={settings.lyricsVisible !== false}
                aria-label="Letra visible"
                onClick={() => updateSetting("lyricsVisible", settings.lyricsVisible === false)}
                style={toggleStyle(settings.lyricsVisible !== false)}
              >
                <div style={toggleKnob(settings.lyricsVisible !== false)} />
              </button>
            </div>
            <div style={rowStyle}>
              <div>
                <div style={labelStyle}>Estilo</div>
                <div style={descStyle}>Lista o escenario Cine</div>
              </div>
              <div style={{ display: "flex", gap: "4px" }}>
                <button
                  type="button"
                  onClick={() => updateSetting("lyricsStyle", "list")}
                  style={chipStyle((settings.lyricsStyle || "list") === "list")}
                >
                  Lista
                </button>
                <button
                  type="button"
                  onClick={() => updateSetting("lyricsStyle", "cinema")}
                  style={chipStyle(settings.lyricsStyle === "cinema")}
                >
                  Cine
                </button>
              </div>
            </div>
            {settings.lyricsStyle === "cinema" && (
              <div style={rowStyle}>
                <div>
                  <div style={labelStyle}>Rebote al ritmo</div>
                  <div style={descStyle}>La línea activa rebota con el beat</div>
                </div>
                <button
                  type="button"
                  role="switch"
                  aria-checked={settings.lyricsCinemaBeat !== false}
                  aria-label="Rebote al ritmo"
                  onClick={() =>
                    updateSetting("lyricsCinemaBeat", settings.lyricsCinemaBeat === false)
                  }
                  style={toggleStyle(settings.lyricsCinemaBeat !== false)}
                >
                  <div style={toggleKnob(settings.lyricsCinemaBeat !== false)} />
                </button>
              </div>
            )}
            <div style={rowStyle}>
              <div>
                <div style={labelStyle}>Tamaño</div>
                <div style={descStyle}>
                  {FONT_SIZES.find((s) => s.key === settings.lyricsFontSize)?.px || "36px"}
                </div>
              </div>
              <div style={{ display: "flex", gap: "4px" }}>
                {FONT_SIZES.map((opt) => (
                  <button
                    key={opt.key}
                    onClick={() => updateSetting("lyricsFontSize", opt.key)}
                    style={chipStyle(settings.lyricsFontSize === opt.key)}
                  >
                    {opt.label}
                  </button>
                ))}
              </div>
            </div>
            <div style={rowStyle}>
              <div style={labelStyle}>Alineación</div>
              <div style={{ display: "flex", gap: "4px" }}>
                {ALIGN_OPTIONS.map((opt) => (
                  <button
                    key={opt.key}
                    onClick={() => updateSetting("lyricsTextPos", opt.key)}
                    style={chipStyle(settings.lyricsTextPos === opt.key)}
                  >
                    {opt.label}
                  </button>
                ))}
              </div>
            </div>
            <div style={{ ...rowStyle, boxShadow: "none" }}>
              <div>
                <div style={labelStyle}>Auto-scroll</div>
                <div style={descStyle}>Seguir la línea activa</div>
              </div>
              <button
                onClick={() =>
                  updateSetting("lyricsScrollResume", settings.lyricsScrollResume > 0 ? 0 : 3)
                }
                style={toggleStyle((settings.lyricsScrollResume ?? 3) > 0)}
              >
                <div style={toggleKnob((settings.lyricsScrollResume ?? 3) > 0)} />
              </button>
            </div>
          </div>
        )}
      </div>
    </div>
  );
}

//  LyricLine — Línea sincronizada memoizada.
//  Recibe props PRIMITIVAS + handlers estables, así React la salta cuando no
//  cambia. El reloj de letras solo re-renderiza cuando cambia la línea activa o
//  su palabra; el resto de la lista no se toca.
const LyricLine = React.memo(function LyricLine({
  index,
  text,
  time,
  isActive,
  isNearActive,
  lineDistance,
  activeWordIdx,
  lyricsFontSize,
  accentColor,
  animate,
  clickSeek,
  onLineClick,
  lineRefs,
  align,
}) {
  const basePx = parseFloat(lyricsFontSize) || 36;

  // Lente cilíndrico ligero: font-size + escala + opacidad (sin 3D compositing)
  //    Font-size: jerarquía de tamaño (afecta layout, sin overlap). Va
  //    CUANTIZADO en tres escalones —activa / vecina / resto—: con la curva
  //    continua, cada cambio de línea tocaba el font-size de ~7 líneas a la
  //    vez (re-layout y repintado de toda el área visible, el pico que sube
  //    la GPU). Con los escalones solo cambian ~4 y a 44px la diferencia
  //    con la curva anterior es de ~3px (d=2: 0.84 → 0.78).
  //    scaleX/scaleY: los extremos se comprimen → curvatura tipo tubo.
  //    opacity: las lejanas se atenúan como profundidad de campo.
  const sizeFactor = isActive ? 1.3 : lineDistance <= 1 ? 0.96 : 0.78;
  const lineFontPx = basePx * sizeFactor;
  const scaleX = isActive ? 1 : Math.max(0.6, 1 - 0.05 * lineDistance);
  const scaleY = isActive ? 1 : Math.max(0.85, 1 - 0.015 * lineDistance);

  // NO usar content-visibility en las líneas no activas: el scroll la
  // activa/desactiva y cada activación corrige contain-intrinsic-size, que
  // añade layout y repintado (medido: peor que montar todas).
  return (
    <div
      data-testid={`lyric-line-${index}`}
      ref={(el) => {
        lineRefs.current[index] = el;
      }}
      onClick={() => onLineClick(time)}
      style={{
        position: "relative",
        fontSize: `${lineFontPx.toFixed(1)}px`,
        fontWeight: isActive ? "900" : isNearActive ? "700" : "500",
        lineHeight: isActive ? "1.5" : "1.7",
        // Interpolar font-size re-forma los glifos y obliga a layout de toda
        // el área en cada cambio de línea; .3s lo deja en ~18 frames en vez
        // de ~40 y sigue viéndose continuo (`steps` daba tirones). `opacity`
        // y `transform` son de composición: no repintan.
        transition:
          "opacity .6s cubic-bezier(.25,.1,.25,1), font-size .3s cubic-bezier(.25,.1,.25,1), transform .65s cubic-bezier(.25,.1,.25,1)",
        transform: `scaleX(${scaleX}) scaleY(${scaleY})`,
        transformOrigin: align === "center" ? "center top" : "left top",
        cursor: clickSeek ? "pointer" : "default",
        padding: `${isActive ? 8 : 3}px 0`,
        opacity: isActive ? 1 : Math.max(0.15, 1 - 0.18 * lineDistance),
      }}
    >
      {/* Karaoke palabra por palabra (si lyricsAnimate está activo) */}
      {isActive && activeWordIdx >= 0 && animate ? (
        <span
          style={{
            position: "relative",
            zIndex: 1,
            whiteSpace: "pre-wrap",
            wordBreak: "break-word",
          }}
        >
          <KaraokeWords text={text} activeWordIdx={activeWordIdx} accentColor={accentColor} />
        </span>
      ) : (
        <span
          style={{
            position: "relative",
            zIndex: 1,
            transition: "color .35s ease",
            color: isActive ? "#ffffff" : COLORS.textSecondary,
            whiteSpace: "pre-wrap",
            wordBreak: "break-word",
          }}
        >
          {text || "\u00A0"}
        </span>
      )}
    </div>
  );
});

export function LyricsView({
  song,
  open,
  onClose,
  queue,
  queueIndex = -1,
  setQueueIndex = () => {},
  playSong,
  onSeek,
  progressRef,
  audioRef,
  accentColor = "#a78bfa",
  lyricsCacheRef,
  onRemoveFromQueue,
  onMoveInQueue,
  streamCacheRef,
  downloaded = false,
  isPlaying = true,
  topOffset = 32,
  chromeHidden = false,
  onChromeHoldChange,
}) {
  const { settings, updateSetting } = useSettings();
  const lyricsVisible = settings.lyricsVisible !== false;
  const cinemaStyle = settings.lyricsStyle === "cinema";
  const { visible, solidOn, sleeping, animOn, blurOn } = usePerformance();
  const [lyrics, setLyrics] = useState(null);
  const [loading, setLoading] = useState(false);
  const [source, setSource] = useState(null);
  const [currentLine, setCurrentLine] = useState(-1);
  const [autoScroll, setAutoScroll] = useState(() => Number(settings.lyricsScrollResume ?? 3) > 0);
  const scrollResume = Number(settings.lyricsScrollResume ?? 3);
  const autoScrollEnabled = Number.isFinite(scrollResume) && scrollResume > 0;
  const [isSynced, setIsSynced] = useState(false);
  const [panelOpen, setPanelOpen] = useState(false);
  const [showCinemaTitle, setShowCinemaTitle] = useState(false);
  const cinemaTitleCheckedRef = useRef("");

  const lyricsContainerRef = useRef(null);
  const [bgLoaded, setBgLoaded] = useState(false); // HD background loaded
  const [bgSrc, setBgSrc] = useState(""); // fuente real del fondo (directa o proxy)
  const [bgBlurUrl, setBgBlurUrl] = useState(""); // fondo pre-difuminado en canvas (1x por canción)
  const lineRefs = useRef({});
  const scrollTimerRef = useRef(null);
  const currentLineRef = useRef(-1);
  // Token por petición de letras: al cambiar de canción, la respuesta lenta
  // de la anterior no debe pisar `lyrics`/`isSynced` (podía dejar Cine vacío).
  const lyricsReqRef = useRef(0);
  const searchLyricsReqRef = useRef(0);
  // Auto-scroll latch: distingue el scroll PROGRAMÁTICO (scrollIntoView)
  //    del scroll MANUAL. Sin esto, el smooth scroll dispara onScroll y el
  //    auto-scroll se auto-cancela (seguimiento en "brincos" cada ~3s).
  const scrollLatchRef = useRef(0); // performance.now() del último scroll programático
  const lastScrolledLineRef = useRef(-1); // última línea centrada por auto-scroll
  const SCROLL_LATCH_MS = 800; // ventana en ms para ignorar el smooth scroll propio
  // Estado del reloj de letras (dirigido por eventos del <audio>)
  //    `wordIdx` lo escribe el reloj SOLO al cruzar de palabra; los mirrors
  //    en ref evitan setState redundantes en cada despertar.
  const [wordIdx, setWordIdx] = useState(-1);
  const wordIdxRef = useRef(-1); // último wordIdx escrito (mirror)
  const wordLineRef = useRef(-1); // línea a la que pertenece wordListRef
  const wordListRef = useRef(null); // palabras de esa línea (se recortan solo al cambiar)
  // Settings modal
  const [showLyricsSettings, setShowLyricsSettings] = useState(false);
  // ESC = «atrás» en la pantalla de letras: primero el popover de
  // configuración, después la propia pantalla. La pila de useEscClose
  // decide cuál está encima (y los modales internos, aún más).
  useEscClose(true, onClose);
  useEscClose(showLyricsSettings, () => setShowLyricsSettings(false));
  const [reloadCounter, setReloadCounter] = useState(0); // fuerza re-fetch
  // Código reportable del último fallo al traer la letra: sin esto, un error
  // de red se mostraba como "Letras no encontradas" (falso negativo).
  const [lyricsError, setLyricsError] = useState(null);
  const showCinemaStage =
    cinemaStyle &&
    !loading &&
    !lyricsError &&
    isSynced &&
    Array.isArray(lyrics) &&
    lyrics.length > 0;
  // La portada/cola arranca oculta en ambos modos (Lista y Cine) y se vuelve a
  // ocultar al cambiar de modo; el botón chevron de arriba la muestra/oculta.
  useEffect(() => {
    if (!open) return;
    setPanelOpen(false);
  }, [open, cinemaStyle]);
  // Ref (no dispara re-render): marca que el próximo fetch debe saltarse
  //    el cache. Evita el doble disparo que causaba resetear reloadCounter.
  const skipCacheRef = useRef(false);

  // Recargar la letra desde cero (botón del estado de error y del modal).
  const reloadLyrics = useCallback(() => {
    clearLyricsOverride(song?.videoId);
    clearStoredLyrics(song?.videoId);
    setReloadCounter((c) => c + 1);
    skipCacheRef.current = true;
  }, [song?.videoId]);

  // Vídeo de fondo (ajuste «Vídeo de fondo» en ⋮ → Apariencia)
  //    Al abrir la pantalla de letras, si el ajuste está encendido se
  //    pregunta al backend si el vídeo está preparado y, si no, se prepara en
  //    segundo plano siguiendo su progreso. Mientras no esté (o si la canción
  //    no tiene videoclip) el fondo sigue siendo la portada.
  const [videoState, setVideoState] = useState(VIDEO_PREP_INITIAL);
  // Canción a la que pertenece videoState: evita pintar el vídeo nuevo con
  // el estado READY/desfase de la canción anterior durante el primer render.
  const [videoSongId, setVideoSongId] = useState(null);
  const videoRef = useRef(null);
  // Ancho del panel de portada y cola (es un `width` fijo en el JSX de abajo):
  // el clip empieza justo donde acaba. Se mide al abrir y en cada cambio de
  // tamaño por si el panel deja de ser fijo, pero el respaldo es el propio
  // 380: así el clip nunca puede taparlo por quedarse sin medida.
  const [areaVideo, setAreaVideo] = useState(null); // { left }

  useLayoutEffect(() => {
    if (!open) return undefined;
    const medir = () => {
      const col = lyricsContainerRef.current;
      if (!col) return;
      const r = col.getBoundingClientRect();
      if (r.width <= 0 || r.height <= 0) return;
      const left = Math.round(r.left);
      setAreaVideo((prev) => (prev && prev.left === left ? prev : { left }));
    };
    medir();
    const observer = typeof ResizeObserver === "function" ? new ResizeObserver(medir) : null;
    observer?.observe(lyricsContainerRef.current);
    window.addEventListener("resize", medir);
    return () => {
      observer?.disconnect();
      window.removeEventListener("resize", medir);
    };
  }, [open, panelOpen]);

  const prepareEsRef = useRef(null);
  // Token por apertura/canción: invalida los callbacks del vídeo anterior.
  const videoReqRef = useRef(0);
  const videoBg = !!settings.lyricsVideoBg;
  // «Sin videoclip» es un estado terminal sin progreso: se avisa unos
  // segundos y el aviso se retira solo (no hay nada que reintentar).
  const [avisoSinVideo, setAvisoSinVideo] = useState(false);

  // Píldora compartida de los avisos del vídeo (progreso, sin clip y error)
  // — EL MISMO Liquid Glass del player bar (petición): translúcido y sin
  // contorno, con blur(12px) porque detrás pasa el videoclip en movimiento
  // (regla del cristal local con vídeo, docs/PERFORMANCE.md §1) y letras
  // blancas. Un velo algo mayor (.24) que el player: detrás hay vídeo
  // brillante y la píldora debe leerse siempre.
  const avisoVideoStyle = {
    position: "absolute",
    top: "20px",
    left: "50%",
    transform: "translateX(-50%)",
    zIndex: 10,
    display: "flex",
    alignItems: "center",
    gap: "8px",
    padding: "7px 14px",
    borderRadius: RADIUS.pill,
    background: "rgba(10,10,18,.24)",
    border: "none",
    backdropFilter: "blur(12px)",
    WebkitBackdropFilter: "blur(12px)",
    color: "#ffffff",
    ...TYPOGRAPHY.caption,
    fontWeight: 700,
  };

  // Engancharse al SSE de progreso de una preparación ya lanzada. Sirve tanto
  // después del POST como al reabrir Letras: si el backend ya está
  // descargando/muxando, no se repite la petición (el límite es 30/min).
  const seguirProgreso = useCallback(
    (token) => {
      const videoId = song?.videoId;
      if (!videoId) return;
      const vigente = () => videoReqRef.current === token;
      let es;
      try {
        es = new EventSource(`${api.base}/video/progress/${videoId}`);
      } catch {
        setVideoState({ status: VIDEO_PREP.ERROR, progress: 0, error: "sse" });
        return;
      }
      prepareEsRef.current?.close();
      prepareEsRef.current = es;
      let framesInvalidos = 0;
      es.onmessage = (e) => {
        if (!vigente()) {
          es.close();
          return;
        }
        let data;
        try {
          data = JSON.parse(e.data);
          framesInvalidos = 0;
        } catch {
          framesInvalidos += 1;
          if (framesInvalidos >= 5) {
            es.close();
            setVideoState({ status: VIDEO_PREP.ERROR, progress: 0, error: "sse" });
          }
          return; // frame no-JSON: seguir esperando el progreso
        }
        const next = normalizePrepareFrame(data);
        setVideoState(next);
        if (next.status !== VIDEO_PREP.PREPARING) es.close();
      };
      es.onerror = () => {
        es.close();
        if (vigente()) {
          setVideoState({ status: VIDEO_PREP.ERROR, progress: 0, error: "sse" });
        }
      };
    },
    [song?.videoId],
  );

  // Pedir la preparación (descarga + mux) y seguir su progreso por SSE.
  const prepareVideo = useCallback(
    (token) => {
      const videoId = song?.videoId;
      if (!videoId) return;
      const vigente = () => videoReqRef.current === token;
      setVideoState({ status: VIDEO_PREP.PREPARING, progress: 0, error: null });
      api
        .post(`/video/prepare/${videoId}?max_alto=${altoPantalla()}`)
        .then(() => {
          if (vigente()) seguirProgreso(token);
        })
        .catch((err) => {
          if (!vigente()) return;
          // 429 puede ser «ya hay una preparación en marcha» o el límite de
          // peticiones: consultar el estado real antes de abrir el SSE.
          if (err?.status === 429) {
            api
              .get(`/video/status/${videoId}?max_alto=${altoPantalla()}`)
              .then((data) => {
                if (!vigente()) return;
                const next = normalizeStatus(data);
                if (next.status === VIDEO_PREP.PREPARING || next.status === VIDEO_PREP.READY) {
                  setVideoState(next);
                  if (next.status === VIDEO_PREP.PREPARING) seguirProgreso(token);
                } else {
                  setVideoState({ status: VIDEO_PREP.ERROR, progress: 0, error: "request" });
                }
              })
              .catch(() => {
                if (vigente()) {
                  setVideoState({ status: VIDEO_PREP.ERROR, progress: 0, error: "request" });
                }
              });
            return;
          }
          setVideoState({ status: VIDEO_PREP.ERROR, progress: 0, error: "request" });
        });
    },
    [song?.videoId, seguirProgreso],
  );

  // El aviso «sin videoclip» se muestra al entrar y se va solo: el fondo
  // sigue siendo la portada y no hay nada que reintentar.
  useEffect(() => {
    if (!videoBg || videoState.status !== VIDEO_PREP.NO_VIDEO) {
      setAvisoSinVideo(false);
      return undefined;
    }
    setAvisoSinVideo(true);
    const t = setTimeout(() => setAvisoSinVideo(false), 5000);
    return () => clearTimeout(t);
  }, [videoBg, videoState.status]);

  // Reintento tras un error (descarga fallida, SSE caído o vídeo ilegible).
  const reintentarVideo = useCallback(() => {
    prepareVideo(videoReqRef.current);
  }, [prepareVideo]);

  useEffect(() => {
    const token = ++videoReqRef.current;
    prepareEsRef.current?.close();
    prepareEsRef.current = null;
    if (!open || !videoBg || !song?.videoId) {
      setVideoSongId(null);
      setVideoState(VIDEO_PREP_INITIAL);
      return;
    }
    setVideoSongId(song.videoId);
    setVideoState(VIDEO_PREP_INITIAL);
    api
      .get(`/video/status/${song.videoId}?max_alto=${altoPantalla()}`)
      .then((data) => {
        if (videoReqRef.current !== token) return;
        const next = normalizeStatus(data);
        setVideoState(next);
        // Sin preparar: se lanza solo (el ajuste ya está encendido). Si ya
        // está en marcha, solo se sigue el progreso sin repetir el POST.
        if (next.status === VIDEO_PREP.IDLE) prepareVideo(token);
        else if (next.status === VIDEO_PREP.PREPARING) seguirProgreso(token);
      })
      .catch(() => {
        // Fallo de red transitorio: mostrar error con reintento en vez de
        // dejar la portada muda para siempre.
        if (videoReqRef.current === token) {
          setVideoState({ ...VIDEO_PREP_INITIAL, status: VIDEO_PREP.ERROR, error: "status" });
        }
      });
  }, [open, videoBg, song?.videoId, prepareVideo, seguirProgreso]);

  // Al desmontar: cerrar el SSE y descartar los callbacks pendientes.
  useEffect(
    () => () => {
      videoReqRef.current += 1;
      prepareEsRef.current?.close();
    },
    [],
  );

  // `true` mientras un overlay a pantalla completa tapa las letras: el vídeo
  // se pausa (deja de decodificar) y el karaoke se detiene mientras tanto.
  const overlayOpen = useOverlayActive();

  // El `<audio>` es el transporte y el reloj de referencia; el vídeo lo sigue
  // y va siempre mudo. Solo se comparan los dos relojes, por eventos: un rAF
  // encadenado pedía fotograma con el clip parado o la ventana oculta.
  useEffect(() => {
    if (!open || sleeping || solidOn || !isVideoReady(videoState)) return undefined;
    const video = videoRef.current;
    const audio = audioRef?.current;
    if (!video) return undefined;
    // El `<audio>` real avisa por eventos (en los tests el ref es parcial).
    const conEventos = typeof audio?.addEventListener === "function";
    // `play()` del audio deja `paused=false` mientras todavía carga; si el
    // vídeo arrancase ahí, al empezar el sonido habría que retrocederlo. Solo
    // se considera que el audio "va" tras `playing` (o si ya va avanzado de
    // una apertura a mitad de canción).
    let audioStarted = false;

    // Un paso del plan: pausar si no se ve; si no, seguir al audio.
    const aplicar = () => {
      const oculto = !visible || overlayOpen;
      // Se lee del ref y no del elemento capturado: al acabar un fundido
      // cruzado los dos `<audio>` intercambian papeles (`usePlayer`).
      const a = audioRef?.current;
      const enMarcha =
        Boolean(a && !a.paused && !a.seeking && a.readyState >= 2) &&
        (audioStarted || (Number.isFinite(a.currentTime) && a.currentTime > 0.05));
      // Con la ventana oculta o un modal encima el vídeo no se ve: se pausa y
      // deja de decodificar (ahorro real); al volver, el mismo plan lo
      // reanuda y re-sincroniza con el audio.
      const plan =
        oculto || !enMarcha
          ? { play: false, seekTo: null }
          : planVideoSync({
              audioTime: a?.currentTime,
              videoTime: video.currentTime,
              audioPaused: false,
              videoEnded: video.ended,
              videoDuration: video.duration,
              desfase: videoState.desfase ?? 0,
            });
      // PRIMERO la posición y después play/pausa. Al revés, el clip arranca
      // en 0, el seek posterior lo pausa/reinicia y se veía como un reinicio
      // al reabrir Letras o al adelantar la canción. Si ya está en ese punto
      // (p. ej. desfase negativo esperando en 0) no se repite el seek en cada
      // timeupdate.
      if (plan.seekTo !== null) {
        const yaAhi =
          Number.isFinite(video.currentTime) && Math.abs(video.currentTime - plan.seekTo) <= 0.01;
        if (!yaAhi) video.currentTime = plan.seekTo;
      }
      if (plan.play) {
        if (video.paused) {
          // jsdom no implementa play(): devuelve undefined. La guarda evita
          // romper nada; en el WebView real devuelve una promesa.
          const p = video.play();
          if (p && typeof p.catch === "function") p.catch(() => {});
        }
      } else if (!video.paused) {
        video.pause();
      }
    };

    // El audio manda el ritmo; el vídeo avisa de su propio estado.
    const eventosAudio = [
      "timeupdate",
      "seeked",
      "seeking",
      "play",
      "playing",
      "pause",
      "waiting",
      "stalled",
      "canplay",
      "canplaythrough",
      "loadeddata",
      "loadstart",
      "emptied",
      "ratechange",
      "loadedmetadata",
      "durationchange",
      "ended",
    ];
    // `loadedmetadata` ya va en eventosVideo: un único listener por evento.
    const eventosVideo = ["play", "playing", "pause", "ended", "loadedmetadata", "seeked"];
    const onAudio = (e) => {
      const a = audioRef?.current;
      if (!a) return;
      if (e.type === "playing" || (e.type === "timeupdate" && !a.paused && a.currentTime > 0.05)) {
        audioStarted = true;
      } else if (
        ["pause", "waiting", "stalled", "seeking", "loadstart", "emptied", "ended"].includes(e.type)
      ) {
        audioStarted = false;
      }
      aplicar();
    };
    if (conEventos) eventosAudio.forEach((ev) => audio.addEventListener(ev, onAudio));
    eventosVideo.forEach((ev) => video.addEventListener(ev, aplicar));
    aplicar();
    return () => {
      if (conEventos) eventosAudio.forEach((ev) => audio.removeEventListener(ev, onAudio));
      eventosVideo.forEach((ev) => video.removeEventListener(ev, aplicar));
    };
    // `sleeping` y `solidOn` deciden si el <video> llega a montarse: al
    // despertar del sueño profundo el elemento se remonta y este efecto debe
    // volver a engancharse para reanudarlo (si no, quedaba en pausa en 0).
    // `song?.videoId` reengancha los listeners si el audio cambia de nodo.
  }, [
    open,
    videoState,
    audioRef,
    visible,
    overlayOpen,
    showCinemaStage,
    sleeping,
    solidOn,
    song?.videoId,
  ]);

  // Búsqueda de letras
  const [searchResults, setSearchResults] = useState(null);
  const [searchLoading, setSearchLoading] = useState(false);
  const [openSearchModal, setOpenSearchModal] = useState(false);
  const [openSourceModal, setOpenSourceModal] = useState(false);
  const [openEditModal, setOpenEditModal] = useState(false);

  // Con un modal de Letras abierto el chrome (player bar + botones de arriba)
  // no debe desvanecerse; al cerrarlo se reanuda el temporizador de 3 s.
  const lyricsModalOpen = showLyricsSettings || openSearchModal || openSourceModal || openEditModal;
  useEffect(() => {
    onChromeHoldChange?.(lyricsModalOpen);
  }, [lyricsModalOpen, onChromeHoldChange]);
  useEffect(() => () => onChromeHoldChange?.(false), [onChromeHoldChange]);

  const handleSearchLyrics = useCallback((title, artist, sources) => {
    const req = ++searchLyricsReqRef.current;
    setSearchLoading(true);
    setSearchResults(null);
    api
      .get(
        `/lyrics/search?title=${encodeURIComponent(title)}&artist=${encodeURIComponent(artist)}&sources=${encodeURIComponent(sources)}`,
      )
      .then((data) => {
        if (req !== searchLyricsReqRef.current) return;
        setSearchResults(data?.results || []);
      })
      .catch(() => {
        if (req !== searchLyricsReqRef.current) return;
        setSearchResults([]);
      })
      .finally(() => {
        if (req === searchLyricsReqRef.current) setSearchLoading(false);
      });
  }, []);

  // Al cambiar de canción o cerrar Letras: sin respuestas de búsqueda viejas.
  useEffect(
    () => () => {
      searchLyricsReqRef.current += 1;
    },
    [],
  );

  useEffect(() => {
    searchLyricsReqRef.current += 1;
    setSearchResults(null);
    setSearchLoading(false);
  }, [song?.videoId]);

  const handleApplySearchResult = useCallback(
    (result) => {
      if (result?.text) {
        const lines = result.text.split("\n").filter((l) => l.trim());
        // Persistir la elección en localStorage: el overlay se DESMONTA al
        //    cerrar letras, así que sin esto la letra buscada se perdía y al
        //    reabrir volvía la original (cache/API).
        setLyricsOverride(song?.videoId, { lines, source: result.source || "unknown" });
        // Una búsqueda/edición manual invalida cualquier fetch automático en
        // vuelo: su respuesta tardía no puede pisar la letra elegida.
        lyricsReqRef.current += 1;
        skipCacheRef.current = false;
        setLoading(false);
        setLyricsError(null);
        const hasTimeTags = lines.some((l) => /\[\d{1,2}:\d{2}(?:\.\d{1,3})?\]/.test(l));
        if (hasTimeTags) {
          const parsed = parseLrc(lines);
          if (parsed.length > 0) {
            setLyrics(parsed);
            setIsSynced(true);
          } else {
            setLyrics(lines);
            setIsSynced(false);
          }
        } else {
          setLyrics(lines);
          setIsSynced(false);
        }
        setSource(result.source || "unknown");
        setSearchResults(null);
      }
    },
    [song?.videoId],
  );

  const handleEditLyrics = useCallback(
    (lines) => {
      if (lines && lines.length > 0) {
        // Igual que la búsqueda: la edición también vive en localStorage,
        // si no se perdía al cerrar la pantalla de letras.
        setLyricsOverride(song?.videoId, { lines, source: "editado" });
        lyricsReqRef.current += 1;
        skipCacheRef.current = false;
        setLoading(false);
        setLyricsError(null);
        const hasTimeTags = lines.some((l) => /\[\d{1,2}:\d{2}(?:\.\d{1,3})?\]/.test(l));
        if (hasTimeTags) {
          const parsed = parseLrc(lines);
          if (parsed.length > 0) {
            setLyrics(parsed);
            setIsSynced(true);
          } else {
            setLyrics(lines);
            setIsSynced(false);
          }
        } else {
          setLyrics(lines);
          setIsSynced(false);
        }
        setSource("editado");
      }
    },
    [song?.videoId],
  );

  // ── Helper compartido: procesar datos de letras (usado por cache y API) ─
  const processLyricsData = useCallback((data) => {
    if (data?.lyrics && Array.isArray(data.lyrics) && data.lyrics.length > 0) {
      const hasTimeTags = data.lyrics.some((l) => /\[\d{1,2}:\d{2}(?:\.\d{1,3})?\]/.test(l));
      if (hasTimeTags) {
        const parsed = parseLrc(data.lyrics);
        if (parsed.length > 0) {
          setLyrics(parsed);
          setIsSynced(true);
        } else {
          setLyrics(data.lyrics);
          setIsSynced(false);
        }
      } else {
        setLyrics(data.lyrics);
        setIsSynced(false);
      }
      setSource(data.source || "unknown");
    } else {
      setLyrics([]);
      setIsSynced(false);
      setSource(null);
    }
  }, []);

  // Fetch lyrics when song changes (con pre-cache)
  //    reloadCounter se incrementa al presionar "Recargar" en el modal
  //    de configuración, forzando un re-fetch incluso si el cache existe.

  useEffect(() => {
    if (!open || !song?.videoId) return undefined;
    const token = ++lyricsReqRef.current;
    const vigente = () => lyricsReqRef.current === token;
    // Consumir el flag de recarga al arrancar el efecto: si la petición se
    // cancela al cambiar de canción, la siguiente no hereda el «forzar».
    const forzar = skipCacheRef.current;
    skipCacheRef.current = false;
    setLyrics(null);
    setLyricsError(null);
    setSource(null);
    setLoading(true);
    setCurrentLine(-1);
    currentLineRef.current = -1;
    setIsSynced(false);
    setWordIdx(-1);
    wordIdxRef.current = -1;
    wordLineRef.current = -1;
    wordListRef.current = null;
    lineRefs.current = {};
    lastScrolledLineRef.current = -1;
    scrollLatchRef.current = 0;

    // La vista se REINICIA al cambiar de canción: el contenedor es el
    //    mismo (sin key) y mantiene el scrollTop de la anterior, así que la
    //    nueva letra arrancaba a media altura o abajo en vez del inicio.
    if (lyricsContainerRef.current) {
      lyricsContainerRef.current.scrollTop = 0;
    }

    const videoId = song.videoId;
    const title = song.title || "";
    const artist = song.artist || "";

    // Letra elegida por el usuario (Buscar/Editar letras) — persistida en
    //    localStorage por videoId, sobrevive al desmontar el overlay. Solo la
    //    salta una recarga forzada ("Recargar letras" la limpia aparte).
    if (!forzar) {
      const override = getLyricsOverride(videoId);
      if (override) {
        processLyricsData({ lyrics: override.lines, source: override.source });
        setLoading(false);
        return;
      }
    }

    // Verificar cache primero (pre-cargado por usePlayer) — SOLO si no es reload forzado
    const cached = lyricsCacheRef?.current?.[videoId];
    if (cached?.lyrics && !forzar) {
      processLyricsData(cached);
      setLoading(false);
      return; // Usó cache, no necesita fetch
    }

    // Persistida en localStorage (sobrevive a recargas/reinicios): sin ella,
    // abrir la app sin internet dejaba la pantalla de letras vacía aunque
    // la canción se hubiera escuchado antes con conexión.
    if (!forzar) {
      const stored = getStoredLyrics(videoId);
      if (stored) {
        if (lyricsCacheRef?.current) lyricsCacheRef.current[videoId] = stored;
        processLyricsData(stored);
        setLoading(false);
        return;
      }
    }

    // No hay cache (o reload forzado), fetch normal
    api
      .get(
        `/lyrics/${videoId}?title=${encodeURIComponent(title)}&artist=${encodeURIComponent(artist)}`,
      )
      .then((data) => {
        // La respuesta puede llegar después de cambiar de canción o de una
        // recarga más reciente: no debe pisar ni la UI ni la caché.
        if (!vigente()) return;
        // Reflejar en el cache lo que se mostró: sin esto, "Recargar letras"
        //    dejaba la pantalla con la letra fresca pero al reabrir volvía la
        //    vieja que seguía cacheada.
        if (Array.isArray(data?.lyrics) && data.lyrics.length > 0) {
          if (lyricsCacheRef?.current) lyricsCacheRef.current[videoId] = data;
          // …y persistirla: la próxima apertura sin internet la sirve ya.
          storeLyrics(videoId, data);
        }
        processLyricsData(data);
      })
      .catch((err) => {
        // Fallo real (red/servidor): se marca con su código para que no se
        // confunda con "la canción no tiene letra".
        if (!vigente()) return;
        setLyricsError(err?.code || codeFromReason(err?.message));
        setLyrics([]);
      })
      .finally(() => {
        if (!vigente()) return;
        setLoading(false);
      });

    return () => {
      // Si la petición sigue viva al desmontar/cambiar de canción, se ignora.
      lyricsReqRef.current += 1;
    };
  }, [
    open,
    song?.videoId,
    song?.title,
    song?.artist,
    processLyricsData,
    lyricsCacheRef,
    reloadCounter,
  ]);

  // `overlayOpen` está declarado arriba, junto al sincronizador del vídeo:
  // el reloj de karaoke de abajo se detiene mientras haya un overlay.

  // Reloj de letras: despierta SOLO cuando cambia el resaltado. Los eventos del
  // `<audio>` re-sincronizan y un `setTimeout` apunta al próximo cambio, así
  // que entre despertar y despertar no se pide ni un fotograma; `progressRef`
  // sigue siendo el reloj de respaldo.

  useEffect(() => {
    // Con un overlay a pantalla completa montado (modal "Buscar letras",
    // Ajustes…) las letras quedan DETRÁS del scrim: los setState de línea y
    // palabra solo repintan un fondo invisible. El reloj se detiene entero y,
    // al cerrar el overlay, este efecto se re-programa, resetea wordLineRef y
    // recalcula desde audio.currentTime (mismo patrón que `visible`).
    if (!open || !isSynced || !visible || overlayOpen || !lyricsVisible) return undefined;
    if (!Array.isArray(lyrics) || lyrics.length === 0) return undefined;
    wordLineRef.current = -1; // las letras pueden haber cambiado (reload)
    let timerId = 0;

    const audio = audioRef?.current;
    // El `<audio>` REAL avisa por eventos; si el ref no trae uno de verdad
    // (tests, ref con forma parcial) se cae al sondeo lento de abajo.
    const conEventos = typeof audio?.addEventListener === "function";

    // Se lee SIEMPRE del ref (no del elemento capturado): al acabar un fundido
    // cruzado los dos `<audio>` de la app intercambian papeles
    // (`usePlayer`: `audioRef.current = nextAudio`), así que el reloj tiene que
    // seguir al que suena ahora.
    const readTime = () => {
      const t = audioRef?.current?.currentTime;
      if (typeof t === "number" && !Number.isNaN(t)) return t;
      return typeof progressRef?.current === "number" ? progressRef.current : 0;
    };

    // Aplica el estado de karaoke para `t` y devuelve el instante (reloj del
    // audio) del PRÓXIMO cambio de resaltado, o `null` si no hay ninguno.
    const apply = (t) => {
      // Línea activa: búsqueda binaria (~8 comparaciones)
      let lo = 0,
        hi = lyrics.length - 1,
        idx = -1;
      while (lo <= hi) {
        const mid = (lo + hi) >> 1;
        if (t >= lyrics[mid].time) {
          idx = mid;
          lo = mid + 1;
        } else {
          hi = mid - 1;
        }
      }
      if (idx !== currentLineRef.current) {
        currentLineRef.current = idx;
        setCurrentLine(idx);
      }
      if (idx < 0) return null; // antes de la primera línea no cambia nada

      // Palabra activa (cambia ~1-6 veces por segundo)
      if (wordLineRef.current !== idx) {
        wordLineRef.current = idx;
        wordListRef.current = lyrics[idx].text.split(/\s+/).filter((x) => x.length > 0);
      }
      const words = wordListRef.current;
      const lineStart = lyrics[idx].time;
      const lineEnd = idx < lyrics.length - 1 ? lyrics[idx + 1].time : lineStart + 5;
      const lineDuration = Math.max(lineEnd - lineStart, 0.5);
      if (!words || words.length === 0) {
        if (wordIdxRef.current !== -1) {
          wordIdxRef.current = -1;
          setWordIdx(-1);
        }
        return lineEnd;
      }
      const progressInLine = Math.min(Math.max((t - lineStart) / lineDuration, 0), 1);
      // Resaltado proporcional a CARACTERES (no uniforme por palabra):
      //    el karaoke avanza según la longitud real de cada palabra.
      const totalChars = words.reduce((s, x) => s + x.length, 0) || 1;
      const targetChars = progressInLine * totalChars;
      let acc = 0;
      let w = words.length - 1;
      let nextAt = lineEnd; // al acabar la línea cambia la LÍNEA activa
      for (let wi = 0; wi < words.length; wi++) {
        acc += words[wi].length;
        if (targetChars < acc) {
          w = wi;
          // Instante exacto en que el resaltado pasa a la palabra siguiente.
          nextAt = lineStart + (acc / totalChars) * lineDuration;
          break;
        }
      }
      if (w !== wordIdxRef.current) {
        wordIdxRef.current = w;
        setWordIdx(w);
      }
      return Math.min(nextAt, lineEnd);
    };

    // El `<audio>` es el reloj de la app: sus eventos marcan cada cambio real
    // (avance, búsqueda, pausa) y `timeupdate` (~4 Hz con la canción en
    // marcha) corrige cualquier deriva.
    const eventos = [
      "timeupdate",
      "seeked",
      "seeking",
      "play",
      "playing",
      "pause",
      "ended",
      "ratechange",
      "loadedmetadata",
      "durationchange",
    ];
    let enganchado = null;
    const engancha = (el) => eventos.forEach((ev) => el.addEventListener(ev, step));
    const suelta = (el) => eventos.forEach((ev) => el.removeEventListener(ev, step));

    // Un paso del reloj: aplica y programa el despertar siguiente.
    const step = () => {
      // Si los `<audio>` han intercambiado papeles (crossfade), el reloj se
      // pasa al que suena ahora antes de leer.
      const el = conEventos ? audioRef?.current : null;
      if (el !== enganchado) {
        if (enganchado) suelta(enganchado);
        if (el) engancha(el);
        enganchado = el;
      }
      const t = readTime();
      if (typeof t !== "number" || Number.isNaN(t)) return;
      const nextAt = apply(t);
      clearTimeout(timerId);
      timerId = 0;
      // Sin `<audio>` (tests, entornos sin elemento de audio) el avance no
      // tiene quien lo avise: de eso se encarga el sondeo de respaldo de
      // abajo, aquí no se programa nada.
      if (nextAt === null || !el) return;
      // Con el medio parado no se programa NADA (el audio no avanza): sus
      // eventos (`play`, `seeked`, `timeupdate`) reanudan el reloj. Cada
      // despertar RELEE el reloj, así que un parón de datos (`waiting`) no
      // adelanta el resaltado: recalcula y vuelve a programar.
      if (el.paused || el.ended) return;
      // 20 ms de colchón: no se encadenan despertares en el mismo instante.
      const ms = Math.max((nextAt - t) * 1000, 0) + 20;
      timerId = setTimeout(step, ms);
    };

    if (!conEventos) {
      // Respaldo sin `<audio>`: sondeo lento (el reloj no puede quedarse
      // quieto). En la app real SIEMPRE hay elemento de audio.
      const pollId = setInterval(step, 250);
      step();
      return () => {
        clearTimeout(timerId);
        clearInterval(pollId);
      };
    }

    engancha(audio);
    enganchado = audio;
    step();

    return () => {
      clearTimeout(timerId);
      suelta(enganchado);
      enganchado = null;
    };
  }, [open, isSynced, visible, overlayOpen, lyrics, progressRef, audioRef, lyricsVisible]);

  const readPlaybackTime = useCallback(() => {
    // progressRef lo resetea playSong al instante al cambiar de canción; el
    // <audio> puede seguir un instante con el currentTime de la anterior.
    const progressTime = progressRef?.current;
    if (typeof progressTime === "number" && Number.isFinite(progressTime)) return progressTime;
    const audioTime = audioRef?.current?.currentTime;
    if (typeof audioTime === "number" && Number.isFinite(audioTime)) return audioTime;
    return 0;
  }, [audioRef, progressRef]);

  // Un título por canción/sesión. Se consume al entrar: si la reproducción
  // ya va avanzada no se muestra, y un seek posterior tampoco lo reabre.
  useEffect(() => {
    setShowCinemaTitle(false);
    cinemaTitleCheckedRef.current = "";
  }, [open, song?.videoId]);

  useEffect(() => {
    if (!cinemaStyle || !open || !showCinemaStage) {
      setShowCinemaTitle(false);
      // Si el escenario se desmontó antes de consumir el título (cambio de
      // canción/carga), al volver a montarse debe reevaluarse, no quedarse
      // pendiente ni reproducirse tarde.
      if (!showCinemaStage) cinemaTitleCheckedRef.current = "";
      return;
    }
    const titleKey = String(song?.videoId || "");
    if (!titleKey || cinemaTitleCheckedRef.current === titleKey) return;
    const playbackTime = readPlaybackTime();
    cinemaTitleCheckedRef.current = titleKey;
    if (playbackTime <= 3) setShowCinemaTitle(true);
  }, [open, cinemaStyle, showCinemaStage, song?.videoId, readPlaybackTime]);

  const handleCinemaTitleDone = useCallback(() => setShowCinemaTitle(false), []);

  // Auto-scroll to current synced line

  useEffect(() => {
    setAutoScroll(autoScrollEnabled);
    if (autoScrollEnabled) lastScrolledLineRef.current = -1;
  }, [autoScrollEnabled, song?.videoId]);

  useEffect(() => {
    if (!isSynced || !Array.isArray(lyrics) || lyrics.length === 0) return;
    if (!autoScrollEnabled) {
      lastScrolledLineRef.current = -1;
      return;
    }
    if (!lyricsVisible) {
      // Con la letra oculta no hay nada que centrar. Se invalida la última
      // línea para que al volver a mostrarla se recolte en la activa.
      lastScrolledLineRef.current = -1;
      return;
    }
    if (!autoScroll || currentLine < 0 || !lyricsContainerRef.current) return;
    if (currentLine === lastScrolledLineRef.current) return;

    const el = lineRefs.current[currentLine];
    if (!el) return;
    // Solo hacer scroll cuando cambia la línea activa (no cada frame):
    //    evita "saltos" constantes y micro-jitter del smooth scroll.
    // Se marca después de comprobar que el nodo existe (en Cine no hay líneas
    // de lista; marcarlo antes impedía recentrar al volver a la lista).
    lastScrolledLineRef.current = currentLine;

    // Banda central 30–70%: mientras la línea activa siga dentro, NO hay
    // scroll. Medido 03/10 (sonda K, pareado al mismo punto de la canción):
    // el glide en cada cambio de línea aportaba ~9 pts a cada pico (sin
    // scroll 24–34 vs control 33–44) — el reposicionado continuo era puro
    // repintado. Al salir de la banda, glide suave al centro (se conserva
    // el look centrado). Sin rectángulos medibles (jsdom, altura 0) →
    // centrar siempre, como antes.
    const cont = lyricsContainerRef.current;
    const r = el.getBoundingClientRect();
    const c = cont.getBoundingClientRect();
    if (c.height > 0) {
      const top = r.top - c.top;
      const bottom = r.bottom - c.top;
      if (top >= c.height * 0.3 && bottom <= c.height * 0.7) return;
    }
    scrollLatchRef.current = performance.now();
    el.scrollIntoView({ behavior: "smooth", block: "center" });
  }, [currentLine, lyrics, isSynced, autoScroll, autoScrollEnabled, lyricsVisible]);

  useEffect(() => {
    // Al entrar/salir de Cine las líneas de la lista se desmontan/montan.
    lastScrolledLineRef.current = -1;
  }, [showCinemaStage]);

  // Reset scroll timer when user scrolls manually

  const handleManualScroll = useCallback(() => {
    if (!isSynced) return;
    // Ignorar scrolls disparados por nuestro propio scrollIntoView
    //    (la animación smooth dispara onScroll de forma continua).
    if (performance.now() - scrollLatchRef.current < SCROLL_LATCH_MS) return;
    setAutoScroll(false);
    clearTimeout(scrollTimerRef.current);
    const delayMs = Number(settings.lyricsScrollResume ?? 3) * 1000;
    if (!Number.isFinite(delayMs) || delayMs <= 0) return; // auto-scroll off
    scrollTimerRef.current = setTimeout(() => {
      // Al reanudar, re-centrar en la línea activa actual
      lastScrolledLineRef.current = -1;
      setAutoScroll(true);
    }, delayMs);
  }, [isSynced, settings.lyricsScrollResume]);

  useEffect(() => {
    return () => {
      clearTimeout(scrollTimerRef.current);
      // Cancelar swipe animation si el componente se desmonta durante la animación
      if (swipeCleanupRef.current) {
        swipeCleanupRef.current.cancelled = true;
        if (swipeCleanupRef.current.timer) clearTimeout(swipeCleanupRef.current.timer);
        if (swipeCleanupRef.current.rafId) cancelAnimationFrame(swipeCleanupRef.current.rafId);
      }
      // Restaurar selección de texto si el componente se desmonta durante un swipe activo
      document.body.style.userSelect = "";
      document.body.style.webkitUserSelect = "";
    };
  }, []);

  // Click on line to seek

  const handleLineClick = useCallback(
    (time) => {
      if (!settings.lyricsClickSeek) return;
      // Pintado optimista: el reloj de letras relee audio.currentTime en
      //    cuanto llega `seeked` (o progressRef si el audio aún no existe).
      if (progressRef && typeof time === "number") progressRef.current = time;
      if (onSeek && typeof time === "number") {
        onSeek(time);
      } else if (song && playSong) {
        playSong(song, time);
      }
    },
    [settings.lyricsClickSeek, onSeek, playSong, song, progressRef],
  );

  // Thumbnail para fondo — usar la más grande disponible para blur HD
  //    Referencia cruda como dep: estable mientras la canción no cambie (un
  //    `? : []` aquí recrearía el array en cada render y anularía el memo).
  const thumbs = song?.thumbnails;
  // useMemo: LyricsView re-renderiza con cada cambio de línea/palabra del
  // karaoke — el sort no debe repetirse en esas pasadas.
  const sortedThumbs = useMemo(() => {
    const list = Array.isArray(thumbs) ? thumbs : [];
    return list.length ? [...list].sort((a, b) => (b.width || 0) - (a.width || 0)) : [];
  }, [thumbs]);
  // Identidad estable para dnd-kit: solo cambia al reordenar la cola, no en
  // cada re-render del karaoke.
  const queueIds = useMemo(() => queue.map((s) => s.videoId), [queue]);
  // bgThumb: la MÁS GRANDE — es la fuente del pre-difuminado en canvas
  const bgThumb = sortedThumbs.length > 0 ? sortedThumbs[0]?.url : song?.thumbnail || "";
  // Fuente de la capa: pre-difuminado del canvas o, si falló (CORS), la
  // imagen grande con el filtro CSS de siempre (fallback con coste de GPU)
  const bgLayerSrc = bgBlurUrl || bgSrc;

  // Pre-cargar la imagen de fondo para evitar latencia
  //    Estrategia optimizada: proxy primero (ya pre-cachado en usePlayer),
  //    luego URL directa como fallback. El browser cache hace que sea
  //    instantáneo si la imagen ya fue precargada.
  //    El proxy manda Access-Control-Allow-Origin: * → con crossOrigin el
  //    canvas queda limpio y se pre-difumina UNA VEZ por canción; la capa
  //    CSS se queda sin `filter` (medido: la cadena en CSS costaba ~1.8%
  //    GPU en Letras re-ejecutándose en cada repintado).
  useEffect(() => {
    setBgLoaded(false);
    setBgSrc("");
    setBgBlurUrl("");
    if (!open || !bgThumb) return;
    let cancelled = false;
    let idleId = null;
    let fallbackTimer = null;
    const proxyUrl = `${api.base}/thumbnail-proxy?url=${encodeURIComponent(bgThumb)}`;

    const succeed = (url) => {
      if (cancelled) return;
      setBgSrc(url);
      setBgLoaded(true);
      // El pre-difuminado en canvas (drawImage con filtros + toDataURL sobre
      // 960-1440 px) cuesta 30-100 ms sincronos: dentro del onload caia en el
      // episodio de apertura de Letras y dominaba el jank medido (picos de
      // 77-101 ms de longtask al abrir). Se difiere al primer idle para que el
      // primer paint de la vista pase limpio; mientras tanto la capa usa el
      // fallback de filtro CSS (ya se ve difuminado) → el swap es invisible.
      const run = async () => {
        if (cancelled) return;
        // preblurToDataUrl es async: dibuja en OffscreenCanvas y codifica con
        // convertToBlob FUERA del hilo principal (la codificación es el 99%
        // del coste: medido 147 ms síncronos a 1280² → hueco máximo de 18 ms
        // con convertToBlob → sin longtask en la apertura de Letras).
        // Se descarga por fetch (blob → bitmap): un `<img crossOrigin>` del
        // proxy falla si el proxy falla una vez y entonces el respaldo directo
        // deja el canvas contaminado → la capa se quedaba con el `filter:
        // blur(12px)` de respaldo en cada repintado (70% de iGPU medido).
        // El blob es del mismo origen y nunca contamina.
        for (const url of [proxyUrl, bgThumb]) {
          if (cancelled) return;
          const blurred = await preblurUrlToDataUrl(url);
          if (cancelled) return;
          if (blurred) {
            setBgBlurUrl(blurred);
            return;
          }
        }
      };
      if (typeof window.requestIdleCallback === "function") {
        idleId = window.requestIdleCallback(run, { timeout: 1500 });
      } else {
        fallbackTimer = setTimeout(run, 120); // jsdom/tests: sin requestIdleCallback
      }
    };
    const fail = () => {
      if (!cancelled) setBgLoaded(true);
    };

    // Primer paint: la imagen en sí. Da igual que venga del proxy o del CDN
    // (pintar no necesita CORS); el difuminado ya no depende de esta carga.
    const imgProxy = new Image();
    imgProxy.crossOrigin = "anonymous";
    imgProxy.onload = () => succeed(proxyUrl);
    imgProxy.onerror = () => {
      if (cancelled) return;
      // Respaldo directo: pinta igual (el canvas del pre-blur va por blob).
      const imgDirect = new Image();
      imgDirect.onload = () => succeed(bgThumb);
      imgDirect.onerror = fail;
      imgDirect.src = bgThumb;
    };
    imgProxy.src = proxyUrl;
    return () => {
      cancelled = true;
      if (idleId !== null && typeof window.cancelIdleCallback === "function") {
        window.cancelIdleCallback(idleId);
      }
      if (fallbackTimer !== null) clearTimeout(fallbackTimer);
    };
  }, [open, bgThumb]);

  // Edit Mode: Lock/Unlock toggle para drag & drop + swipe-to-delete
  const [editMode, setEditMode] = useState(false);

  // ── dnd-kit sensors (solo pointer para desktop, touch se maneja igual) ─
  const sensors = useSensors(
    useSensor(DragHandleSensor, {
      activationConstraint: { distance: 6 },
    }),
    useSensor(TouchSensor, {
      activationConstraint: { delay: 150, tolerance: 8 },
    }),
  );

  // Drag & Drop end handler
  const handleDragEnd = useCallback(
    (event) => {
      const { active, over } = event;
      if (!over || active.id === over.id) return;
      {
        const oldIndex = queue.findIndex((s) => s.videoId === active.id);
        const newIndex = queue.findIndex((s) => s.videoId === over.id);
        if (oldIndex !== -1 && newIndex !== -1) {
          onMoveInQueue?.(oldIndex, newIndex);
        }
      }
    },
    [queue, onMoveInQueue],
  );

  // Swipe-to-delete (pointer events) — con React state
  //    Usamos React state (swipeData) en vez de DOM mutations para:
  //    1. Evitar conflictos con dnd-kit (ambos usan pointer events)
  //    2. React reconcilia el style inline -> sin overwrites entre sistemas
  //    3. El swipe transform va en .sortable-content (padre de SortableQueueItem)
  //       y dnd-kit transform va en SortableQueueItem (hijo) — no hay conflicto
  const [swipeData, setSwipeData] = useState({ index: -1, delta: 0, exiting: false });
  const swipeCleanupRef = useRef(null); // cleanup de rAF/setTimeout en unmount
  const queueRef = useRef(queue);
  queueRef.current = queue;

  // Constantes de swipe: límites MUCHO más ajustados
  const SWIPE_MAX_NO_RESIST = 80; // Hasta aquí sin resistencia
  const SWIPE_MAX_DISPLAY = 140; // Tope asintótico absoluto (nunca se supera)
  const SWIPE_EXIT_THRESHOLD = 70; // Mínimo para considerar "eliminar"

  const handleSwipePointerDown = useCallback(
    (e, index) => {
      if (!editMode) return;
      if (e.target.closest(".sw-drag-handle")) return;

      // Prevenir selección de texto durante el swipe
      document.body.style.userSelect = "none";
      document.body.style.webkitUserSelect = "none";

      const row = e.currentTarget;
      const startX = e.clientX;
      const cancionSw = queueRef.current?.[index]?.videoId || null;
      row.setPointerCapture(e.pointerId);

      const bg = row.parentElement?.querySelector(".swipe-bg");
      let lastDelta = 0;

      const onMove = (me) => {
        // Prevenir selección de texto en las letras durante el swipe
        me.preventDefault();

        const rawDelta = Math.max(0, me.clientX - startX);
        // Resistencia asintótica MUCHO más agresiva (rubber-band):
        //    - Hasta SWIPE_MAX_NO_RESIST: sin resistencia
        //    - Después: se acerca a SWIPE_MAX_DISPLAY con exponencial agresiva
        //    El denominador pequeño (30) hace que la resistencia se sienta INMEDIATA
        const delta =
          rawDelta < SWIPE_MAX_NO_RESIST
            ? rawDelta
            : SWIPE_MAX_NO_RESIST +
              (SWIPE_MAX_DISPLAY - SWIPE_MAX_NO_RESIST) *
                (1 - Math.exp(-(rawDelta - SWIPE_MAX_NO_RESIST) / 30));
        lastDelta = delta;
        // Actualizar React state para que reconcilie el style del .sortable-content
        setSwipeData({ index, delta, exiting: false });
        if (bg) {
          bg.style.opacity = Math.min(1, delta / 80);
          bg.style.pointerEvents = delta > 40 ? "auto" : "none";
        }
      };

      const onUp = (ue) => {
        // Restaurar selección de texto
        document.body.style.userSelect = "";
        document.body.style.webkitUserSelect = "";

        try {
          if (!row.hasPointerCapture || row.hasPointerCapture(ue.pointerId)) {
            row.releasePointerCapture(ue.pointerId);
          }
        } catch {
          // La captura ya se perdió (pointercancel): no abortar el cleanup.
        }
        row.removeEventListener("pointermove", onMove);
        row.removeEventListener("pointerup", onUp);
        row.removeEventListener("pointercancel", onUp);

        if (bg) {
          bg.style.transition = "opacity .15s";
          bg.style.opacity = 0;
          bg.style.pointerEvents = "none";
        }

        const isExit = lastDelta > SWIPE_EXIT_THRESHOLD;
        const exitTarget = Math.min(lastDelta + 40, SWIPE_MAX_DISPLAY);
        // 3-step transition via React state (no DOM mutations):
        //    1. Activar TRANSITION en el style (pero mantener el mismo transform)
        //    2. Siguiente frame: cambiar el delta (0 para snap, 400 para exit)
        //       CSS transition anima el cambio suavemente
        //    3. Después de la animación: resetear swipeData
        setSwipeData({
          index,
          delta: lastDelta,
          exiting: false,
          snapBack: !isExit,
        });
        const rafId = requestAnimationFrame(() => {
          if (swipeCleanupRef.current?.cancelled) return;
          setSwipeData({
            index,
            delta: isExit ? exitTarget : 0,
            exiting: isExit,
            snapBack: !isExit,
          });
          const delay = isExit ? 380 : 220;
          swipeCleanupRef.current = {
            cancelled: false,
            timer: setTimeout(() => {
              if (swipeCleanupRef.current?.cancelled) return;
              if (isExit) {
                // Borrar por canción, no por índice: la cola pudo reordenarse
                // durante los 380 ms de animación.
                const liveIdx = cancionSw
                  ? queueRef.current.findIndex((s) => s?.videoId === cancionSw)
                  : -1;
                if (liveIdx >= 0) onRemoveFromQueue?.(liveIdx);
              }
              // Reset completo
              setSwipeData({ index: -1, delta: 0, exiting: false });
            }, delay),
          };
        });
        swipeCleanupRef.current = { cancelled: false, rafId, timer: null };
      };

      row.addEventListener("pointermove", onMove);
      row.addEventListener("pointerup", onUp);
      row.addEventListener("pointercancel", onUp);
    },
    [editMode, onRemoveFromQueue],
  );

  const fontSizeMap = { small: "30px", medium: "36px", large: "44px" };
  const lyricsFontSize = fontSizeMap[settings.lyricsFontSize] || "36px";
  const textAlign = settings.lyricsTextPos === "center" ? "center" : "left";
  const panelHidden = !panelOpen;
  const defaultVideoLeft = panelOpen ? 380 : 0;
  const cinemaLite = !animOn || !blurOn || solidOn;
  // El vídeo ocupa la capa 1 (en vez de la portada) cuando está listo y su
  // estado pertenece a la canción actual (sin el desfase de la anterior).
  const videoActivo =
    videoSongId === song?.videoId && !solidOn && !sleeping && isVideoReady(videoState);
  // Rebote de Cine: solo con Cine visible, animación activa y el ajuste
  // encendido. El análisis es local (Web Audio), sin red.
  const cinemaBeatOn =
    showCinemaStage &&
    isPlaying &&
    lyricsVisible &&
    settings.lyricsCinemaBeat !== false &&
    settings.lyricsAnimate !== false &&
    !cinemaLite &&
    !sleeping &&
    visible &&
    !overlayOpen;
  const { pulse: cinemaBeatPulse, strength: cinemaBeatStrength } = useBeatPulse({
    audioRef,
    enabled: cinemaBeatOn,
    videoId: song?.videoId || "",
    downloaded,
  });

  // Cristal local de los botones de arriba, que sí flotan sobre el clip (están
  // dentro del área de letras). El panel de portada y cola ya no lleva: queda
  // fuera del área del vídeo. Ver `videoActivo` y `encaje`.
  const videoGlass = videoActivo;

  // Estilo glass compartido para botones superiores
  const btnGlass = {
    width: "44px",
    height: "44px",
    borderRadius: "50%",
    border: `1px solid ${COLORS.borderLight}`,
    background: "rgba(255,255,255,.08)",
    color: COLORS.settingsIcon,
    cursor: "pointer",
    display: "flex",
    alignItems: "center",
    justifyContent: "center",
    transition: "background .16s ease, color .16s ease",
    // Sin vídeo de fondo NO lleva backdrop-filter: el botón flota sobre la
    // portada difuminada, que es estática — medición GPU, dentro del 1.80% de
    // blur que costaban los backdrop. Con el vídeo de fondo sí hay movimiento
    // real que difuminar: el botón pasa a ser una hoja de cristal del sistema
    // (GLASS.close usa blur(6px)). En modo Rendimiento lo apaga
    // `perf-blur-off`/`perf-solid` por el selector [style*="backdrop-filter"].
    ...(videoGlass && {
      backdropFilter: "blur(6px)",
      WebkitBackdropFilter: "blur(6px)",
    }),
  };

  // El vídeo vive siempre en la capa de fondo (fuera del escenario Cine):
  // meterlo dentro del grupo aislado lo ocultaba y congelaba su composición.
  // En Cine el escenario usa `has-video` para no aislar/tapar el clip.
  const videoElement = React.useMemo(() => {
    if (!videoActivo) return null;
    return (
      <video
        ref={videoRef}
        data-testid="lyrics-video"
        src={videoFileUrl(api.base, song?.videoId)}
        muted
        playsInline
        preload="auto"
        onError={() =>
          setVideoState({ ...VIDEO_PREP_INITIAL, status: VIDEO_PREP.ERROR, error: "file" })
        }
        style={{
          position: "absolute",
          top: 0,
          // Un `<video>` es un elemento REEMPLAZADO: con `top/bottom/left/
          // right` no se estira —toma su tamaño intrínseco y deja hueco hasta
          // el borde—. Por eso el ancho y el alto van explícitos: así la caja
          // es el área de letras y «cover» llena los dos ejes.
          left: `${areaVideo?.left ?? defaultVideoLeft}px`,
          width: `calc(100% - ${areaVideo?.left ?? defaultVideoLeft}px)`,
          height: "100%",
          objectFit: "cover",
          objectPosition: "center",
          contain: "paint",
        }}
      />
    );
  }, [videoActivo, song?.videoId, areaVideo?.left, defaultVideoLeft]);

  if (!open || !song) return null;

  return (
    <div
      style={{
        position: "fixed",
        inset: 0,
        top: `${topOffset}px`,
        zIndex: 200,
        display: "flex",
        fontFamily: FONT,
        color: COLORS.textPrimary,
        animation: "sw-fade-slide-up .25s cubic-bezier(.16,1,.3,1) both",
      }}
    >
      {/* Fondo: portada con blur extremo (100px) + saturación, gradiente oscuro,
          gradiente del color extraído y textura de noise. */}
      <div
        style={{
          position: "absolute",
          inset: 0,
          zIndex: -1,
          overflow: "hidden",
          background: "#08080c",
        }}
      >
        <div
          style={{
            position: "absolute",
            inset: 0,
            background: "#08080c",
            opacity: 1,
          }}
        />

        {/* Capa 1: Fondo pre-difuminado en canvas (sin filter en CSS) */}
        {/* app-sleep (≥15 s con la ventana oculta): se DESMONTA la capa →
            la textura 150vmax se libera (era el mayor consumidor de GPU:
            abrir Letras +341MB / cerrar −191MB medidos). Al volver a verse
            se remonta con la misma src → repaint inmediato, sin recarga. */}
        {/* Capa 1: el vídeo de fondo cuando está listo; si no (o si la canción
            no tiene videoclip) la portada difuminada de siempre.
            El clip vive SOLO en el área de letras: el panel de portada y cola
            no cuenta, y ahí se ve el fondo de la pantalla.
            En Cine el vídeo se monta dentro del escenario (ver más abajo);
            aquí solo va en Lista, para no duplicarlo. */}
        {videoElement}

        {!solidOn && bgThumb && !sleeping && !videoActivo && (
          <div
            data-testid="lyrics-bg"
            className="ow-lyrics-bg-fade"
            style={{
              position: "absolute",
              // «Girar el fondo» (lyricsRotateBg): capa cuadrada centrada
              // con lado = diagonal del viewport — el lado mínimo que
              // cubre el rectángulo en TODOS los ángulos es √(w²+h²)
              // (basta la esquina más lejana: max |x·cosθ+y·senθ| = r);
              // ×1.02 de margen por redondeo. Sin la opción: 110% + scale.
              ...(settings.lyricsRotateBg
                ? {
                    // hypot() (CSS Values 4, Chrome 111+) calcula la
                    // diagonal en vivo con el resize. Antes era 150vmax
                    // (2880² a 1920×1079) = −39% de píxeles por paso:
                    // 720@diagonal 38,9% vs 720@150vmax 44,1% vs el
                    // 360@150vmax 40,4% que se envió la mañana del
                    // 03/10 (sistema 82–87%, mismas condiciones).
                    width: "calc(hypot(100vw, 100vh) * 1.02)",
                    height: "calc(hypot(100vw, 100vh) * 1.02)",
                    left: "50%",
                    top: "50%",
                    transform: "translate(-50%, -50%)",
                    animation: "sw-bg-spin 90s linear infinite",
                    // steps(720, jump-none): 0,5° cada 125 ms — 8 pasos/s;
                    // jump-none cierra en 360°=0° → bucle seamless. La
                    // rotación continua costaba +14–37 pts de GPU; el
                    // steps(360) (1°/250 ms) ahorraba ~9 pts PERO se
                    // VEÍA en pausas («se mira que avanza en pausas»,
                    // 03/10) → se revierte a 720, aceptado visualmente
                    // desde la mañana. La capa diagonal devuelve esos
                    // ~5 pts sin tocar la suavidad.
                    animationTimingFunction: "steps(720, jump-none)",
                  }
                : // Sin giro no hace falta el margen del 110%: ese scale(1.1)
                  // solo existe para que no asome el borde de la capa al
                  // rotarla. Quitarlo deja el mismo recorte `cover` (la
                  // textura va difuminada) y ahorra ~21% de píxeles en la
                  // superficie más grande de la vista.
                  { inset: 0 }),
              backgroundImage: bgLoaded && bgLayerSrc ? `url(${bgLayerSrc})` : "none",
              backgroundSize: "cover",
              backgroundPosition: "center",
              // Filtro CSS solo como fallback si el pre-difuminado falló
              // (canvas contaminado por CORS, o proxy de miniaturas bloqueado
              // por el CSP: `img-src` no permitía 127.0.0.1:8765 hasta
              // 2026-10-03 — la app instalada mandaba SIEMPRE este filtro;
              // en el A/B pareado el filtro a 4 pasos/s no movió la aguja,
              // pero el flujo diseñado es la cadena aplicada una vez en
              // canvas, con textura pre-difuminada más ligera). En el flujo
              // normal la capa pinta sin `filter`.
              filter:
                bgLoaded && bgSrc && !bgBlurUrl
                  ? "blur(12px) saturate(1.2) brightness(0.7)"
                  : undefined,
              opacity: bgLoaded ? 1 : 0,
              transition: "opacity .3s cubic-bezier(.16,1,.3,1)",
              contain: "paint",
              // SIN capa propia (`will-change`). Con el `filter` de respaldo
              // fuera de la ecuación, promocionar el fondo ya no evita ningún
              // desenfoque: solo añade una textura de pantalla completa que el
              // compositor vuelve a MEZCLAR en cada fotograma. A 1920×1047 son
              // ~8 MB por capa y fotograma; con el texto del karaoke animándose
              // encima, quitar capas ahorra más ancho de banda que el repintado
              // por teselas que evita (el fondo se vuelve a dibujar solo en las
              // teselas sucias del texto, ~0,5 Mpx). Ver §9.7.
            }}
          />
        )}

        <div
          data-testid="lyrics-dim"
          style={{
            position: "absolute",
            inset: 0,
            // Cine ya aplica su grade/viñeta encima del clip: el velo general
            // se rebaja para que el vídeo se vea.
            background: videoActivo
              ? showCinemaStage
                ? "rgba(5,5,10,.34)"
                : "rgba(5,5,10,.58)"
              : "rgba(5,5,10,.76)",
          }}
        />
      </div>

      {/* Botón de portada: esquina contraria, arriba de la portada. */}
      <div
        data-testid="lyrics-panel-toggle-wrap"
        aria-hidden={chromeHidden || undefined}
        inert={chromeHidden ? "" : undefined}
        style={{
          position: "absolute",
          top: "18px",
          left: "22px",
          zIndex: 10,
          opacity: chromeHidden ? 0 : 1,
          pointerEvents: chromeHidden ? "none" : "auto",
          transition: "opacity .25s cubic-bezier(.16,1,.3,1)",
        }}
      >
        <CollapseToggleButton
          testId="lyrics-panel-toggle"
          onClick={() => setPanelOpen((value) => !value)}
          title={panelOpen ? "Ocultar portada" : "Mostrar portada"}
          ariaLabel={panelOpen ? "Ocultar portada" : "Mostrar portada"}
          expanded={panelOpen}
          direction={panelOpen ? "left" : "right"}
        />
      </div>

      {/* Botones superiores: ojo + configuración + cerrar */}
      <div
        data-testid="lyrics-top-controls"
        aria-hidden={chromeHidden || undefined}
        inert={chromeHidden ? "" : undefined}
        style={{
          position: "absolute",
          top: "18px",
          right: "22px",
          zIndex: 10,
          display: "flex",
          alignItems: "center",
          gap: "10px",
          opacity: chromeHidden ? 0 : 1,
          pointerEvents: chromeHidden ? "none" : "auto",
          transition: "opacity .25s cubic-bezier(.16,1,.3,1)",
        }}
      >
        {/* Ojo — oculta/muestra la letra sin abrir el modal */}
        <button
          onClick={() => updateSetting("lyricsVisible", !lyricsVisible)}
          title={lyricsVisible ? "Ocultar letra" : "Mostrar letra"}
          aria-label={lyricsVisible ? "Ocultar letra" : "Mostrar letra"}
          aria-pressed={!lyricsVisible}
          data-testid="lyrics-visible-toggle"
          style={btnGlass}
          onMouseEnter={(e) => {
            e.currentTarget.style.background = `color-mix(in srgb, ${accentColor} 22%, transparent)`;
            e.currentTarget.style.color = COLORS.textPrimary;
          }}
          onMouseLeave={(e) => {
            e.currentTarget.style.background = "rgba(255,255,255,.08)";
            e.currentTarget.style.color = COLORS.settingsIcon;
          }}
        >
          {lyricsVisible ? Ic.eyeSlash(18) : Ic.eye(18)}
        </button>
        {/* 3-dots — abre/cierra modal de configuración de letras */}
        <button
          onClick={() => setShowLyricsSettings((v) => !v)}
          title="Configuración de letras"
          style={btnGlass}
          onMouseEnter={(e) => {
            e.currentTarget.style.background = `color-mix(in srgb, ${accentColor} 22%, transparent)`;
            e.currentTarget.style.color = COLORS.textPrimary;
          }}
          onMouseLeave={(e) => {
            e.currentTarget.style.background = "rgba(255,255,255,.08)";
            e.currentTarget.style.color = COLORS.settingsIcon;
          }}
        >
          {Ic.dots}
        </button>
        {/* Cerrar */}
        <button
          onClick={onClose}
          title="Cerrar letras"
          style={btnGlass}
          onMouseEnter={(e) => {
            e.currentTarget.style.background = `color-mix(in srgb, ${accentColor} 22%, transparent)`;
            e.currentTarget.style.color = COLORS.textPrimary;
          }}
          onMouseLeave={(e) => {
            e.currentTarget.style.background = "rgba(255,255,255,.08)";
            e.currentTarget.style.color = COLORS.settingsIcon;
          }}
        >
          {Ic.close}
        </button>
      </div>

      {/* ── Avisos de la preparación del vídeo de fondo: progreso, «sin
              videoclip» y error con reintento. Sin ellos, los estados
              finales dejaban la portada sin explicación y el aviso de
              progreso parecía desaparecer de la nada. ──────────────────── */}
      {videoBg && videoState.status === VIDEO_PREP.PREPARING && (
        <div data-testid="lyrics-video-progress" style={avisoVideoStyle}>
          <span
            style={{
              width: "7px",
              height: "7px",
              borderRadius: "50%",
              background: "rgba(255,255,255,.9)",
            }}
          />
          Preparando el vídeo… {Math.round(videoState.progress)}%
        </div>
      )}

      {videoBg && videoState.status === VIDEO_PREP.NO_VIDEO && avisoSinVideo && (
        <div data-testid="lyrics-video-sin-clip" style={avisoVideoStyle}>
          <span
            style={{
              width: "7px",
              height: "7px",
              borderRadius: "50%",
              background: "rgba(255,255,255,.9)",
            }}
          />
          Esta canción no tiene videoclip
        </div>
      )}

      {videoBg && videoState.status === VIDEO_PREP.ERROR && (
        <div data-testid="lyrics-video-error" style={avisoVideoStyle}>
          <span
            style={{
              width: "7px",
              height: "7px",
              borderRadius: "50%",
              background: "rgba(255,255,255,.9)",
            }}
          />
          No se pudo preparar el vídeo
          <button
            type="button"
            data-testid="lyrics-video-retry"
            onClick={reintentarVideo}
            style={{
              ...TYPOGRAPHY.caption,
              fontWeight: 700,
              color: "#ffffff",
              background: "rgba(255,255,255,.12)",
              border: "none",
              borderRadius: RADIUS.pill,
              padding: "2px 10px",
              cursor: "pointer",
            }}
          >
            Reintentar
          </button>
        </div>
      )}

      {/* Modal de configuración de letras */}
      {showLyricsSettings && (
        <LyricsSettingsModal
          accentColor={accentColor}
          settings={settings}
          updateSetting={updateSetting}
          onReload={() => {
            // Recargar = volver a la fuente automática: descarta la letra
            // elegida/buscada por el usuario para esta canción.
            reloadLyrics();
            setShowLyricsSettings(false);
          }}
          song={song}
          source={source}
          lyrics={lyrics}
          onSearch={handleSearchLyrics}
          onApplyResult={handleApplySearchResult}
          onEditLyrics={handleEditLyrics}
          searchResults={searchResults}
          searchLoading={searchLoading}
          onOpenSearch={() => setOpenSearchModal(true)}
          onOpenSource={() => setOpenSourceModal(true)}
          onOpenEdit={() => setOpenEditModal(true)}
        />
      )}

      {openSearchModal && (
        <SearchLyricsModal
          accentColor={accentColor}
          song={song}
          settings={settings}
          onSearch={handleSearchLyrics}
          onApplyResult={handleApplySearchResult}
          searchResults={searchResults}
          searchLoading={searchLoading}
          onClose={() => setOpenSearchModal(false)}
        />
      )}
      {openSourceModal && (
        <SourceModal
          accentColor={accentColor}
          settings={settings}
          updateSetting={updateSetting}
          onClose={() => setOpenSourceModal(false)}
        />
      )}
      {openEditModal && (
        <EditLyricsModal
          key={song?.videoId || "sin-cancion"}
          accentColor={accentColor}
          lyrics={lyrics}
          onEditLyrics={handleEditLyrics}
          onClose={() => setOpenEditModal(false)}
        />
      )}

      {/* Panel izquierdo: portada grande, cola y relacionadas.
          Retracción idéntica a la barra lateral de Inicio: el contenedor
          recorta su width y el núcleo interior (380px fijos) se desliza y
          atenúa, sin aplastar el contenido. */}
      <div
        data-testid="lyrics-panel"
        aria-hidden={panelHidden || undefined}
        inert={panelHidden ? "" : undefined}
        style={{
          width: panelOpen ? "380px" : "0px",
          flexShrink: 0,
          display: "flex",
          overflow: "hidden",
          zIndex: 1,
          background: "rgba(12,12,16,.72)",
          transition: "width .28s cubic-bezier(.16,1,.3,1)",
        }}
      >
        <div
          data-testid="lyrics-panel-core"
          style={{
            width: "380px",
            minWidth: "380px",
            height: "100%",
            display: "flex",
            flexDirection: "column",
            padding: "30px 28px 20px",
            gap: "20px",
            borderRight: `1px solid ${COLORS.borderSubtle}`,
            transform: panelOpen ? "translateX(0)" : "translateX(-16px)",
            opacity: panelOpen ? 1 : 0,
            visibility: panelOpen ? "visible" : "hidden",
            transition:
              "transform .28s cubic-bezier(.16,1,.3,1), " +
              "opacity .18s cubic-bezier(.16,1,.3,1), " +
              "visibility .28s linear",
          }}
        >
          {/* Album art — CUADRADO completo */}
          <div
            style={{
              width: "100%",
              aspectRatio: "1",
              borderRadius: RADIUS.default,
              overflow: "hidden",
              background: COLORS.surfaceCoverBg,
              border: `1px solid ${COLORS.borderSubtle}`,
              flexShrink: 0,
              maxHeight: "340px",
            }}
          >
            <MusicCover
              thumbnails={song.thumbnails}
              src={song.thumbnail}
              displaySize={380}
              alt=""
              style={{ width: "100%", height: "100%" }}
            />
          </div>

          {/* Song info */}
          <div style={{ minWidth: 0 }}>
            <div
              style={{
                ...TYPOGRAPHY.h2,
                overflow: "hidden",
                textOverflow: "ellipsis",
                whiteSpace: "nowrap",
                color: COLORS.textPrimary,
              }}
            >
              {song.title}
            </div>
            <div
              style={{
                fontSize: "15px",
                color: safeAccentText(accentColor),
                fontWeight: "700",
                marginTop: "4px",
                overflow: "hidden",
                textOverflow: "ellipsis",
                whiteSpace: "nowrap",
              }}
            >
              {song.artist}
            </div>
          </div>

          {/* Queue — con Lock/Unlock toggle y soporte Drag & Drop */}
          <div style={{ flex: 1, overflow: "hidden", display: "flex", flexDirection: "column" }}>
            {/* Header de la cola con botón candado */}
            <div
              style={{
                display: "flex",
                alignItems: "center",
                justifyContent: "space-between",
                marginBottom: "12px",
              }}
            >
              <span
                style={{
                  fontSize: "16px",
                  fontWeight: "800",
                  color: `${accentColor}dd`,
                  letterSpacing: ".5px",
                  textTransform: "uppercase",
                }}
              >
                Cola
              </span>
              <button
                onClick={() => setEditMode((v) => !v)}
                title={editMode ? "Bloquear edición" : "Desbloquear edición"}
                style={{
                  width: "32px",
                  height: "32px",
                  borderRadius: "8px",
                  // Material del player bar, sin contorno: el candado bloqueado
                  // es cristal y desbloqueado (editMode) tinte del acento.
                  ...BAR_BTN_GLASS,
                  background: editMode ? `${mutedAccent(accentColor)}30` : BAR_BTN_GLASS.background,
                  color: safeAccentText(accentColor),
                  cursor: "pointer",
                  display: "flex",
                  alignItems: "center",
                  justifyContent: "center",
                  fontSize: "16px",
                  transition:
                    "background .2s cubic-bezier(.16,1,.3,1), color .2s cubic-bezier(.16,1,.3,1), " +
                    "transform .2s cubic-bezier(.16,1,.3,1)",
                }}
                onMouseEnter={(e) => {
                  e.currentTarget.style.background = `${mutedAccent(accentColor)}30`;
                  e.currentTarget.style.color = safeAccentText(accentColor);
                  e.currentTarget.style.transform = "scale(1.1)";
                }}
                onMouseLeave={(e) => {
                  e.currentTarget.style.background = editMode
                    ? `${mutedAccent(accentColor)}30`
                    : BAR_BTN_GLASS.background;
                  e.currentTarget.style.color = safeAccentText(accentColor);
                  e.currentTarget.style.transform = "scale(1)";
                }}
              >
                {editMode ? Ic.unlock(18) : Ic.lock(18)}
              </button>
            </div>

            <div
              style={{
                flex: 1,
                overflowY: "auto",
                display: "flex",
                flexDirection: "column",
                gap: "0px",
              }}
              className="queue-scroll"
            >
              {/* DndContext + SortableContext para drag & drop */}
              <DndContext
                sensors={sensors}
                collisionDetection={closestCenter}
                onDragEnd={handleDragEnd}
              >
                <SortableContext items={queueIds} strategy={verticalListSortingStrategy}>
                  {queue.map((qSong, i) => {
                    const isCurrent = i === queueIndex;
                    const isPast = i < queueIndex;
                    const isUpcoming = i > queueIndex;
                    // Las claves del cache llevan la calidad (id|calidad):
                    // basta con una entrada cacheada para este video.
                    const sc = streamCacheRef?.current;
                    const isPrecached = !!(
                      sc &&
                      Object.keys(sc).some(
                        (k) => k === qSong.videoId || k.startsWith(`${qSong.videoId}|`),
                      )
                    );

                    return (
                      <div
                        key={qSong.videoId || `q-${i}`}
                        className="swipe-wrapper"
                        style={{
                          position: "relative",
                          overflow: "visible",
                          borderRadius: RADIUS.default,
                          marginBottom: "14px",
                        }}
                      >
                        {/* Fondo que se revela al hacer swipe (Quitar) */}
                        <div
                          className="swipe-bg"
                          style={{
                            position: "absolute",
                            inset: 0,
                            background: "rgba(239,68,68,.92)",
                            display: "flex",
                            alignItems: "center",
                            justifyContent: "flex-end",
                            padding: "0 18px",
                            borderRadius: RADIUS.default,
                            opacity: 0,
                            pointerEvents: "none",
                            transition: "opacity .15s",
                          }}
                        >
                          <span
                            style={{
                              color: "#fff",
                              fontWeight: "800",
                              fontSize: "12px",
                              letterSpacing: ".5px",
                            }}
                          >
                            Quitar ✕
                          </span>
                        </div>

                        {/* Contenido arrastrable (sortable) y swipable */}
                        <div
                          className="sortable-content"
                          onPointerDown={(e) => handleSwipePointerDown(e, i)}
                          style={{
                            position: "relative",
                            zIndex: 1,
                            touchAction: editMode ? "pan-y" : "auto",
                            // Prevenir selección de texto durante swipe activo
                            userSelect: swipeData.index === i ? "none" : "",
                            WebkitUserSelect: swipeData.index === i ? "none" : "",
                            // Swipe transform via React state (no DOM mutation)
                            //    Así React reconcilia sin conflicto con dnd-kit
                            transform:
                              swipeData.index === i && swipeData.exiting
                                ? `translateX(${Math.min(swipeData.delta, SWIPE_MAX_DISPLAY)}px)`
                                : swipeData.index === i
                                  ? `translateX(${swipeData.delta}px)`
                                  : "",
                            opacity: swipeData.index === i && swipeData.exiting ? "0" : "",
                            transition:
                              swipeData.index === i && (swipeData.exiting || swipeData.snapBack)
                                ? swipeData.exiting
                                  ? "transform .35s cubic-bezier(.16,1,.3,1), opacity .3s ease"
                                  : "transform .25s cubic-bezier(.16,1,.3,1)"
                                : swipeData.index === i
                                  ? "none"
                                  : "",
                          }}
                        >
                          <SortableQueueItem
                            song={qSong}
                            index={i}
                            isCurrent={isCurrent}
                            isPast={isPast}
                            isUpcoming={isUpcoming}
                            isPrecached={isPrecached}
                            editMode={editMode}
                            accentColor={accentColor}
                            onPlaySong={(s) => {
                              // Clic en la COLA: saltar al índice de la pista
                              // dentro de la cola viva y marcar fromQueue para
                              // que playSong NO reconstruya la radio (la cola
                              // del panel es la cola que ya está montada).
                              const i = queue.findIndex((x) => x?.videoId === s?.videoId);
                              if (i >= 0) setQueueIndex(i);
                              playSong(s, 0, true);
                            }}
                          />
                        </div>
                      </div>
                    );
                  })}
                </SortableContext>
              </DndContext>

              {queue.length === 0 && (
                <div
                  style={{
                    ...TYPOGRAPHY.body,
                    color: COLORS.textMuted,
                    textAlign: "center",
                    paddingTop: "24px",
                  }}
                >
                  Sin canciones en cola
                </div>
              )}
            </div>
          </div>
        </div>
      </div>

      {/* Panel derecho: letras con word-wrap. */}
      <div
        ref={lyricsContainerRef}
        data-testid="lyrics-scroll"
        aria-hidden={!lyricsVisible}
        inert={!lyricsVisible ? "" : undefined}
        onScroll={handleManualScroll}
        style={{
          flex: 1,
          position: "relative",
          overflowY: showCinemaStage ? "hidden" : "auto",
          padding: showCinemaStage ? 0 : SPACING.lyrics.pad,
          display: "flex",
          justifyContent: textAlign === "center" ? "center" : "flex-start",
          zIndex: 1,
          // Se oculta sin desmontar: el panel conserva su caja (areaVideo no
          // se recoloca) y el fondo/vídeo queda limpio. La opacidad a 0
          // garantiza que la letra de Cine desaparezca aunque un hijo fije su
          // propia visibilidad.
          visibility: lyricsVisible ? "visible" : "hidden",
          opacity: lyricsVisible ? 1 : 0,
          // El «glide» del auto-scroll (`scrollIntoView` suave al cambiar de
          // línea) medía ~9 pts por pico cuando el scroller no era una capa
          // propia: cada fotograma del desplazamiento re-rasterizaba el texto
          // que se movía. `scroll-position` promueve SOLO el scroller —el
          // compositor desplaza la capa ya rasterizada y no se repinta nada
          // mientras dura el desplazamiento—. No cambia ni un píxel: el
          // karaoke sigue repintando sus propias teselas cuando cambia.
          willChange: lyricsVisible && !showCinemaStage ? "scroll-position" : "auto",
          // Las letras sincronizadas no deben poder seleccionarse: al
          //    mantener el clic y arrastrar salía el subrayado azul.
          userSelect: "none",
        }}
      >
        {showCinemaStage ? (
          <MemoCinemaLyricsStage
            hasVideo={videoActivo}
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
            lite={cinemaLite}
            beatEnabled={cinemaBeatOn}
            beatPulse={cinemaBeatPulse}
            beatStrength={cinemaBeatStrength}
          />
        ) : (
          <div
            style={{
              // Izquierda: el texto aprovecha más rango a la derecha.
              //    Centrado: mantiene su ancho actual (hasta 960px).
              maxWidth: textAlign === "center" ? "min(100%, 960px)" : "min(100%, 1200px)",
              width: "100%",
              textAlign,
              overflowWrap: "anywhere",
              wordBreak: "break-word",
            }}
          >
            {loading && <SkeletonLyrics fontSize={lyricsFontSize} accentColor={accentColor} />}

            {/* Fallo al traer la letra: estado de error con CÓDIGO + Recargar
              (separate de "Letras no encontradas": eso es ausencia real). */}
            {!loading && lyricsError && (
              <StatusState
                compact
                code={lyricsError}
                onRetry={reloadLyrics}
                accentColor={accentColor}
              />
            )}

            {!loading &&
              !lyricsError &&
              (!lyrics || (Array.isArray(lyrics) && lyrics.length === 0)) && (
                <div
                  style={{
                    fontSize: "20px",
                    color: COLORS.textMuted,
                    fontWeight: "700",
                    textAlign: "center",
                    paddingTop: "120px",
                  }}
                >
                  <div style={{ marginBottom: "24px", opacity: 0.3, transform: "scale(1.8)" }}>
                    {Ic.mic(22)}
                  </div>
                  Letras no encontradas para esta canción
                </div>
              )}

            {!loading && isSynced && Array.isArray(lyrics) && (
              <div style={{ display: "flex", flexDirection: "column", gap: "8px" }}>
                {lyrics.map((line, i) => {
                  const isActive = i === currentLine;
                  // Estado inicial (currentLine === -1, antes del 1er timestamp):
                  //    primeras líneas visibles con estilo "cerca" en vez de todo apagado.
                  const isNearActive = currentLine >= 0 ? Math.abs(i - currentLine) <= 2 : i <= 2;

                  // Distancia al activo (para efecto lente / profundidad)
                  //    Clamp en 10: TODAS las fórmulas de estilo de LyricLine
                  //    (sizeFactor, scaleX, scaleY, opacity) saturan en d≥10,
                  //    así que el valor es pixel-idéntico más allá de ahí y el
                  //    memo puede saltarse las líneas lejanas en cada salto de
                  //    línea (sin clamp, N props cambiaban y se re-renderizaba
                  //    la lista entera 1-6×/s durante la reproducción).
                  const rawDistance =
                    currentLine >= 0 ? Math.abs(i - currentLine) : Math.max(0, 2 - i);
                  const lineDistance = Math.min(rawDistance, 10);

                  // ── Palabra iluminada: la escribe el reloj de letras; solo
                  //    la línea activa la recibe (el resto, -1 = apagado) ──
                  const activeWordIdx = isActive ? wordIdx : -1;

                  // LyricLine memoizada: con props primitivas y handlers
                  //    estables, en cada frame SOLO cambia la línea activa.
                  return (
                    <LyricLine
                      key={i}
                      index={i}
                      text={line.text}
                      time={line.time}
                      isActive={isActive}
                      isNearActive={isNearActive}
                      lineDistance={lineDistance}
                      activeWordIdx={activeWordIdx}
                      lyricsFontSize={lyricsFontSize}
                      accentColor={accentColor}
                      animate={settings.lyricsAnimate}
                      clickSeek={settings.lyricsClickSeek}
                      onLineClick={handleLineClick}
                      lineRefs={lineRefs}
                      align={textAlign}
                    />
                  );
                })}
              </div>
            )}

            {!loading && !isSynced && Array.isArray(lyrics) && lyrics.length > 0 && (
              <div style={{ display: "flex", flexDirection: "column", gap: "10px" }}>
                {lyrics.map((line, i) => (
                  <div
                    key={i}
                    style={{
                      fontSize: lyricsFontSize,
                      fontWeight: "600",
                      color: COLORS.settingsIcon,
                      lineHeight: "1.8",
                      padding: "4px 0",
                    }}
                  >
                    {typeof line === "string" ? line : line.text || line}
                  </div>
                ))}
              </div>
            )}

            {source && !loading && (
              <div
                style={{
                  marginTop: "50px",
                  fontSize: "13px",
                  color: `${accentColor}aa`,
                  fontWeight: "600",
                  textAlign: "center",
                  letterSpacing: ".5px",
                }}
              >
                Letras vía {source}
              </div>
            )}
          </div>
        )}
      </div>

      {/* Keyframes (sw-modal-in / sw-bg-spin) en index.html: con el nonce de
          la CSP de Tauri, la hoja de estilos que React inyecta en runtime
          queda bloqueada (`sheet: null`).
          Regresión vigilada por LyricsView.test.jsx. */}
    </div>
  );
}
