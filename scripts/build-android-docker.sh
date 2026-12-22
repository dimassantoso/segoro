#!/usr/bin/env bash
set -euo pipefail

# Self-hosted Docker APK builder for Segoro Terminal.
# Run on a Linux x86_64 (amd64) VPS or home server with Docker installed.
#
# Usage:
#   bash scripts/build-android-docker.sh            # Build sideloadable debug APK
#   bash scripts/build-android-docker.sh release    # Build unsigned release APK
#   bash scripts/build-android-docker.sh --clean    # Remove Docker image & caches

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"
DOCKER_DIR="${REPO_ROOT}/docker/android"
IMAGE_NAME="segoro-apk-builder:latest"
CACHE_DIR="${SEGORO_DOCKER_CACHE_DIR:-${REPO_ROOT}/.docker-cache}"
OUT_DIR="${REPO_ROOT}/dist"

if ! command -v docker >/dev/null 2>&1; then
  echo "Error: docker is not installed. Install Docker first:" >&2
  echo "  curl -fsSL https://get.docker.com | sh" >&2
  exit 1
fi

if [ "${1:-}" = "--clean" ]; then
  echo "==> Removing Docker image and local build caches..."
  docker rmi -f "${IMAGE_NAME}" 2>/dev/null || true
  rm -rf "${CACHE_DIR}" "${OUT_DIR}"
  echo "==> Cleaned."
  exit 0
fi

BUILD_TYPE="${1:-debug}"
case "${BUILD_TYPE}" in
  debug|release) ;;
  *)
    echo "Usage: $0 [debug|release|--clean]" >&2
    exit 1
    ;;
esac

ARCH="$(uname -m)"
if [ "${ARCH}" != "x86_64" ] && [ "${ARCH}" != "amd64" ]; then
  echo "Warning: host architecture is '${ARCH}'. Android NDK/build-tools require linux/amd64."
  echo "Building/running with --platform linux/amd64 (requires QEMU emulation and will be slower)."
  PLATFORM_ARGS=(--platform linux/amd64)
else
  PLATFORM_ARGS=()
fi

mkdir -p "${CACHE_DIR}/gradle" "${CACHE_DIR}/android" "${OUT_DIR}"

echo "==> Building/checking self-hosted builder image (${IMAGE_NAME})..."
docker build ${PLATFORM_ARGS[@]+"${PLATFORM_ARGS[@]}"} \
  -f "${DOCKER_DIR}/Dockerfile" \
  -t "${IMAGE_NAME}" \
  "${DOCKER_DIR}"

echo "==> Running isolated APK build container..."
docker run --rm ${PLATFORM_ARGS[@]+"${PLATFORM_ARGS[@]}"} \
  --user "$(id -u):$(id -g)" \
  -v "${REPO_ROOT}:/src:ro" \
  -v "${CACHE_DIR}/gradle:/cache/gradle" \
  -v "${CACHE_DIR}/android:/cache/android" \
  -v "${OUT_DIR}:/out" \
  "${IMAGE_NAME}" "${BUILD_TYPE}"

if [ "${BUILD_TYPE}" = "debug" ]; then
  echo "==> Ready: ${OUT_DIR}/segoro-terminal.apk"
else
  echo "==> Ready: ${OUT_DIR}/segoro-terminal-release-unsigned.apk"
fi
