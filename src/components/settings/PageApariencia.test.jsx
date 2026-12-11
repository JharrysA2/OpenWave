import React from "react";
import { describe, it, expect, beforeEach, afterEach } from "vitest";
import { render, screen, fireEvent, cleanup } from "@testing-library/react";
import { SettingsProvider } from "../../contexts/SettingsContext";
import { SW_SETTINGS_KEY } from "../../constants";
import { PageApariencia } from "./PageApariencia";

beforeEach(() => {
  localStorage.clear();
});

afterEach(() => {
  cleanup();
  localStorage.clear();
});

describe("PageApariencia — estilo de letras", () => {
  it("el selector Lista/Cine guarda lyricsStyle", () => {
    render(
      <SettingsProvider>
        <PageApariencia section="lyrics" neonColor="#a78bfa" />
      </SettingsProvider>,
    );

    expect(screen.getByRole("button", { name: "Lista" })).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Cine" }));
    expect(JSON.parse(localStorage.getItem(SW_SETTINGS_KEY) || "{}").lyricsStyle).toBe("cinema");

    fireEvent.click(screen.getByRole("button", { name: "Lista" }));
    expect(JSON.parse(localStorage.getItem(SW_SETTINGS_KEY) || "{}").lyricsStyle).toBe("list");
  });
});

describe("PageApariencia — rebote al ritmo", () => {
  it("solo aparece con Cine y se guarda", () => {
    render(
      <SettingsProvider>
        <PageApariencia section="lyrics" neonColor="#a78bfa" />
      </SettingsProvider>,
    );

    expect(screen.queryByRole("switch", { name: "Rebote al ritmo" })).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Cine" }));
    const toggle = screen.getByRole("switch", { name: "Rebote al ritmo" });
    expect(toggle).toHaveAttribute("aria-checked", "true");

    fireEvent.click(toggle);
    expect(JSON.parse(localStorage.getItem(SW_SETTINGS_KEY) || "{}").lyricsCinemaBeat).toBe(false);

    fireEvent.click(screen.getByRole("button", { name: "Lista" }));
    expect(screen.queryByRole("switch", { name: "Rebote al ritmo" })).not.toBeInTheDocument();
  });
});

describe("PageApariencia — letra visible", () => {
  it("el interruptor de la sección Letras guarda lyricsVisible", () => {
    render(
      <SettingsProvider>
        <PageApariencia section="lyrics" neonColor="#a78bfa" />
      </SettingsProvider>,
    );

    const toggle = screen.getByRole("switch", { name: "Letra visible" });
    expect(toggle).toHaveAttribute("aria-checked", "true");

    fireEvent.click(toggle);

    expect(JSON.parse(localStorage.getItem(SW_SETTINGS_KEY) || "{}").lyricsVisible).toBe(false);
    expect(screen.getByRole("switch", { name: "Letra visible" })).toHaveAttribute(
      "aria-checked",
      "false",
    );
  });
});
