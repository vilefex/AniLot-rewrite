#!/usr/bin/env bash
# Сборка неподписанного .ipa: macOS, Xcode 15+, XcodeGen (brew install xcodegen).
#   rustup target add aarch64-apple-ios
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
# Keep native objects compatible with the deployment target declared in project.yml.
export IPHONEOS_DEPLOYMENT_TARGET="${IPHONEOS_DEPLOYMENT_TARGET:-13.0}"
cd "$ROOT/platform/mobile"
cargo build --release --target aarch64-apple-ios
mkdir -p "$ROOT/platform/ios/lib"
cp target/aarch64-apple-ios/release/libanilot_mobile.a "$ROOT/platform/ios/lib/"
cd "$ROOT/platform/ios"
xcodegen generate --spec project.yml
xcodebuild -project AniLot.xcodeproj -scheme AniLot -configuration Release \
  -destination "generic/platform=iOS" -derivedDataPath build CODE_SIGNING_ALLOWED=NO build
rm -rf Payload && mkdir Payload && cp -R build/Build/Products/Release-iphoneos/AniLot.app Payload/
zip -qr AniLot.ipa Payload
echo "IPA (без подписи): platform/ios/AniLot.ipa"
