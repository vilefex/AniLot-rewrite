#!/usr/bin/env bash
# Скачивает Anime4K v4.0.1 (MIT), проверяет SHA-256 архива и кладёт плоский набор .glsl в указанный каталог.
#   bash scripts/build-mpv/fetch-anime4k.sh <каталог назначения>
# После копирования проверяется, что присутствуют ВСЕ файлы, которые используют шесть профилей
# (crates/anilot-player/src/shaders.rs::builtin_profiles; соответствие списков проверяет тест
# `all_profile_files_are_listed_for_fetch_script`) и что каждый из них — шейдер mpv (`//!HOOK`).
source "$(dirname "${BASH_SOURCE[0]}")/common.sh"
DEST="${1:?каталог назначения}"
TMP="$(mktemp -d)"; trap 'rm -rf "$TMP"' EXIT

sha256_of() { if command -v sha256sum >/dev/null 2>&1; then sha256sum "$1" | cut -d' ' -f1; else shasum -a 256 "$1" | cut -d' ' -f1; fi; }

curl -fsSL "$ANIME4K_URL" -o "$TMP/a4k.zip"
ACTUAL="$(sha256_of "$TMP/a4k.zip")"
[ "$ACTUAL" = "$ANIME4K_SHA256" ] || { echo "ОШИБКА: SHA-256 Anime4K не совпал ($ACTUAL)" >&2; exit 1; }
unzip -q "$TMP/a4k.zip" -d "$TMP"
mkdir -p "$DEST"
# Только каталог glsl/ релиза (без tensorflow/…); `-exec … {} +` и `-path` работают и в BSD find (macOS).
find "$TMP" -path '*/glsl/*' -name '*.glsl' -type f -exec cp {} "$DEST"/ \;
cp "$TMP"/Anime4K-*/LICENSE "$DEST/LICENSE-Anime4K.txt"

# Файлы, используемые профилями Mode A/B/C × Fast/HQ.
REQUIRED=(
  Anime4K_Clamp_Highlights
  Anime4K_Restore_CNN_M Anime4K_Restore_CNN_Soft_M Anime4K_Restore_CNN_VL Anime4K_Restore_CNN_Soft_VL
  Anime4K_Upscale_CNN_x2_S Anime4K_Upscale_CNN_x2_M Anime4K_Upscale_CNN_x2_VL
  Anime4K_Upscale_Denoise_CNN_x2_M Anime4K_Upscale_Denoise_CNN_x2_VL
  Anime4K_AutoDownscalePre_x2 Anime4K_AutoDownscalePre_x4
)
for f in "${REQUIRED[@]}"; do
  [ -f "$DEST/$f.glsl" ] || { echo "ОШИБКА: $f.glsl отсутствует в релизе Anime4K" >&2; exit 1; }
  grep -q '//!HOOK' "$DEST/$f.glsl" || { echo "ОШИБКА: $f.glsl не шейдер mpv" >&2; exit 1; }
done
echo "Anime4K v4.0.1: $(ls "$DEST"/*.glsl | wc -l | tr -d ' ') шейдеров, обязательные ${#REQUIRED[@]} файлов профилей проверены → $DEST"
