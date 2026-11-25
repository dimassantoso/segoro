#!/usr/bin/env bash
set -euo pipefail

# Build the shared Rust core XCFramework (SegoroCore.xcframework) for iPhone & iPad (iOS).

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
APP_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"
OUT_DIR="${SCRIPT_DIR}/ios-framework"

if ! command -v xcodebuild >/dev/null 2>&1 || ! xcodebuild -version >/dev/null 2>&1; then
  echo "Full Xcode is required to build and install apps onto an iPhone or iPad."
  echo "1) Install Xcode (free) from the Mac App Store"
  echo "2) Open Xcode once and accept the license, then re-run this script."
  exit 1
fi

echo "==> Checking Rust iOS targets..."
for target in aarch64-apple-ios aarch64-apple-ios-sim; do
  if ! rustup target list --installed | grep -q "^${target}$"; then
    echo "Installing Rust target ${target}..."
    rustup target add "${target}"
  fi
done

cd "${APP_DIR}"
echo "==> Building zero-dependency libsegoro_core.a for iOS device (arm64) and simulator..."
cargo build --lib --no-default-features --release --target aarch64-apple-ios
cargo build --lib --no-default-features --release --target aarch64-apple-ios-sim

rm -rf "${OUT_DIR}/SegoroCore.xcframework"
mkdir -p "${OUT_DIR}"

xcodebuild -create-xcframework \
  -library "${APP_DIR}/target/aarch64-apple-ios/release/libsegoro_core.a" \
  -headers "${SCRIPT_DIR}/include" \
  -library "${APP_DIR}/target/aarch64-apple-ios-sim/release/libsegoro_core.a" \
  -headers "${SCRIPT_DIR}/include" \
  -output "${OUT_DIR}/SegoroCore.xcframework"

echo "==> Created iOS framework at: ${OUT_DIR}/SegoroCore.xcframework"
echo ""
echo "Next steps:"
echo "  1. Open an iOS SwiftUI App in Xcode and drag SegoroCore.xcframework into Frameworks"
echo "  2. Plug in your iPhone via USB and pick your free Apple ID under Signing & Capabilities"
echo "  3. Press the Play button in Xcode to install directly onto your iPhone!"
