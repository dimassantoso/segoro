# How to Install Segoro Terminal on Android (.apk) & iPhone (iOS)

## Quick Answer: Do you need an `.apk`?
- **For Android phones: YES** — Android installs apps from an `.apk` file (just like Windows uses `.exe` or Mac uses `.app`).
- **For iPhone / iPad: NO `.apk`** — iOS does not run `.apk` files; Apple requires building and signing with free **Xcode** on a Mac.
- **Zero-dependency core**: The Rust terminal & zero-mistake autocomplete engine (`segoro_core`) builds with **0 external crates** (~360 KB) so your phone saves storage.

---

## Install on Android (`.apk` via USB)

A ready-to-build minimal Android `.apk` project is already included in `app/mobile/android-app/`.

1. **Install Android Studio** (free at developer.android.com/studio), then open *Settings -> SDK Manager -> SDK Tools* and check **NDK (Side by side)**.
2. **Add Rust's Android target once**:
   ```bash
   rustup target add aarch64-linux-android && cargo install cargo-ndk
   ```
3. **Build the `.apk` & install onto your phone**:
   - Turn on **USB Debugging** on your phone (*Settings -> About phone* -> tap *Build number* 7 times -> *Developer options -> USB debugging*), connect via USB, and run:
   ```bash
   bash app/mobile/build-android.sh
   ```
   Or simply open `app/mobile/android-app/` in Android Studio and click the green **Run** button!

### Keeping SSH alive in the background

While an SSH session is open, Segoro shows an "SSH session open" notification and keeps running with the screen off. This uses extra battery until you disconnect. Swiping the app away from Recents closes every session.

If your phone still stops it (common on Samsung and Xiaomi), set **Settings > Apps > Segoro > Battery** to **Unrestricted**. Changing networks (Wi-Fi to mobile data) always drops SSH; run `tmux` on the server to pick up where you left off.

---

## Install on iPhone / iPad (iOS)

1. Install free **Xcode** from the Mac App Store and open it once.
2. Run:
   ```bash
   bash app/mobile/build-ios.sh
   ```
   This creates `SegoroCore.xcframework` with zero external Rust crates.
3. Open a SwiftUI iOS App in Xcode, drag `SegoroCore.xcframework` in, choose your free Apple ID under *Signing & Capabilities*, plug in your iPhone (*Developer Mode -> On*), and click **Play**.
