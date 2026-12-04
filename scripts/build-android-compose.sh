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

# 5. APK
cd "$APP"
if [ ! -f gradlew ]; then gradle wrapper --gradle-version 8.9; fi
./gradlew assembleDebug
echo "APK: platform/android-compose/app/build/outputs/apk/debug/app-debug.apk"
