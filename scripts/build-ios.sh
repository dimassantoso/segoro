#!/usr/bin/env bash
set -euo pipefail

# Build the shared zero-dependency Rust core XCFramework (build/ios/SegoroCore.xcframework)
# for iPhone & iPad (arm64 device + arm64 simulator).

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"
HEADERS_DIR="${REPO_ROOT}/crates/segoro-core/include"
OUT_DIR="${REPO_ROOT}/build/ios"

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

cd "${REPO_ROOT}"
echo "==> Building zero-dependency libsegoro_core.a for iOS device (arm64) and simulator..."
cargo build -p segoro-core --lib --release --target aarch64-apple-ios
cargo build -p segoro-core --lib --release --target aarch64-apple-ios-sim

rm -rf "${OUT_DIR}/SegoroCore.xcframework"
mkdir -p "${OUT_DIR}"

xcodebuild -create-xcframework \
  -library "${REPO_ROOT}/target/aarch64-apple-ios/release/libsegoro_core.a" \
  -headers "${HEADERS_DIR}" \
  -library "${REPO_ROOT}/target/aarch64-apple-ios-sim/release/libsegoro_core.a" \
  -headers "${HEADERS_DIR}" \
  -output "${OUT_DIR}/SegoroCore.xcframework"

echo "==> Created iOS framework at: ${OUT_DIR}/SegoroCore.xcframework"
echo ""
echo "Next steps:"
echo "  1. Run 'cd clients/ios && xcodegen generate' to generate SegoroTerminal.xcodeproj"
echo "  2. Open clients/ios/SegoroTerminal.xcodeproj in Xcode and select your Apple ID under Signing & Capabilities"
echo "  3. Plug in your iPhone (Developer Mode On) and press Play"
