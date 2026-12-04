#!/usr/bin/env bash
# Удаляет старый мобильный слой на GPUI (gpui-mobile / NativeActivity / XcodeGen-оболочку).
# Запускать один раз после `git apply anilot-native.patch`.
set -euo pipefail
cd "$(dirname "$0")/.."
git rm -r -q --ignore-unmatch platform/mobile platform/android platform/ios scripts/build-android.sh scripts/build-ios.sh
echo "Готово. Старые платформенные каталоги удалены (изменения в индексе git)."
