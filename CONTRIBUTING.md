# Contributing to SoundLane

Thanks for your interest in contributing to **SoundLane**!

## Architecture Rules

SoundLane is organized as a Rust workspace with two crates:

```text
soundlane/
├─ core/   soundlane-core — WebRTC, encrypted signalling, audio capture, Opus, sync, media metadata, self-update
└─ gui/    soundlane-gui  — Cross-platform desktop app built with Slint (Windows & Linux)
```

Please keep these boundaries in mind when making changes:

1. **Frontends never contain networking or audio logic.** `gui/` depends only on `soundlane-core`, sending `Command`s and reacting to `Event`s over `CoreHandle`.
2. **Core API stability (`core/src/api.rs`).** Adding new `Command`/`Event` variants is fine; renaming, removing, or changing semantics of existing variants is a breaking change and should be called out clearly in your PR.
3. **Wire compatibility (`core/src/protocol.rs`, `core/src/code.rs`).** Avoid breaking existing manual `O-`/`A-` invite codes or WebRTC data-channel frames unless strictly necessary.

## Developing Locally

### Prerequisites
- **Rust stable** (`1.95+`)
- **C toolchain + CMake** (for building `libopus` from source)
- **Linux dev packages** (Debian / Ubuntu):
  ```bash
  sudo apt-get update && sudo apt-get install -y \
    pkg-config cmake build-essential \
    libasound2-dev libfontconfig1-dev libxkbcommon-dev \
    libwayland-dev libx11-dev libxcb-shape0-dev libxcb-xfixes0-dev libegl1-mesa-dev
  ```

### Fast UI Iteration with Mock Core
You can build and test the Slint desktop app without audio hardware or network access using `soundlane_core::mock::spawn()`:

```bash
cargo run -p soundlane-gui -- --mock
```

### Testing & Linting Before Opening a PR

```bash
# Run all unit, mock, and live WebRTC end-to-end tests
cargo test --workspace -- --test-threads=1

# Zero-warning Clippy across the workspace
cargo clippy --workspace --all-targets --no-deps -- -D warnings

# GUI formatting check
cargo fmt -p soundlane-gui -- --check
```

> Note: End-to-end WebRTC tests in `core/src/e2e.rs` use a synthetic sine-wave audio source (no sound card required) and require a non-loopback network interface.

## Pull Requests

1. Fork the repository and create a short-lived feature or fix branch from `main`.
2. Keep changes focused and add or extend tests in `core/` or `gui/` where appropriate.
3. Run the verification commands above before opening your PR.
4. Note that SoundLane is source-available (**All Rights Reserved** — see [LICENSE](LICENSE)); by opening a pull request, you agree to grant the maintainer rights to include your contribution in SoundLane.
