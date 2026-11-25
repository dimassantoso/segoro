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

if [ ! -f "/src/Cargo.toml" ] || [ ! -d "/src/mobile/android-app" ]; then
  echo "Error: mount the project's app/ directory at /src (missing /src/Cargo.toml)." >&2
  exit 1
fi

WORK_DIR="/tmp/segoro-work"
rm -rf "${WORK_DIR}"
mkdir -p "${WORK_DIR}/app" "${WORK_DIR}/target" /cache/gradle /cache/android /out

# Copy source from read-only /src excluding any host build outputs
tar -C /src \
  --exclude='./target' \
  --exclude='./mobile/android-app/app/build' \
  --exclude='./mobile/android-app/.gradle' \
  --exclude='./mobile/.docker-cache' \
  --exclude='./mobile/segoro-terminal.apk' \
  -cf - . | tar -C "${WORK_DIR}/app" -xf -

export CARGO_TARGET_DIR="${WORK_DIR}/target"
export GRADLE_USER_HOME="/cache/gradle"
export ANDROID_USER_HOME="/cache/android"
export HOME="${WORK_DIR}/home"
mkdir -p "${HOME}"

JNI_DIR="${WORK_DIR}/app/mobile/android-app/app/src/main/jniLibs"
mkdir -p "${JNI_DIR}"

echo "==> [1/2] Compiling zero-dependency libsegoro_core.so (arm64-v8a)..."
cd "${WORK_DIR}/app"
cargo ndk -t arm64-v8a -o "${JNI_DIR}" build --lib --no-default-features --release
ls -lh "${JNI_DIR}/arm64-v8a/libsegoro_core.so"

echo "==> [2/2] Assembling Android APK (${BUILD_TYPE})..."
cd "${WORK_DIR}/app/mobile/android-app"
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
