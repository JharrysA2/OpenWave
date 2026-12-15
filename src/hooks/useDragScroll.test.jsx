import React from "react";
import { render, screen, fireEvent } from "@testing-library/react";
import { describe, it, expect, vi } from "vitest";
import { useDragScroll } from "./useDragScroll";

/**
 * useDragScroll — arrastre horizontal de las bandas de la home.
 * jsdom guarda `scrollLeft` como propiedad simple, así que el resultado del
 * arrastre se puede asertar directamente.
 */

function ShelfProbe({ onCardClick }) {
  const { ref, onMouseDown, onClickCapture, onDragStart } = useDragScroll();
  return (
    <div
      data-testid="shelf"
      ref={ref}
      onMouseDown={onMouseDown}
      onClickCapture={onClickCapture}
      onDragStart={onDragStart}
    >
      <button data-testid="card" onClick={onCardClick}>
        card
      </button>
    </div>
  );
}

/** Espera al rAF donde useDragScroll agrupa el scrollLeft. */
const flushFrame = () => new Promise((resolve) => requestAnimationFrame(() => resolve()));

describe("useDragScroll", () => {
  it("arrastra agrupando el scrollLeft por frame (mousedown + mover)", async () => {
    const onCardClick = vi.fn();
    render(<ShelfProbe onCardClick={onCardClick} />);
    const shelf = screen.getByTestId("shelf");
    shelf.scrollLeft = 40; // arrastre acumulado sobre el scroll actual

    fireEvent.mouseDown(shelf, { button: 0, clientX: 400 });
    fireEvent.mouseMove(window, { clientX: 380, buttons: 1 });
    fireEvent.mouseMove(window, { clientX: 300, buttons: 1 }); // dx = -100
    // Varios mousemove en el mismo frame: una sola escritura en rAF
    expect(shelf.scrollLeft).toBe(40);
    await flushFrame();
    expect(shelf.scrollLeft).toBe(140);
    fireEvent.mouseUp(window);
  });

  it("umbral de 5 px: un micro-movimiento no arrastra y el click cuenta", () => {
    const onCardClick = vi.fn();
    render(<ShelfProbe onCardClick={onCardClick} />);
    const shelf = screen.getByTestId("shelf");

    fireEvent.mouseDown(shelf, { button: 0, clientX: 400 });
    fireEvent.mouseMove(window, { clientX: 398, buttons: 1 }); // dx = -2 < umbral
    expect(shelf.scrollLeft).toBe(0);
    fireEvent.mouseUp(window);

    fireEvent.click(screen.getByTestId("card"));
    expect(onCardClick).toHaveBeenCalledTimes(1);
  });

  it("el click que cierra un arrastre NO activa la tarjeta; el siguiente sí", async () => {
    const onCardClick = vi.fn();
    render(<ShelfProbe onCardClick={onCardClick} />);
    const shelf = screen.getByTestId("shelf");
    const card = screen.getByTestId("card");

    // Arrastre sobre la tarjeta → el click de cierre queda suprimido
    fireEvent.mouseDown(shelf, { button: 0, clientX: 400 });
    fireEvent.mouseMove(window, { clientX: 250, buttons: 1 });
    await flushFrame();
    fireEvent.mouseUp(window);
    fireEvent.click(card);
    expect(onCardClick).not.toHaveBeenCalled();

    // Click normal posterior (sin arrastre) → sí activa
    fireEvent.mouseDown(shelf, { button: 0, clientX: 250 });
    fireEvent.mouseUp(window);
    fireEvent.click(card);
    expect(onCardClick).toHaveBeenCalledTimes(1);
  });

  it("solo el botón izquierdo inicia un arrastre", () => {
    const onCardClick = vi.fn();
    render(<ShelfProbe onCardClick={onCardClick} />);
    const shelf = screen.getByTestId("shelf");

    fireEvent.mouseDown(shelf, { button: 2, clientX: 400 });
    fireEvent.mouseMove(window, { clientX: 100, buttons: 2 });
    expect(shelf.scrollLeft).toBe(0);
    fireEvent.mouseUp(window);
  });

  it("la zona de la barra de scroll no inicia arrastre (la mueve el browser)", async () => {
    const onCardClick = vi.fn();
    render(<ShelfProbe onCardClick={onCardClick} />);
    const shelf = screen.getByTestId("shelf");
    // Simular layout: caja de 400 px útiles + scrollbar a la derecha
    Object.defineProperty(shelf, "clientWidth", { value: 400, configurable: true });
    vi.spyOn(shelf, "getBoundingClientRect").mockReturnValue({
      left: 0,
      top: 0,
      right: 408,
      bottom: 260,
      width: 408,
      height: 260,
      x: 0,
      y: 0,
      toJSON: () => ({}),
    });

    fireEvent.mouseDown(shelf, { button: 0, clientX: 405 }); // sobre la scrollbar
    fireEvent.mouseMove(window, { clientX: 200, buttons: 1 });
    expect(shelf.scrollLeft).toBe(0);
    fireEvent.mouseUp(window);

    // Dentro de la caja, el arrastre sí funciona
    fireEvent.mouseDown(shelf, { button: 0, clientX: 300 });
    fireEvent.mouseMove(window, { clientX: 200, buttons: 1 });
    await flushFrame();
    expect(shelf.scrollLeft).toBe(100);
    fireEvent.mouseUp(window);
  });

  it("clase .is-dragging solo tras cruzar el umbral (no en mousedown) y se quita al soltar", () => {
    const onCardClick = vi.fn();
    render(<ShelfProbe onCardClick={onCardClick} />);
    const shelf = screen.getByTestId("shelf");

    fireEvent.mouseDown(shelf, { button: 0, clientX: 400 });
    // Un click normal no debe activar la clase: en la app real desactiva
    // pointer-events de las tarjetas y el mouseup ya no cae en la tarjeta.
    expect(shelf.classList.contains("is-dragging")).toBe(false);
    fireEvent.mouseUp(window);
    fireEvent.click(screen.getByTestId("card"));
    expect(onCardClick).toHaveBeenCalledTimes(1);

    fireEvent.mouseDown(shelf, { button: 0, clientX: 400 });
    fireEvent.mouseMove(window, { clientX: 300, buttons: 1 });
    expect(shelf.classList.contains("is-dragging")).toBe(true);
    fireEvent.mouseUp(window);
    expect(shelf.classList.contains("is-dragging")).toBe(false);
  });

  it("un mouseup perdido no deja la banda enganchada al volver el ratón", async () => {
    const onCardClick = vi.fn();
    render(<ShelfProbe onCardClick={onCardClick} />);
    const shelf = screen.getByTestId("shelf");

    fireEvent.mouseDown(shelf, { button: 0, clientX: 400 });
    fireEvent.mouseMove(window, { clientX: 300, buttons: 1 });
    await flushFrame();
    expect(shelf.scrollLeft).toBe(100);
    expect(shelf.classList.contains("is-dragging")).toBe(true);

    // El botón se soltó fuera de la ventana: el siguiente movimiento llega
    // sin él y debe cerrar el arrastre, no seguir scrolleando.
    fireEvent.mouseMove(window, { clientX: 200, buttons: 0 });
    expect(shelf.scrollLeft).toBe(100);
    expect(shelf.classList.contains("is-dragging")).toBe(false);

    // El click normal vuelve a funcionar (mousedown resetea `moved`).
    fireEvent.mouseDown(shelf, { button: 0, clientX: 200 });
    fireEvent.mouseUp(window);
    fireEvent.click(screen.getByTestId("card"));
    expect(onCardClick).toHaveBeenCalledTimes(1);
  });

  it("al perder el foco de la ventana se quita el estado de arrastre", () => {
    render(<ShelfProbe onCardClick={vi.fn()} />);
    const shelf = screen.getByTestId("shelf");

    fireEvent.mouseDown(shelf, { button: 0, clientX: 400 });
    fireEvent.mouseMove(window, { clientX: 300, buttons: 1 });
    expect(shelf.classList.contains("is-dragging")).toBe(true);

    fireEvent.blur(window);
    expect(shelf.classList.contains("is-dragging")).toBe(false);
  });

  it("anula el drag nativo de imágenes (sin fantasma al arrastrar)", () => {
    const onCardClick = vi.fn();
    render(<ShelfProbe onCardClick={onCardClick} />);
    const shelf = screen.getByTestId("shelf");
    const evt = new Event("dragstart", { cancelable: true, bubbles: true });
    shelf.dispatchEvent(evt);
    expect(evt.defaultPrevented).toBe(true);
  });
});
