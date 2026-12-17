# SoundLane GUI

Cross-platform desktop frontend for SoundLane built with [Slint](https://slint.dev), available on **Windows** and **Linux**.

SoundLane GUI is a compact vertical listening-room companion (`420×660`) built on top of `soundlane-core` with zero networking or audio logic in the frontend.

## Building from Source

### Prerequisites

- **Rust stable** (1.95+)
- **C toolchain + CMake** (required by `soundlane-core` to build `libopus` from source)
- **Linux additional dev packages** (Debian / Ubuntu):
  ```bash
  sudo apt-get update
  sudo apt-get install -y pkg-config cmake build-essential \
    libasound2-dev libfontconfig1-dev libxkbcommon-dev \
    libwayland-dev libx11-dev libxcb-shape0-dev libxcb-xfixes0-dev libegl1-mesa-dev
  ```
- **Linux runtime audio tools** (used by `soundlane-core` for per-app capture & media keys):
  - `pactl` and `parec` (PulseAudio / PipeWire `pipewire-pulse`)
  - `playerctl` (optional, for Play/Pause/Prev/Next media controls)

### Build & Run

```bash
# Release binary
cargo build --release -p soundlane-gui

# Run against mock core (no network or audio hardware needed)
cargo run -p soundlane-gui -- --mock

# Run normally
cargo run -p soundlane-gui
```

## CLI Flags

- `--mock` — Use `soundlane_core::mock::spawn()` for offline UI testing and demos.
- `--name <NAME>` — Override saved/default display name for this launch.
- `--stun <URL>` — Use a custom STUN server URL (defaults to Google STUN).
- `--no-stun` — Disable STUN for pure LAN / VPN / IPv6 connections.
- `--signal <URL>` — Use a custom signalling broker URL (defaults to `https://ntfy.sh`).
- `--no-signal` — Disable short room-code signalling and use manual `O-`/`A-` invite codes only.
- `--no-update-check` — Skip the automatic GitHub Releases update check on startup.
- `--version` — Print the build version.

## Local Settings

Display name, volume, and guest playout trim are stored locally as JSON:

- **Windows**: `%APPDATA%\soundlane\gui.json`
- **Linux**: `$XDG_CONFIG_HOME/soundlane/gui.json` (fallback `~/.config/soundlane/gui.json`)

## Testing & Linting

```bash
cargo test -p soundlane-gui
cargo fmt -p soundlane-gui -- --check
cargo clippy -p soundlane-gui --all-targets --no-deps -- -D warnings
```
