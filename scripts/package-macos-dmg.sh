#!/usr/bin/env bash
# Упаковка AniLot для macOS: AniLot.app (с libmpv и её зависимостями внутри) → .dmg.
#   bash scripts/package-macos-dmg.sh <путь-к-бинарнику anilot> <выходной.dmg> [версия]
# Нужны: macOS, Homebrew `mpv` и `dylibbundler` (brew install mpv dylibbundler).
# Архитектура .dmg = архитектура бинарника (Apple Silicon: aarch64-apple-darwin, Intel: x86_64-apple-darwin);
# libmpv берётся из Homebrew той же архитектуры, что и runner.
#
# Подпись — ad-hoc (`codesign -s -`): без платного Apple Developer ID. Для Apple Silicon подпись обязательна, ad-hoc её удовлетворяет;
# при первом запуске macOS Gatekeeper попросит подтвердить открытие (ПКМ → «Открыть»).
set -euo pipefail
BIN="${1:?usage: package-macos-dmg.sh <anilot-binary> <out.dmg> [version]}"
OUT_DMG="${2:?usage: package-macos-dmg.sh <anilot-binary> <out.dmg> [version]}"
VERSION="${3:-0.0.0}"
VERSION="${VERSION#v}"
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

APP="$WORK/stage/AniLot.app"
MACOS="$APP/Contents/MacOS"; RES="$APP/Contents/Resources"; FW="$APP/Contents/Frameworks"
mkdir -p "$MACOS" "$RES" "$FW"

[ -x "$BIN" ] || { echo "Нет исполняемого файла: $BIN" >&2; exit 1; }
ARCH="$(lipo -archs "$BIN")"
echo "Бинарник: $BIN ($ARCH), версия $VERSION"
cp "$BIN" "$MACOS/anilot"
chmod +x "$MACOS/anilot"

# ── Иконка: repo/app_icon.png (512×512) → AniLot.icns ────────────────────────────────────────
ICONSET="$WORK/AniLot.iconset"; mkdir -p "$ICONSET"
SRC_ICON="$ROOT/repo/app_icon.png"
if [ -f "$SRC_ICON" ]; then
  for s in 16 32 128 256; do
    sips -z "$s" "$s" "$SRC_ICON" --out "$ICONSET/icon_${s}x${s}.png" >/dev/null
    sips -z "$((s * 2))" "$((s * 2))" "$SRC_ICON" --out "$ICONSET/icon_${s}x${s}@2x.png" >/dev/null
  done
  cp "$SRC_ICON" "$ICONSET/icon_512x512.png"
  iconutil -c icns "$ICONSET" -o "$RES/AniLot.icns"
else
  echo "Предупреждение: нет $SRC_ICON — приложение без иконки" >&2
fi

# ── libmpv и все её зависимости внутрь бандла (Contents/Frameworks) ───────────────────────────
# anilot-player ищет libmpv в <exe>/../Frameworks (см. crates/anilot-player/src/libmpv.rs: search_dirs).
BREW="$(brew --prefix)"
MPV_LIB=""
for c in "$(brew --prefix mpv 2>/dev/null)/lib/libmpv.2.dylib" "$BREW/lib/libmpv.2.dylib" "$BREW/lib/libmpv.dylib"; do
  [ -f "$c" ] && { MPV_LIB="$c"; break; }
done
[ -n "$MPV_LIB" ] || { echo "libmpv не найдена (brew install mpv)" >&2; exit 1; }
echo "libmpv: $MPV_LIB"
cp -L "$MPV_LIB" "$FW/libmpv.2.dylib"
chmod u+w "$FW/libmpv.2.dylib"
lipo -archs "$FW/libmpv.2.dylib" | grep -qw "${ARCH%% *}" || { echo "Архитектура libmpv не совпадает с бинарником ($ARCH)" >&2; exit 1; }
dylibbundler -of -b -cd -x "$FW/libmpv.2.dylib" -d "$FW" -p "@loader_path/" -s "$BREW/lib" -s "$(dirname "$MPV_LIB")"

