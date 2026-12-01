#!/usr/bin/env bash
# Сборка APK: нужны Android SDK + NDK r25+, Rust, cargo-ndk, Gradle 8.x.
#   rustup target add aarch64-linux-android && cargo install cargo-ndk
set -euo pipefail
cd "$(dirname "$0")/../platform/mobile"
cargo ndk -t arm64-v8a -P 26 -o ../android/app/src/main/jniLibs build --release
cd ../android
if [ ! -f gradlew ]; then gradle wrapper --gradle-version 8.9; fi
./gradlew assembleDebug
echo "APK: platform/android/app/build/outputs/apk/debug/app-debug.apk"
