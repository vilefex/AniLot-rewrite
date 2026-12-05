#!/usr/bin/env bash
# XCFramework-ы libmpv для iOS: сборка MPVKit (LGPL-вариант) на зафиксированном коммите. Только macOS + Xcode.
# Результат: platform/ios-swiftui/Frameworks/*.xcframework и Frameworks/mpvkit.yml (зависимости для XcodeGen).
# Аппаратное декодирование — VideoToolbox; рендеринг — Vulkan/MoltenVK в CAMetalLayer (не штатный Metal-бэкенд mpv).
source "$(dirname "${BASH_SOURCE[0]}")/common.sh"
FW="$ROOT/platform/ios-swiftui/Frameworks"
STAMP="$(build_stamp ios.sh "platform=ios" "lgpl" "no-nonfree-patch")"
if [ -f "$FW/.done-$STAMP" ] && ls "$FW"/*.xcframework >/dev/null 2>&1; then echo "XCFramework-ы iOS уже собраны (кэш $STAMP)"; exit 0; fi
rm -f "$FW"/.done-*

fetch_pinned MPVKit "$MPVKIT_REPO" "$MPVKIT_TAG" "$MPVKIT_COMMIT"
SRC="$BUILD_ROOT/src/MPVKit"
cd "$SRC"

# MPVKit 0.40.0 безусловно добавляет `--enable-nonfree` (и `--enable-version3`) в конфигурацию FFmpeg
# (Sources/BuildScripts/XCFrameworkBuild/main.swift, ffmpegConfiguers). Сборка с nonfree не подлежит распространению, а ничто в
# нашей конфигурации (GnuTLS, VideoToolbox, без fdk-aac/OpenSSL в FFmpeg) его не требует — убираем флаг до сборки.
# `fetch_pinned` делает checkout --force, поэтому патч применяется заново при каждом запуске. perl есть и на штатном macOS.
MAIN="Sources/BuildScripts/XCFrameworkBuild/main.swift"
perl -0pi -e 's/"--enable-nonfree",\s*//' "$MAIN"
if grep -q 'enable-nonfree' "$MAIN"; then echo "ОШИБКА: не удалось убрать --enable-nonfree из MPVKit" >&2; exit 1; fi
grep -q 'enable-gpl' "$MAIN" || { echo "ОШИБКА: структура MPVKit изменилась — проверьте патч и лицензионные флаги" >&2; exit 1; }

# MPVKit 0.40.0 builds FFmpeg XCFrameworks and libmpv XCFrameworks into the same
# dist/release/xcframework directory. Its BaseBuild.createXCFramework() currently
# deletes every existing XCFramework before each library is emitted, so the
# subsequent libmpv build erases the FFmpeg frameworks it just produced.
# Each individual framework is already replaced in buildXCFramework(); remove
# only that unsafe global cleanup so the FFmpeg frameworks survive the mpv build.
BASE="$SRC/Sources/BuildScripts/XCFrameworkBuild/base.swift"
python3 - "$BASE" <<'PY'
from pathlib import Path
import sys

path = Path(sys.argv[1])
text = path.read_text()
old = '        try? Utility.removeFiles(extensions: [".xcframework"], currentDirectoryURL: self.xcframeworkDirectoryURL)'
if text.count(old) != 1:
    raise SystemExit("Unexpected MPVKit XCFramework cleanup implementation; refusing an unverified patch")
path.write_text(text.replace(
    old,
    "        // Keep XCFrameworks produced by earlier libraries; buildXCFramework replaces each named output."
))
PY
if grep -Fq 'Utility.removeFiles(extensions: [".xcframework"], currentDirectoryURL: self.xcframeworkDirectoryURL)' "$BASE"; then
  echo "ОШИБКА: небезопасная очистка XCFramework осталась в MPVKit" >&2
  exit 1
fi

make build platform=ios            # LGPL: аргумент enable-gpl НЕ передаётся

# Результат MPVKit — `dist/release/xcframework/*.xcframework` (BaseBuild.xcframeworkDirectoryURL),
# а не `Sources/*.xcframework`.
OUT="$SRC/dist/release/xcframework"
[ -d "$OUT" ] && ls "$OUT"/*.xcframework >/dev/null 2>&1 \
  || { echo "ОШИБКА: XCFramework-ы не найдены в $OUT (структура вывода MPVKit изменилась?). Содержимое release/:" >&2; ls -R "$SRC/release" 2>&1 | head -30 >&2; exit 1; }

mkdir -p "$FW" && rm -rf "$FW"/*.xcframework
cp -R "$OUT"/*.xcframework "$FW"/
for need in Libmpv Libavcodec Libavdevice Libavfilter Libavformat Libavutil Libswresample Libswscale Libass; do
  [ -d "$FW/$need.xcframework" ] || { echo "ОШИБКА: нет $need.xcframework среди собранных ($(ls "$FW" | tr '\n' ' '))" >&2; exit 1; }
done
# Срезы: должны быть устройство (ios-arm64) и симулятор.
for x in Libmpv Libavutil; do
  grep -q 'ios-arm64' "$FW/$x.xcframework/Info.plist" || { echo "ОШИБКА: в $x.xcframework нет среза ios-arm64" >&2; exit 1; }
  grep -q 'simulator' "$FW/$x.xcframework/Info.plist" || echo "ПРЕДУПРЕЖДЕНИЕ: в $x.xcframework нет среза симулятора — сборка для Simulator невозможна"
done

# Лицензия: конфигурация FFmpeg внутри XCFramework (ошибки не подавляются). version3 допускается: итог — LGPL-3.0 (docs/THIRD_PARTY.md).
ALLOW_VERSION3=1 assert_lgpl "$FW"
if ls "$FW" | grep -i -E 'smb|gpl' >/dev/null; then echo "ОШИБКА: в Frameworks есть GPL-компонент: $(ls "$FW" | grep -i -E 'smb|gpl')" >&2; exit 1; fi

# Файл для XcodeGen (`include: Frameworks/mpvkit.yml`).
{
  echo "targets:"; echo "  AniLot:"; echo "    dependencies:"
  emit_framework() {
    local name="$1"
    [ -d "$FW/$name.xcframework" ] || return 0
    echo "      - framework: Frameworks/$name.xcframework"
    echo "        embed: false"
  }
  # libmpv references FFmpeg; link it first, followed by the FFmpeg libraries it uses.
  for name in Libmpv Libavdevice Libavfilter Libavformat Libavcodec Libswresample Libswscale Libavutil; do
    emit_framework "$name"
  done
  # Then link the remaining MPVKit dependencies without relying on glob/alphabetical order.
  for x in "$FW"/*.xcframework; do
    [ -d "$x" ] || continue
    name="$(basename "$x" .xcframework)"
    case "$name" in
      Libmpv|Libavdevice|Libavfilter|Libavformat|Libavcodec|Libswresample|Libswscale|Libavutil) continue ;;
    esac
    emit_framework "$name"
  done
  for s in Metal QuartzCore VideoToolbox AudioToolbox CoreAudio CoreVideo CoreMedia AVFoundation Security CoreFoundation; do echo "      - sdk: $s.framework"; done
  for l in libc++.tbd libbz2.tbd libz.tbd libiconv.tbd libxml2.tbd; do echo "      - sdk: $l"; done
} > "$FW/mpvkit.yml"
echo "XCFramework-ы ($(ls "$FW"/*.xcframework | wc -l | tr -d ' ')): $(cd "$FW" && ls -d *.xcframework | tr '\n' ' ')"
touch "$FW/.done-$STAMP"