# Homebrew's libmpv keeps its absolute Homebrew install-name even after its dependencies are bundled.
install_name_tool -id "@loader_path/libmpv.2.dylib" "$FW/libmpv.2.dylib"

# После dylibbundler в бандле не должно остаться ссылок на Homebrew — иначе у пользователя без Homebrew приложение не запустится.
BAD=0
while IFS= read -r f; do
  if otool -L "$f" 2>/dev/null | tail -n +2 | awk '{print $1}' | grep -E '^(/opt/homebrew|/usr/local/(opt|Cellar|lib))' ; then
    echo "ОШИБКА: $f ссылается на библиотеки вне бандла (см. выше)" >&2; BAD=1
  fi
done < <(find "$APP" -type f \( -name '*.dylib' -o -path '*/MacOS/*' \))
[ "$BAD" = 0 ] || exit 1
echo "В Frameworks: $(find "$FW" -name '*.dylib' | wc -l | tr -d ' ') библиотек"

# ── Минимальная версия macOS: максимум из minos всех Mach-O бандла ───────────────────────────
min_os() { # файл → версия
  { otool -l "$1" 2>/dev/null | awk '
      /cmd LC_BUILD_VERSION/ {b=1}
      b && /minos/ {print $2; b=0}
      /cmd LC_VERSION_MIN_MACOSX/ {m=1}
      m && /version/ {print $2; m=0}'; } || true
}
MINOS="11.0"
while IFS= read -r f; do
  v="$(min_os "$f" | sort -V | tail -n1)"
  [ -n "$v" ] && [ "$(printf '%s\n%s\n' "$MINOS" "$v" | sort -V | tail -n1)" = "$v" ] && MINOS="$v"
done < <(find "$APP" -type f \( -name '*.dylib' -o -path '*/MacOS/*' \))
echo "LSMinimumSystemVersion: $MINOS"

# ── Info.plist ────────────────────────────────────────────────────────────────────────────────
cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>AniLot</string>
  <key>CFBundleDisplayName</key><string>AniLot</string>
  <key>CFBundleIdentifier</key><string>org.aateam.anilot.desktop</string>
  <key>CFBundleExecutable</key><string>anilot</string>
  <key>CFBundleIconFile</key><string>AniLot</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
  <key>CFBundleShortVersionString</key><string>${VERSION}</string>
  <key>CFBundleVersion</key><string>${VERSION}</string>
  <key>LSMinimumSystemVersion</key><string>${MINOS}</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.entertainment</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSSupportsAutomaticGraphicsSwitching</key><true/>
</dict>
</plist>
PLIST
plutil -lint "$APP/Contents/Info.plist"

# ── Лицензии и список поставляемых библиотек ──────────────────────────────────────────────────
cp "$ROOT/LICENSE" "$RES/LICENSE"
cp "$ROOT/docs/THIRD_PARTY.md" "$RES/THIRD_PARTY.md"
{
  echo "libmpv и её зависимости взяты из Homebrew (mpv $(brew list --versions mpv | awk '{print $2}'))."
  echo "Их лицензии (в том числе LGPL/GPL) — у соответствующих проектов; подробности: THIRD_PARTY.md."
  echo
  (cd "$FW" && ls -1 *.dylib)
} > "$RES/BUNDLED-LIBRARIES.txt"

# ── Подпись (ad-hoc): сначала библиотеки, затем приложение ───────────────────────────────────
find "$FW" -type f -name '*.dylib' -exec codesign --force --sign - {} \;
codesign --force --sign - "$MACOS/anilot"
codesign --force --sign - "$APP"
codesign --verify --deep --strict --verbose=2 "$APP"

# ── DMG: приложение + ссылка на /Applications ─────────────────────────────────────────────────
ln -s /Applications "$WORK/stage/Applications"
mkdir -p "$(dirname "$OUT_DMG")"
rm -f "$OUT_DMG"
hdiutil create -volname "AniLot $VERSION" -srcfolder "$WORK/stage" -fs HFS+ -format UDZO -ov "$OUT_DMG"
hdiutil verify "$OUT_DMG"
ls -lh "$OUT_DMG"
