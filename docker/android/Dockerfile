# Self-hosted Linux x86_64 (amd64) Docker builder for Segoro Terminal Android APK.
# Builds the zero-dependency Rust core (libsegoro_core.so) + Android APK without
# installing Android SDK/NDK/Gradle on the host OS.

FROM debian:bookworm-slim

ARG DEBIAN_FRONTEND=noninteractive
ARG ANDROID_CMDLINE_TOOLS_REV=11076708
ARG ANDROID_COMPILE_SDK=34
ARG ANDROID_BUILD_TOOLS=34.0.0
ARG ANDROID_NDK_VERSION=26.3.11579264
ARG GRADLE_VERSION=8.7
ARG RUST_VERSION=1.82.0
ARG CARGO_NDK_VERSION=3.5.4

ENV ANDROID_HOME=/opt/android-sdk \
    ANDROID_SDK_ROOT=/opt/android-sdk \
    ANDROID_NDK_HOME=/opt/android-sdk/ndk/${ANDROID_NDK_VERSION} \
    GRADLE_HOME=/opt/gradle/gradle-${GRADLE_VERSION} \
    RUSTUP_HOME=/opt/rustup \
    CARGO_HOME=/opt/cargo \
    JAVA_HOME=/usr/lib/jvm/java-17-openjdk-amd64 \
    PATH="/opt/cargo/bin:/opt/gradle/gradle-${GRADLE_VERSION}/bin:/opt/android-sdk/cmdline-tools/latest/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin"

# 1. Base OS packages + OpenJDK 17
RUN apt-get update && apt-get install -y --no-install-recommends \
        ca-certificates \
        curl \
        gcc \
        libc6-dev \
        openjdk-17-jdk-headless \
        unzip \
    && rm -rf /var/lib/apt/lists/*

# 2. Android Command-Line Tools + minimal SDK / NDK packages
RUN mkdir -p "${ANDROID_HOME}/cmdline-tools" \
    && curl -fsSL --proto '=https' --tlsv1.2 \
        "https://dl.google.com/android/repository/commandlinetools-linux-${ANDROID_CMDLINE_TOOLS_REV}_latest.zip" \
        -o /tmp/cmdline-tools.zip \
    && unzip -q /tmp/cmdline-tools.zip -d "${ANDROID_HOME}/cmdline-tools" \
    && mv "${ANDROID_HOME}/cmdline-tools/cmdline-tools" "${ANDROID_HOME}/cmdline-tools/latest" \
    && rm -f /tmp/cmdline-tools.zip \
    && yes | sdkmanager --sdk_root="${ANDROID_HOME}" --licenses >/dev/null \
    && sdkmanager --sdk_root="${ANDROID_HOME}" \
        "platforms;android-${ANDROID_COMPILE_SDK}" \
        "build-tools;${ANDROID_BUILD_TOOLS}" \
        "ndk;${ANDROID_NDK_VERSION}" \
    && chmod -R a+rX "${ANDROID_HOME}"

# 3. Gradle 8.7 (matches Android Gradle Plugin 8.5.2)
RUN mkdir -p /opt/gradle \
    && curl -fsSL --proto '=https' --tlsv1.2 \
        "https://services.gradle.org/distributions/gradle-${GRADLE_VERSION}-bin.zip" \
        -o /tmp/gradle.zip \
    && unzip -q /tmp/gradle.zip -d /opt/gradle \
    && rm -f /tmp/gradle.zip \
    && chmod -R a+rX /opt/gradle

# 4. Rust toolchain + Android arm64 target + cargo-ndk
RUN curl -fsSL --proto '=https' --tlsv1.2 https://sh.rustup.rs \
        | sh -s -- -y --profile minimal --default-toolchain "${RUST_VERSION}" \
    && rustup target add aarch64-linux-android \
    && cargo install cargo-ndk --version "${CARGO_NDK_VERSION}" --locked \
    && rm -rf "${CARGO_HOME}/registry" "${CARGO_HOME}/git" \
    && chmod -R a+rX "${RUSTUP_HOME}" "${CARGO_HOME}"

# 5. Container build entrypoint
COPY entrypoint.sh /usr/local/bin/segoro-build-apk
RUN chmod 0755 /usr/local/bin/segoro-build-apk

WORKDIR /tmp
ENTRYPOINT ["/usr/local/bin/segoro-build-apk"]
