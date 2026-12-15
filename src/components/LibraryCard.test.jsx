import React from "react";
import { render, screen, fireEvent } from "@testing-library/react";
import { describe, it, expect, vi } from "vitest";
import { AlbumGridCard, ArtistGridCard } from "./LibraryCard";

// Mock MusicCover
vi.mock("./MusicCover", () => ({
  MusicCover: ({ alt, style }) => <div data-testid="music-cover" aria-label={alt} style={style} />,
}));

const ACCENT = "rgb(167, 139, 250)";

const album = {
  browseId: "MPREb_hover1",
  title: "Álbum Hover",
  artist: "Artista Hover",
  type: "Álbum",
  thumbnail: "https://example.com/a.jpg",
};

const artist = {
  browseId: "UC_hover1",
  name: "Artista Hover",
  thumbnail: "https://example.com/u.jpg",
};

function renderAlbum(props = {}) {
  return render(
    <AlbumGridCard
      album={album}
      accentColor={ACCENT}
      subtitle="Álbum"
      onClick={() => {}}
      onPlay={() => {}}
      onOptions={() => {}}
      {...props}
    />,
  );
}

describe("LibraryCard — hover declarativo (regresión del botón 'pegado')", () => {
  it("el ▶ conserva su acento tras pasar y retirar el cursor", () => {
    renderAlbum();
    const play = screen.getByTitle("Reproducir");

    // Base: color de acento del caller
    expect(play.style.background).toContain("167");

    fireEvent.mouseEnter(play);
    // Nunca debe pasar a negro en hover (bug: rgba(0,0,0,.75) hardcodeado).
    // Sin transform: durante el scroll no debe crear capas por botón/tarjeta.
    expect(play.style.background).toContain("167");
    expect(play.style.transform ?? "").toBe("");

    fireEvent.mouseLeave(play);
    // Regresión clave: antes el mouseleave escribía rgba(0,0,0,.55) y el
    // acento se perdía hasta el siguiente re-render.
    expect(play.style.background).toContain("167");
    expect(play.style.transform ?? "").toBe("");
    expect(play.style.filter).toBe("");
  });

  it("el ▶ usa --neon-fg y anillo adaptativo en hover (sin negro/brillo fijo)", () => {
    renderAlbum();
    const play = screen.getByTitle("Reproducir");
    // Icono sobre el acento → primer plano dinámico, nunca COLORS.black
    expect(play.style.color).toContain("var(--neon-fg)");
    const baseShadow = play.style.boxShadow;
    fireEvent.mouseEnter(play);
    // Anillo vía --neon-fg en lugar de brightness(1.12), invisible sobre blanco
    expect(play.style.boxShadow).toContain("var(--neon-fg)");
    fireEvent.mouseLeave(play);
    expect(play.style.boxShadow).toBe(baseShadow);
  });

  it("el ▶ no aplica backdrop-filter (ninguna capa de la tarjeta difumina)", () => {
    renderAlbum();
    const play = screen.getByTitle("Reproducir");
    expect(play.style.backdropFilter ?? "").toBe("");
    expect(play.style.webkitBackdropFilter ?? play.style.WebkitBackdropFilter ?? "").toBe("");
  });

  it("las tarjetas no llevan backdrop-filter de pie (regresión de rendimiento)", () => {
    // Con GPU el blur por tarjeta es barato; en render por software (sin GPU
    // dedicada) cada tarjeta re-difumina su fondo en cada repintado y la
    // cuadrícula entera congela la app. Gradiente/borde/sombra sí se quedan.
    renderAlbum();
    const albumCard = screen.getByText("Álbum Hover").parentElement.parentElement;
    expect(albumCard.style.backdropFilter ?? "").toBe("");
    expect(albumCard.style.webkitBackdropFilter ?? albumCard.style.WebkitBackdropFilter ?? "").toBe(
      "",
    );
    expect(albumCard.style.boxShadow).not.toBe("");

    render(
      <ArtistGridCard artist={artist} subtitle="Artista" onClick={() => {}} onOptions={() => {}} />,
    );
    const artistCard = screen.getByText("Artista Hover").parentElement.parentElement;
    expect(artistCard.style.backdropFilter ?? "").toBe("");
    expect(
      artistCard.style.webkitBackdropFilter ?? artistCard.style.WebkitBackdropFilter ?? "",
    ).toBe("");
    expect(artistCard.style.boxShadow).not.toBe("");
  });

  it("el ⋮ responde al hover y restaura su superficie al salir", () => {
    renderAlbum();
    const dots = screen.getByTitle("Más opciones");
    const baseBg = dots.style.background;
    fireEvent.mouseEnter(dots);
    expect(dots.style.background).not.toBe(baseBg);
    fireEvent.mouseLeave(dots);
    expect(dots.style.background).toBe(baseBg);
  });

  it("la tarjeta cambia de fondo en hover sin transform ni content-visibility", () => {
    renderAlbum();
    const card = screen.getByText("Álbum Hover").parentElement.parentElement;
    const baseBg = card.style.background;
    expect(card).toHaveClass("ow-card");
    expect(card.style.contentVisibility ?? "").toBe("");
    expect(card.style.transform ?? "").toBe("");
    fireEvent.mouseEnter(card);
    expect(card.style.background).not.toBe(baseBg);
    expect(card.style.transform ?? "").toBe("");
    fireEvent.mouseLeave(card);
    expect(card.style.background).toBe(baseBg);
    expect(card.style.transform ?? "").toBe("");
  });

  it("ArtistGridCard restaura su hover sin transform", () => {
    render(
      <ArtistGridCard artist={artist} subtitle="Artista" onClick={() => {}} onOptions={() => {}} />,
    );
    const card = screen.getByText("Artista Hover").parentElement.parentElement;
    expect(card).toHaveClass("ow-card");
    expect(card.style.contentVisibility ?? "").toBe("");
    const baseBg = card.style.background;
    fireEvent.mouseEnter(card);
    expect(card.style.background).not.toBe(baseBg);
    expect(card.style.transform ?? "").toBe("");
    fireEvent.mouseLeave(card);
    expect(card.style.background).toBe(baseBg);
    expect(card.style.transform ?? "").toBe("");
  });
});
