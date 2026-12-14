import { useState, useCallback, useRef } from "react";

const ALBUMS_KEY = "sw_liked_albums_v1";
const ARTISTS_KEY = "sw_followed_artists_v1";

function readList(key) {
  try {
    const raw = localStorage.getItem(key);
    const v = raw ? JSON.parse(raw) : [];
    return Array.isArray(v) ? v : [];
  } catch {
    return [];
  }
}

function writeList(key, value) {
  try {
    localStorage.setItem(key, JSON.stringify(value));
  } catch {}
}

/**
 * Álbumes con "Me gusta" + artistas que sigues (persistidos en localStorage).
 * Devuelve listas, chequeos y toggles; los toggles retornan true si se añadió.
 */
export function useSavedEntities() {
  const [likedAlbums, setLikedAlbums] = useState(() => readList(ALBUMS_KEY));
  const [followedArtists, setFollowedArtists] = useState(() => readList(ARTISTS_KEY));
  // Espejos síncronos: varios toggles seguidos antes del render no se pisan.
  const likedAlbumsRef = useRef(likedAlbums);
  const followedArtistsRef = useRef(followedArtists);

  const isAlbumLiked = useCallback(
    (browseId) => !!browseId && likedAlbumsRef.current.some((a) => a.browseId === browseId),
    [],
  );

  const isArtistFollowed = useCallback((artist) => {
    const key = typeof artist === "string" ? artist : artist?.browseId || artist?.name;
    if (!key) return false;
    return followedArtistsRef.current.some(
      (a) => a.browseId === key || a.name === key || (artist?.name && a.name === artist.name),
    );
  }, []);

  const toggleAlbumLike = useCallback((album) => {
    if (!album?.browseId) return false;
    const current = likedAlbumsRef.current;
    const exists = current.some((a) => a.browseId === album.browseId);
    const next = exists
      ? current.filter((a) => a.browseId !== album.browseId)
      : [
          {
            browseId: album.browseId,
            title: album.title || "",
            artist: album.artist || "",
            type: album.type || "Álbum",
            year: album.year || "",
            artistBrowseId: album.artistBrowseId || "",
            thumbnail: album.thumbnail || "",
            thumbnails: album.thumbnails || [],
            likedAt: Date.now(),
          },
          ...current,
        ];
    likedAlbumsRef.current = next;
    setLikedAlbums(next);
    writeList(ALBUMS_KEY, next);
    return !exists;
  }, []);

  const toggleFollow = useCallback((artist) => {
    const browseId = typeof artist === "string" ? "" : artist?.browseId || "";
    const name = typeof artist === "string" ? artist : artist?.name || "";
    if (!browseId && !name) return false;
    const current = followedArtistsRef.current;
    const exists = current.some(
      (a) => (browseId && a.browseId === browseId) || (name && a.name === name),
    );
    const next = exists
      ? current.filter((a) => !((browseId && a.browseId === browseId) || (name && a.name === name)))
      : [
          {
            browseId,
            name,
            thumbnail:
              (typeof artist === "string" ? "" : artist?.thumbnail) ||
              (typeof artist === "string" ? "" : artist?.thumbnails?.[0]?.url) ||
              "",
            thumbnails: typeof artist === "string" ? [] : artist?.thumbnails || [],
            followedAt: Date.now(),
          },
          ...current,
        ];
    followedArtistsRef.current = next;
    setFollowedArtists(next);
    writeList(ARTISTS_KEY, next);
    return !exists;
  }, []);

  return {
    likedAlbums,
    followedArtists,
    isAlbumLiked,
    isArtistFollowed,
    toggleAlbumLike,
    toggleFollow,
  };
}
