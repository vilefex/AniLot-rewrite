#!/usr/bin/env bash
# libmpv + FFmpeg + libass для Android через скрипты mpv-android на зафиксированном коммите.
# ABI: ТОЛЬКО arm64-v8a (намеренно; совпадает с abiFilters в app/build.gradle.kts и с `cargo ndk -t arm64-v8a`).
# Результат: platform/android-compose/app/src/main/jniLibs/arm64-v8a/*.so (libmpv.so и ВСЕ транзитивные зависимости).
#   Нужны: Android SDK/NDK (ANDROID_NDK_HOME), JDK 17, meson, ninja, nasm, pkg-config, git.
source "$(dirname "${BASH_SOURCE[0]}")/common.sh"
OUT="$ROOT/platform/android-compose/app/src/main/jniLibs/arm64-v8a"
STAMP="$(build_stamp android.sh "abi=arm64-v8a" "mpv-android")"
DONE="$BUILD_ROOT/android-arm64.done-$STAMP"   # маркер вне jniLibs: в APK попадают только .so
if [ -f "$DONE" ] && [ -f "$OUT/libmpv.so" ]; then echo "libmpv для Android уже собрана (кэш $STAMP)"; exit 0; fi
rm -f "$BUILD_ROOT"/android-arm64.done-*

fetch_pinned mpv-android "$MPV_ANDROID_REPO" "" "$MPV_ANDROID_COMMIT"
SRC="$BUILD_ROOT/src/mpv-android/buildscripts"
cd "$SRC"
# Загрузка зависимостей по их собственным зафиксированным версиям (include/depinfo.sh) и сборка только arm64.
./download.sh
# mpv-android's pinned upstream scripts enable GPL and FFmpeg version3 by default.
# Patch only the exact pinned options; fail closed if upstream changes their shape.
python3 - "$SRC/scripts/ffmpeg.sh" "$SRC/scripts/mpv.sh" <<'PY'
from pathlib import Path
import sys

def replace_once(filename: str, old: str, new: str) -> None:
    path = Path(filename)
    source = path.read_text(encoding="utf-8")
    if old in source:
        source = source.replace(old, new, 1)
    elif new not in source:
        raise SystemExit(f"ОШИБКА: ожидаемые флаги не найдены в {path}")
    path.write_text(source, encoding="utf-8")

replace_once(sys.argv[1], "--enable-{gpl,version3}", "--disable-gpl --enable-version3")
replace_once(sys.argv[2], "-Dlibmpv=true -Dcplayer=false", "-Dlibmpv=true -Dcplayer=false -Dgpl=false")
PY
# libmpv собирается этим NDK (сейчас r30); его libc++_shared.so должна идти в APK,
# а не runtime из отдельного NDK, которым Gradle собирает JNI-мост.
source "$SRC/include/depinfo.sh"
MPV_NDK_ROOT="$SRC/sdk/android-ndk-${v_ndk}"
# Clean is required because the GPL defaults above differ from the upstream build configuration.
./buildall.sh --arch arm64 --clean mpv
meson configure "$SRC/deps/mpv/_build_arm64" | grep -E '^[[:space:]]*gpl[[:space:]]+false' >/dev/null \
  || { echo "ОШИБКА: Android mpv собран не с -Dgpl=false" >&2; exit 1; }
PREFIX="$SRC/prefix/arm64"
rm -rf "$OUT"; mkdir -p "$OUT"
cp -v "$PREFIX/lib/libmpv.so" "$OUT/"

READELF_BIN="${READELF:-$(command -v readelf || command -v llvm-readelf || ls "${ANDROID_NDK_HOME:-/nonexistent}"/toolchains/llvm/prebuilt/*/bin/llvm-readelf 2>/dev/null | head -1)}"
[ -n "$READELF_BIN" ] || { echo "ОШИБКА: нужен readelf/llvm-readelf" >&2; exit 1; }
find_dep() { # имя → путь: сначала prefix mpv-android, затем libc++_shared из NDK
  local dep="$1" p
  [ -f "$PREFIX/lib/$dep" ] && { echo "$PREFIX/lib/$dep"; return; }
  if [ "$dep" = libc++_shared.so ]; then
    # Приоритет — runtime именно того NDK, которым mpv-android собрал libmpv.
    p="$(find "$MPV_NDK_ROOT/toolchains/llvm/prebuilt" -path '*/sysroot/usr/lib/aarch64-linux-android/libc++_shared.so' -print -quit 2>/dev/null)"
    if [ -z "$p" ]; then
      # Резерв для нестандартного layout NDK; не подменяем найденный runtime.
      p="$(find "${ANDROID_NDK_HOME:-/nonexistent}/toolchains/llvm/prebuilt" -path '*/sysroot/usr/lib/aarch64-linux-android/libc++_shared.so' -print -quit 2>/dev/null)"
    fi
    [ -n "$p" ] && echo "$p"
  fi
  return 0
}
# Транзитивное замыкание: libmpv → libavcodec → libavutil → …; системные библиотеки проверяет verify_elf_deps.
changed=1
while [ "$changed" = 1 ]; do
  changed=0
  for f in "$OUT"/*.so; do
    for dep in $("$READELF_BIN" -d "$f" | sed -n 's/.*Shared library: \[\(.*\)\]/\1/p'); do
      [ -f "$OUT/$dep" ] && continue
      src="$(find_dep "$dep")"
      if [ -n "$src" ]; then cp -v "$src" "$OUT/"; changed=1; fi
    done
  done
done
# FFmpeg для MediaCodec ищется через libavcodec.so рядом с libmpv.so.
test -f "$OUT/libavcodec.so" || { echo "ОШИБКА: libavcodec.so не попала в jniLibs" >&2; exit 1; }
verify_elf_deps "$OUT"
ALLOW_VERSION3=1 assert_lgpl "$OUT"
touch "$DONE"
