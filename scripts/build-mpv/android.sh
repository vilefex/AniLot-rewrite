#!/usr/bin/env bash
# libmpv + FFmpeg + libass для Android через скрипты mpv-android на зафиксированном коммите.
# ABI выбирается переменной ANDROID_ABI: arm64-v8a (по умолчанию), armeabi-v7a, x86_64 или x86.
# Один запуск = один ABI; он обязан совпадать с `cargo ndk -t <abi>` и с -Panilot.abi в Gradle (см. build-android-compose.sh).
# Результат: platform/android-compose/app/src/main/jniLibs/<abi>/*.so (libmpv.so и ВСЕ транзитивные зависимости).
#   Нужны: Android SDK/NDK (ANDROID_NDK_HOME), JDK 17, meson, ninja, nasm, pkg-config, git.
source "$(dirname "${BASH_SOURCE[0]}")/common.sh"
ABI="${ANDROID_ABI:-arm64-v8a}"
MPV_ARCH="$(android_mpv_arch "$ABI")"            # имя архитектуры в скриптах mpv-android (и каталога prefix/)
OUT="$ROOT/platform/android-compose/app/src/main/jniLibs/$ABI"
STAMP="$(build_stamp android.sh "abi=$ABI" "mpv-android")"
DONE="$BUILD_ROOT/android-$ABI.done-$STAMP"      # маркер вне jniLibs: в APK попадают только .so
if [ -f "$DONE" ] && [ -f "$OUT/libmpv.so" ]; then echo "libmpv для Android ($ABI) уже собрана (кэш $STAMP)"; exit 0; fi
rm -f "$BUILD_ROOT"/android-"$ABI".done-*

fetch_pinned mpv-android "$MPV_ANDROID_REPO" "" "$MPV_ANDROID_COMMIT"
SRC="$BUILD_ROOT/src/mpv-android/buildscripts"
cd "$SRC"
# Загрузка зависимостей по их собственным зафиксированным версиям (include/depinfo.sh) и сборка только выбранного ABI.
./download.sh

# Mbed TLS is linked statically into libmpv.so. The pinned mpv-android build omits
# -fPIC when compiling libmbedtls.a, which causes Android linker relocation errors
# (for example R_AARCH64_ADR_PREL_PG_HI21) on every ABI. Patch the pinned build
# script so all Mbed TLS objects are position-independent before building.
MBEDTLS_SCRIPT="$SRC/scripts/mbedtls.sh"
python3 - "$MBEDTLS_SCRIPT" <<'PY'
from pathlib import Path
import sys

path = Path(sys.argv[1])
text = path.read_text()
old = "make -j$cores no_test"
new = 'make -j$cores no_test CFLAGS="-O2 -fPIC"'
if text.count(old) != 1:
    raise SystemExit("Unexpected mpv-android Mbed TLS build command; refusing an unverified PIC patch")
path.write_text(text.replace(old, new, 1))
PY
grep -Fq 'CFLAGS="-O2 -fPIC"' "$MBEDTLS_SCRIPT"

# The pinned mpv-android scripts enable GPL in both FFmpeg and mpv by default.
# AniLot distributes the LGPL build: keep --enable-version3 for Mbed TLS 3,
# but remove --enable-gpl and disable mpv's GPL-only components.
FFMPEG_SCRIPT="$SRC/scripts/ffmpeg.sh"
MPV_SCRIPT="$SRC/scripts/mpv.sh"
python3 - "$FFMPEG_SCRIPT" "$MPV_SCRIPT" <<'PY'
from pathlib import Path
import sys

ffmpeg_path, mpv_path = map(Path, sys.argv[1:])
ffmpeg = ffmpeg_path.read_text()
old_ffmpeg = "--disable-static --enable-shared --enable-{gpl,version3}"
new_ffmpeg = "--disable-static --enable-shared --enable-version3"
if ffmpeg.count(old_ffmpeg) != 1:
    raise SystemExit("Unexpected mpv-android FFmpeg flags; refusing an unverified LGPL patch")
ffmpeg_path.write_text(ffmpeg.replace(old_ffmpeg, new_ffmpeg, 1))

