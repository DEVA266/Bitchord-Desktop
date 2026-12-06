<div align="center">

<img src="src-tauri/icons/128x128.png" alt="BitChord Logo" width="96" height="96" />

# BitChord for macOS

**Lightweight, open-source music desktop client for macOS (Apple Silicon & Intel, macOS 10.15+) — featuring lossless audio playback via external addons, bit-perfect CoreAudio Exclusive Hog Mode, automatic DAC sample-rate switching, and synced lyrics.**

### [Download Here — Latest Releases](https://github.com/DEVA266/BitChord-Windows/releases)

[![Download Here](https://img.shields.io/badge/Download%20Here-BitChord%20v1.0.0%20for%20macOS-1DB954?style=for-the-badge&logo=apple)](https://github.com/DEVA266/BitChord-Windows/releases)
[![Release v1.0.0](https://img.shields.io/github/v/release/DEVA266/BitChord-Windows?style=for-the-badge&color=2b2d31)](https://github.com/DEVA266/BitChord-Windows/releases/tag/v1.0.0)
[![License: GPL v3](https://img.shields.io/badge/License-GPLv3-blue?style=for-the-badge)](LICENSE)

<br />

![BitChord Home Page & Miniplayer](docs/screenshots/home-page.png)

</div>

---

## Download Here

Ready to listen on Mac? Grab the Universal macOS installer from the shared Releases page:

> **Direct Link:** [**Download Here (GitHub Releases)**](https://github.com/DEVA266/BitChord-Windows/releases)

### Which File Should I Install?

| File on Releases Page | Supported Macs & macOS | Who Should Use This? |
| --- | --- | --- |
| **`BitChord_1.0.0_universal.dmg`** *(Recommended)* | **Apple Silicon (M1 / M2 / M3 / M4)** & **Intel Macs** · macOS 10.15 Catalina through macOS Sequoia & Tahoe | **All Mac users.** Universal binary `.dmg` installer — open and drag **BitChord** into **Applications**. |
| **`BitChord_1.0.0_universal-macos.app.tar.gz`** | **Apple Silicon** & **Intel Macs** · macOS 10.15+ | **Direct `.app` archive** for users or scripts preferring a `.tar.gz` bundle. |
| **`Source code (zip)` / `Source code (tar.gz)`** | macOS 10.15+ (for local builds) | **Developers & contributors** who want to audit the code or compile from source. |

> [!NOTE]
> Because BitChord is an independent, free open-source build without a paid Apple Developer ID certificate, macOS Gatekeeper may show *"BitChord cannot be opened because the developer cannot be verified"* on first launch. To open it: **Control-click (Right-click) → Open** in `/Applications`, or run:
> ```bash
> xattr -cr /Applications/BitChord.app
> ```

---

## App Showcase

### Home Feed & Floating Miniplayer
Browse albums and trending picks in a clean dark frosted-glass interface with native macOS vibrancy, traffic-light window controls, quick playback controls, and the live **Lossless** badge pinned in the floating miniplayer.

![BitChord Home Feed with English Albums and Miniplayer](docs/screenshots/home-page.png)

### Full-Screen Player, Synced Lyrics & Lossless Badge
Expand into the full-screen player for dynamic artwork-matched mesh gradients, smooth crossfade transitions, time-synced lyrics, and the interactive **Hi-Res Lossless** quality badge under the scrubber.

![BitChord Full-Screen Player with Synced Lyrics and Hi-Res Lossless Badge](docs/screenshots/player-fullscreen-lyrics.png)

### Unified Search (YouTube Music & Addons)
Search across artists, albums, playlists, and songs — and switch between YouTube Music and your connected addon sources in one click.

![BitChord Search for English Songs and Albums](docs/screenshots/search-english.png)

---

## Lossless Audio & CoreAudio Bit-Perfect Output

BitChord for macOS supports playing **Lossless (16-bit / 44.1 kHz)** and **Hi-Res Lossless (up to 24-bit / 192 kHz FLAC / ALAC)** audio streams through **external HTTP addon servers**, paired with a native Rust audio engine (`Symphonia` + `Rubato` + `CoreAudio HAL`).

1. **Connect Any External Addon:** Add your compatible addon server URL in **Settings → Addons**. Enable **Direct Source Stream** to wait for the lossless stream from the very first note, or stream immediately and let BitChord automatically upgrade to the lossless copy mid-track.
2. **Inspect the Live Audio Pipeline:** Click the **Lossless** / **Hi-Res Lossless** badge on any playing track to view real-time source format, bit depth, sample rate, Rust Symphonia decoding, and bit-exact CoreAudio status.
3. **Bit-Perfect CoreAudio Exclusive (Hog Mode):** Enable **Bit-Perfect Mode (CoreAudio Exclusive)** in **Settings → Audio Quality** to claim Exclusive Hog Mode on your DAC and automatically switch your Mac's hardware sample rate to match each track's native sample rate without OS mixer resampling.

---

## macOS Native Features

- **Universal Apple Silicon + Intel Support:** Native `arm64` + `x86_64` Universal binary supporting macOS 10.15 Catalina and newer.
- **Native Rust CoreAudio Engine:** Powered by Symphonia lossless decoding, Rubato FFT Sinc resampling, and CoreAudio HAL / Exclusive Hog Mode with automatic DAC sample-rate switching.
- **macOS Control Center & Media Keys:** Native `MPNowPlayingInfoCenter` and `MPRemoteCommandCenter` integration for F7/F8/F9 hardware keys, Touch Bar, Lock Screen, Control Center, and AirPods controls.
- **macOS Vibrancy & Window Chrome:** Native `NSVisualEffectView` dark vibrancy, overlay titlebar traffic lights, Dock reopen support, and Menu Bar playback controls (`⌘Q` to quit, `⌘W` to keep playing in the Menu Bar).
- **Smooth Crossfade & Gapless Playback:** Configurable crossfade blending between tracks with sample-accurate playback timing.
- **Replay Stats & Cloud Sync:** Local listening stats, Google Drive sync, and iCloud Drive / CloudStorage folder detection for syncing with BitChord Android.
- **Optional Integrations:** YouTube Music sign-in, Spotify playlist import, Discord Rich Presence (via Unix IPC socket), and Last.fm.

---

## Building from Source (macOS)

### Prerequisites
- **OS:** macOS 10.15 Catalina or newer (Apple Silicon or Intel)
- **Xcode Command Line Tools:** `xcode-select --install`
- **Node.js:** `>= 22` and **pnpm** (`12.x` via Corepack)
- **Rust:** Stable toolchain with `aarch64-apple-darwin` and `x86_64-apple-darwin` targets for Universal builds

### Development & Production Commands

```bash
# Install workspace dependencies
pnpm install

# Run the desktop app in development mode
pnpm tauri:dev

# Run frontend typecheck, frontend tests, and Rust tests
pnpm typecheck
pnpm test
cargo test --manifest-path src-tauri/Cargo.toml --lib

# Build Universal macOS .app and .dmg (Apple Silicon + Intel, macOS 10.15+)
MACOSX_DEPLOYMENT_TARGET=10.15 pnpm tauri build --target universal-apple-darwin --bundles dmg,app
```

Built artifacts are output under `src-tauri/target/universal-apple-darwin/release/bundle/`:
- macOS Disk Image: `src-tauri/target/universal-apple-darwin/release/bundle/dmg/BitChord_1.0.0_universal.dmg`
- macOS Application Bundle: `src-tauri/target/universal-apple-darwin/release/bundle/macos/BitChord.app`

---

## License

BitChord for macOS is free, open-source software licensed under the **GNU General Public License v3.0 (GPLv3)**. See [LICENSE](LICENSE).
