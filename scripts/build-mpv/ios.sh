#!/usr/bin/env bash
# XCFramework-ы libmpv для iOS: сборка MPVKit (LGPL-вариант) на зафиксированном коммите.
# Результат: platform/ios-swiftui/Frameworks/*.xcframework и Frameworks/mpvkit.yml (зависимости для XcodeGen).
# Вывод об устройствах: MPVKit рендерит через Vulkan/MoltenVK в CAMetalLayer, аппаратное декодирование — VideoToolbox.
source "$(dirname "${BASH_SOURCE[0]}")/common.sh"
FW="$ROOT/platform/ios-swiftui/Frameworks"
fetch_pinned MPVKit "$MPVKIT_REPO" "$MPVKIT_TAG" "$MPVKIT_COMMIT"
cd "$BUILD_ROOT/src/MPVKit"
make build platform=ios            # LGPL; флаг enable-gpl НЕ передаётся
mkdir -p "$FW" && rm -rf "$FW"/*.xcframework
cp -R Sources/*.xcframework "$FW"/ 2>/dev/null || find . -name '*.xcframework' -maxdepth 4 -exec cp -R {} "$FW"/ \;
ls "$FW"/*.xcframework >/dev/null
{
  echo "targets:"; echo "  AniLot:"; echo "    dependencies:"
  for x in "$FW"/*.xcframework; do echo "      - framework: Frameworks/$(basename "$x")"; echo "        embed: false"; done
  for s in Metal QuartzCore VideoToolbox AudioToolbox CoreAudio CoreVideo CoreMedia AVFoundation Security CoreFoundation; do echo "      - sdk: $s.framework"; done
  for l in libc++.tbd libbz2.tbd libz.tbd libiconv.tbd libxml2.tbd; do echo "      - sdk: $l"; done
} > "$FW/mpvkit.yml"
# Лицензионная проверка: в сборке не должно быть GPL-опций FFmpeg.
if grep -R -a -E -q -- '--enable-(gpl|nonfree)' "$FW"/Libavutil.xcframework 2>/dev/null; then echo "ОШИБКА: GPL-сборка FFmpeg" >&2; exit 1; fi
echo "XCFramework-ы: $(ls "$FW"/*.xcframework | wc -l)"
