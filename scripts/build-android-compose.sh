#!/usr/bin/env bash
# Сборка Android-клиента (Jetpack Compose + Rust-ядро через UniFFI).
# Нужны: Android SDK + NDK r25+, JDK 17, Rust, cargo-ndk, Gradle 8.x
#   rustup target add aarch64-linux-android && cargo install cargo-ndk --locked
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
FFI="$ROOT/platform/ffi"
APP="$ROOT/platform/android-compose"

cd "$FFI"
# 1. libanilot_ffi.so → jniLibs
cargo ndk -t arm64-v8a -P 26 -o "$APP/app/src/main/jniLibs" build --release

# 2. Kotlin-биндинги. Генерируем в build/ и явно подключаем каталог в Gradle,
# чтобы не смешивать исходники приложения с автоматически создаваемым кодом.
KOTLIN_OUT="$APP/app/build/generated/source/uniffi"
rm -rf "$KOTLIN_OUT"
mkdir -p "$KOTLIN_OUT"
cargo run --release --features bindgen --bin uniffi-bindgen -- generate \
  --library "target/aarch64-linux-android/release/libanilot_ffi.so" \
  --language kotlin --no-format \
  --out-dir "$KOTLIN_OUT"

# Не запускаем Gradle с пустыми биндингами: это приводило к каскаду
# "Unresolved reference: uniffi/Engine" вместо исходной причины.
if ! find "$KOTLIN_OUT" -type f -name '*.kt' -print -quit | grep -q .; then
  echo "UniFFI не создал Kotlin-файлы в $KOTLIN_OUT" >&2
  find "$APP/app/src/main/java" -type f -name '*.kt' -print >&2
  exit 1
fi
if ! grep -R -qE 'class Engine|interface Engine' "$KOTLIN_OUT"; then
  echo "UniFFI создал Kotlin-файлы, но класс Engine отсутствует:" >&2
  find "$KOTLIN_OUT" -type f -maxdepth 8 -print >&2
  grep -R '^package ' "$KOTLIN_OUT" --include='*.kt' >&2 || true
  exit 1
fi
echo "Generated UniFFI Kotlin bindings:"
find "$KOTLIN_OUT" -type f -name '*.kt' -print

# 3. APK
cd "$APP"
if [ ! -f gradlew ]; then gradle wrapper --gradle-version 8.9; fi
./gradlew assembleDebug
echo "APK: platform/android-compose/app/build/outputs/apk/debug/app-debug.apk"
