# How to Install Segoro Terminal on Android (.apk) & iPhone (iOS)

## Quick Answer: Do you need an `.apk`?
- **For Android phones: YES** - Android installs apps from an `.apk` file.
- **For iPhone / iPad: NO `.apk`** - iOS requires building and signing with **Xcode** on macOS, or sideloading `Segoro-ios-unsigned-<version>.ipa` from GitHub Releases with AltStore / SideStore / Sideloadly.
- **Zero-dependency core**: The Rust terminal and autocomplete engine (`segoro_core`) builds with **0 external crates** (~360 KB).

---

## Install on Android (`.apk` via USB)

The native Android project lives in `clients/android/`.

1. **Install Android Studio** (or CLI tools), then install **NDK (Side by side)**.
2. **Add Rust's Android target once**:
   ```bash
   rustup target add aarch64-linux-android && cargo install cargo-ndk
   ```
3. **Build the `.apk` and install onto your phone**:
   - Turn on **USB Debugging** on your phone (*Settings -> About phone* -> tap *Build number* 7 times -> *Developer options -> USB debugging*), connect via USB, and run:
   ```bash
   bash scripts/build-android-local.sh
   ```
   Or build inside Docker on a Linux `x86_64` VPS with `bash scripts/build-android-docker.sh` (see `docs/SELF_HOSTED_VPS.md`), or open `clients/android/` in Android Studio and click **Run**.

### Keeping SSH alive in the background
Android suspends background apps aggressively. While an SSH session is open, Segoro runs a foreground service (`SshKeepAliveService`) with a quiet ongoing notification and a partial wake lock so your connection stays alive with the screen off. If your phone still kills it (Xiaomi, Huawei, Samsung, OnePlus), set Segoro's battery setting to **Unrestricted**.

---

## Install on iPhone / iPad (iOS)

1. Install free **Xcode** from the Mac App Store and open it once.
2. Build `build/ios/SegoroCore.xcframework`:
   ```bash
   bash scripts/build-ios.sh
   ```
3. Generate the Xcode project and run on your iPhone:
   ```bash
   cd clients/ios && xcodegen generate
   open SegoroTerminal.xcodeproj
   ```
   Choose your Apple ID under *Signing & Capabilities*, plug in your iPhone (*Developer Mode -> On*), and click **Play**.
