# Releasing

`.github/workflows/release.yml` builds both apps with [rakit](https://github.com/dimassantoso/rakit): Android on
GitHub's Linux ARM64 runner and iOS on its macOS runner. Pushing a tag such as `v0.0.2` starts it and publishes a
GitHub Release.

## The signing key, once

Android installs an update only if it is signed with the same key as the installed app. Create the key, and keep a
backup outside GitHub. If it is lost, users have to uninstall the app before they can update.

```bash
keytool -genkeypair -keystore segoro-release.keystore -alias segoro -keyalg RSA -keysize 4096 -validity 10000
base64 < segoro-release.keystore | gh secret set ANDROID_KEYSTORE_BASE64
gh secret set ANDROID_KEYSTORE_PASSWORD
```

Releases up to v0.0.1 were signed with a debug key. Users of those have to uninstall once.

## Try it without publishing

Every pull request builds both apps and never publishes. To do the same for a branch:

```bash
gh workflow run release.yml --ref main -f release_tag=v0.0.2 -f publish_release=false
```

Download the APK and IPA from the run's page. Pull requests, and test builds without the signing
secrets, use a throwaway key, so uninstall it before you install a real release.

## Use your own runner for Android

Any glibc Linux on x86_64 or ARM64 works, such as Armbian. In the `build-android` job, set `runs-on` to the runner's
labels, but keep GitHub's runner for pull requests, which can contain anyone's code:

```yaml
    runs-on: ${{ github.event_name == 'pull_request' && 'ubuntu-24.04-arm' || fromJSON('["self-hosted", "linux", "ARM64"]') }}
```

The tools are kept in its `_work/_tool` directory (about 2 GB).
Docker and root access are not needed.

This repository is public. Before you connect a runner, set **Settings > Actions > General > Approval for running
fork pull request workflows from contributors** to **Require approval for all external contributors**. Otherwise a
stranger's pull request could run code on your machine.
