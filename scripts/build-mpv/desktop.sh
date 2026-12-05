#!/usr/bin/env bash
# Сборка libmpv (LGPL) для Windows (MSYS2/MinGW64), Linux и macOS на зафиксированных версиях.
#   bash scripts/build-mpv/desktop.sh <windows|linux|macos>
# Результат: build/mpv/<os>/{lib,include,bin} и build/mpv/<os>/BUILD-INFO.txt.
# FFmpeg — LGPL (--disable-gpl --disable-nonfree --disable-version3), mpv — `-Dgpl=false`.
# Кэш (`.done-<ключ>`): ключ включает versions.env, все скрипты, ОС/архитектуру хоста и параметры — см. `build_stamp`.
source "$(dirname "${BASH_SOURCE[0]}")/common.sh"
OS="${1:?windows|linux|macos}"
PREFIX="$BUILD_ROOT/$OS"
JOBS="${JOBS:-$( (nproc || sysctl -n hw.ncpu) 2>/dev/null || echo 4)}"
STAMP="$(build_stamp desktop.sh "$OS" "ffmpeg=lgpl" "mpv=-Dgpl=false")"
if [ -f "$PREFIX/.done-$STAMP" ]; then echo "libmpv для $OS уже собрана (кэш $STAMP)"; exit 0; fi
rm -f "$PREFIX"/.done-*   # маркеры других конфигураций недействительны
require_meson 1.3.0
export PKG_CONFIG_PATH="$PREFIX/lib/pkgconfig:$PREFIX/lib64/pkgconfig:${PKG_CONFIG_PATH:-}"
export PATH="$PREFIX/bin:$PATH"

fetch_pinned ffmpeg "$FFMPEG_REPO" "$FFMPEG_TAG" "$FFMPEG_COMMIT"
fetch_pinned libass "$LIBASS_REPO" "$LIBASS_TAG" "$LIBASS_COMMIT"
fetch_pinned libplacebo "$LIBPLACEBO_REPO" "$LIBPLACEBO_TAG" "$LIBPLACEBO_COMMIT"
fetch_pinned mpv "$MPV_REPO" "$MPV_TAG" "$MPV_COMMIT"

# Python 3.14 tightened ElementTree's constructor: libplacebo passes an
# ElementTree where its VkXML subclass needs the root Element. Patch the
# pinned generator deterministically on Windows, and fail if upstream changes.
if [ "$OS" = windows ] || [ "$OS" = macos ]; then
  PYTHON_BIN="$(command -v python3 || command -v python || true)"
  [ -n "$PYTHON_BIN" ] || { echo "ОШИБКА: Python 3 нужен для патча libplacebo utils_gen.py" >&2; exit 1; }
  "$PYTHON_BIN" - "$BUILD_ROOT/src/libplacebo/src/vulkan/utils_gen.py" <<'PY'
from pathlib import Path
import sys

path = Path(sys.argv[1])
source = path.read_text(encoding="utf-8")
old = "registry = VkXML(ET.parse(xmlfile))"
new = "registry = VkXML(ET.parse(xmlfile).getroot())"
if old in source:
    source = source.replace(old, new, 1)
elif new not in source:
    raise SystemExit(f"ОШИБКА: неизвестный вызов ElementTree в {path}")
path.write_text(source, encoding="utf-8")
PY
fi

# 0. NVDEC (Linux): заголовки ffnvcodec — зафиксированная версия, установленная в наш prefix (а не системные из пакета).
if [ "$OS" = linux ]; then
  fetch_pinned nv-codec-headers "$NV_CODEC_HEADERS_REPO" "$NV_CODEC_HEADERS_TAG" "$NV_CODEC_HEADERS_COMMIT"
  make -C "$BUILD_ROOT/src/nv-codec-headers" PREFIX="$PREFIX" install
  pkg-config --exists ffnvcodec || { echo "ОШИБКА: ffnvcodec.pc не найден в $PREFIX" >&2; exit 1; }
  # Системные заголовки не должны подменять наши: pkg-config обязан указывать в prefix.
  case "$(pkg-config --variable=prefix ffnvcodec)" in "$PREFIX") ;; *) echo "ОШИБКА: ffnvcodec берётся не из $PREFIX" >&2; exit 1 ;; esac
fi

