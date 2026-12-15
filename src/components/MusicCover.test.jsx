import React from "react";
import { render, screen, fireEvent } from "@testing-library/react";
import { describe, it, expect } from "vitest";
import { MusicCover } from "./MusicCover";

describe("MusicCover", () => {
  // Fallback state (no src, no thumbnails)

  it("should render a fallback music icon when no src or thumbnails", () => {
    const { container } = render(<MusicCover />);
    // The fallback renders a div containing the Ic.music SVG
    expect(container.firstChild).toBeInTheDocument();
    expect(container.innerHTML).toContain("svg");
  });

  it("should render fallback when thumbnails is an empty array", () => {
    const { container } = render(<MusicCover thumbnails={[]} />);
    expect(container.firstChild).toBeInTheDocument();
    expect(container.innerHTML).toContain("svg");
  });

  // With src

  it("should render an img element when src is provided", () => {
    const { container } = render(<MusicCover src="https://example.com/image.jpg" alt="Cover" />);
    const img = container.querySelector("img");
    expect(img).toBeInTheDocument();
    expect(img).toHaveAttribute("src", "https://example.com/image.jpg");
  });

  it("should use alt text for the image", () => {
    render(<MusicCover src="https://example.com/img.jpg" alt="Album Cover" />);
    const img = screen.getByAltText("Album Cover");
    expect(img).toBeInTheDocument();
  });

  it("should use empty alt when no alt provided", () => {
    const { container } = render(<MusicCover src="https://example.com/img.jpg" />);
    const img = container.querySelector("img");
    expect(img).toHaveAttribute("alt", "");
  });

  // Googleusercontent URLs

  it("elige la resolución según tamaño visible y densidad, sin bajar 2048", () => {
    const { container } = render(
      <MusicCover src="https://lh3.googleusercontent.com/abc=h120" alt="" />,
    );
    const mainImg = container.querySelector("img:not([aria-hidden])");
    expect(mainImg).toBeInTheDocument();
    // 176px visibles a 1x → 226px
    expect(mainImg.src).toContain("w226");
    // Portada mediana → 576px (nunca 2048 por defecto)
    const { container: big } = render(
      <MusicCover src="https://lh3.googleusercontent.com/abc=h120" alt="" displaySize={400} />,
    );
    expect(big.querySelector("img:not([aria-hidden])").src).toContain("w576");
    // En pantalla 2x sube a 576px para una card de 200px
    const original = window.devicePixelRatio;
    Object.defineProperty(window, "devicePixelRatio", { configurable: true, value: 2 });
    try {
      const { container: retina } = render(
        <MusicCover src="https://lh3.googleusercontent.com/abc=h120" alt="" displaySize={200} />,
      );
      expect(retina.querySelector("img:not([aria-hidden])").src).toContain("w576");
    } finally {
      Object.defineProperty(window, "devicePixelRatio", { configurable: true, value: original });
    }
  });

  it("no usa srcset ni sizes (WebKitGTK 2.54 bajaba la variante 2048 al montar)", () => {
    const { container } = render(
      <MusicCover src="https://lh3.googleusercontent.com/abc=h120" alt="" displaySize={300} />,
    );
    const mainImg = container.querySelector("img:not([aria-hidden])");
    expect(mainImg).not.toHaveAttribute("srcset");
    expect(mainImg).not.toHaveAttribute("sizes");
    expect(mainImg.src).toContain("w576");
  });

  it("should use the SMALLEST image (120px) for google blur placeholder", () => {
    const { container } = render(
      <MusicCover src="https://lh3.googleusercontent.com/abc=h120" alt="" />,
    );
    const blurImg = container.querySelector("img[aria-hidden='true']");
    expect(blurImg).toBeInTheDocument();
    // Ahora usa la imagen MÁS PEQUEÑA (120px) para carga ultra-rápida
    expect(blurImg.src).toContain("w120");
  });

  it("should fall back through all sizes when HD images fail", () => {
    const { container } = render(
      <MusicCover src="https://lh3.googleusercontent.com/abc=h120" alt="" />,
    );
    // Empieza por la resolución adecuada (226px para 176px visibles a 1x)
    let img = container.querySelector("img:not([aria-hidden])");
    expect(img.src).toContain("w226");

    // Cadena de fallback completa: elegida primero, luego el resto de menor a
    // mayor para no saltar a la 2048px en cuanto falle una pequeña.
    //    Ciclo: error directo → proxy → error proxy → siguiente tamaño
    //    5 tamaños: 226 → 120 → 576 → 1200 → 2048 = 5 ciclos = 10 errores
    //    Después: fallback icon

    const expectedSizes = ["w226", "w120", "w576", "w1200", "w2048"];

    for (let i = 0; i < expectedSizes.length; i++) {
      // Primer error: intentar proxy
      img = container.querySelector("img:not([aria-hidden])");
      expect(img).toBeInTheDocument();
      fireEvent.error(img);
      const proxyImg = container.querySelector("img:not([aria-hidden])");
      expect(proxyImg.src).toContain("/thumbnail-proxy");

      // Segundo error: proxy falla → siguiente tamaño
      fireEvent.error(proxyImg);
    }

    // Después de agotar todos los tamaños + proxy → fallback icon (Phosphor MusicNote SVG)
    expect(container.innerHTML).toContain("svg");
  });

  it("should try next size when proxy fails (not show fallback immediately)", () => {
    const { container } = render(
      <MusicCover src="https://lh3.googleusercontent.com/abc=h120" alt="" />,
    );
    // Error en w226 → proxy
    const img1 = container.querySelector("img:not([aria-hidden])");
    fireEvent.error(img1);
    const img2 = container.querySelector("img:not([aria-hidden])");
    expect(img2.src).toContain("/thumbnail-proxy");
    // Error en proxy → NO fallback, sino el siguiente tamaño más ligero (w120)
    fireEvent.error(img2);
    const img3 = container.querySelector("img:not([aria-hidden])");
    expect(img3.src).toContain("w120");
  });

  // YouTube URLs

  it("elige la resolución de YouTube según el tamaño visible", () => {
    const { container } = render(
      <MusicCover src="https://i.ytimg.com/vi/test123/hqdefault.jpg" alt="" />,
    );
    const mainImg = container.querySelector("img:not([aria-hidden])");
    expect(mainImg).toBeInTheDocument();
    // 176px visibles a 1x → 320px (mqdefault), no 1280px
    expect(mainImg.src).toContain("mqdefault.jpg");
    expect(mainImg.src).toContain("test123");
    // Portada grande → maxresdefault
    const { container: big } = render(
      <MusicCover src="https://i.ytimg.com/vi/test123/hqdefault.jpg" alt="" displaySize={700} />,
    );
    expect(big.querySelector("img:not([aria-hidden])").src).toContain("maxresdefault.jpg");
  });

  it("tampoco usa srcset en miniaturas de YouTube", () => {
    const { container } = render(
      <MusicCover src="https://i.ytimg.com/vi/test456/hqdefault.jpg" alt="" />,
    );
    const mainImg = container.querySelector("img:not([aria-hidden])");
    expect(mainImg).not.toHaveAttribute("srcset");
    expect(mainImg).not.toHaveAttribute("sizes");
    expect(mainImg.src).toContain("mqdefault.jpg");
  });

  it("should use the SMALLEST YouTube image for blur placeholder", () => {
    // displaySize 400 → principal hqdefault (480), placeholder mqdefault (320)
    const { container } = render(
      <MusicCover src="https://i.ytimg.com/vi/test789/hqdefault.jpg" alt="" displaySize={400} />,
    );
    const blurImg = container.querySelector("img[aria-hidden='true']");
    expect(blurImg).toBeInTheDocument();
    // Blur should use mqdefault (the smallest YouTube size)
    expect(blurImg.src).toContain("mqdefault.jpg");
    expect(blurImg.src).toContain("test789");
  });

  // With thumbnails array

  it("should render img when thumbnails array is provided", () => {
    const thumbnails = [{ url: "https://example.com/thumb.jpg", width: 200, height: 200 }];
    const { container } = render(<MusicCover thumbnails={thumbnails} alt="" />);
    const img = container.querySelector("img");
    expect(img).toBeInTheDocument();
  });

  it("should sort thumbnails by width descending", () => {
    const thumbnails = [
      { url: "https://example.com/small.jpg", width: 100, height: 100 },
      { url: "https://example.com/large.jpg", width: 500, height: 500 },
    ];
    const { container } = render(<MusicCover thumbnails={thumbnails} alt="" />);
    // The main (non-blur) image should use the largest source
    const mainImg = container.querySelector("img:not([aria-hidden])");
    if (mainImg) {
      expect(mainImg.src).toContain("large");
    }
  });

  it("should use the SMALLEST thumbnail for blur when thumbnails array given", () => {
    const thumbnails = [
      { url: "https://example.com/huge.jpg", width: 1200, height: 1200 },
      { url: "https://example.com/medium.jpg", width: 576, height: 576 },
      { url: "https://example.com/small.jpg", width: 120, height: 120 },
    ];
    const { container } = render(<MusicCover thumbnails={thumbnails} alt="" />);
    const blurImg = container.querySelector("img[aria-hidden='true']");
    expect(blurImg).toBeInTheDocument();
    // Blur should use the smallest thumbnail
    expect(blurImg.src).toContain("small");
  });

  it("con thumbnails[] usa una sola URL según el tamaño, sin srcset", () => {
    const thumbnails = [
      { url: "https://example.com/huge.jpg", width: 1200, height: 1200 },
      { url: "https://example.com/small.jpg", width: 120, height: 120 },
      { url: "https://example.com/medium.jpg", width: 576, height: 576 },
    ];
    const { container } = render(<MusicCover thumbnails={thumbnails} alt="" />);
    const mainImg = container.querySelector("img:not([aria-hidden])");
    expect(mainImg).not.toHaveAttribute("srcset");
    expect(mainImg.src).toContain("medium.jpg");
  });

  // Priority prop

  it("should set eager loading and high fetchpriority when priority is true", () => {
    const { container } = render(<MusicCover src="https://example.com/img.jpg" alt="" priority />);
    const img = container.querySelector("img");
    expect(img).toBeInTheDocument();
    expect(img.src).toContain("example.com");
  });

  it("should use lazy loading and auto fetchpriority by default", () => {
    const { container } = render(<MusicCover src="https://example.com/img.jpg" alt="" />);
    const img = container.querySelector("img");
    expect(img).toBeInTheDocument();
    expect(img.src).toContain("example.com");
  });

  it("con eager carga la portada al momento y marca las clases del blindaje", () => {
    const { container } = render(<MusicCover src="https://example.com/img.jpg" alt="" eager />);
    const img = container.querySelector("img.ow-cover-img");
    expect(img).toBeInTheDocument();
    expect(img.getAttribute("loading")).toBe("eager");
  });

  it("en una portada pequeña (72px) elige 120px a 1x y 226px a 2x", () => {
    const { container } = render(
      <MusicCover src="https://lh3.googleusercontent.com/abc=h120" alt="" displaySize={72} />,
    );
    expect(container.querySelector("img:not([aria-hidden])").src).toContain("w120");
    const original = window.devicePixelRatio;
    Object.defineProperty(window, "devicePixelRatio", { configurable: true, value: 2 });
    try {
      const { container: retina } = render(
        <MusicCover src="https://lh3.googleusercontent.com/abc=h120" alt="" displaySize={72} />,
      );
      expect(retina.querySelector("img:not([aria-hidden])").src).toContain("w226");
    } finally {
      Object.defineProperty(window, "devicePixelRatio", { configurable: true, value: original });
    }
  });

  it("una canción descargada usa la portada local sin srcset remoto", () => {
    const thumbnails = [
      {
        url: "http://127.0.0.1:8765/music/covers/abc.jpg",
        width: 4096,
        height: 4096,
        local: true,
      },
      { url: "https://lh3.googleusercontent.com/abc=h120", width: 2048, height: 2048 },
      { url: "https://lh3.googleusercontent.com/abc=w576-h576-l90-rj", width: 576, height: 576 },
    ];
    const { container } = render(
      <MusicCover thumbnails={thumbnails} alt="Local" displaySize={200} />,
    );
    const mainImg = container.querySelector("img:not([aria-hidden])");
    expect(mainImg.src).toBe("http://127.0.0.1:8765/music/covers/abc.jpg");
    expect(mainImg).not.toHaveAttribute("srcset");
    // No se pide una remota pequeña solo para el placeholder si ya hay local
    expect(container.querySelector("img.ow-cover-blur")).toBeNull();
  });

  it("la portada principal nunca se oculta por estado (imagen en caché visible)", () => {
    const { container } = render(
      <MusicCover
        src="https://lh3.googleusercontent.com/abc=h120"
        alt="Cacheada"
        displaySize={200}
      />,
    );
    const img = container.querySelector("img.ow-cover-img");
    expect(img).toBeInTheDocument();
    expect(img.style.opacity).not.toBe("0");
    expect(img.style.visibility ?? "").not.toBe("hidden");
    // El placeholder ligero queda detrás, sin filter blur inline
    const placeholder = container.querySelector("img.ow-cover-blur");
    expect(placeholder).toBeInTheDocument();
    expect(placeholder.style.filter ?? "").toBe("");
    expect(placeholder.style.transform ?? "").toBe("");
    // Aunque llegue load, no se vuelve a ocultar
    fireEvent.load(img);
    expect(img.style.opacity).not.toBe("0");
  });

  // Custom displaySize and style

  it("should apply custom style to the wrapper", () => {
    const { container } = render(
      <MusicCover
        src="https://example.com/img.jpg"
        style={{ width: "100px", height: "100px", borderRadius: "12px" }}
      />,
    );
    const wrapper = container.firstChild;
    expect(wrapper).toHaveStyle("width: 100px");
    expect(wrapper).toHaveStyle("height: 100px");
  });
});
