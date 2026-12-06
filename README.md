<div align="center">

<img src="src-tauri/icons/128x128.png" alt="BitChord Logo" width="96" height="96" />

# BitChord for Linux

**Lightweight, open-source music desktop client for Linux — featuring lossless audio playback via external addons, bit-perfect ALSA Direct / PipeWire output, MPRIS2 media controls, and synced lyrics.**

### [Download Here — Latest Linux & Windows Releases](https://github.com/DEVA266/Bitchord-Desktop/releases)

[![Download Here](https://img.shields.io/badge/Download%20Here-BitChord%20v1.0.0%20for%20Linux-1DB954?style=for-the-badge&logo=linux)](https://github.com/DEVA266/Bitchord-Desktop/releases)
[![Release v1.0.0](https://img.shields.io/github/v/release/DEVA266/Bitchord-Desktop?style=for-the-badge&color=2b2d31)](https://github.com/DEVA266/Bitchord-Desktop/releases/tag/v1.0.0)
[![License: GPL v3](https://img.shields.io/badge/License-GPLv3-blue?style=for-the-badge)](LICENSE)

<br />

![BitChord Home Page & Miniplayer](docs/screenshots/home-page.png)

</div>

---

## Linux Installation Guide

Download **`BitChord_1.0.0_amd64.AppImage`** from the [**GitHub Releases page**](https://github.com/DEVA266/Bitchord-Desktop/releases/tag/v1.0.0).

### Option 1: Using Your File Manager (No Terminal Needed)
1. Right-click **`BitChord_1.0.0_amd64.AppImage`** → **Properties** → **Permissions**.
2. Enable **Allow executing file as program** (or **Is executable** on KDE).
3. Double-click the `.AppImage` to launch BitChord.

### Option 2: Using the Terminal
```bash
chmod +x BitChord_*_amd64.AppImage
./BitChord_*_amd64.AppImage
```

### Distro-Specific Requirements (If It Doesn't Launch on Double-Click)
Most modern distros run AppImages out of the box. If you see a FUSE error (`dlopen(): error loading libfuse.so.2`) or WebKit error:
- **Ubuntu 24.04+ / Pop!_OS 24.04 / Linux Mint 22+:**
  ```bash
  sudo apt update && sudo apt install -y libfuse2t64
  ```
- **Ubuntu 22.04 / Debian 12 / Linux Mint 21:**
  ```bash
  sudo apt update && sudo apt install -y libfuse2
  ```
- **Fedora:**
  ```bash
  sudo dnf install -y fuse fuse-libs
  ```
- **Arch Linux / Manjaro / EndeavourOS:**
  ```bash
  sudo pacman -S --needed fuse2
  ```
- **No FUSE at all (containers / restricted setups):** extract and run directly:
  ```bash
  ./BitChord_*_amd64.AppImage --appimage-extract
  ./squashfs-root/AppRun
  ```

### Optional: Add BitChord to Your App Menu & Dock
- Install [**Gear Lever**](https://flathub.org/apps/it.mijorus.gearlever) (Flatpak) or **AppImageLauncher** and open the `.AppImage` with it — it automatically adds BitChord to your Applications menu, pins the icon, and manages updates.
- All user data, cached tracks, and settings are stored cleanly under `~/.local/share/BitChord`.

---

## App Showcase

### Home Feed & Floating Miniplayer
Browse albums and trending picks in a clean dark frosted-glass interface while keeping quick playback controls and the live **Lossless** badge pinned in the floating miniplayer.

![BitChord Home Feed with English Albums and Miniplayer](docs/screenshots/home-page.png)

### Full-Screen Player, Synced Lyrics & Lossless Badge
Expand into the full-screen player for dynamic artwork-matched mesh gradients, smooth crossfade transitions, time-synced lyrics, and the interactive **Hi-Res Lossless** quality badge under the scrubber.

![BitChord Full-Screen Player with Synced Lyrics and Hi-Res Lossless Badge](docs/screenshots/player-fullscreen-lyrics.png)

### Unified Search (YouTube Music & Addons)
Search across artists, albums, playlists, and songs — and switch between YouTube Music and your connected addon sources in one click.

![BitChord Search for English Songs and Albums](docs/screenshots/search-english.png)

---

## Lossless Audio & External Addon Support

BitChord supports playing **Lossless (16-bit / 44.1 kHz)** and **Hi-Res Lossless (up to 24-bit / 192 kHz FLAC)** audio streams through **external HTTP addon servers**, paired with a native Rust audio engine (`Symphonia` + `Rubato` + `ALSA`).

1. **Connect Any External Addon:** Add your compatible addon server URL in **Settings → Addons**. Enable **Direct Source Stream** to wait for the lossless stream from the very first note, or stream immediately and let BitChord automatically upgrade to the lossless copy mid-track.
2. **Inspect the Live Audio Pipeline:** Click the **Lossless** / **Hi-Res Lossless** badge on any playing track to view real-time source format, bit depth, sample rate, Rust Symphonia decoding, and bit-exact resampler status.
3. **Bit-Perfect ALSA Direct Mode:** Enable **Bit-Perfect Mode (ALSA Direct Hardware)** in **Settings → Audio Quality** to bypass the PipeWire/PulseAudio mixer and open the ALSA hardware DAC directly at the track's native sample rate and bit depth (with automatic fallback to shared PipeWire/ALSA mixer if the device is busy).

| External Addon Support (`Settings → Addons`) | Live Audio Pipeline (`Lossless Badge`) |
| :---: | :---: |
| ![External Addons Settings](docs/screenshots/addons-lossless.png) | ![Live Audio Pipeline with Hi-Res Lossless Badge](docs/screenshots/audio-pipeline-lossless.png) |

---

## Features

- **Hi-Res Lossless External Addons:** Stream FLAC/lossless audio via HTTP addon servers with configurable Track Length Tolerance and quality selectors, plus automatic fallback to YouTube Music.
- **Native Rust Audio Engine:** Powered by Symphonia lossless decoding, Rubato sample-rate conversion, and Linux ALSA / PipeWire Shared & Direct Bit-Perfect output.
- **Smooth Crossfade & Gapless Playback:** Configurable crossfade blending between tracks with hardware-accurate deck timing.
- **Dynamic Full-Screen Player & Miniplayer:** Adaptive artwork mesh backdrop, synchronized lyrics via LRCLIB / YouTube Music, Queue management, and interactive Lossless badge telemetry.
- **Linux Native Integration:** MPRIS2 D-Bus media controls (`playerctl`, GNOME, KDE Plasma), hardware media keys, system tray support (`libayatana-appindicator3`), XDG directories (`~/.local/share/BitChord`), and Discord Rich Presence (native, Flatpak, and Snap sockets).
- **Optional Integrations:** Sign in with YouTube Music for personal Home feeds and playlists, or connect Discord Rich Presence / Google Drive Replay Sync.

---

## Building from Source

### Prerequisites (Ubuntu / Debian)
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
- **Node.js:** `>= 22` and **pnpm** (`12.x` via Corepack)
- **Rust:** Stable toolchain (`x86_64-unknown-linux-gnu`)

### Development & Production Commands

```bash
# Install workspace dependencies
pnpm install

# Run the desktop app in development mode
pnpm tauri:dev

# Run frontend typecheck and unit tests
pnpm typecheck
pnpm test

# Build the release AppImage
pnpm tauri build --bundles appimage
```

The built artifacts are output under `src-tauri/target/release/`:
- Standalone binary: `src-tauri/target/release/bitchord-linux`
- Linux AppImage: `src-tauri/target/release/bundle/appimage/BitChord_1.0.0_amd64.AppImage`

---

## License

BitChord for Linux is free, open-source software licensed under the **GNU General Public License v3.0 (GPLv3)**. See [LICENSE](LICENSE).
