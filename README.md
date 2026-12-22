# Segoro

A minimal terminal built on a zero-dependency Rust VT100/xterm-256color core (`segoro_core`), targeting Android, iOS, and desktop.

## Clients

| Platform | Artifact | Capabilities |
| --- | --- | --- |
| **Android** (API 26+, `arm64-v8a`) | `segoro-terminal.apk` | Full-screen `#000000` VT100 canvas, direct keyboard input, local `/system/bin/sh`, interactive SSH (Ed25519 / RSA-SHA2, password & PEM/OpenSSH key auth, TOFU `known_hosts`), touch keybar (`ESC`, `TAB`, sticky `CTRL`, `^C`, arrows), swipe scrollback, text selection, tappable links, multiple tabs (each with its own shell or SSH session), SSH that stays connected in the background, Rust autocomplete & safety guard. |
| **iOS** (iOS 16+) | `Segoro-ios-unsigned.ipa`, `SegoroCore.xcframework.zip` | SwiftUI terminal shell linked against `SegoroCore.xcframework` with Rust VT100 buffer, autocomplete, safety guard, tabs, text selection, and tappable links. No SSH or real shell yet. Unsigned `.ipa` for sideloading via AltStore, SideStore, or Sideloadly (or build and sign with Xcode). |
| **Desktop** (macOS / Linux) | `segoro-terminal` | Lightweight `eframe`/`winit` terminal with native Unix PTY (`openpty`), profiles, and SSH launcher. |

## Installing a Release

Download the latest release assets from [GitHub Releases](https://github.com/dimassantoso/segoro/releases).

### Android

```bash
# Download latest APK via GitHub CLI
gh release download v0.0.2 -R dimassantoso/segoro -p segoro-terminal.apk -D ~/Downloads --clobber

# Install over USB (with USB Debugging enabled)
adb install -r ~/Downloads/segoro-terminal.apk
```

You can also download `segoro-terminal.apk` directly on your phone and tap it to install.

### iOS

- Sideload `Segoro-ios-unsigned.ipa` with AltStore, SideStore, or Sideloadly using your Apple ID, or
- Open `app/mobile/ios-app/` in Xcode (after running `bash app/mobile/build-ios.sh` and `xcodegen generate`), select your Apple ID under Signing & Capabilities, and deploy over USB.

## Repository Layout

```text
.
├── .github/workflows/release.yml   # CI/CD: Android (self-hosted Linux x64) + iOS (macos-15) -> GitHub Release
└── app/
    ├── Cargo.toml                  # Rust workspace crate (segoro_core + desktop binary)
    ├── src/
    │   ├── lib.rs                  # Zero-dependency C-ABI & Android JNI exports
    │   ├── core/                   # VT100 emulator, autocomplete, profiles, SSH config, desktop PTY
    │   └── ui/                     # Desktop eframe GUI
    └── mobile/
        ├── Dockerfile.android      # Isolated x86_64 Docker builder (JDK 17, Android SDK 34, NDK 26.3, Gradle 8.7, Rust)
        ├── docker-build-apk.sh     # One-command Docker APK build wrapper
        ├── build-android.sh        # Local host Android build script
        ├── build-ios.sh            # Builds SegoroCore.xcframework (arm64 device + simulator)
        ├── include/                # C header (segoro_core.h) & Clang module.modulemap
        ├── android-app/            # Native Kotlin Android app
        ├── ios-app/                # SwiftUI iOS app + XcodeGen spec (project.yml)
        ├── SELF_HOSTED_VPS.md      # Self-hosted VPS Docker build guide & minimum specs
        └── MOBILE_INSTALL.md       # Local Android & iOS install notes
```

## Building from Source

### Rust Core & Desktop

```bash
cd app

# Run mobile core unit tests (zero external crates)
cargo test --lib --no-default-features

# Check Android arm64 library target
cargo check --lib --no-default-features --target aarch64-linux-android

# Run desktop terminal
cargo run --release
```

### Android APK via Docker (Self-Hosted Linux `x86_64`)

Requires Docker on an `x86_64` (`amd64`) Linux host (minimum 2 vCPU, 2 GB RAM + 2 GB swap, 15 GB free disk). See `app/mobile/SELF_HOSTED_VPS.md` for full setup steps.

```bash
bash app/mobile/docker-build-apk.sh          # Output: app/mobile/segoro-terminal.apk
bash app/mobile/docker-build-apk.sh release  # Unsigned release APK
bash app/mobile/docker-build-apk.sh --clean  # Remove Docker builder image and local caches
```

### iOS Framework (macOS with Xcode)

```bash
bash app/mobile/build-ios.sh
```

## CI/CD & Releasing

`.github/workflows/release.yml` runs on any pushed `v*` tag or manual **Run workflow** dispatch:

1. **`build-android`** runs on `[self-hosted, linux, x64]` (`instabox-gurame`) using Docker with persistent Gradle and debug-keystore cache at `~/.cache/segoro-apk`.
2. **`build-ios`** runs on `macos-15` to compile `SegoroCore.xcframework` and package `Segoro-ios-unsigned.ipa`.
3. **`publish-release`** generates `SHA256SUMS.txt` and attaches all artifacts to the GitHub Release.

To publish a new version:

```bash
# Update versionName in app/mobile/android-app/app/build.gradle
# and MARKETING_VERSION in app/mobile/ios-app/project.yml, commit, then tag:
git tag -a v0.0.3 -m "Release v0.0.3"
git push origin v0.0.3
```

## Security Notes

- **SSH host verification:** Android uses Trust On First Use (`StrictHostKeyChecking=ask`) backed by an app-private `known_hosts` file and warns if a host key changes.
- **No stored secrets:** Only the last `user@host` and port are remembered locally; passwords and private keys are never written to preferences or logs and key buffers are cleared after connect.
- **Transport & integrity:** Android sets `usesCleartextTraffic="false"` and `allowBackup="false"`. Every GitHub Release includes `SHA256SUMS.txt`.
