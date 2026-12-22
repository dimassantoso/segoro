use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MobileGuideTab {
    Android,
    Ios,
}

#[derive(Debug, Clone)]
pub(crate) struct MobileToolchainStatus {
    pub apk_exists: bool,
    pub apk_path: PathBuf,
    pub has_adb: bool,
    pub usb_android_connected: bool,
    pub has_java: bool,
    pub has_android_sdk: bool,
    pub has_cargo_ndk: bool,
    pub has_android_rust_target: bool,
    pub has_xcode: bool,
    pub has_ios_rust_target: bool,
}

impl MobileToolchainStatus {
    pub fn detect() -> Self {
        let cmd_ok = |prog: &str, args: &[&str]| -> bool {
            std::process::Command::new(prog)
                .args(args)
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .map(|s| s.success())
                .unwrap_or(false)
        };

        let rust_targets = std::process::Command::new("rustup")
            .args(["target", "list", "--installed"])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
            .unwrap_or_default();

        let adb_devices_out = std::process::Command::new("adb")
            .args(["devices"])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
            .unwrap_or_default();
        let usb_android_connected = adb_devices_out
            .lines()
            .skip(1)
            .any(|l| l.trim().ends_with("device"));

        let home = std::env::var("HOME").unwrap_or_default();
        let default_sdk = PathBuf::from(&home).join("Library/Android/sdk");
        let brew_sdk = PathBuf::from("/opt/homebrew/share/android-commandlinetools");
        let has_android_sdk = std::env::var("ANDROID_HOME")
            .map(|v| !v.is_empty())
            .unwrap_or(false)
            || std::env::var("ANDROID_NDK_HOME")
                .map(|v| !v.is_empty())
                .unwrap_or(false)
            || default_sdk.exists()
            || brew_sdk.exists();

        let has_java = cmd_ok("java", &["-version"])
            || PathBuf::from(
                "/opt/homebrew/opt/openjdk@17/libexec/openjdk.jdk/Contents/Home/bin/java",
            )
            .exists();

        let apk_path = resolve_repo_root().join("dist/segoro-terminal.apk");
        let apk_exists = apk_path.exists();

        Self {
            apk_exists,
            apk_path,
            has_adb: cmd_ok("adb", &["--version"]),
            usb_android_connected,
            has_java,
            has_android_sdk,
            has_cargo_ndk: cmd_ok("cargo-ndk", &["--version"]),
            has_android_rust_target: rust_targets
                .lines()
                .any(|l| l.trim() == "aarch64-linux-android"),
            has_xcode: cmd_ok("xcodebuild", &["-version"]),
            has_ios_rust_target: rust_targets
                .lines()
                .any(|l| l.trim() == "aarch64-apple-ios"),
        }
    }
}

pub(crate) fn resolve_repo_root() -> PathBuf {
    let cwd = PathBuf::from(".");
    if cwd.join("scripts").exists() {
        return cwd;
    }
    if let Ok(exe) = std::env::current_exe() {
        for ancestor in exe.ancestors() {
            if ancestor.join("scripts").exists() {
                return ancestor.to_path_buf();
            }
        }
    }
    cwd
}
