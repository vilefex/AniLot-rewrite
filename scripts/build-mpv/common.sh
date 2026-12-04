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

# Запрещает GPL-сборку: конфигурация FFmpeg не должна содержать --enable-gpl / --enable-nonfree.
assert_lgpl() { # каталог с библиотеками
  local bad=0
  for lib in "$1"/libavutil*.so* "$1"/libavutil*.dylib "$1"/avutil*.dll "$1"/libavutil*.a; do
    [ -f "$lib" ] || continue
    if strings "$lib" | grep -E -q -- '--enable-(gpl|nonfree|version3)'; then
      echo "ОШИБКА: $lib собрана с GPL/nonfree-опциями" >&2; bad=1
    fi
  done
  [ "$bad" = 0 ]
}
