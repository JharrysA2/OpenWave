/**
 * Detector de pulso por energía de graves.
 *
 * Función pura y sin DOM: recibe la energía normalizada (0..1) de la banda
 * baja en cada lectura y devuelve un pulso cuando supera un umbral adaptativo.
 * No calcula BPM ni un beat grid: para una animación visual basta con detectar
 * los golpes fuertes y su intensidad.
 */

const clamp01 = (value) => Math.max(0, Math.min(1, value));

/**
 * @param {{history?:number, refractarioMs?:number, minimo?:number}} [opciones]
 * @returns {{push:(energia:number, ahora:number)=>{fuerza:number,at:number}|null,
 *            reset:()=>void}}
 */
export function crearDetectorBeat({
  history = 30, // ~1 s a 30 lecturas/s: se adapta al beat sin olvidarlo
  refractarioMs = 260, // evita dobles disparos en un mismo golpe
  minimo = 0.02, // por debajo de esto es silencio/ruido de fondo
} = {}) {
  const energias = [];
  let ultimo = -Infinity;

  return {
    push(energia, ahora = 0) {
      const valor = Number(energia);
      if (!Number.isFinite(valor)) return null;

      // El umbral se calcula con la historia ANTERIOR: si el propio golpe
      // entrase en la media, subiría el listón y se perdería a sí mismo.
      const previas = energias.slice();
      energias.push(valor);
      if (energias.length > history) energias.shift();
      if (previas.length < 8) return null;

      const media = previas.reduce((suma, x) => suma + x, 0) / previas.length;
      const varianza = previas.reduce((suma, x) => suma + (x - media) ** 2, 0) / previas.length;
      const desviacion = Math.sqrt(varianza);
      const umbral = media + Math.max(desviacion * 0.85, 0.01);
      const fuerza = clamp01((valor - media) / (desviacion * 3 + 0.05));
      const anterior = previas[previas.length - 1] ?? 0;
      // Un bajo sostenido no es un golpe: hace falta un ataque (subida).
      const subida = valor - anterior;
      const hay =
        valor > umbral &&
        valor >= minimo &&
        subida > Math.max(0.004, desviacion * 0.15) &&
        ahora - ultimo >= refractarioMs;

      if (!hay) return null;
      ultimo = ahora;
      return { fuerza, at: ahora };
    },
    reset() {
      energias.length = 0;
      ultimo = -Infinity;
    },
  };
}
