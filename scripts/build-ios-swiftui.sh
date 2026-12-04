#!/usr/bin/env bash
# Сборка iOS-клиента (SwiftUI + Rust-ядро через UniFFI). Нужны: macOS, Xcode 15+, Rust, XcodeGen.
#   rustup target add aarch64-apple-ios && brew install xcodegen
# Симулятор (Apple Silicon): WITH_SIM=1 bash scripts/build-ios-swiftui.sh
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
FFI="$ROOT/platform/ffi"
APP="$ROOT/platform/ios-swiftui"

cd "$FFI"
# 1. Swift-биндинги: метаданные читаем из библиотеки под хост
cargo build --profile uniffi --features bindgen --lib
cargo run --profile uniffi --features bindgen --bin uniffi-bindgen -- generate \
  --library "target/uniffi/libanilot_ffi.dylib" \
  --language swift --out-dir "$APP/Generated/ffi"
mv -f "$APP/Generated/ffi/anilot_ffi.swift" "$APP/Generated/anilot_ffi.swift"
mv -f "$APP/Generated/ffi/anilot_ffiFFI.modulemap" "$APP/Generated/ffi/module.modulemap"

# 2. Статическая библиотека для устройства (и, по желанию, симулятора)
# The target cdylib is an intermediate artifact; the shipped static archive
# resolves mpv_* against MPVKit's XCFramework in the final Xcode link.
cargo build --release --target aarch64-apple-ios
mkdir -p "$APP/Libs/iphoneos"
cp "target/aarch64-apple-ios/release/libanilot_ffi.a" "$APP/Libs/iphoneos/"
if [ "${WITH_SIM:-0}" = "1" ]; then
  rustup target add aarch64-apple-ios-sim
  cargo build --release --target aarch64-apple-ios-sim
  mkdir -p "$APP/Libs/iphonesimulator"
  cp "target/aarch64-apple-ios-sim/release/libanilot_ffi.a" "$APP/Libs/iphonesimulator/"
fi

# 3. libmpv (MPVKit XCFramework, LGPL) и шейдеры Anime4K. SKIP_MPV_BUILD=1 — использовать готовые Frameworks/.
if [ "${SKIP_MPV_BUILD:-0}" != "1" ]; then
  bash "$ROOT/scripts/build-mpv/ios.sh"
fi
bash "$ROOT/scripts/build-mpv/fetch-anime4k.sh" "$APP/Shaders"

# 4. Проект Xcode и сборка без подписи
cd "$APP"
xcodegen generate
xcodebuild -project AniLot.xcodeproj -scheme AniLot -configuration Release -sdk iphoneos \
  -derivedDataPath build CODE_SIGNING_ALLOWED=NO CODE_SIGNING_REQUIRED=NO CODE_SIGN_IDENTITY="" build
rm -rf Payload AniLot.ipa
mkdir Payload
cp -R build/Build/Products/Release-iphoneos/AniLot.app Payload/
zip -qry AniLot.ipa Payload
rm -rf Payload
echo "IPA (без подписи): platform/ios-swiftui/AniLot.ipa"
