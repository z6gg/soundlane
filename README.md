<p align="center">
  <img src="assets/hero-banner.png" alt="SoundLane — Shared listening. Zero servers." width="100%" />
</p>

<p align="center">
  <a href="https://github.com/z6gg/soundlane/actions/workflows/build.yml">
    <img src="https://img.shields.io/github/actions/workflow/status/z6gg/soundlane/build.yml?branch=main&style=for-the-badge&label=CI&color=CCFF00&labelColor=141416" alt="CI Status" />
  </a>
  <a href="https://github.com/z6gg/soundlane/releases">
    <img src="https://img.shields.io/github/v/release/z6gg/soundlane?include_prereleases&style=for-the-badge&color=25252A&labelColor=141416" alt="Latest Release" />
  </a>
  <img src="https://img.shields.io/badge/Platforms-Windows%20%7C%20Linux-25252A?style=for-the-badge&labelColor=141416" alt="Platforms: Windows and Linux" />
  <a href="LICENSE">
    <img src="https://img.shields.io/badge/License-MIT-25252A?style=for-the-badge&labelColor=141416" alt="MIT License" />
  </a>
</p>

<p align="center">
  <strong>Broadcast one application's audio directly to friends over peer-to-peer WebRTC —<br/>clock-synchronized in Rust, with encrypted 6-character room codes and zero audio servers.</strong>
</p>

---

## Live Preview

<p align="center">
  <img src="assets/demo-showcase.gif" alt="SoundLane animated showcase — Host room code, direct P2P WebRTC connection, and synced playback" width="100%" />
</p>

---

## Why SoundLane?

Most listening-party tools force everyone onto the same streaming subscription, route audio through a central server, or capture your entire desktop (leaking Discord calls and notification chimes).

**SoundLane stays out of your way:**

- **Per-App Audio Isolation** — Captures *only* the application you choose (Spotify, YouTube Music, Apple Music, VLC, browser tabs, etc.) via **Windows WASAPI per-process loopback** or **Linux PipeWire / PulseAudio** null-sink routing.
- **Direct Peer-to-Peer WebRTC + Opus** — High-clarity stereo Opus (`128 kbps` default, configurable) streams directly from host to guests over WebRTC data channels. No accounts, no logins, no media servers.
- **Sub-Millisecond Clock Sync** — Continuous min-RTT clock estimation and a micro-resampling playout buffer lock every guest to the host's timeline (`< 1 ms` drift), plus per-listener `±trim` for Bluetooth headphones.
- **One-Step Encrypted Room Codes** — Hosts automatically get a short, reusable room code (e.g. `K7M-4QP`) with lock/unlock and regeneration. Signalling payloads are **ChaCha20-Poly1305** encrypted over hashed topics (`ntfy.sh` with `X-Cache: no`), with full offline manual `O-` / `A-` invite fallback.
- **Shared Listening Controls** — Live **Now Playing** track title, artist, and album art synced to all guests (Windows SMTC / Linux MPRIS), real-time audio-reactive waveform deck, per-guest media control permissions (`Prev` / `Play-Pause` / `Next`), guest streaming permissions, and seamless **host handoff**.
- **Native Cross-Platform Desktop App** — Lightweight, frameless **Slint** desktop UI (`Windows` & `Linux`, system dark/light theme) plus a terminal CLI.

---

## How It Works

<p align="center">
  <img src="assets/how-it-works.png" alt="SoundLane Architecture: Per-app capture, encrypted 1-step room code handshake, and direct P2P clock-synced playout" width="100%" />
</p>

---

## Quick Start

### Option 1 — Download Pre-built Binaries

Grab the latest automatic build for **Windows (`x64`)** or **Linux (`x64`)** from the [Releases](https://github.com/z6gg/soundlane/releases) page:

- **Windows GUI:** `soundlane-gui-windows-x64.exe`
- **Linux GUI:** `soundlane-gui-linux-x64`
- **Windows CLI:** `soundlane-windows-x64.exe`

> **Linux runtime requirements:** Ensure `pactl` and `parec` (PulseAudio or `pipewire-pulse`) are installed for per-app capture, and optionally `playerctl` for media controls & Now Playing metadata.

### Option 2 — Build from Source

#### Prerequisites
- **Rust stable** (`1.95+`)
- **C toolchain + CMake** (used to build `libopus` from source)
- **Linux dev libraries** (Debian / Ubuntu):
  ```bash
  sudo apt-get update && sudo apt-get install -y \
    pkg-config cmake build-essential \
    libasound2-dev libfontconfig1-dev libxkbcommon-dev \
    libwayland-dev libx11-dev libxcb-shape0-dev libxcb-xfixes0-dev libegl1-mesa-dev
  ```

#### Run the Desktop App
```bash
# Live mode (real audio capture & room codes)
cargo run --release -p soundlane-gui

# Mock mode (simulated audio, Now Playing & peers — no network/audio hardware needed)
cargo run -p soundlane-gui -- --mock
```

#### Run the Terminal CLI (Optional)
```bash
# Host a room
cargo run --release -p soundlane-cli -- host

# Join a room
cargo run --release -p soundlane-cli -- join
```

---

## Workspace Architecture

SoundLane strictly separates networking and audio from UI frontends:

```text
soundlane/
├─ core/    soundlane-core — WebRTC, encrypted signalling, WASAPI/PipeWire capture,
│           Opus codec, clock-synced playout, SMTC/MPRIS Now Playing, permissions, handoff
├─ gui/     soundlane-gui  — Cross-platform Slint desktop app (Windows & Linux)
└─ cli/     soundlane-cli  — Minimal terminal client & diagnostic harness
```

Frontends never depend on `webrtc`, `cpal`, `opus`, or `wasapi` — they communicate exclusively with `soundlane-core` over typed `Command` / `Event` channels (`CoreHandle`).

### Development & Testing

```bash
# Run all unit, mock, and live WebRTC end-to-end tests
cargo test --workspace -- --test-threads=1

# Strict lint & formatting checks
cargo clippy --workspace --all-targets --no-deps -- -D warnings
cargo fmt -p soundlane-gui -- --check
```

---

## Contributing, Security & License

- See [CONTRIBUTING.md](CONTRIBUTING.md) for architecture rules and local dev setup.
- See [SECURITY.md](SECURITY.md) for SoundLane's encryption model and vulnerability reporting.
- See [CHANGELOG.md](CHANGELOG.md) for a full history of changes.
- Released under the [MIT License](LICENSE).
