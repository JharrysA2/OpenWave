import React from "react";
import { COLORS } from "../../utils/theme";

//  KaraokeWords — Iluminación palabra por palabra mediante color y peso.
//  NO usa transform: scale() (causa overlap) ni sombras.
export const KaraokeWords = React.memo(
  function KaraokeWords({ text, activeWordIdx, accentColor: _accentColor }) {
    let idx = -1;
    return text.split(/(\s+)/).map((part, pi) => {
      const isSpace = /^\s+$/.test(part);
      if (!isSpace) idx++;
      const isLit = !isSpace && idx <= activeWordIdx;
      return (
        <span
          key={pi}
          style={{
            // Solo color y peso: animar text-shadow re-rasteriza el glow. El
            // peso mueve el layout, así que .15s evita re-formar la línea en
            // cada fotograma y el cambio sigue viéndose continuo.
            transition:
              "color .5s cubic-bezier(.25,.1,.25,1), font-weight .15s cubic-bezier(.25,.1,.25,1)",
            color: isLit ? "#ffffff" : COLORS.textTertiary,
            // Un solo escalón 500→700: DM Sans se declara `400 700`, así que
            // 900 se recorta a 700 y solo marcaba la línea sucia sin cambio
            // visible en los glifos.
            fontWeight: isLit ? "700" : "500",
          }}
        >
          {part}
        </span>
      );
    });
  },
  (prev, next) =>
    prev.text === next.text &&
    prev.activeWordIdx === next.activeWordIdx &&
    prev.accentColor === next.accentColor,
);
