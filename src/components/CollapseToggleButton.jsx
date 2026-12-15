import React from "react";

/**
 * Botón chevron para retraer/mostrar un panel lateral.
 *
 * Mismo diseño que el botón de ocultar la barra lateral de Inicio
 * (`sidebar-collapse-btn`): 26×26, radio 8, fondo transparente, chevron
 * 13×13, hover/pulsación con las transiciones de la casa. Se comparte para
 * que Letras y la sidebar no diverjan.
 */
export function CollapseToggleButton({
  onClick,
  title,
  ariaLabel,
  expanded,
  direction = "left",
  testId,
  style,
}) {
  const path = direction === "right" ? "M9.5 6 L15.5 12 L9.5 18" : "M14.5 6 L8.5 12 L14.5 18";
  return (
    <button
      type="button"
      data-testid={testId}
      onClick={onClick}
      title={title}
      aria-label={ariaLabel || title}
      aria-expanded={expanded}
      style={{
        width: "26px",
        height: "26px",
        borderRadius: "8px",
        flexShrink: 0,
        background: "transparent",
        border: "none",
        color: "rgba(255,255,255,.5)",
        cursor: "pointer",
        display: "flex",
        alignItems: "center",
        justifyContent: "center",
        transition:
          "background .15s cubic-bezier(.16,1,.3,1), color .15s cubic-bezier(.16,1,.3,1), transform .15s cubic-bezier(.16,1,.3,1)",
        ...style,
      }}
      onMouseDown={(e) => {
        e.currentTarget.style.transform = "scale(0.9)";
      }}
      onMouseUp={(e) => {
        e.currentTarget.style.transform = "scale(1)";
      }}
      onMouseEnter={(e) => {
        e.currentTarget.style.background = "rgba(255,255,255,.10)";
        e.currentTarget.style.color = "rgba(255,255,255,.9)";
      }}
      onMouseLeave={(e) => {
        e.currentTarget.style.background = "transparent";
        e.currentTarget.style.color = "rgba(255,255,255,.5)";
        e.currentTarget.style.transform = "scale(1)";
      }}
    >
      <svg
        width="13"
        height="13"
        viewBox="0 0 24 24"
        fill="none"
        stroke="currentColor"
        strokeWidth="2.3"
        strokeLinecap="round"
        strokeLinejoin="round"
      >
        <path d={path} />
      </svg>
    </button>
  );
}
