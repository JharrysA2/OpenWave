let _nextId = 0;

import { useState, useCallback, useRef, useEffect } from "react";

export function useToast() {
  const [toasts, setToasts] = useState([]);
  // Claves visibles y timers vivos: el dedup no crea timers huérfanos y al
  // desmontar no queda ningún setState programado.
  const shownRef = useRef(new Set());
  const timersRef = useRef(new Map());

  useEffect(
    () => () => {
      for (const timer of timersRef.current.values()) clearTimeout(timer);
      timersRef.current.clear();
      shownRef.current.clear();
    },
    [],
  );

  const show = useCallback((msg, type = "info") => {
    // Dedup: si el MISMO mensaje+tipo ya está en pantalla no se apila otra
    // copia (un mismo error puede venir de dos fuentes — p.ej. playSong y el
    // evento error del <audio>). El timer del toast original sigue vigente.
    const key = `${type}\u0000${msg}`;
    if (shownRef.current.has(key)) return;
    const id = ++_nextId;
    shownRef.current.add(key);
    const timer = setTimeout(() => {
      shownRef.current.delete(key);
      timersRef.current.delete(id);
      setToasts((t) => t.filter((x) => x.id !== id));
    }, 3000);
    timersRef.current.set(id, timer);
    setToasts((t) => [...t, { id, msg, type }]);
  }, []);

  return { toasts, show };
}
