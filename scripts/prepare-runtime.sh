#!/usr/bin/env bash
# Prepara build/staging-linux para `tauri build --bundles deb,appimage`.
#
#   build/staging-linux/backend/openwave-backend   binario Rust release
#   build/staging-linux/yt-dlp/yt-dlp_linux        yt-dlp standalone pineado
#   build/staging-linux/qjs/qjs                    QuickJS-ng (retos JS de yt-dlp)
#   build/staging-linux/ffmpeg/ffmpeg              ffmpeg estático (MP3/vídeo)
#   build/staging-linux/licenses/                  licencias de las herramientas
#   build/staging-linux/.openwave-installed        marca del layout empaquetado
#
# Mismo contrato que scripts/prepare-runtime.ps1 en Windows. El arranque
# (src-tauri/src/lib.rs) y el backend (config.rs/ytdlp.rs) descubren el binario
# y las herramientas por layout, sin intérprete Python embebido.
#
# Idempotente: si existe build/staging-linux/.ready y no cambiaron el backend
# Rust ni los pines, no hace nada. `--force` reconstruye.

set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
CACHE="$ROOT/build/cache"
STAGE="$ROOT/build/staging-linux"
BACKEND_DST="$STAGE/backend"
YTDLP_DIR="$STAGE/yt-dlp"
QJS_DIR="$STAGE/qjs"
FFMPEG_DIR="$STAGE/ffmpeg"
LICENSES_DIR="$STAGE/licenses"
MARKER="$STAGE/.ready"
FORCE=0

for arg in "$@"; do
  case "$arg" in
    --force) FORCE=1 ;;
    -h|--help) sed -n '2,16p' "${BASH_SOURCE[0]}"; exit 0 ;;
    *) echo "Argumento desconocido: $arg" >&2; exit 2 ;;
  esac
done

# Pines de herramientas (URL + SHA-256; yt-dlp y QuickJS verificados en
# docs/research/rust-backend/f0-ytdlp.md y contra los assets de GitHub).
YTDLP_VERSION="2026.11.23"
YTDLP_NAME="yt-dlp_linux"
YTDLP_SHA256="249ddb058234276bc449b9cd9492aad9f133bda5923c61a9e39983ae114ef17d"
YTDLP_URL="https://github.com/yt-dlp/yt-dlp/releases/download/${YTDLP_VERSION}/${YTDLP_NAME}"

QJS_VERSION="0.18.0"
QJS_NAME="qjs-linux-x86_64"
QJS_SHA256="85ded23b9fabe8c1644fc40a8d2bbdd71157affcbd807359c618cc717ee24d7d"
QJS_URL="https://github.com/quickjs-ng/quickjs/releases/download/v${QJS_VERSION}/${QJS_NAME}"

# FFmpeg-Builds (antes BtbN) rota los autobuilds (los publica a diario y
# retira los antiguos): el pin caduca. Para renovarlo, coge el asset
# linux64-gpl-8.1 del release autobuild más reciente y actualiza nombre, URL
# y sha256 (la API de GitHub expone el digest del asset).
FFMPEG_BUILD="autobuild-2026-12-16-12-43"
FFMPEG_NAME="ffmpeg-n8.1.4-41-gffe6cbcbb3-linux64-gpl-8.1.tar.xz"
FFMPEG_SHA256="cf32b67a10069a2dd5f69a99248d871beb282b13c9d51c18244b0c06b88cb584"
FFMPEG_URL="https://github.com/FFmpeg-Builds/FFmpeg-Builds/releases/download/${FFMPEG_BUILD}/${FFMPEG_NAME}"

# Licencias distribuidas junto a las herramientas.
LIC_YTDLP_URL="https://raw.githubusercontent.com/yt-dlp/yt-dlp/${YTDLP_VERSION}/LICENSE"
LIC_YTDLP_SHA256="7e12e5df4bae12cb21581ba157ced20e1986a0508dd10d0e8a4ab9a4cf94e85c"
LIC_YTDLP_THIRD_URL="https://raw.githubusercontent.com/yt-dlp/yt-dlp/${YTDLP_VERSION}/THIRD_PARTY_LICENSES.txt"
LIC_YTDLP_THIRD_SHA256="510233b06ab5222b087d3384ac82ee3f369fde9991fb71e08175d88b72383584"
LIC_QJS_URL="https://raw.githubusercontent.com/quickjs-ng/quickjs/v${QJS_VERSION}/LICENSE"
LIC_QJS_SHA256="96f73f9d2a16c21a36b418f06073be26e7d6d5e7c1bc99756b21a4f2c74ef171"
LIC_FFMPEG_URL="https://raw.githubusercontent.com/FFmpeg/FFmpeg/n8.1.3/COPYING.GPLv3"
LIC_FFMPEG_SHA256="8ceb4b9ee5adedde47b31e975c1d90c73ad27b6b165a1dcd80c7c545eb65b903"

