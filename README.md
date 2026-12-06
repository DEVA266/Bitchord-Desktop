<div align="center">

<img src="src-tauri/icons/128x128.png" alt="BitChord Logo" width="96" height="96" />

# BitChord for Windows

**Lightweight, open-source music desktop client for Windows 10 & Windows 11 — featuring lossless audio playback via external addons, bit-perfect WASAPI Exclusive output, and synced lyrics.**

### [Download Here — Latest Windows Releases](https://github.com/DEVA266/BitChord-Windows/releases)

[![Download Here](https://img.shields.io/badge/Download%20Here-BitChord%20v1.0.0%20for%20Windows-1DB954?style=for-the-badge&logo=windows)](https://github.com/DEVA266/BitChord-Windows/releases)
[![Release v1.0.0](https://img.shields.io/github/v/release/DEVA266/BitChord-Windows?style=for-the-badge&color=2b2d31)](https://github.com/DEVA266/BitChord-Windows/releases/tag/v1.0.0)
[![License: GPL v3](https://img.shields.io/badge/License-GPLv3-blue?style=for-the-badge)](LICENSE)

<br />

![BitChord Home Page & Miniplayer](docs/screenshots/home-page.png)

</div>

---

## Download Here

Ready to listen on Windows? Go straight to the Releases page to grab the latest executable:

> **Direct Link:** [**Download Here (GitHub Releases)**](https://github.com/DEVA266/BitChord-Windows/releases)

### Which File Should I Install?

| File on Releases Page | Size | Supported Windows OS | Who Should Use This? |
| --- | --- | --- | --- |
| **`BitChord_1.0.0_x64-setup.exe`** *(Recommended)* | ~6.0 MB | Windows 10 (64-bit, Build 19041+) & Windows 11 (64-bit) | **Most users.** Installs BitChord normally with Start Menu shortcuts, clean uninstallation via Windows Settings, and automatic WebView2 Runtime setup if needed. |
| **`BitChord-v1.0.0-windows-portable.exe`** *(saves as `bitchord-windows.exe`)* | ~11.6 MB | Windows 10 (64-bit, updated) & Windows 11 (64-bit) | **Portable / Zero-install users.** Single standalone `.exe` — run directly from any folder or USB drive with no installation required (requires Edge WebView2, pre-installed on Windows 11). |
| **`Source code (zip)` / `Source code (tar.gz)`** | — | Windows 10 / 11 (for local builds) | **Developers & contributors** who want to audit the code or compile from source. |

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

BitChord supports playing **Lossless (16-bit / 44.1 kHz)** and **Hi-Res Lossless (up to 24-bit / 192 kHz FLAC)** audio streams through **external HTTP addon servers**, paired with a native Rust audio engine (`Symphonia` + `Rubato` + `WASAPI`).

1. **Connect Any External Addon:** Add your compatible addon server URL in **Settings → Addons**. Enable **Direct Source Stream** to wait for the lossless stream from the very first note, or stream immediately and let BitChord automatically upgrade to the lossless copy mid-track.
2. **Inspect the Live Audio Pipeline:** Click the **Lossless** / **Hi-Res Lossless** badge on any playing track to view real-time source format, bit depth, sample rate, Rust Symphonia decoding, and bit-exact resampler status.
3. **Bit-Perfect WASAPI Exclusive Output:** Enable **Bit-Perfect Mode (WASAPI Exclusive)** in **Settings → Audio Quality** to bypass the Windows audio mixer and send audio to your DAC at the track's native sample rate and bit depth.

| External Addon Support (`Settings → Addons`) | Live Audio Pipeline (`Lossless Badge`) |
| :---: | :---: |
| ![External Addons Settings](docs/screenshots/addons-lossless.png) | ![Live Audio Pipeline with Hi-Res Lossless Badge](docs/screenshots/audio-pipeline-lossless.png) |

![Windows Bit-Perfect WASAPI Exclusive Audio Settings](docs/screenshots/audio-quality-wasapi.png)

---

## Features

- **Hi-Res Lossless External Addons:** Stream FLAC/lossless audio via HTTP addon servers with configurable Track Length Tolerance and quality selectors, plus automatic fallback to YouTube Music.
- **Native Rust Audio Engine:** Powered by Symphonia lossless decoding, Rubato sample-rate conversion, and Windows WASAPI Shared / Exclusive Bit-Perfect output.
- **Smooth Crossfade & Gapless Playback:** Configurable crossfade blending between tracks with hardware-accurate deck timing.
- **Dynamic Full-Screen Player & Miniplayer:** Adaptive artwork mesh backdrop, synchronized lyrics via LRCLIB / YouTube Music, Queue management, and interactive Lossless badge telemetry.
- **Windows Native Integration:** Windows Media Controls (SMTC), hardware media keys, system tray support, and offline track caching/downloads.
- **Optional Integrations:** Sign in with YouTube Music for personal Home feeds and playlists, or connect Discord Rich Presence / Last.fm.

---

## Building from Source

### Prerequisites
- **OS:** Windows 10 (Build 19041+) or Windows 11 (64-bit)
- **Node.js:** `>= 22` and **pnpm** (`12.x` via Corepack)
- **Rust:** Stable toolchain (`x86_64-pc-windows-msvc`) + Visual Studio C++ Build Tools
- **Microsoft Edge WebView2 Runtime** (pre-installed on Windows 11 and modern Windows 10)

### Development & Production Commands

```powershell
# Install workspace dependencies
pnpm install

# Run the desktop app in development mode
pnpm tauri:dev

# Run frontend typecheck and unit tests
pnpm typecheck
pnpm test

# Build the release executable and NSIS Windows installer
pnpm tauri:build
```

The built artifacts are output under `src-tauri/target/release/`:
- Standalone executable: `src-tauri/target/release/bitchord-windows.exe`
- Windows NSIS installer: `src-tauri/target/release/bundle/nsis/BitChord_1.0.0_x64-setup.exe`

---

## License

BitChord for Windows is free, open-source software licensed under the **GNU General Public License v3.0 (GPLv3)**. See [LICENSE](LICENSE).