# Linux: FFmpeg --enable-gnutls требует dev-пакет GnuTLS (libgnutls28-dev) и gnutls.pc — проверяем до долгой сборки.
if [ "$OS" = linux ]; then
  pkg-config --exists gnutls || { echo "ОШИБКА: не найден gnutls.pc — установите libgnutls28-dev (без TLS HLS по https не работает)" >&2; exit 1; }
fi

# 1. FFmpeg (LGPL, динамические библиотеки, аппаратные декодеры платформы).
HW=()
case "$OS" in
  windows) HW=(--enable-d3d11va --enable-dxva2 --target-os=mingw32) ;;
  linux)   HW=(--enable-vaapi --enable-vdpau --enable-ffnvcodec --enable-gnutls) ;;   # NVDEC через nv-codec-headers; HTTPS(HLS) через GnuTLS (LGPL)
  macos)   HW=(--enable-videotoolbox --enable-audiotoolbox) ;;
esac
FF_OBJ="$BUILD_ROOT/obj/ffmpeg-$OS"
mkdir -p "$FF_OBJ" && cd "$FF_OBJ"
"$BUILD_ROOT/src/ffmpeg/configure" --prefix="$PREFIX" --enable-shared --disable-static --disable-gpl --disable-nonfree --disable-version3 \
  --disable-programs --disable-doc --disable-debug --enable-pic "${HW[@]}"

# Проверка того, что FFmpeg СОБРАЛ на самом деле (а не того, что мы просили): итоговые config.h / config_components.h.
need_cfg() { grep -q "#define $2 $3\$" "$FF_OBJ/$1" || { echo "ОШИБКА: в итоговой конфигурации FFmpeg нет $2 $3 ($1)" >&2; exit 1; }; }
need_cfg config.h CONFIG_GPL 0; need_cfg config.h CONFIG_NONFREE 0; need_cfg config.h CONFIG_VERSION3 0
need_cfg config_components.h CONFIG_HTTPS_PROTOCOL 1   # без TLS HLS по https не работает — не принимаем такую сборку
need_cfg config_components.h CONFIG_HLS_DEMUXER 1
NVDEC="нет (платформа не Linux)"
if [ "$OS" = linux ]; then
  need_cfg config.h CONFIG_FFNVCODEC 1
  need_cfg config_components.h CONFIG_H264_NVDEC_HWACCEL 1
  need_cfg config_components.h CONFIG_HEVC_NVDEC_HWACCEL 1
  NVDEC="да: FFmpeg собран с ffnvcodec (nv-codec-headers $NV_CODEC_HEADERS_TAG); на машине без драйвера NVIDIA mpv использует VAAPI/программный декодер"
fi
make -j"$JOBS" && make install

# MinGW FFmpeg installs runtime DLLs in bin/libav*/ and bin/libsw*/.
# Windows loads dependent DLLs from the executable directory, so flatten
# these runtime files into bin/ before packaging libmpv beside them.
if [ "$OS" = windows ]; then
  for dll in "$PREFIX"/bin/libav*/*.dll "$PREFIX"/bin/libsw*/*.dll; do
    [ -f "$dll" ] || continue
    cp -f "$dll" "$PREFIX/bin/$(basename "$dll")"
  done
  for name in avcodec avdevice avfilter avformat avutil swresample swscale; do
    [ -s "$PREFIX/bin/$name.dll" ] || {
      echo "ОШИБКА: FFmpeg runtime DLL $name.dll не найдена после make install" >&2
      exit 1
    }
  done
fi

# 2. libass (ASS/SSA).
msetup "$BUILD_ROOT/obj/libass-$OS" "$BUILD_ROOT/src/libass" --prefix="$PREFIX" --libdir=lib --default-library=shared --buildtype=release
meson install -C "$BUILD_ROOT/obj/libass-$OS"

# 3. libplacebo (gpu-next, шейдеры); glslang/shaderc берутся из подмодулей/системы.
# Ubuntu's glslang static-library metadata on Noble omits libglslang from the link interface.
# Use shaderc explicitly on Linux; preserve normal auto-detection on macOS/Windows.
# Avoid expanding an empty Bash array under macOS's system Bash 3.2 + set -u.
if [ "$OS" = linux ]; then
  msetup "$BUILD_ROOT/obj/libplacebo-$OS" "$BUILD_ROOT/src/libplacebo" --prefix="$PREFIX" --libdir=lib --default-library=shared --buildtype=release -Ddemos=false -Dtests=false -Dshaderc=enabled -Dglslang=disabled
