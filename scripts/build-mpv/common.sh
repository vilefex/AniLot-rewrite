#!/usr/bin/env bash
# Общие функции скриптов сборки libmpv.
set -euo pipefail
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
# shellcheck source=versions.env
source "$HERE/versions.env"
BUILD_ROOT="${BUILD_ROOT:-$ROOT/build/mpv}"
mkdir -p "$BUILD_ROOT"

# Клонирует репозиторий на конкретный коммит и проверяет, что тег указывает именно на него.
fetch_pinned() { # name repo tag commit
  local name="$1" repo="$2" tag="$3" commit="$4" dir="$BUILD_ROOT/src/$1"
  if [ ! -d "$dir/.git" ]; then
    mkdir -p "$BUILD_ROOT/src"
    git clone --filter=blob:none "$repo" "$dir"
  fi
  git -C "$dir" fetch --tags --quiet origin
  git -C "$dir" checkout --quiet --force "$commit"
  git -C "$dir" submodule update --init --recursive --quiet
  if [ -n "$tag" ]; then
    local tagged
    tagged="$(git -C "$dir" rev-parse "refs/tags/$tag^{commit}")"
    [ "$tagged" = "$commit" ] || { echo "ОШИБКА: тег $tag ($tagged) не совпадает с зафиксированным коммитом $commit" >&2; exit 1; }
  fi
  echo "$name @ $commit"
}

hash_stdin() { if command -v sha256sum >/dev/null 2>&1; then sha256sum | cut -d' ' -f1; else shasum -a 256 | cut -d' ' -f1; fi; }

# Ключ кэша сборки: версии, ВСЕ общие скрипты, сам скрипт платформы, ОС/архитектура хоста и параметры сборки.
# Изменение любого из них даёт новый ключ — старая несовместимая библиотека не используется.
build_stamp() { # скрипт-платформы параметры…
  local script="$1"; shift
  { cat "$HERE/versions.env" "$HERE/common.sh" "$HERE/$script"; printf '%s\n' "$(uname -s)-$(uname -m)" "$@"; } | hash_stdin | cut -c1-16
}

# `version_ge A B` — A ≥ B (сортировка версий).
version_ge() { [ "$(printf '%s\n%s\n' "$2" "$1" | sort -V | head -n1)" = "$2" ]; }

# mpv v0.40.0 требует meson ≥ 1.3.0 (libass 0.17.3 — ≥ 0.64, libplacebo v7.349.0 — ≥ 0.63). Старый meson (например, apt в Ubuntu 22.04: 0.61)
# падает посреди сборки с невнятной ошибкой — проверяем заранее.
require_meson() { # минимальная-версия
  local need="${1:-1.3.0}" have
  have="$(meson --version 2>/dev/null)" || { echo "ОШИБКА: meson не найден" >&2; exit 1; }
  version_ge "$have" "$need" || { echo "ОШИБКА: meson $have старше требуемого $need (mpv $MPV_TAG). Установите: python3 -m pip install --user 'meson>=$need'" >&2; exit 1; }
}

# Meson: первая настройка или переконфигурация; ошибки НЕ скрываются (раньше `--wipe 2>/dev/null || …` их маскировал).
msetup() { # каталог-сборки исходники аргументы…
  local obj="$1" src="$2"; shift 2
  if [ -d "$obj/meson-private" ]; then (cd "$src" && meson setup "$obj" --reconfigure "$@"); else (cd "$src" && meson setup "$obj" "$@"); fi
}

# Лицензионная проверка. Не заменяет аудит лицензий зависимостей (см. docs/THIRD_PARTY.md), но не пропускает молча:
#  * ищет конфигурацию FFmpeg в каждом файле libavutil и падает на `--enable-gpl|nonfree` (и на `--enable-version3`,
#    если не задано ALLOW_VERSION3=1 — iOS: MPVKit собирает FFmpeg с version3, итог LGPL-3.0, это отражено в THIRD_PARTY.md);
#  * падает, если libavutil не найдена или в ней нет строки конфигурации (проверять нечего → не «успех»).
assert_lgpl() { # каталог
  local dir="$1" f found=0 bad=0
  while IFS= read -r f; do
    if LC_ALL=C grep -a -q -E -- '--(prefix|enable|disable)-?[a-z0-9=/_-]*' "$f"; then
      found=1
      if LC_ALL=C grep -a -q -E -- '--enable-(gpl|nonfree)' "$f"; then echo "ОШИБКА: $f собрана с GPL/nonfree-опциями FFmpeg" >&2; bad=1; fi
      if [ "${ALLOW_VERSION3:-0}" != 1 ] && LC_ALL=C grep -a -q -- '--enable-version3' "$f"; then echo "ОШИБКА: $f собрана с --enable-version3" >&2; bad=1; fi
    fi
  done < <(find "$dir" -type f \( -ipath '*avutil*' \) ! -name '*.h' ! -name '*.plist' ! -name '*.modulemap' ! -name '*.json' 2>/dev/null)
  [ "$found" = 1 ] || { echo "ОШИБКА: в $dir не найдена конфигурация FFmpeg (libavutil) — лицензионная проверка невозможна" >&2; return 1; }
  [ "$bad" = 0 ]
}

# Android: каждая зависимость (DT_NEEDED) упакованных .so лежит рядом или входит в список системных библиотек.
# Иначе APK соберётся, но упадёт при System.loadLibrary.
verify_elf_deps() { # каталог-с-.so
  local dir="$1" readelf="${READELF:-}" f dep missing=0
  if [ -z "$readelf" ]; then
    readelf="$(command -v readelf || command -v llvm-readelf || true)"
    [ -n "$readelf" ] || readelf="$(ls "${ANDROID_NDK_HOME:-/nonexistent}"/toolchains/llvm/prebuilt/*/bin/llvm-readelf 2>/dev/null | head -1)"
  fi
  [ -n "$readelf" ] || { echo "ОШИБКА: нужен readelf/llvm-readelf (NDK)" >&2; return 1; }
  local system=" libc.so libm.so libdl.so liblog.so libandroid.so libEGL.so libGLESv1_CM.so libGLESv2.so libGLESv3.so libOpenSLES.so libaaudio.so libmediandk.so libz.so libvulkan.so libnativewindow.so libjnigraphics.so "
  for f in "$dir"/*.so; do
    for dep in $("$readelf" -d "$f" | sed -n 's/.*Shared library: \[\(.*\)\]/\1/p'); do
      case "$system" in *" $dep "*) continue ;; esac
      [ -f "$dir/$dep" ] || { echo "ОШИБКА: $(basename "$f") требует $dep, которой нет в $dir" >&2; missing=1; }
    done
  done
  [ "$missing" = 0 ] && echo "Зависимости .so в $dir: все на месте"
}
