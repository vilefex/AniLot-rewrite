#!/usr/bin/env bash
# Скачивает Anime4K v4.0.1 (MIT), проверяет SHA-256 и кладёт плоский набор .glsl в указанный каталог.
#   bash scripts/build-mpv/fetch-anime4k.sh <каталог назначения>
source "$(dirname "${BASH_SOURCE[0]}")/common.sh"
DEST="${1:?каталог назначения}"
TMP="$(mktemp -d)"; trap 'rm -rf "$TMP"' EXIT
curl -fsSL "$ANIME4K_URL" -o "$TMP/a4k.zip"
ACTUAL="$( (sha256sum "$TMP/a4k.zip" 2>/dev/null || shasum -a 256 "$TMP/a4k.zip") | cut -d' ' -f1)"
[ "$ACTUAL" = "$ANIME4K_SHA256" ] || { echo "ОШИБКА: SHA-256 Anime4K не совпал ($ACTUAL)" >&2; exit 1; }
unzip -q "$TMP/a4k.zip" -d "$TMP"
mkdir -p "$DEST"
find "$TMP" -path '*/glsl/*' -name '*.glsl' -exec cp {} "$DEST"/ \;
cp "$TMP"/Anime4K-*/LICENSE "$DEST/LICENSE-Anime4K.txt"
# Обязательные файлы профилей должны существовать и быть шейдерами mpv.
for f in Anime4K_Clamp_Highlights Anime4K_Restore_CNN_M Anime4K_Upscale_CNN_x2_M Anime4K_AutoDownscalePre_x2 Anime4K_AutoDownscalePre_x4 Anime4K_Upscale_CNN_x2_S; do
  grep -q '//!HOOK' "$DEST/$f.glsl" || { echo "ОШИБКА: $f.glsl отсутствует или не шейдер mpv" >&2; exit 1; }
done
echo "Anime4K: $(ls "$DEST"/*.glsl | wc -l) шейдеров → $DEST"