mpv = mpv_path.read_text()
old_mpv = "-Dlibmpv=true -Dcplayer=false"
new_mpv = "-Dlibmpv=true -Dcplayer=false -Dgpl=false"
if mpv.count(old_mpv) != 1:
    raise SystemExit("Unexpected mpv-android mpv Meson flags; refusing an unverified LGPL patch")
mpv_path.write_text(mpv.replace(old_mpv, new_mpv, 1))
PY
grep -Fq -- '--enable-version3' "$FFMPEG_SCRIPT"
! grep -Fq -- '--enable-{gpl,version3}' "$FFMPEG_SCRIPT"
grep -Fq -- '-Dgpl=false' "$MPV_SCRIPT"

./buildall.sh --arch "$MPV_ARCH" mpv
PREFIX="$SRC/prefix/$MPV_ARCH"

# NDK, которым mpv-android собрал libmpv/FFmpeg (скачивается его download.sh; версия — v_ndk в include/depinfo.sh).
# libc++_shared.so ОБЯЗАНА быть из этого же NDK: libmpv требует более новые символы libc++, чем есть в NDK 26 из CI
# (ANDROID_NDK_HOME), а APK, который собирает Rust-часть, — именно им. Иначе на телефоне:
#   UnsatisfiedLinkError: dlopen failed: cannot locate symbol "_ZNSt6__ndk127__from_chars_floating_pointIfEE…"
#   referenced by lib/arm64-v8a/libmpv.so  →  «Встроенный плеер недоступен».
MPV_NDK_VERSION="$(. ./include/depinfo.sh; echo "$v_ndk")"
MPV_NDK_DIR="$SRC/sdk/android-ndk-$MPV_NDK_VERSION"
[ -d "$MPV_NDK_DIR" ] || MPV_NDK_DIR="$(ls -d "$SRC"/sdk/android-ndk-* 2>/dev/null | head -1 || true)"
[ -n "$MPV_NDK_DIR" ] && [ -d "$MPV_NDK_DIR" ] || { echo "ОШИБКА: NDK mpv-android не найден в $SRC/sdk" >&2; exit 1; }
export MPV_NDK_DIR
echo "libc++_shared.so берётся из NDK mpv-android: $MPV_NDK_DIR"
rm -rf "$OUT"; mkdir -p "$OUT"
cp -v "$PREFIX/lib/libmpv.so" "$OUT/"

READELF_BIN="${READELF:-$(command -v readelf || command -v llvm-readelf || ls "${ANDROID_NDK_HOME:-/nonexistent}"/toolchains/llvm/prebuilt/*/bin/llvm-readelf 2>/dev/null | head -1)}"
[ -n "$READELF_BIN" ] || { echo "ОШИБКА: нужен readelf/llvm-readelf" >&2; exit 1; }
find_dep() { # имя → путь: сначала prefix mpv-android, затем libc++_shared из NDK
  local dep="$1" p
  [ -f "$PREFIX/lib/$dep" ] && { echo "$PREFIX/lib/$dep"; return; }
  if [ "$dep" = libc++_shared.so ]; then
    p="$(ls "$MPV_NDK_DIR"/toolchains/llvm/prebuilt/*/sysroot/usr/lib/$(android_triple "$ABI")/libc++_shared.so 2>/dev/null | head -1 || true)"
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
# libc++_shared.so из NDK mpv-android запоминается отдельно: `cargo ndk -o` (шаг сборки Rust) может положить в jniLibs свою,
# более старую копию — build-android-compose.sh возвращает эту.
mkdir -p "$BUILD_ROOT/android-libcxx/$ABI"
if [ -f "$OUT/libc++_shared.so" ]; then cp -v "$OUT/libc++_shared.so" "$BUILD_ROOT/android-libcxx/$ABI/libc++_shared.so"; fi
# FFmpeg для MediaCodec ищется через libavcodec.so рядом с libmpv.so.
test -f "$OUT/libavcodec.so" || { echo "ОШИБКА: libavcodec.so не попала в jniLibs" >&2; exit 1; }
verify_elf_deps "$OUT"
verify_libcxx_symbols "$OUT"
# --enable-version3 is required by Mbed TLS 3 and makes this an LGPL-3.0 build, not GPL.
ALLOW_VERSION3=1 assert_lgpl "$OUT"
touch "$DONE"