log() { printf '%s\n' "$*"; }
die() { printf 'ERROR: %s\n' "$*" >&2; exit 1; }

sha256_of() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | cut -d' ' -f1
  else
    shasum -a 256 "$1" | cut -d' ' -f1
  fi
}

# Hash del código Rust que se compila en el binario (mismo conjunto que el
# script de Windows) para invalidar el marcador si cambia.
backend_code_hash() {
  (
    cd "$ROOT"
    {
      find src-tauri/backend/src -type f -print0 | sort -z | xargs -0 sha256sum
      # Cargo.lock se excluye en ambos scripts: Cargo puede reescribirlo
      # durante el build sin que cambie el codigo empaquetado.
      sha256sum src-tauri/backend/Cargo.toml src-tauri/Cargo.toml
    } | sha256sum | cut -d' ' -f1
  )
}

# Descarga con hash pineado; reutiliza la caché si ya está.
fetch() {
  local url="$1" dest="$2" expected="$3" what="$4"
  if [ -f "$dest" ] && [ "$(sha256_of "$dest")" = "$expected" ]; then
    log "  $what: en caché"
    return 0
  fi
  log "  $what: descargando $(basename "$dest")"
  curl -fL --retry 3 --retry-delay 2 --connect-timeout 20 \
    -o "$dest.part" "$url" || die "falló la descarga de $what"
  local got
  got="$(sha256_of "$dest.part")"
  [ "$got" = "$expected" ] || {
    rm -f "$dest.part"
    die "$what con hash inesperado ($got, se esperaba $expected)"
  }
  mv "$dest.part" "$dest"
}

command -v cargo >/dev/null 2>&1 || die "falta cargo para compilar openwave-backend"

mkdir -p "$CACHE" "$STAGE"

# Versión del layout del staging. Súbela al cambiar cómo se empaqueta para
# invalidar cachés `.ready` antiguas aunque los pines no cambien.
LAYOUT_VERSION="3"
want="$( {
  printf 'layout=%s\n' "$LAYOUT_VERSION"
  printf 'ytdlp=%s %s\n' "$YTDLP_VERSION" "$YTDLP_SHA256"
  printf 'qjs=%s %s\n' "$QJS_VERSION" "$QJS_SHA256"
  printf 'ffmpeg=%s %s %s\n' "$FFMPEG_BUILD" "$FFMPEG_NAME" "$FFMPEG_SHA256"
  printf 'licencias=%s %s %s %s\n' \
    "$LIC_YTDLP_SHA256" "$LIC_YTDLP_THIRD_SHA256" "$LIC_QJS_SHA256" "$LIC_FFMPEG_SHA256"
  backend_code_hash
} | sha256sum | cut -d' ' -f1)"
if [ "$FORCE" -eq 0 ] && [ -f "$MARKER" ] && [ "$(cat "$MARKER")" = "$want" ]; then
  log "Staging ya preparado (build/staging-linux/.ready). Usa --force para reconstruir."
  exit 0
fi

log "[1/7] Descargas pineadas -> build/cache"
fetch "$YTDLP_URL" "$CACHE/$YTDLP_NAME" "$YTDLP_SHA256" "yt-dlp $YTDLP_VERSION"
fetch "$QJS_URL" "$CACHE/$QJS_NAME" "$QJS_SHA256" "QuickJS-ng $QJS_VERSION"
fetch "$FFMPEG_URL" "$CACHE/$FFMPEG_NAME" "$FFMPEG_SHA256" "ffmpeg $FFMPEG_BUILD"
fetch "$LIC_YTDLP_URL" "$CACHE/yt-dlp-LICENSE" "$LIC_YTDLP_SHA256" "licencia yt-dlp"
fetch "$LIC_YTDLP_THIRD_URL" "$CACHE/yt-dlp-THIRD_PARTY_LICENSES.txt" \
  "$LIC_YTDLP_THIRD_SHA256" "licencias de terceros de yt-dlp"
