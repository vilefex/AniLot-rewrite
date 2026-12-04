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

# 2. Kotlin-биндинги (uniffi/anilot_ffi/anilot_ffi.kt) из собранной библиотеки
cargo run --release --features bindgen --bin uniffi-bindgen -- generate \
  --library "target/aarch64-linux-android/release/libanilot_ffi.so" \
  --language kotlin --no-format \
  --out-dir "$APP/app/src/main/java"

# 3. APK
cd "$APP"
if [ ! -f gradlew ]; then gradle wrapper --gradle-version 8.9; fi
./gradlew assembleDebug
echo "APK: platform/android-compose/app/build/outputs/apk/debug/app-debug.apk"
