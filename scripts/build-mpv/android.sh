#!/usr/bin/env bash
# libmpv + FFmpeg + libass для Android arm64 через скрипты mpv-android на зафиксированном коммите.
# Результат: platform/android-compose/app/src/main/jniLibs/arm64-v8a/*.so (libmpv.so и зависимости).
#   Нужны: Android SDK/NDK (ANDROID_NDK_HOME), JDK 17, meson, ninja, nasm, pkg-config, git.
source "$(dirname "${BASH_SOURCE[0]}")/common.sh"
OUT="$ROOT/platform/android-compose/app/src/main/jniLibs/arm64-v8a"
fetch_pinned mpv-android "$MPV_ANDROID_REPO" "" "$MPV_ANDROID_COMMIT"
SRC="$BUILD_ROOT/src/mpv-android/buildscripts"
cd "$SRC"
# Загрузка зависимостей по их собственным зафиксированным версиям (include/depinfo.sh) и сборка только arm64.
./download.sh
./buildall.sh --arch arm64 mpv
PREFIX="$SRC/prefix/arm64"
mkdir -p "$OUT"
cp -v "$PREFIX"/lib/libmpv.so "$OUT/"
for dep in $(readelf -d "$PREFIX/lib/libmpv.so" | sed -n 's/.*Shared library: \[\(.*\)\]/\1/p'); do
  [ -f "$PREFIX/lib/$dep" ] && cp -v "$PREFIX/lib/$dep" "$OUT/"
done
# FFmpeg для MediaCodec ищется через libavcodec.so рядом с libmpv.so.
test -f "$OUT/libavcodec.so" || { echo "ОШИБКА: libavcodec.so не попала в jniLibs" >&2; exit 1; }
assert_lgpl "$OUT"
