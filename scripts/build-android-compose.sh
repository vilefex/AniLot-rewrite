#!/usr/bin/env bash
# Сборка Android-клиента (Jetpack Compose + Rust-ядро через UniFFI).
# Нужны: Android SDK + NDK r25+, JDK 17, Rust, cargo-ndk, Gradle 8.x
#   rustup target add aarch64-linux-android && cargo install cargo-ndk --locked
#
# Переменные окружения:
#   ANDROID_ABI    arm64-v8a (по умолчанию) | armeabi-v7a | x86_64 | x86 — один ABI на запуск (APK под каждый ABI свой).
#   ANDROID_BUILD  release (по умолчанию; подписанный APK, см. ниже) | debug
#   Подпись release (если не заданы — APK подписывается отладочным ключом Android, чтобы сборка не ломалась локально):
#     ANILOT_KEYSTORE (путь к .jks/.p12), ANILOT_KEYSTORE_PASSWORD, ANILOT_KEY_ALIAS, ANILOT_KEY_PASSWORD
#   ANILOT_VERSION_NAME  versionName (по умолчанию из build.gradle.kts)
#   SKIP_MPV_BUILD=1     использовать уже собранную libmpv
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
FFI="$ROOT/platform/ffi"
APP="$ROOT/platform/android-compose"
source "$ROOT/scripts/build-mpv/common.sh"
ABI="${ANDROID_ABI:-arm64-v8a}"
BUILD_TYPE="${ANDROID_BUILD:-release}"
RUST_TARGET="$(android_rust_target "$ABI")" || { echo "Неизвестный ANDROID_ABI '$ABI' (arm64-v8a | armeabi-v7a | x86_64 | x86)" >&2; exit 1; }
case "$BUILD_TYPE" in release|debug) ;; *) echo "ANDROID_BUILD: release | debug" >&2; exit 1 ;; esac
echo "Android: ABI=$ABI, сборка=$BUILD_TYPE, Rust-цель=$RUST_TARGET"

cd "$FFI"
# 1. Собираем host-библиотеку. UniFFI metadata extraction выполняется
# из host cdylib (так же, как в build-ios-swiftui.sh), а не из Android ELF.
cargo build --profile uniffi --features bindgen --lib
HOST_LIBRARY="$FFI/target/uniffi/libanilot_ffi.so"
if [ ! -s "$HOST_LIBRARY" ]; then
  echo "Host UniFFI library not found: $HOST_LIBRARY" >&2
  exit 1
fi

# 2. Kotlin-биндинги генерируются из host cdylib и попадают в отдельный
# Gradle generated-source каталог.
KOTLIN_OUT="$APP/app/build/generated/source/uniffi"
rm -rf "$KOTLIN_OUT"
mkdir -p "$KOTLIN_OUT"
cargo run --profile uniffi --features bindgen --bin uniffi-bindgen -- generate \
  --library "$HOST_LIBRARY" \
  --language kotlin --no-format \
  --out-dir "$KOTLIN_OUT"

# Fail early with a useful diagnostic if metadata was not embedded/read.
if ! find "$KOTLIN_OUT" -type f -name '*.kt' -print -quit | grep -q .; then
  echo "UniFFI did not generate Kotlin files from $HOST_LIBRARY" >&2
  find "$KOTLIN_OUT" -maxdepth 6 -type f -print >&2
  exit 1
fi
if ! grep -R -qE 'class Engine|interface Engine' "$KOTLIN_OUT"; then
  echo "UniFFI generated Kotlin files, but Engine is missing:" >&2
  find "$KOTLIN_OUT" -type f -name '*.kt' -print >&2
  grep -R '^package ' "$KOTLIN_OUT" --include='*.kt' >&2 || true
  exit 1
fi
echo "Generated UniFFI Kotlin bindings:"
find "$KOTLIN_OUT" -type f -name '*.kt' -print

