import { useState, useRef, useCallback, useEffect } from "react";
import { api } from "../utils/api";
import { DEFAULT_ERROR_CODE } from "../utils/errorCodes";

export function useSearch(initialTab = "music") {
  const [query, setQuery] = useState("");
  const [results, setResults] = useState([]);
  const [searchArtists, setSearchArtists] = useState([]);
  const [searchAlbums, setSearchAlbums] = useState([]);
  const [songsVisible, setSongsVisible] = useState(5);
  // Pestaña inicial de Búsqueda — settings.defaultSearchTab ("music" | "videos").
  const [searchTab, setSearchTab] = useState(initialTab);
  const [videoResults, setVideoResults] = useState([]);
  const [videoLoading, setVideoLoading] = useState(false);
  const [videoError, setVideoError] = useState(null);
  const [searchLoading, setSearchLoading] = useState(false);
  // Errores con código reportable
  // Sin esto un fallo de búsqueda se tragaba en silencio y la pantalla
  // decía "Sin resultados" cuando en realidad no se pudo consultar.
  const [searchError, setSearchError] = useState(null); // { message, code }
  const [videoErrorCode, setVideoErrorCode] = useState(null);

  const searchInputRef = useRef(null);
  const searchTimeoutRef = useRef(null);
  // Cada búsqueda tiene token: una respuesta lenta de una consulta anterior
  // (o de antes de vaciar el campo) no puede pisar los resultados actuales.
  const searchReqRef = useRef(0);
  const videoReqRef = useRef(0);

  // Al desmontar: sin timers colgados ni setState de búsquedas en vuelo.
  useEffect(
    () => () => {
      if (searchTimeoutRef.current) clearTimeout(searchTimeoutRef.current);
      searchReqRef.current += 1;
      videoReqRef.current += 1;
    },
    [],
  );

  // Búsqueda de canciones

  const doSearch = useCallback(async (q) => {
    const req = ++searchReqRef.current;
    if (!q.trim()) {
      setResults([]);
      setSearchArtists([]);
      setSearchAlbums([]);
      setSearchError(null);
      setSearchLoading(false);
      return;
    }
    setSearchLoading(true);
    setSearchError(null);
    try {
      const d = await api.get(`/search?q=${encodeURIComponent(q)}&limit=25`);
      if (req !== searchReqRef.current) return;
      setResults(d.results || []);
      setSearchArtists(d.artists || []);
      setSearchAlbums(d.albums || []);
    } catch (e) {
      if (req !== searchReqRef.current) return;
      // Sin datos fiables: se limpian para que el estado de error no conviva
      // con resultados de una búsqueda anterior.
      setResults([]);
      setSearchArtists([]);
      setSearchAlbums([]);
      setSearchError({
        message: e?.message || "Error de búsqueda",
        code: e?.code || DEFAULT_ERROR_CODE,
      });
    } finally {
      if (req === searchReqRef.current) setSearchLoading(false);
    }
  }, []);

  // Búsqueda de videos

  const doSearchVideos = useCallback(async (q) => {
    const req = ++videoReqRef.current;
    if (!q.trim()) {
      setVideoResults([]);
      setVideoError(null);
      setVideoErrorCode(null);
      setVideoLoading(false);
      return;
    }
    setVideoLoading(true);
    setVideoError(null);
    setVideoErrorCode(null);
    try {
      const d = await api.get(`/search/videos?q=${encodeURIComponent(q)}&limit=20`);
      if (req !== videoReqRef.current) return;
      if (d.error) {
        // El backend devuelve 200 con { results: [], error } cuando el
        // proveedor de música falla: el mensaje llega sin `code`, se deriva.
        setVideoError(d.error);
        setVideoErrorCode(/ytmusic/i.test(String(d.error)) ? "E-YTM-01" : DEFAULT_ERROR_CODE);
        setVideoResults([]);
      } else setVideoResults(d.results || []);
    } catch (e) {
      if (req !== videoReqRef.current) return;
      setVideoError(e?.message || "Error de búsqueda de videos");
      setVideoErrorCode(e?.code || DEFAULT_ERROR_CODE);
      setVideoResults([]);
    } finally {
      if (req === videoReqRef.current) setVideoLoading(false);
    }
  }, []);

  // Manejador del input con debounce de 300 ms (lanza canciones y videos en
  // paralelo). El botón/Enter de SearchView también llama a este handler.
  // Rule: async-parallel — Promise.allSettled para operaciones independientes

  const handleSearchChange = useCallback(
    (value) => {
      setQuery(value);
      if (!value.trim()) {
        // Invalida también lo que esté en vuelo: no puede repoblar la vista
        // después de vaciar el buscador.
        searchReqRef.current += 1;
        videoReqRef.current += 1;
        setResults([]);
        setSearchArtists([]);
        setSearchAlbums([]);
        setVideoResults([]);
        setSearchError(null);
        setVideoError(null);
        setVideoErrorCode(null);
        setSearchLoading(false);
        setVideoLoading(false);
        if (searchTimeoutRef.current) {
          clearTimeout(searchTimeoutRef.current);
          searchTimeoutRef.current = null;
        }
        return;
      }
      if (searchTimeoutRef.current) {
        clearTimeout(searchTimeoutRef.current);
      }
      searchTimeoutRef.current = setTimeout(() => {
        searchTimeoutRef.current = null;
        void Promise.allSettled([doSearch(value), doSearchVideos(value)]);
      }, 300);
    },
    [doSearch, doSearchVideos],
  );

  return {
    query,
    setQuery,
    results,
    setResults,
    searchArtists,
    setSearchArtists,
    searchAlbums,
    setSearchAlbums,
    songsVisible,
    setSongsVisible,
    searchTab,
    setSearchTab,
    videoResults,
    setVideoResults,
    videoLoading,
    setVideoLoading,
    videoError,
    setVideoError,
    videoErrorCode,
    searchError,
    searchLoading,
    searchInputRef,
    doSearch,
    doSearchVideos,
    handleSearchChange,
  };
}
