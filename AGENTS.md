---
description: Segoro project architecture, mobile terminal UX, Rust core invariants, and CI/CD release rules.
---

# Segoro Engineering Rules

## 1. Architecture & Dependency Boundaries
- **Zero-dependency mobile core**: `segoro-core` (`libsegoro_core.so` / `SegoroCore.xcframework`) MUST have zero external crate dependencies. Never add third-party crates to `segoro-core`.
- **Platform gating**: Desktop-only Unix PTY (`openpty`) and `eframe`/`winit` UI code MUST stay isolated from Android/iOS targets (`#[cfg(not(target_os = "android"))]` / separate `segoro-desktop` crate).
- **JNI & C-ABI parity**: Any change to native JNI method names or signatures in Kotlin (`NativeBridge`) MUST be updated in lockstep in Rust `ffi/jni.rs` and `segoro_core.h`, and verified with `cargo check -p segoro-core --target aarch64-linux-android` and `cargo test --workspace`.

## 2. Mobile Terminal UI/UX Guardrails
- **True terminal, never a chat box**: Never add a separate bottom chat `EditText` + Send button. Typing goes directly to the full-screen `#000000` VT100 canvas via IME (`InputType.TYPE_NULL` on Android) at the live cursor.
- **Visual restraint**: Use true neutral darks (`#000000` canvas, `#111111` chrome, `#1C1C1C` keys, `#222222` 1px hairlines — no navy/slate, no gradients, no glows, no emoji in UI chrome, no em dashes in UI copy). Reserve `#58A6FF` for the cursor and armed `CTRL` state, `#3FC07A` for live SSH state, and `#E5566F` for disconnect/safety warnings.
- **Upgrade compatibility**: Never rename `applicationId` (`com.segoro.terminal`), `.MainActivity`, or `.SshKeepAliveService` in `AndroidManifest.xml`, so new APKs upgrade cleanly over installed builds.

## 3. Android SSH & Security Invariants
- Use `com.github.mwiede:jsch` + `org.bouncycastle:bcprov-jdk18on` for modern OpenSSH (Ed25519 / RSA-SHA2). Keep `META-INF/versions/*/OSGI-INF/MANIFEST.MF` and `META-INF/versions/*/module-info.class` excluded in Gradle `packaging.resources.excludes`.
- Always enforce TOFU host-key verification (`StrictHostKeyChecking=ask`) backed by app-private `known_hosts`.
- Save a password only when the user ticks **Save password**, and only through `PasswordStore` (Android Keystore encrypted file, iOS Keychain).
- Background SSH must not hold a lasting wake lock or Wi-Fi lock. `SshKeepAliveService` wakes the phone briefly by alarm instead.
- Never persist passwords or private keys in `SharedPreferences` or logs; zero out key/password byte arrays in `finally` blocks. Keep `allowBackup="false"` and `usesCleartextTraffic="false"`.

## 4. Self-Hosted Build & Release Rules
- **Docker APK builder**: Targets `linux/amd64` (required by Google's Linux Android NDK/build-tools). Keep `gradle.properties` capped for low-RAM VPS builds (`-Xmx1024m`, `org.gradle.daemon=false`, `org.gradle.parallel=false`).
- **CI/CD runners**: `build-android` runs on `ubuntu-24.04-arm` and `build-ios` on `macos-15`, because SwiftUI and asset catalogs need Xcode. Both use [rakit](https://github.com/dimassantoso/rakit), configured in `rakit.toml`. See `docs/RELEASING.md`.
- **Self-hosted safety**: This repository is public. `release.yml` also runs for pull requests, so never give one of its jobs a self-hosted runner without excluding `pull_request` events, as `docs/RELEASING.md` shows.
- **Two Android builds**: Keep SDK levels and library versions the same in `clients/android/app/build.gradle`, `rakit.toml` and `scripts/fetch-android-libs.sh`.
- **Build triggers**: Workflows run only for a pushed `v*` tag, a new pull request, and new pushes to a pull request. Do not add branch-push, schedule, or manual triggers.
- **Changelog**: Record every change in a new file `docs/CHANGELOG/<YYYYMMDD><unix>_<title>.md` (`date +%Y%m%d%s`, title in lowercase snake_case), in the same commit or pull request as the change.
- **Versioning**: Releases take the version of both apps from the tag, which must be `vMAJOR.MINOR.PATCH`. The versions in `build.gradle`, `project.yml` and `rakit.toml` only matter for local builds.
