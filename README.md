# BitChord for Windows (v1.0)

A lightweight, open-source Windows 10 & 11 desktop music client based on [BitChord](https://github.com/kushagrasinghx/BitChord), powered by **Tauri v2 (Edge WebView2)** and a **native Rust WASAPI lossless audio engine**.

## Features

- **Native Rust Lossless & Hi-Res Audio:** Streams FLAC, ALAC, WAV, AAC, Opus, MP3, HLS, and DASH directly in Rust and outputs through **Windows WASAPI Shared** or **WASAPI Exclusive (Bit-Perfect)** mode with seamless sample-aligned transitions.
- **Synced Apple-Style Lyrics & Canvas:** Smooth frame-interpolated lyrics (`am-lyrics`) synced across both Web Audio and WASAPI playback, plus Apple Music Motion Artwork and Spotify Canvas support in the full-screen player.
- **Music Videos up to 4K:** Supports up to 4K (`2160p`) VP9/AV1/H.264 playback in the player with manual quality selection.
- **Crossfade:** Background-preloaded equal-power crossfading (`3s`, `6s`, `9s`, `12s`) across tracks.
- **YouTube Music, Spotify & Addons:** Personalized Home, New, Search, Library, Playlists, Album & Artist pages, Replay stats, Listen Together, Discord Rich Presence, and Android-compatible HTTP(S) addons.
- **Windows Integration:** Frosted glass & Mica/Acrylic styling, system tray, taskbar thumbnail controls, and SMTC media keys.

## Windows Release (`.exe`)

Pre-built Windows executables are published on GitHub Releases:

- **`BitChord_1.0.0_x64-setup.exe`** — Windows installer (NSIS, per-user install, no admin required)
- **`bitchord-windows.exe`** — Portable standalone Windows executable

## Building from Source

### Prerequisites

- **Windows 10 (19041+) or Windows 11** (WebView2 Runtime)
- **Node.js 22+** & **pnpm 12+**
- **Rust toolchain** (`stable-x86_64-pc-windows-msvc` or `stable-x86_64-pc-windows-gnu` with MinGW)

### Commands

```powershell
pnpm install
pnpm tauri:dev
```

Run checks:

```powershell
pnpm typecheck
pnpm test
cargo test --lib --manifest-path src-tauri/Cargo.toml
```

Build the Windows `.exe` installer and standalone executable:

```powershell
pnpm tauri:build
```

## License

Licensed under the **GNU General Public License v3.0 (GPLv3)**. See [LICENSE](LICENSE).