else
  msetup "$BUILD_ROOT/obj/libplacebo-$OS" "$BUILD_ROOT/src/libplacebo" --prefix="$PREFIX" --libdir=lib --default-library=shared --buildtype=release -Ddemos=false -Dtests=false
fi
meson install -C "$BUILD_ROOT/obj/libplacebo-$OS"

# libplacebo links against shaderc at runtime on Linux. Read the exact SONAME
# from the built library instead of assuming a distro-specific filename.
if [ "$OS" = linux ]; then
  SHADERC_SONAME="$(readelf -d "$PREFIX/lib/libplacebo.so.349" \
    | sed -n 's/.*Shared library: \[\(libshaderc[^]]*\.so[^]]*\)\].*/\1/p' | head -n1)"
  [ -n "$SHADERC_SONAME" ] || {
    echo "ОШИБКА: libplacebo не объявляет runtime-зависимость shaderc" >&2
    readelf -d "$PREFIX/lib/libplacebo.so.349" >&2
    exit 1
  }
  SHADERC_RUNTIME="$(ldconfig -p | awk -v soname="$SHADERC_SONAME" '$1 == soname { print $NF; exit }')"
  if [ -z "$SHADERC_RUNTIME" ]; then
    SHADERC_LIBDIR="$(pkg-config --variable=libdir shaderc)"
    [ -f "$SHADERC_LIBDIR/$SHADERC_SONAME" ] && SHADERC_RUNTIME="$SHADERC_LIBDIR/$SHADERC_SONAME"
  fi
  [ -f "$SHADERC_RUNTIME" ] || {
    echo "ОШИБКА: не найдена runtime-библиотека $SHADERC_SONAME" >&2
    ldconfig -p | grep -i shaderc >&2 || true
    exit 1
  }
  install -m 755 "$(readlink -f "$SHADERC_RUNTIME")" "$PREFIX/lib/$SHADERC_SONAME"
fi

# 4. mpv → только libmpv, без GPL.
FEATURES=(-Dlibmpv=true -Dcplayer=false -Dgpl=false -Dtests=false -Dlua=disabled -Djavascript=disabled -Dmanpage-build=disabled)
case "$OS" in
  windows) FEATURES+=(-Dd3d11=enabled -Dwin32-threads=enabled) ;;
  linux)   FEATURES+=(-Dx11=disabled -Dwayland=enabled -Dvaapi=enabled -Dvulkan=enabled) ;;
  macos)   FEATURES+=(-Dcocoa=enabled -Dmacos-cocoa-cb=enabled -Dvideotoolbox-gl=enabled) ;;
esac
msetup "$BUILD_ROOT/obj/mpv-$OS" "$BUILD_ROOT/src/mpv" --prefix="$PREFIX" --libdir=lib --buildtype=release "${FEATURES[@]}"
meson configure "$BUILD_ROOT/obj/mpv-$OS" | grep -E '^[[:space:]]*gpl[[:space:]]+false' >/dev/null \
  || { echo "ОШИБКА: mpv сконфигурирован не с -Dgpl=false" >&2; exit 1; }
meson install -C "$BUILD_ROOT/obj/mpv-$OS"

# Лицензионная проверка: FFmpeg shared objects находятся в lib/ на Unix, DLL — в bin/ на Windows.
# Проверяем каталог, содержащий сам libavutil runtime, а не import-библиотеку libavutil.dll.a.
if [ "$OS" = windows ]; then
  assert_lgpl "$PREFIX/bin"
else
  assert_lgpl "$PREFIX/lib"
fi

cat > "$PREFIX/BUILD-INFO.txt" <<INFO
platform: $OS ($(uname -s)-$(uname -m))
mpv $MPV_TAG ($MPV_COMMIT), -Dgpl=false
FFmpeg $FFMPEG_TAG ($FFMPEG_COMMIT), CONFIG_GPL=0 CONFIG_NONFREE=0 CONFIG_VERSION3=0 (из config.h)
libass $LIBASS_TAG, libplacebo $LIBPLACEBO_TAG
NVDEC: $NVDEC
cache-key: $STAMP
INFO
touch "$PREFIX/.done-$STAMP"
echo "libmpv ($OS) → $PREFIX"; cat "$PREFIX/BUILD-INFO.txt"
