#!/usr/bin/env bash
# XCFramework-ы libmpv для iOS: сборка MPVKit (LGPL-вариант) на зафиксированном коммите. Только macOS + Xcode.
# Результат: platform/ios-swiftui/Frameworks/*.xcframework и Frameworks/mpvkit.yml (зависимости для XcodeGen).
# Аппаратное декодирование — VideoToolbox; рендеринг — Vulkan/MoltenVK в CAMetalLayer (не штатный Metal-бэкенд mpv).
source "$(dirname "${BASH_SOURCE[0]}")/common.sh"
FW="$ROOT/platform/ios-swiftui/Frameworks"
SRC="$BUILD_ROOT/src/MPVKit"
OUT="$SRC/dist/release/xcframework"
STAMP="$(build_stamp ios.sh "platform=ios" "lgpl" "local-mpvkit-spm")"
if [ -f "$FW/.done-$STAMP" ] && [ -f "$SRC/Package.swift" ] &&
   grep -Fq 'path: "dist/release/xcframework/Libmpv.xcframework"' "$SRC/Package.swift" &&
   [ -d "$OUT/Libmpv.xcframework" ] && [ -d "$OUT/Libavcodec.xcframework" ]; then
  echo "Локальный LGPL MPVKit Swift Package уже собран (кэш $STAMP)"
  exit 0
fi
mkdir -p "$FW"
rm -f "$FW"/.done-*
rm -rf "$FW"/*.xcframework
rm -f "$FW/mpvkit.yml"

fetch_pinned MPVKit "$MPVKIT_REPO" "$MPVKIT_TAG" "$MPVKIT_COMMIT"
SRC="$BUILD_ROOT/src/MPVKit"
OUT="$SRC/dist/release/xcframework"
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

# MPVKit builds FFmpeg and libmpv XCFrameworks into dist/release/xcframework.
[ -d "$OUT" ] || { echo "ОШИБКА: каталог XCFramework-ов не найден: $OUT" >&2; exit 1; }
for need in Libmpv Libavcodec Libavdevice Libavfilter Libavformat Libavutil Libswresample Libswscale; do
  [ -d "$OUT/$need.xcframework" ] || { echo "ОШИБКА: нет $need.xcframework в $OUT ($(ls "$OUT" | tr '\n' ' '))" >&2; exit 1; }
done

# Use locally built LGPL libmpv/FFmpeg binaries from MPVKit's Swift Package. The
# package itself supplies the rest of MPVKit's LGPL dependencies as pinned binary targets.
for x in Libmpv Libavutil; do
  grep -q 'ios-arm64' "$OUT/$x.xcframework/Info.plist" || { echo "ОШИБКА: в $x.xcframework нет среза ios-arm64" >&2; exit 1; }
  grep -q 'simulator' "$OUT/$x.xcframework/Info.plist" || echo "ПРЕДУПРЕЖДЕНИЕ: в $x.xcframework нет среза симулятора"
done

ALLOW_VERSION3=1 assert_lgpl "$OUT"
if find "$OUT" -maxdepth 1 \( -iname '*gpl*' -o -iname '*smb*' \) | grep -q .; then
  echo "ОШИБКА: в локальных MPVKit артефактах обнаружен GPL/SMB компонент" >&2
  exit 1
fi

python3 - "$SRC/Package.swift" <<'PY'
from pathlib import Path
import re
import sys

manifest = Path(sys.argv[1])
text = manifest.read_text()
names = (
    "Libmpv",
    "Libavcodec",
    "Libavdevice",
    "Libavfilter",
    "Libavformat",
    "Libavutil",
    "Libswresample",
    "Libswscale",
)
for name in names:
    pattern = re.compile(
        r'\.binaryTarget\(\s*name:\s*"'
        + re.escape(name)
        + r'",\s*url:\s*"[^"]+",\s*checksum:\s*"[^"]+"\s*\)'
    )
    replacement = (
        '.binaryTarget(\n'
        f'            name: "{name}",\n'
        f'            path: "dist/release/xcframework/{name}.xcframework"\n'
        '        )'
    )
    text, count = pattern.subn(replacement, text)
    if count != 1:
        raise SystemExit(f"Expected exactly one remote binaryTarget for {name}; found {count}")
    if not (manifest.parent / "dist/release/xcframework" / f"{name}.xcframework").is_dir():
        raise SystemExit(f"Local XCFramework for {name} is missing")
manifest.write_text(text)
PY

grep -Fq 'path: "dist/release/xcframework/Libmpv.xcframework"' "$SRC/Package.swift"
grep -Fq 'path: "dist/release/xcframework/Libavcodec.xcframework"' "$SRC/Package.swift"
touch "$FW/.done-$STAMP"
