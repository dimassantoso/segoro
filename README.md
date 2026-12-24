# Segoro

A minimal terminal built on a zero-dependency Rust VT100/xterm-256color core (`segoro_core`), targeting Android, iOS, and desktop.

## Clients

| Platform | Artifact | Capabilities |
| --- | --- | --- |
| **Android** (API 26+, `arm64-v8a`) | `segoro-terminal-<version>.apk` | Full-screen `#000000` VT100 canvas, direct keyboard input, local `/system/bin/sh`, interactive SSH (Ed25519 / RSA-SHA2, password & PEM/OpenSSH key auth, TOFU `known_hosts`), touch keybar (`ESC`, `TAB`, sticky `CTRL`, `^C`, arrows), swipe scrollback, text selection, tappable links, multiple tabs (each with its own shell or SSH session, named automatically, with rename and duplicate), background SSH keep-alive, Rust autocomplete & safety guard. |
| **iOS** (iOS 16+) | `Segoro-ios-unsigned-<version>.ipa`, `SegoroCore-<version>.xcframework.zip` | SwiftUI terminal shell linked against `SegoroCore.xcframework` with Rust VT100 buffer, multiple tabs (named automatically, with rename and duplicate), text selection, tappable links, autocomplete, and safety guard. Unsigned `.ipa` for sideloading via AltStore, SideStore, or Sideloadly (or build and sign with Xcode). |
| **Desktop** (macOS / Linux) | `segoro-terminal` | Lightweight `eframe`/`winit` terminal with native Unix PTY (`openpty`), profiles, and SSH launcher. |

## Installing a Release

Download the latest release assets from [GitHub Releases](https://github.com/dimassantoso/segoro/releases).

### Android

```bash
# Download latest APK via GitHub CLI
gh release download -R dimassantoso/segoro -p 'segoro-terminal-*.apk' -D ~/Downloads --clobber

# Install over USB (with USB Debugging enabled)
adb install -r ~/Downloads/segoro-terminal-v0.0.2.apk
```

You can also download the `.apk` directly on your phone and tap it to install.

**Updating from v0.0.1:** uninstall it first, which deletes the app's saved data. Newer releases are signed with a different key, so Android refuses to install them over v0.0.1. Later updates install normally.

### iOS

- Sideload `Segoro-ios-unsigned-<version>.ipa` with AltStore, SideStore, or Sideloadly using your Apple ID, or
- Build locally on macOS with Xcode (`bash scripts/build-ios.sh`, then `cd clients/ios && xcodegen generate`).

## Repository Layout

```text
.
├── Cargo.toml                        # Cargo workspace (segoro-core + segoro-desktop)
├── AGENTS.md                         # Project engineering & release guardrails
├── rakit.toml                        # Release build of both apps (rakit)
├── .github/workflows/release.yml     # CI/CD: Android (Linux ARM64) + iOS (macos-15) -> GitHub Release
├── crates/
│   ├── segoro-core/                  # Zero-dependency Rust core (VT100, autocomplete/, profiles, ssh, ffi/, include/)
│   └── segoro-desktop/               # Lightweight eframe/winit desktop terminal
├── clients/
│   ├── android/                      # Native Kotlin Android app (core/, session/, ui/)
│   └── ios/                          # SwiftUI iOS app + XcodeGen spec (project.yml)
├── docker/
│   └── android/                      # Isolated x86_64 Docker APK builder (Dockerfile + entrypoint.sh)
├── scripts/
│   ├── build-android-docker.sh       # Self-hosted Docker APK build wrapper
│   ├── build-android-local.sh        # Local host Android build script
│   ├── build-ios.sh                  # Builds build/ios/SegoroCore.xcframework
│   └── fetch-android-libs.sh         # Downloads the Java libraries for rakit
└── docs/
    ├── MECHANICS.md                  # Reverse-engineered macOS Terminal.app constants
    ├── MOBILE_INSTALL.md             # Local Android & iOS install guide
    ├── RELEASING.md                  # Signing key, test builds and runners
    ├── SELF_HOSTED_VPS.md            # Self-hosted VPS Docker build guide & specs
    └── screenshots/                  # Desktop and mobile preview screenshots
```

## Building from Source

### Rust Workspace & Desktop

```bash
# Run all workspace unit tests
cargo test --workspace

# Check zero-dependency Android arm64 core library
cargo check -p segoro-core --target aarch64-linux-android

# Run desktop terminal
cargo run -p segoro-desktop --release
```

### Android APK via Docker (Self-Hosted Linux `x86_64`)

Requires Docker on an `x86_64` (`amd64`) Linux host (minimum 2 vCPU, 2 GB RAM + 2 GB swap, 15 GB free disk). See `docs/SELF_HOSTED_VPS.md` for full setup steps.

```bash
bash scripts/build-android-docker.sh          # Output: dist/segoro-terminal.apk
bash scripts/build-android-docker.sh release  # Unsigned release APK
bash scripts/build-android-docker.sh --clean  # Remove Docker builder image and local caches
```

### iOS Framework (macOS with Xcode)

```bash
bash scripts/build-ios.sh
```

## CI/CD & Releasing

`.github/workflows/release.yml` publishes a release for any pushed `v*` tag. It also builds both apps, without publishing, when a pull request is opened or pushed to. `.github/workflows/ci.yml` runs the Rust tests and checks for the same pull requests. Nothing else starts a build, including a push to `main`.

Changes are recorded in `docs/CHANGELOG/`, one file per change.

1. **`build-android`** runs on `ubuntu-24.04-arm` using [rakit](https://github.com/dimassantoso/rakit), and signs with the release key from the repository's secrets. See `docs/RELEASING.md`.
2. **`build-ios`** runs on `macos-15` to compile `SegoroCore.xcframework`, and uses rakit to run Xcode and package the unsigned `.ipa`.
3. **`publish-release`** generates `SHA256SUMS.txt` and attaches all artifacts to the GitHub Release.

To publish a new version:

```bash
# Both apps take their version from the tag:
git tag -a v0.0.2 -m "Release v0.0.2"
git push origin v0.0.2
```

## Security Notes

- **SSH host verification:** Android uses Trust On First Use (`StrictHostKeyChecking=ask`) backed by an app-private `known_hosts` file and warns if a host key changes.
- **No stored secrets:** Only the last `user@host` and port are remembered locally; passwords and private keys are never written to preferences or logs and key buffers are cleared after connect.
- **Transport & integrity:** Android sets `usesCleartextTraffic="false"` and `allowBackup="false"`. Every GitHub Release includes `SHA256SUMS.txt`.
