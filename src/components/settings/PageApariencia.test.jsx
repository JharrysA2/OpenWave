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

  it("el selector Estilo guarda lyricsStyle", () => {
    render(
      <SettingsProvider>
        <PageApariencia section="lyrics" neonColor="#a78bfa" />
      </SettingsProvider>,
    );

    fireEvent.click(screen.getByText("Profundidad"));

    expect(JSON.parse(localStorage.getItem(SW_SETTINGS_KEY) || "{}").lyricsStyle).toBe("depth");
  });
});
