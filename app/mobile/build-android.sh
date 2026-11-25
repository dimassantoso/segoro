#!/usr/bin/env bash
set -euo pipefail

# Build the zero-dependency Rust core (libsegoro_core.so) and assemble a personal-use
# sideloadable Android APK (`app/mobile/segoro-terminal.apk`).

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
APP_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"
ANDROID_PROJECT="${SCRIPT_DIR}/android-app"
JNI_DIR="${ANDROID_PROJECT}/app/src/main/jniLibs"
OUT_APK="${SCRIPT_DIR}/segoro-terminal.apk"

# Ensure Java 17+ is available (needed by Android Gradle plugin)
if ! java -version >/dev/null 2>&1; then
  if [ -d "/opt/homebrew/opt/openjdk@17/libexec/openjdk.jdk/Contents/Home" ]; then
    export JAVA_HOME="/opt/homebrew/opt/openjdk@17/libexec/openjdk.jdk/Contents/Home"
    export PATH="${JAVA_HOME}/bin:${PATH}"
  else
    echo "Java JDK 17 is missing on this Mac."
    echo "Install lightweight CLI tools (no Android Studio needed):"
    echo "  brew install openjdk@17 gradle && brew install --cask android-commandlinetools"
    exit 1
  fi
fi

# Locate Android SDK / NDK
if [ -z "${ANDROID_HOME:-}" ]; then
  for candidate in "${HOME}/Library/Android/sdk" "/opt/homebrew/share/android-commandlinetools"; do
    if [ -d "${candidate}" ]; then
      export ANDROID_HOME="${candidate}"
      break
    fi
  done
fi

if [ -z "${ANDROID_HOME:-}" ]; then
  echo "Android SDK not found on this Mac."
  echo "Run once:"
  echo "  brew install openjdk@17 gradle && brew install --cask android-commandlinetools"
  echo "  sdkmanager \"platforms;android-34\" \"build-tools;34.0.0\" \"ndk;26.3.11579264\""
  exit 1
fi

echo "==> Step 1: Checking Rust Android target (aarch64-linux-android)..."
if ! rustup target list --installed | grep -q "^aarch64-linux-android$"; then
  rustup target add aarch64-linux-android
fi

if ! command -v cargo-ndk >/dev/null 2>&1; then
  echo "Installing cargo-ndk..."
  cargo install cargo-ndk
fi

mkdir -p "${JNI_DIR}"
cd "${APP_DIR}"
echo "==> Step 2: Building zero-dependency libsegoro_core.so (arm64-v8a)..."
cargo ndk -t arm64-v8a -o "${JNI_DIR}" build --lib --no-default-features --release
ls -lh "${JNI_DIR}/arm64-v8a/libsegoro_core.so"

echo "==> Step 3: Assembling personal Android APK..."
if ! command -v gradle >/dev/null 2>&1; then
  echo "Gradle not found. Install once with: brew install gradle"
  exit 1
fi

cd "${ANDROID_PROJECT}"
gradle assembleDebug
cp "${ANDROID_PROJECT}/app/build/outputs/apk/debug/app-debug.apk" "${OUT_APK}"
echo "==> Personal APK ready at: ${OUT_APK}"
ls -lh "${OUT_APK}"

if command -v adb >/dev/null 2>&1 && adb devices | grep -q "device$"; then
  echo "==> Android phone detected over USB! Installing APK..."
  adb install -r "${OUT_APK}"
  echo "==> Installed Segoro Terminal onto your Android phone!"
else
  echo "Copy ${OUT_APK} to your Android phone and tap it to install, or plug in via USB and run:"
  echo "  adb install -r \"${OUT_APK}\""
fi
