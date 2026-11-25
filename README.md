# Segoro Terminal

Minimal, zero-dependency Rust VT100 terminal core (`segoro_core`) with Android, iOS, and desktop clients.

## Structure
- `app/` — Rust VT100 emulator, autocomplete/safety guard, desktop client, and C-ABI/JNI core.
- `app/mobile/android-app/` — True-black native Android terminal (local `/system/bin/sh` + modern SSH via `mwiede/jsch`).
- `app/mobile/ios-app/` — SwiftUI iOS terminal shell linked to `SegoroCore.xcframework`.
- `.github/workflows/release.yml` — CI/CD pipeline building Android APK on self-hosted Linux runner (`gurame`) and iOS `.ipa` + `XCFramework` on `macos-15`, publishing both to GitHub Releases.

## Triggering a Release
Push a version tag (or run **Release Mobile Apps** manually in GitHub Actions):
```bash
git tag v1.1.0
git push origin v1.1.0
```
