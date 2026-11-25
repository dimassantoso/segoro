# Self-Hosted VPS Android APK Build Guide

Build `segoro-terminal.apk` on your own Linux VPS or home server using Docker — keeping your Mac and VPS host OS clean.

## Minimum VPS Specs

| Resource | Minimum | Recommended | Notes |
| --- | --- | --- | --- |
| **Architecture** | **x86_64 (`amd64`)** | **x86_64 (`amd64`)** | Required — Google's official Linux Android NDK & build-tools are x86_64-only (avoid ARM64 VPSes). |
| **CPU** | 1–2 vCPU | 2+ vCPU | First image build takes ~4–6 min on 2 vCPU; repeat APK builds take ~30–60 sec. |
| **RAM** | **2 GB RAM + 2 GB swap** | **4 GB RAM** | Gradle heap is capped at `-Xmx1024m` in `gradle.properties` for 2 GB VPS compatibility. |
| **Disk** | **15 GB free** | **20 GB free** | Docker builder image (~4 GB) + Gradle/Maven cache (~500 MB) + OS overhead. |
| **OS** | Ubuntu 22.04/24.04 or Debian 12 | Ubuntu 24.04 / Debian 12 | Any Linux distro with Docker Engine. |

---

## Step 1: Prepare a 2 GB RAM VPS (add 2 GB swap)

If your VPS has only **2 GB RAM**, add 2 GB of swap so Gradle + Rust LTO never hit OOM:

```bash
sudo fallocate -l 2G /swapfile
sudo chmod 600 /swapfile
sudo mkswap /swapfile
sudo swapon /swapfile
echo '/swapfile none swap sw 0 0' | sudo tee -a /etc/fstab
```

Install Docker (if not installed yet):

```bash
curl -fsSL https://get.docker.com | sudo sh
sudo usermod -aG docker "$USER"
# Log out and back in once so docker works without sudo
```

---

## Step 2: Copy `app/` to Your VPS & Build the APK

From your Mac (excluding local macOS build artifacts):

```bash
rsync -avz --exclude 'target' --exclude '.DS_Store' \
  /Users/dimas/Documents/Project/personal/segoro/app/ \
  user@your-vps-ip:~/segoro/app/
```

On your VPS:

```bash
cd ~/segoro
bash app/mobile/docker-build-apk.sh
```

The built APK is written to:

```text
~/segoro/app/mobile/segoro-terminal.apk
```

The debug keystore is persisted in `app/mobile/.docker-cache/android`, so future rebuilds can install right over the previous APK on your phone without uninstalling first.

---

## Step 3: Transfer to Your Android Phone

Pull it back to your Mac over SSH (or download via Tailscale / SFTP app on Android):

```bash
scp user@your-vps-ip:~/segoro/app/mobile/segoro-terminal.apk ~/Downloads/
```

Then either install over USB (`adb install -r ~/Downloads/segoro-terminal.apk`) or transfer the `.apk` to your phone and tap it to install.

> Avoid exposing `segoro-terminal.apk` via an unauthenticated public HTTP server on `0.0.0.0`. Use `scp`, SFTP, or a private mesh like Tailscale.

---

## Reclaiming Disk Space Later

To remove the Docker builder image and caches on the VPS:

```bash
bash app/mobile/docker-build-apk.sh --clean
```
