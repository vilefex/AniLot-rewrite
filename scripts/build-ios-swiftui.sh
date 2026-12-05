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

# 2. Статическая библиотека для устройства (и, по желанию, симулятора).
# Cargo.toml also declares cdylib for Android. On iOS only the static archive is used:
# its mpv_* references must remain unresolved until Xcode links MPVKit's XCFrameworks.
# Temporarily omit cdylib so rustc does not try to create an intermediate dylib before
# the static MPVKit frameworks are linked into the final app.
MANIFEST="$FFI/Cargo.toml"
MANIFEST_BACKUP="$(mktemp)"
cp "$MANIFEST" "$MANIFEST_BACKUP"
restore_manifest() {
  cp "$MANIFEST_BACKUP" "$MANIFEST"
  rm -f "$MANIFEST_BACKUP"
}
trap restore_manifest EXIT
python3 - "$MANIFEST" <<'PY'
from pathlib import Path
import sys

manifest = Path(sys.argv[1])
text = manifest.read_text()
old = 'crate-type = ["cdylib", "staticlib", "lib"]'
new = 'crate-type = ["staticlib", "lib"]'
if text.count(old) != 1:
    raise SystemExit("Unexpected FFI crate-type declaration; refusing an unverified iOS build patch")
manifest.write_text(text.replace(old, new, 1))
PY

# Keep native dependencies on the same deployment target as Xcode (project.yml: iOS 16.0).
export IPHONEOS_DEPLOYMENT_TARGET="${IPHONEOS_DEPLOYMENT_TARGET:-16.0}"
cargo build --release --target aarch64-apple-ios
mkdir -p "$APP/Libs/iphoneos"
cp "target/aarch64-apple-ios/release/libanilot_ffi.a" "$APP/Libs/iphoneos/"
if [ "${WITH_SIM:-0}" = "1" ]; then
  rustup target add aarch64-apple-ios-sim
  cargo build --release --target aarch64-apple-ios-sim
  mkdir -p "$APP/Libs/iphonesimulator"
  cp "target/aarch64-apple-ios-sim/release/libanilot_ffi.a" "$APP/Libs/iphonesimulator/"
fi
restore_manifest
trap - EXIT

# 3. libmpv (MPVKit XCFramework, LGPL) и шейдеры Anime4K. SKIP_MPV_BUILD=1 — использовать готовые Frameworks/.
if [ "${SKIP_MPV_BUILD:-0}" != "1" ] ||
   [ ! -f "$ROOT/build/mpv/src/MPVKit/Package.swift" ] ||
   [ ! -d "$ROOT/build/mpv/src/MPVKit/dist/release/xcframework/Libmpv.xcframework" ]; then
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
