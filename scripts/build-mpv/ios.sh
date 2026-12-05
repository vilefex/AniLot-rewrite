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

make build platform=ios            # LGPL: аргумент enable-gpl НЕ передаётся

# MPVKit 0.40.0 кладёт Libmpv в dist/release/xcframework, а отдельные
# FFmpeg XCFramework-ы — в dist/release/*.xcframework.zip.
OUT="$SRC/dist/release"
MPV_OUT="$OUT/xcframework/Libmpv.xcframework"
[ -d "$MPV_OUT" ] || { echo "ОШИБКА: нет $MPV_OUT. Содержимое dist/release/:" >&2; ls -R "$OUT" 2>&1 | head -60 >&2; exit 1; }

mkdir -p "$FW" && rm -rf "$FW"/*.xcframework
cp -R "$MPV_OUT" "$FW/"
found_archives=0
for archive in "$OUT"/*.xcframework.zip; do
  [ -f "$archive" ] || continue
  found_archives=1
  unzip -oq "$archive" -d "$FW"
done
[ "$found_archives" = 1 ] || { echo "ОШИБКА: MPVKit не создал отдельные dependency XCFramework ZIP-ы в $OUT" >&2; exit 1; }
for need in Libmpv Libavcodec Libavdevice Libavfilter Libavformat Libavutil Libswresample Libswscale; do
  [ -d "$FW/$need.xcframework" ] || { echo "ОШИБКА: нет $need.xcframework после распаковки MPVKit (содержимое: $(ls "$FW" | tr '\n' ' '))" >&2; exit 1; }
done
# Срезы: должны быть устройство (ios-arm64) и симулятор.
for x in Libmpv Libavcodec Libavutil; do
  grep -q 'ios-arm64' "$FW/$x.xcframework/Info.plist" || { echo "ОШИБКА: в $x.xcframework нет среза ios-arm64" >&2; exit 1; }
  grep -q 'simulator' "$FW/$x.xcframework/Info.plist" || echo "ПРЕДУПРЕЖДЕНИЕ: в $x.xcframework нет среза симулятора — сборка для Simulator невозможна"
done

# Лицензия: конфигурация FFmpeg внутри XCFramework (ошибки не подавляются). version3 допускается: итог — LGPL-3.0 (docs/THIRD_PARTY.md).
ALLOW_VERSION3=1 assert_lgpl "$FW"
if ls "$FW" | grep -i -E 'smb|gpl' >/dev/null; then echo "ОШИБКА: в Frameworks есть GPL-компонент: $(ls "$FW" | grep -i -E 'smb|gpl')" >&2; exit 1; fi

# Файл для XcodeGen (`include: Frameworks/mpvkit.yml`).
{
  echo "targets:"; echo "  AniLot:"; echo "    dependencies:"
  # MPVKit and FFmpeg are static frameworks: keep dependants before the
  # libraries they reference so the final Apple linker resolves symbols.
  for name in Libmpv Libavdevice Libavfilter Libavformat Libavcodec Libswscale Libswresample Libavutil; do
    x="$FW/$name.xcframework"
    [ -d "$x" ] || { echo "ОШИБКА: не найден $x при генерации mpvkit.yml" >&2; exit 1; }
    echo "      - framework: Frameworks/$name.xcframework"
    echo "        embed: false"
  done
  for s in Metal QuartzCore VideoToolbox AudioToolbox CoreAudio CoreVideo CoreMedia AVFoundation Security CoreFoundation; do echo "      - sdk: $s.framework"; done
  for l in libc++.tbd libbz2.tbd libz.tbd libiconv.tbd libxml2.tbd; do echo "      - sdk: $l"; done
} > "$FW/mpvkit.yml"
echo "XCFramework-ы ($(ls "$FW"/*.xcframework | wc -l | tr -d ' ')): $(cd "$FW" && ls -d *.xcframework | tr '\n' ' ')"
touch "$FW/.done-$STAMP"
