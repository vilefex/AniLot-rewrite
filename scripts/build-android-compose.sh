#!/usr/bin/env bash
# Сборка Android-клиента (Jetpack Compose + Rust-ядро через UniFFI).
# Нужны: Android SDK + NDK r25+, JDK 17, Rust, cargo-ndk, Gradle 8.x
#   rustup target add aarch64-linux-android && cargo install cargo-ndk --locked
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
FFI="$ROOT/platform/ffi"
APP="$ROOT/platform/android-compose"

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

# 3. libmpv (+ FFmpeg, libass) для arm64 и шейдеры Anime4K. SKIP_MPV_BUILD=1 — использовать уже собранное.
if [ "${SKIP_MPV_BUILD:-0}" != "1" ]; then
  bash "$ROOT/scripts/build-mpv/android.sh"
fi
bash "$ROOT/scripts/build-mpv/fetch-anime4k.sh" "$APP/app/src/main/assets/shaders"
test -f "$APP/app/src/main/jniLibs/arm64-v8a/libmpv.so" || { echo "libmpv.so не найдена в jniLibs" >&2; exit 1; }

# 4. Rust native library (UniFFI + JNI-адаптер поверхности, feature android) → jniLibs.
cd "$FFI"
cargo ndk -t arm64-v8a -P 26 -o "$APP/app/src/main/jniLibs" build --release --features android

# 4b. Проверка нативных библиотек. ABI — ТОЛЬКО arm64-v8a (так же, как abiFilters в app/build.gradle.kts, libmpv и Rust FFI);
# остальные ABI не заявляются. Каждая зависимость упакованных .so должна лежать рядом или быть системной, иначе APK упадёт при загрузке.
source "$ROOT/scripts/build-mpv/common.sh"
JNI="$APP/app/src/main/jniLibs/arm64-v8a"
for lib in libmpv.so libanilot_ffi.so libavcodec.so; do test -f "$JNI/$lib" || { echo "ОШИБКА: $lib не найдена в jniLibs/arm64-v8a" >&2; exit 1; }; done
ls "$APP/app/src/main/jniLibs" | grep -v '^arm64-v8a$' && { echo "ОШИБКА: в jniLibs есть ABI, которые не собирались" >&2; exit 1; } || true
verify_elf_deps "$JNI"
# cargo-ndk мог положить свою libc++_shared.so из NDK 26 поверх копии из NDK mpv-android (r30) — вернуть нужную:
# libmpv использует символы libc++, которых нет в старой (иначе «Встроенный плеер недоступен: cannot locate symbol …from_chars…»).
LIBCXX_STASH="$BUILD_ROOT/android-libcxx/libc++_shared.so"
if [ -f "$JNI/libc++_shared.so" ]; then
  [ -f "$LIBCXX_STASH" ] || { echo "ОШИБКА: нет $LIBCXX_STASH — удалите build/mpv/android-arm64.done-* и пересоберите libmpv" >&2; exit 1; }
  cp -v "$LIBCXX_STASH" "$JNI/libc++_shared.so"
fi
MPV_NDK_DIR="$(ls -d "$BUILD_ROOT"/src/mpv-android/buildscripts/sdk/android-ndk-* 2>/dev/null | head -1 || true)" verify_libcxx_symbols "$JNI"

# 5. APK
cd "$APP"
if [ ! -f gradlew ]; then gradle wrapper --gradle-version 8.9; fi
./gradlew assembleDebug
echo "APK: platform/android-compose/app/build/outputs/apk/debug/app-debug.apk"
