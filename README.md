<div align="center">

<img src="src-tauri/icons/128x128.png" alt="BitChord Logo" width="96" height="96" />

# BitChord Desktop

**Lightweight, open-source music desktop client for Windows, macOS (Apple Silicon & Intel, macOS 10.15+), and Linux — featuring lossless audio playback via external addons, bit-perfect native DAC output (WASAPI Exclusive, CoreAudio Exclusive Hog Mode, ALSA Direct), and synced lyrics.**

### [Download Here — Latest Releases](https://github.com/DEVA266/Bitchord-Desktop/releases)

[![Download Latest](https://img.shields.io/badge/Download%20Here-BitChord%20v1.0.0-1DB954?style=for-the-badge)](https://github.com/DEVA266/Bitchord-Desktop/releases)
[![Release v1.0.0](https://img.shields.io/github/v/release/DEVA266/Bitchord-Desktop?style=for-the-badge&color=2b2d31)](https://github.com/DEVA266/Bitchord-Desktop/releases/tag/v1.0.0)
[![License: GPL v3](https://img.shields.io/badge/License-GPLv3-blue?style=for-the-badge)](LICENSE)

<br />

![BitChord Home Page & Miniplayer](docs/screenshots/home-page.png)

</div>

---

## Downloads & Installation Guide

Grab the installer for your platform from the [**GitHub Releases page**](https://github.com/DEVA266/Bitchord-Desktop/releases/tag/v1.0.0):

| Platform | Asset on Releases Page | Supported Systems | Installation Notes |
| --- | --- | --- | --- |
| **macOS** *(Universal)* | **`BitChord_1.0.0_universal.dmg`** / `.app.tar.gz` | **Apple Silicon (M1–M4)** & **Intel Macs** · macOS 10.15+ | Open the `.dmg` and drag **BitChord** into **Applications**. |
| **Windows** | **`BitChord_1.0.0_x64-setup.exe`** | Windows 10 / 11 (x64) | Run the NSIS installer (per-user install, no admin required). |
| **Linux** | **`BitChord_1.0.0_amd64.AppImage`** | Modern x86_64 distros | Mark executable (`chmod +x`) and run, or launch via **Gear Lever**. |

### macOS First-Launch Note (Gatekeeper)
> [!NOTE]
> Because BitChord is an independent, free open-source build without a paid Apple Developer ID certificate, macOS Gatekeeper may show *"BitChord cannot be opened because the developer cannot be verified"* on first launch. To open it: **Control-click (Right-click) → Open** in `/Applications`, or run:
> ```bash
> xattr -cr /Applications/BitChord.app
> ```

### Linux AppImage Notes
- **File Manager:** Right-click **`BitChord_1.0.0_amd64.AppImage`** → **Properties** → **Permissions** → **Allow executing file as program**, then double-click.
- **Terminal:**
  ```bash
  chmod +x BitChord_*_amd64.AppImage
  ./BitChord_*_amd64.AppImage
  ```
- **Distro FUSE packages (if needed):**
  - Ubuntu 24.04+ / Pop!\_OS 24.04 / Linux Mint 22+: `sudo apt update && sudo apt install -y libfuse2t64`
  - Ubuntu 22.04 / Debian 12 / Linux Mint 21: `sudo apt update && sudo apt install -y libfuse2`
  - Fedora: `sudo dnf install -y fuse fuse-libs`
  - Arch / Manjaro / EndeavourOS: `sudo pacman -S --needed fuse2`
  - Without FUSE: `./BitChord_*_amd64.AppImage --appimage-extract && ./squashfs-root/AppRun`
- All user data, cached tracks, and settings on Linux are stored under `~/.local/share/BitChord`.

---

## App Showcase

### Home Feed & Floating Miniplayer
Browse albums and trending picks in a clean dark frosted-glass interface with quick playback controls and the live **Lossless** badge pinned in the floating miniplayer.

![BitChord Home Feed with English Albums and Miniplayer](docs/screenshots/home-page.png)

### Full-Screen Player, Synced Lyrics & Lossless Badge
Expand into the full-screen player for dynamic artwork-matched mesh gradients, smooth crossfade transitions, time-synced lyrics, and the interactive **Hi-Res Lossless** quality badge under the scrubber.

![BitChord Full-Screen Player with Synced Lyrics and Hi-Res Lossless Badge](docs/screenshots/player-fullscreen-lyrics.png)

### Unified Search (YouTube Music & Addons)
Search across artists, albums, playlists, and songs — and switch between YouTube Music and your connected addon sources in one click.

![BitChord Search for English Songs and Albums](docs/screenshots/search-english.png)

---

## Lossless Audio & Bit-Perfect Output

BitChord supports playing **Lossless (16-bit / 44.1 kHz)** and **Hi-Res Lossless (up to 24-bit / 192 kHz FLAC / ALAC)** audio streams through **external HTTP addon servers**, paired with a native Rust audio engine (`Symphonia` + `Rubato` + native OS audio HAL).

1. **Connect Any External Addon:** Add your compatible addon server URL in **Settings → Addons**. Enable **Direct Source Stream** to wait for the lossless stream from the very first note, or stream immediately and let BitChord automatically upgrade to the lossless copy mid-track.
2. **Inspect the Live Audio Pipeline:** Click the **Lossless** / **Hi-Res Lossless** badge on any playing track to view real-time source format, bit depth, sample rate, Rust Symphonia decoding, and bit-exact output status.
3. **Bit-Perfect Exclusive Mode:** Enable Bit-Perfect Mode in **Settings → Audio Quality** on any desktop OS:
   - **Windows:** **WASAPI Exclusive** bypasses the Windows audio mixer at native rate and bit depth.
   - **macOS:** **CoreAudio Exclusive (Hog Mode)** claims exclusive DAC access and switches hardware sample rates automatically without CoreAudio mixer resampling.
   - **Linux:** **ALSA Direct Hardware** opens the ALSA hardware DAC directly (falling back cleanly to PipeWire/ALSA shared mixer if busy).

| External Addon Support (`Settings → Addons`) | Live Audio Pipeline (`Lossless Badge`) |
| :---: | :---: |
| ![External Addons Settings](docs/screenshots/addons-lossless.png) | ![Live Audio Pipeline with Hi-Res Lossless Badge](docs/screenshots/audio-pipeline-lossless.png) |

---

## Platform Features

- **Cross-Platform Native Engine:** Rust Symphonia lossless decoding, Rubato FFT Sinc resampling, and bit-perfect WASAPI (Windows), CoreAudio HAL + Hog Mode (macOS 10.15+ Universal), and ALSA / PipeWire (Linux).
- **OS Media Controls & Keys:** Windows SMTC, macOS `MPNowPlayingInfoCenter` / `MPRemoteCommandCenter` (Control Center, Lock Screen, AirPods, media keys), and Linux MPRIS2 D-Bus (`playerctl`, GNOME, KDE Plasma).
- **Native Window Experience:** Windows Acrylic/transparency, macOS `NSVisualEffectView` dark vibrancy + overlay traffic lights + Dock reopen + Menu Bar controls, and Linux tray indicator (`libayatana-appindicator3`).
- **Smooth Crossfade & Gapless Playback:** Configurable crossfade blending between tracks with sample-accurate playback timing.
- **Replay Stats & Cloud Sync:** Local listening stats, Google Drive sync, and iCloud Drive / CloudStorage / local download folder detection for syncing with BitChord Android.
- **Optional Integrations:** YouTube Music sign-in, Spotify playlist import, Discord Rich Presence, and Last.fm.

---

## Building from Source

### Prerequisites
- **Node.js:** `>= 22` and **pnpm** (`12.x` via Corepack)
- **Rust:** Stable toolchain
- **macOS:** macOS 10.15+, `xcode-select --install`, plus `aarch64-apple-darwin` & `x86_64-apple-darwin` targets for Universal builds
- **Linux (Ubuntu / Debian):**
  ```bash
  sudo apt-get update
  sudo apt-get install -y \
    libwebkit2gtk-4.1-dev \
    libayatana-appindicator3-dev \
    libasound2-dev \
    librsvg2-dev \
    libssl-dev \
    patchelf \
    xdg-utils \
    build-essential
  ```

### Development & Build Commands

```bash
# Install workspace dependencies
pnpm install

# Run the desktop app in development mode
pnpm tauri:dev

# Run frontend typecheck, frontend tests, and Rust tests
pnpm typecheck
pnpm test
cargo test --manifest-path src-tauri/Cargo.toml --lib

# Build macOS Universal .dmg & .app (Apple Silicon + Intel, macOS 10.15+)
MACOSX_DEPLOYMENT_TARGET=10.15 pnpm tauri build --target universal-apple-darwin --bundles dmg,app

# Build Linux AppImage
pnpm tauri build --bundles appimage

# Build Windows NSIS installer
pnpm tauri build --bundles nsis
```

---

## License

BitChord Desktop is free, open-source software licensed under the **GNU General Public License v3.0 (GPLv3)**. See [LICENSE](LICENSE).
