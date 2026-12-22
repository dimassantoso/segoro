# Self-Hosted VPS Android APK Build Guide

Build `dist/segoro-terminal.apk` on your own Linux VPS or home server using Docker, keeping your Mac and VPS host OS clean.

## Minimum VPS Specs

| Resource | Minimum | Recommended | Notes |
| --- | --- | --- | --- |
| **Architecture** | **x86_64 (`amd64`)** | **x86_64 (`amd64`)** | Required: Google's official Linux Android NDK & build-tools are x86_64-only (avoid ARM64 VPSes). |
| **CPU** | 1-2 vCPU | 2+ vCPU | First image build takes ~4-6 min on 2 vCPU; repeat APK builds take ~30-60 sec. |
| **RAM** | **2 GB RAM + 2 GB swap** | **4 GB RAM** | Gradle heap is capped at `-Xmx1024m` in `clients/android/gradle.properties` for 2 GB VPS compatibility. |
| **Disk** | **15 GB free** | **20 GB free** | Docker builder image (~4 GB) + Gradle/Maven cache (~500 MB) + OS overhead. |
| **OS** | Ubuntu 22.04/24.04 or Debian 12 | Ubuntu 24.04 / Debian 12 | Any Linux distro with Docker Engine. |

---

## Step 1: Prepare a 2 GB RAM VPS (add 2 GB swap)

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

## Step 2: Build the APK on Your VPS

```bash
git clone git@github.com:dimassantoso/segoro.git
cd segoro
bash scripts/build-android-docker.sh
```

The built APK is written to:

```text
dist/segoro-terminal.apk
```

The debug keystore is persisted in `.docker-cache/android` (or `$SEGORO_DOCKER_CACHE_DIR/android`), so future rebuilds install cleanly over previous APKs without uninstalling.

---

## Step 3: Transfer to Your Android Phone

Pull it back to your Mac over SSH (or download from GitHub Releases):

```bash
scp user@your-vps:~/segoro/dist/segoro-terminal.apk ~/Downloads/
adb install -r ~/Downloads/segoro-terminal.apk
```

---

## Reclaiming Disk Space Later

```bash
bash scripts/build-android-docker.sh --clean
```
