<div align="center">

<img src="src-tauri/icons/128x128.png" alt="BitChord Logo" width="96" height="96" />

# BitChord Desktop

**Lightweight, open-source music desktop client for Windows, macOS (Apple Silicon & Intel, macOS 10.15+), and Linux — featuring lossless audio playback via external addons, bit-perfect native DAC output (WASAPI Exclusive, CoreAudio Exclusive Hog Mode, ALSA Direct), and synced lyrics.**

### [**Download Here — Go to Releases Page (Windows · macOS · Linux)**](https://github.com/DEVA266/Bitchord-Desktop/releases)

[![Download Here](https://img.shields.io/badge/Download%20Here-Latest%20Releases%20(Win%20%7C%20Mac%20%7C%20Linux)-1DB954?style=for-the-badge)](https://github.com/DEVA266/Bitchord-Desktop/releases)
[![Release v1.0.0](https://img.shields.io/github/v/release/DEVA266/Bitchord-Desktop?style=for-the-badge&color=2b2d31)](https://github.com/DEVA266/Bitchord-Desktop/releases/tag/v1.0.0)
[![License: GPL v3](https://img.shields.io/badge/License-GPLv3-blue?style=for-the-badge)](LICENSE)

<br />

![BitChord Home Page & Miniplayer](docs/screenshots/home-page.png)

</div>

---

## Downloads

All desktop builds for **Windows**, **macOS**, and **Linux** are published together on GitHub Releases:

> [**Download Here — Open BitChord Releases Page**](https://github.com/DEVA266/Bitchord-Desktop/releases)

### Which File Should I Download?

| Platform | File on Releases Page | Size | Supported Systems | Best For |
| --- | --- | --- | --- | --- |
| **Windows** *(Installer — Recommended)* | **`BitChord_1.0.0_x64-setup.exe`** | ~6.0 MB | Windows 10 (64-bit, Build 19041+) & Windows 11 (64-bit) | **Most Windows users.** Standard per-user NSIS installer with Start Menu shortcut, uninstaller, and automatic WebView2 Runtime bootstrapper. |
| **Windows** *(Portable)* | **`BitChord-v1.0.0-windows-portable.exe`** *(saves as `bitchord-windows.exe`)* | ~11.6 MB | Windows 10 (64-bit, updated) & Windows 11 (64-bit) | **Portable / Zero-install users.** Single standalone `.exe` — run directly from any folder or USB drive *(requires Microsoft Edge WebView2 Runtime)*. |
| **macOS** *(Universal — Recommended)* | **`BitChord_1.0.0_universal.dmg`** | ~10.5 MB | **Apple Silicon (All M-Series)** & **Intel Macs** · macOS 10.15+ | **Most macOS users.** Universal disk image — open and drag **BitChord** into **Applications**. |
| **macOS** *(Archive)* | **`BitChord_1.0.0_universal-macos.app.tar.gz`** | ~10.3 MB | **Apple Silicon (All M-Series)** & **Intel Macs** · macOS 10.15+ | **Archive fallback.** Extract `BitChord.app` directly without mounting a `.dmg`. |
| **Linux** *(AppImage)* | **`BitChord_1.0.0_amd64.AppImage`** | ~91.7 MB | Modern 64-bit (`x86_64` / `amd64`) Linux distributions | **Linux desktop users.** Portable AppImage — mark executable and run, or manage cleanly via **Gear Lever**. |
| **Source Code** | **`Source code (zip)` / `Source code (tar.gz)`** | — | Windows, macOS, Linux | **Developers** auditing the code or building locally from source. |

### Quick Install Notes by OS

- **Windows:** Because `v1.0.0` is an open-source build without a commercial EV code-signing certificate yet, Windows SmartScreen may ask before running — click **More info → Run anyway** (full steps are on the [Releases page](https://github.com/DEVA266/Bitchord-Desktop/releases/tag/v1.0.0)).
- **macOS (Gatekeeper):** Because BitChord is distributed outside the Mac App Store without a paid Apple Developer ID certificate, on first launch try opening it once, then go to **System Settings → Privacy & Security → Open Anyway** *(or **Control-click `BitChord.app` → Open** on older macOS)*, or run:
  ```bash
  xattr -cr /Applications/BitChord.app
  ```
- **Linux (AppImage & FUSE):**
  ```bash
  chmod +x BitChord_*_amd64.AppImage
  ./BitChord_*_amd64.AppImage
  ```
  - Missing FUSE 2? Install `libfuse2t64` (Ubuntu 24.04+ / Mint 22+), `libfuse2` (Ubuntu 22.04 / Debian 12), `fuse fuse-libs` (Fedora), or `fuse2` (Arch), or run FUSE-free via `./BitChord_*_amd64.AppImage --appimage-extract && ./squashfs-root/AppRun`.
  - App data, cache, and config on Linux live under `~/.local/share/BitChord`.

---

## App Showcase

### Home Feed & Floating Miniplayer
Browse albums and trending picks in a dark frosted-glass interface while keeping playback controls and the **Hi-Res Lossless** badge pinned in the floating miniplayer.

![BitChord Home Feed with English Albums and Miniplayer](docs/screenshots/home-page.png)

### Full-Screen Player, Synced Lyrics & Lossless Badge
Expand into the full-screen player for dynamic artwork-matched mesh gradients, smooth crossfade transitions, time-synced lyrics, and the interactive **Hi-Res Lossless** quality badge beneath the scrubber.

![BitChord Full-Screen Player with Synced Lyrics and Hi-Res Lossless Badge](docs/screenshots/player-fullscreen-lyrics.png)

### Unified Search (YouTube Music & Addons)
Search across artists, albums, playlists, and songs — and switch between YouTube Music and connected external addon sources in one click.

![BitChord Search for English Songs and Albums](docs/screenshots/search-english.png)

---

## Lossless Audio, External Addons & Bit-Perfect Output

BitChord supports playing **Lossless (16-bit / 44.1 kHz)** and **Hi-Res Lossless (up to 24-bit / 192 kHz FLAC / ALAC)** audio streams via **external HTTP addon servers**, paired with a native Rust audio engine (`Symphonia` + `Rubato` + native OS audio HAL).

1. **Connect External Addons:** Add any compatible HTTP addon URL under **Settings → Addons**. Enable **Direct Source Stream** to wait for the lossless stream from the first note, or stream immediately and automatically upgrade mid-track when a higher-quality source resolves.
2. **Inspect Live Audio Telemetry:** Click the **Lossless** / **Hi-Res Lossless** badge on any playing track to view real-time source format, bit depth, sample rate, Rust Symphonia decoding, and bit-exact resampler status.
3. **Bit-Perfect Exclusive Mode (`Settings → Audio Quality`):**
   - **Windows:** **WASAPI Exclusive** bypasses the Windows audio mixer at native rate and bit depth.
   - **macOS:** **CoreAudio Exclusive (Hog Mode)** claims exclusive DAC access and switches hardware sample rates automatically without CoreAudio mixer resampling.
   - **Linux:** **ALSA Direct** opens the ALSA hardware DAC directly (falling back cleanly to PipeWire / ALSA shared mixing if busy).

| External Addon Support (`Settings → Addons`) | Live Audio Pipeline (`Lossless Badge`) |
| :---: | :---: |
| ![External Addons Settings](docs/screenshots/addons-lossless.png) | ![Live Audio Pipeline with Hi-Res Lossless Badge](docs/screenshots/audio-pipeline-lossless.png) |

![Bit-Perfect Audio Quality & Output Settings](docs/screenshots/audio-quality-wasapi.png)

---

## Cross-Platform Features

- **Cross-Platform Native Audio:** Rust `Symphonia` lossless decoding, `Rubato` FFT Sinc resampling, and bit-perfect WASAPI (Windows), CoreAudio HAL + Hog Mode (macOS 10.15+ Universal), and ALSA / PipeWire (Linux).
- **OS Media Controls & Keys:** Windows SMTC, macOS `MPNowPlayingInfoCenter` / `MPRemoteCommandCenter` (Control Center, Lock Screen, AirPods, media keys), and Linux MPRIS2 D-Bus (`playerctl`, GNOME, KDE Plasma).
- **Native Window Experience:** Windows Acrylic/transparency, macOS `NSVisualEffectView` dark vibrancy + overlay traffic lights + Dock reopen + Menu Bar controls, and Linux tray indicator (`libayatana-appindicator3`).
- **Smooth Crossfade & Gapless Playback:** Configurable crossfade blending between tracks with sample-accurate deck timing.
- **Replay Stats & Sync:** Local listening stats, Google Drive sync, and iCloud Drive / CloudStorage / Downloads folder detection for syncing with BitChord on Android.
- **Integrations:** Optional YouTube Music sign-in, Spotify playlist import, Discord Rich Presence, and Last.fm.

---

## Repository Structure & Building from Source

- `main`: Unified multi-platform desktop codebase supporting **Windows**, **macOS Universal**, and **Linux**.
- `linux` / `macos`: Platform development branches previously merged cleanly into `main`.

### Prerequisites
- **Node.js:** `>= 22` and **pnpm** (`12.x` via Corepack)
- **Rust:** Stable toolchain
- **Windows:** Windows 10 (Build 19041+) / Windows 11 64-bit, Visual Studio C++ Build Tools, Microsoft Edge WebView2 Runtime
- **macOS:** macOS 10.15+, Xcode Command Line Tools (`xcode-select --install`), plus `aarch64-apple-darwin` & `x86_64-apple-darwin` targets for Universal builds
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

# Run frontend typecheck, frontend tests, and Rust unit tests
pnpm typecheck
pnpm test
cargo test --manifest-path src-tauri/Cargo.toml --lib

# Build Windows NSIS installer (.exe)
pnpm tauri build --target x86_64-pc-windows-msvc --bundles nsis

# Build macOS Universal .dmg & .app (Apple Silicon + Intel, macOS 10.15+)
MACOSX_DEPLOYMENT_TARGET=10.15 pnpm tauri build --target universal-apple-darwin --bundles dmg,app

# Build Linux AppImage
pnpm tauri build --bundles appimage
```

---

## License

BitChord Desktop is free, open-source software licensed under the **GNU General Public License v3.0 (GPLv3)**. See [LICENSE](LICENSE).
