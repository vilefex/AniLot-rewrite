#!/usr/bin/env bash
# Сборка libmpv (LGPL) для Windows (MSYS2/MinGW64), Linux и macOS на зафиксированных версиях.
#   bash scripts/build-mpv/desktop.sh <windows|linux|macos>
# Результат: build/mpv/<os>/{lib,include,bin}. FFmpeg — LGPL (--disable-gpl --disable-nonfree),
# mpv — `-Dgpl=false`. Каталог кэшируется в CI по хэшу versions.env.
source "$(dirname "${BASH_SOURCE[0]}")/common.sh"
OS="${1:?windows|linux|macos}"
PREFIX="$BUILD_ROOT/$OS"
JOBS="${JOBS:-$( (nproc || sysctl -n hw.ncpu) 2>/dev/null || echo 4)}"
if [ -f "$PREFIX/.done-$(sha256sum "$HERE/versions.env" 2>/dev/null | cut -c1-16 || shasum -a 256 "$HERE/versions.env" | cut -c1-16)" ]; then
  echo "libmpv для $OS уже собрана (кэш)"; exit 0
fi
export PKG_CONFIG_PATH="$PREFIX/lib/pkgconfig:$PREFIX/lib64/pkgconfig:${PKG_CONFIG_PATH:-}"
export PATH="$PREFIX/bin:$PATH"

fetch_pinned ffmpeg "$FFMPEG_REPO" "$FFMPEG_TAG" "$FFMPEG_COMMIT"
fetch_pinned libass "$LIBASS_REPO" "$LIBASS_TAG" "$LIBASS_COMMIT"
fetch_pinned libplacebo "$LIBPLACEBO_REPO" "$LIBPLACEBO_TAG" "$LIBPLACEBO_COMMIT"
fetch_pinned mpv "$MPV_REPO" "$MPV_TAG" "$MPV_COMMIT"

# 1. FFmpeg (LGPL, динамические библиотеки, аппаратные декодеры платформы).
HW=()
case "$OS" in
  windows) HW=(--enable-d3d11va --enable-dxva2 --target-os=mingw32) ;;
  linux)   HW=(--enable-vaapi --enable-vdpau --enable-ffnvcodec) ;;   # NVDEC через nv-codec-headers
  macos)   HW=(--enable-videotoolbox --enable-audiotoolbox) ;;
esac
mkdir -p "$BUILD_ROOT/obj/ffmpeg-$OS" && cd "$BUILD_ROOT/obj/ffmpeg-$OS"
"$BUILD_ROOT/src/ffmpeg/configure" --prefix="$PREFIX" --enable-shared --disable-static --disable-gpl --disable-nonfree --disable-version3 \
  --disable-programs --disable-doc --disable-debug --enable-pic "${HW[@]}"
make -j"$JOBS" && make install

# 2. libass (ASS/SSA).
cd "$BUILD_ROOT/src/libass" && meson setup "$BUILD_ROOT/obj/libass-$OS" --prefix="$PREFIX" --libdir=lib --default-library=shared --buildtype=release --wipe 2>/dev/null \
  || meson setup "$BUILD_ROOT/obj/libass-$OS" --prefix="$PREFIX" --libdir=lib --default-library=shared --buildtype=release
meson install -C "$BUILD_ROOT/obj/libass-$OS"

# 3. libplacebo (gpu-next, шейдеры); glslang/shaderc берутся из подмодулей/системы.
cd "$BUILD_ROOT/src/libplacebo" && (meson setup "$BUILD_ROOT/obj/libplacebo-$OS" --prefix="$PREFIX" --libdir=lib --default-library=shared --buildtype=release -Ddemos=false -Dtests=false --wipe 2>/dev/null \
  || meson setup "$BUILD_ROOT/obj/libplacebo-$OS" --prefix="$PREFIX" --libdir=lib --default-library=shared --buildtype=release -Ddemos=false -Dtests=false)
meson install -C "$BUILD_ROOT/obj/libplacebo-$OS"

# 4. mpv → только libmpv, без GPL.
cd "$BUILD_ROOT/src/mpv"
FEATURES=(-Dlibmpv=true -Dcplayer=false -Dgpl=false -Dtests=false -Dlua=disabled -Djavascript=disabled -Dmanpage-build=disabled)
case "$OS" in
  windows) FEATURES+=(-Dd3d11=enabled -Dwin32-threads=enabled) ;;
  linux)   FEATURES+=(-Dx11=enabled -Dwayland=enabled -Dvaapi=enabled -Dvulkan=enabled) ;;
  macos)   FEATURES+=(-Dcocoa=enabled -Dmacos-cocoa-cb=enabled -Dvideotoolbox-gl=enabled) ;;
esac
meson setup "$BUILD_ROOT/obj/mpv-$OS" --prefix="$PREFIX" --libdir=lib --buildtype=release "${FEATURES[@]}" --wipe 2>/dev/null \
  || meson setup "$BUILD_ROOT/obj/mpv-$OS" --prefix="$PREFIX" --libdir=lib --buildtype=release "${FEATURES[@]}"
meson install -C "$BUILD_ROOT/obj/mpv-$OS"

assert_lgpl "$PREFIX/lib"; assert_lgpl "$PREFIX/bin" || true
touch "$PREFIX/.done-$(sha256sum "$HERE/versions.env" 2>/dev/null | cut -c1-16 || shasum -a 256 "$HERE/versions.env" | cut -c1-16)"
echo "libmpv ($OS) → $PREFIX"
