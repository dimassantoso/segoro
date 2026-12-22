#!/usr/bin/env bash
set -euo pipefail

BUILD_TYPE="${1:-debug}"
case "${BUILD_TYPE}" in
  debug|release) ;;
  *)
    echo "Error: unsupported build type '${BUILD_TYPE}'. Expected 'debug' or 'release'." >&2
    exit 1
    ;;
esac

if [ ! -f "/src/Cargo.toml" ] || [ ! -d "/src/crates/segoro-core" ] || [ ! -d "/src/clients/android" ]; then
  echo "Error: mount the repository root at /src (missing Cargo.toml, crates/segoro-core, or clients/android)." >&2
  exit 1
fi

WORK_DIR="/tmp/segoro-work"
rm -rf "${WORK_DIR}"
mkdir -p "${WORK_DIR}/repo" "${WORK_DIR}/target" /cache/gradle /cache/android /out

# Copy only the zero-dependency Rust core and Android client from read-only /src
tar -C /src \
  --exclude='./clients/android/app/build' \
  --exclude='./clients/android/.gradle' \
  --exclude='./clients/android/app/src/main/jniLibs' \
  -cf - crates/segoro-core clients/android | tar -C "${WORK_DIR}/repo" -xf -

# Build segoro-core in a minimal workspace so Cargo never resolves desktop crates
cat > "${WORK_DIR}/repo/Cargo.toml" <<'EOF'
[workspace]
resolver = "2"
members = ["crates/segoro-core"]

[workspace.package]
version = "0.0.2"
edition = "2021"

[profile.release]
opt-level = "z"
lto = true
codegen-units = 1
strip = true
panic = "abort"
EOF

export CARGO_TARGET_DIR="${WORK_DIR}/target"
export GRADLE_USER_HOME="/cache/gradle"
export ANDROID_USER_HOME="/cache/android"
export HOME="${WORK_DIR}/home"
mkdir -p "${HOME}"

JNI_DIR="${WORK_DIR}/repo/clients/android/app/src/main/jniLibs"
mkdir -p "${JNI_DIR}"

echo "==> [1/2] Compiling zero-dependency libsegoro_core.so (arm64-v8a)..."
cd "${WORK_DIR}/repo"
cargo ndk -t arm64-v8a -o "${JNI_DIR}" build -p segoro-core --lib --release --offline
ls -lh "${JNI_DIR}/arm64-v8a/libsegoro_core.so"

echo "==> [2/2] Assembling Android APK (${BUILD_TYPE})..."
cd "${WORK_DIR}/repo/clients/android"
if [ "${BUILD_TYPE}" = "debug" ]; then
  gradle --no-daemon assembleDebug
  APK_SRC="app/build/outputs/apk/debug/app-debug.apk"
  APK_OUT="/out/segoro-terminal.apk"
else
  gradle --no-daemon assembleRelease
  APK_SRC="app/build/outputs/apk/release/app-release-unsigned.apk"
  APK_OUT="/out/segoro-terminal-release-unsigned.apk"
fi

cp "${APK_SRC}" "${APK_OUT}"
chmod 0644 "${APK_OUT}"
echo "==> Done! APK written to: ${APK_OUT}"
ls -lh "${APK_OUT}"
