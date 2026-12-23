#!/usr/bin/env bash
set -euo pipefail

# Download the Java libraries that rakit.toml lists, for builds without Gradle.
# Keep the versions the same as in clients/android/app/build.gradle.

cd "$(dirname "${BASH_SOURCE[0]}")/.."
dir=build/android-libs
maven=https://repo1.maven.org/maven2
mkdir -p "${dir}"

fetch() { # <file> <sha256> <path on Maven Central>
  if ! echo "$2  ${dir}/$1" | sha256sum -c --status 2>/dev/null; then
    curl -fsSL --retry 3 --proto '=https' -o "${dir}/$1.part" "${maven}/$3"
    echo "$2  ${dir}/$1.part" | sha256sum -c --quiet
    mv "${dir}/$1.part" "${dir}/$1"
  fi
}

fetch jsch.jar 2afca1357d816028f2ac33f22407d2488a68406682973949cebb1b8ea6688a8b \
  com/github/mwiede/jsch/2.28.8/jsch-2.28.8.jar
fetch bcprov.jar 14cde2fdfaa8890480a8e5b67aceef0c90f96682c1e23c133bafdc9e0b3255ce \
  org/bouncycastle/bcprov-jdk18on/1.82/bcprov-jdk18on-1.82.jar
echo "==> Android libraries are in ${dir}"