# 2b. В jniLibs остаётся только выбранный ABI (от предыдущих запусков с другим ANDROID_ABI могли остаться каталоги).
JNI_ROOT="$APP/app/src/main/jniLibs"
mkdir -p "$JNI_ROOT"
find "$JNI_ROOT" -mindepth 1 -maxdepth 1 ! -name "$ABI" -exec rm -rf {} +

# 3. libmpv (+ FFmpeg, libass) для выбранного ABI и шейдеры Anime4K. SKIP_MPV_BUILD=1 — использовать уже собранное.
if [ "${SKIP_MPV_BUILD:-0}" != "1" ]; then
  ANDROID_ABI="$ABI" bash "$ROOT/scripts/build-mpv/android.sh"
fi
bash "$ROOT/scripts/build-mpv/fetch-anime4k.sh" "$APP/app/src/main/assets/shaders"
test -f "$APP/app/src/main/jniLibs/$ABI/libmpv.so" || { echo "libmpv.so не найдена в jniLibs/$ABI" >&2; exit 1; }

# 4. Rust native library (UniFFI + JNI-адаптер поверхности, feature android) → jniLibs.
cd "$FFI"
cargo ndk -t "$ABI" -P 26 -o "$APP/app/src/main/jniLibs" build --release --features android

# 4b. Проверка нативных библиотек. ABI — ТОЛЬКО выбранный (так же, как abiFilters в app/build.gradle.kts, libmpv и Rust FFI);
# остальные ABI не заявляются. Каждая зависимость упакованных .so должна лежать рядом или быть системной, иначе APK упадёт при загрузке.
JNI="$APP/app/src/main/jniLibs/$ABI"
for lib in libmpv.so libanilot_ffi.so libavcodec.so; do test -f "$JNI/$lib" || { echo "ОШИБКА: $lib не найдена в jniLibs/$ABI" >&2; exit 1; }; done
if ls "$APP/app/src/main/jniLibs" | grep -qvx "$ABI"; then echo "ОШИБКА: в jniLibs есть ABI, которые не собирались (ожидался только $ABI)" >&2; ls "$APP/app/src/main/jniLibs" >&2; exit 1; fi
verify_elf_deps "$JNI"
# cargo-ndk мог положить свою libc++_shared.so из NDK 26 поверх копии из NDK mpv-android (r30) — вернуть нужную:
# libmpv использует символы libc++, которых нет в старой (иначе «Встроенный плеер недоступен: cannot locate symbol …from_chars…»).
LIBCXX_STASH="$BUILD_ROOT/android-libcxx/$ABI/libc++_shared.so"
if [ -f "$JNI/libc++_shared.so" ]; then
  [ -f "$LIBCXX_STASH" ] || { echo "ОШИБКА: нет $LIBCXX_STASH — удалите build/mpv/android-$ABI.done-* и пересоберите libmpv" >&2; exit 1; }
  cp -v "$LIBCXX_STASH" "$JNI/libc++_shared.so"
fi
MPV_NDK_DIR="$(ls -d "$BUILD_ROOT"/src/mpv-android/buildscripts/sdk/android-ndk-* 2>/dev/null | head -1 || true)" verify_libcxx_symbols "$JNI"

# 5. APK
cd "$APP"
if [ ! -f gradlew ]; then gradle wrapper --gradle-version 8.9; fi
GRADLE_ARGS=(-Panilot.abi="$ABI")
[ -n "${ANILOT_VERSION_NAME:-}" ] && GRADLE_ARGS+=(-Panilot.versionName="$ANILOT_VERSION_NAME")
if [ "$BUILD_TYPE" = release ]; then
  ./gradlew "${GRADLE_ARGS[@]}" assembleRelease
  APK="platform/android-compose/app/build/outputs/apk/release/app-release.apk"
else
  ./gradlew "${GRADLE_ARGS[@]}" assembleDebug
  APK="platform/android-compose/app/build/outputs/apk/debug/app-debug.apk"
fi
test -s "$ROOT/$APK" || { echo "APK не создан: $APK" >&2; exit 1; }
echo "APK: $APK"