fetch "$LIC_QJS_URL" "$CACHE/quickjs-ng-LICENSE" "$LIC_QJS_SHA256" "licencia QuickJS-ng"
fetch "$LIC_FFMPEG_URL" "$CACHE/ffmpeg-COPYING.GPLv3" "$LIC_FFMPEG_SHA256" "licencia ffmpeg"

log "[2/7] Staging limpio -> build/staging-linux"
rm -rf "$STAGE"
mkdir -p "$BACKEND_DST" "$YTDLP_DIR" "$QJS_DIR" "$FFMPEG_DIR" "$LICENSES_DIR"

log "[3/7] Backend Rust -> backend/openwave-backend"
cargo build --manifest-path "$ROOT/src-tauri/Cargo.toml" --release -p openwave-backend
backend_bin="$ROOT/src-tauri/target/release/openwave-backend"
[ -x "$backend_bin" ] || die "no aparece $backend_bin tras compilar"
cp "$backend_bin" "$BACKEND_DST/openwave-backend"
chmod 755 "$BACKEND_DST/openwave-backend"
if command -v strip >/dev/null 2>&1; then
  strip --strip-unneeded "$BACKEND_DST/openwave-backend" || true
fi

log "[4/7] yt-dlp standalone -> yt-dlp/yt-dlp_linux"
cp "$CACHE/$YTDLP_NAME" "$YTDLP_DIR/yt-dlp_linux"
chmod 755 "$YTDLP_DIR/yt-dlp_linux"
ytdlp_version="$("$YTDLP_DIR/yt-dlp_linux" --version | tr -d '\r')"
[ "$ytdlp_version" = "$YTDLP_VERSION" ] ||
  die "yt-dlp inesperado: $ytdlp_version (se esperaba $YTDLP_VERSION)"
log "  yt-dlp $ytdlp_version"

log "[5/7] QuickJS-ng -> qjs/qjs"
cp "$CACHE/$QJS_NAME" "$QJS_DIR/qjs"
chmod 755 "$QJS_DIR/qjs"
[ "$("$QJS_DIR/qjs" --version 2>&1 | head -n1 | tr -d '\r')" = "$QJS_VERSION" ] ||
  die "QuickJS-ng inesperado (se esperaba $QJS_VERSION)"
"$QJS_DIR/qjs" -e 'console.log("  QuickJS ok")' || die "QuickJS-ng no ejecuta scripts"

log "[6/7] ffmpeg estático -> ffmpeg/ffmpeg"
ff_tmp="$(mktemp -d)"
tar -xJf "$CACHE/$FFMPEG_NAME" -C "$ff_tmp" || die "no se pudo extraer ffmpeg"
ff_bin="$(find "$ff_tmp" -type f -path '*/bin/ffmpeg' | head -n1)"
[ -n "$ff_bin" ] || die "no encuentro el binario ffmpeg en el tar"
cp "$ff_bin" "$FFMPEG_DIR/ffmpeg"
chmod 755 "$FFMPEG_DIR/ffmpeg"
# El binario estático viene sin strip: se quitan los símbolos de depuración.
if command -v strip >/dev/null 2>&1; then
  strip --strip-unneeded "$FFMPEG_DIR/ffmpeg" || true
fi
rm -rf "$ff_tmp"
"$FFMPEG_DIR/ffmpeg" -hide_banner -version | head -n1 | sed 's/^/  /'

log "[7/7] Licencias, marca de layout y marcador"
cp "$CACHE/yt-dlp-LICENSE" "$LICENSES_DIR/yt-dlp-LICENSE"
cp "$CACHE/yt-dlp-THIRD_PARTY_LICENSES.txt" \
  "$LICENSES_DIR/yt-dlp-THIRD_PARTY_LICENSES.txt"
cp "$CACHE/quickjs-ng-LICENSE" "$LICENSES_DIR/quickjs-ng-LICENSE"
cp "$CACHE/ffmpeg-COPYING.GPLv3" "$LICENSES_DIR/ffmpeg-COPYING.GPLv3"
printf 'layout=rust\n' > "$STAGE/.openwave-installed"
printf '%s' "$want" > "$MARKER"

log ""
log "Staging listo en build/staging-linux:"
du -sh "$BACKEND_DST" "$YTDLP_DIR" "$QJS_DIR" "$FFMPEG_DIR" "$LICENSES_DIR" | sed 's/^/  /'
log "Layout:"
log "  backend/openwave-backend | yt-dlp/yt-dlp_linux | qjs/qjs | ffmpeg/ffmpeg"
