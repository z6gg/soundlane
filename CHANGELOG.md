# Changelog

All notable changes to **SoundLane** are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).
Because no numbered `v*` release tag has been cut yet (workspace version `0.1.0`), entries are tracked under `[Unreleased]` for active work and by milestone date for committed history on `main`.

---

## [Unreleased]

- **Licensing (`LICENSE`, `README.md`, `CONTRIBUTING.md`, `aur/PKGBUILD`):**
  - Switched from All Rights Reserved (source-available) to **GNU GPL v3 or later**.

---

## [v0.1.8] — 2026-12-19

### Fixed
- **Core & GUI — Initial Guest Roster & Now Playing Race (`core/src/guest.rs`, `gui/src/state.rs`):**
  - Cached the latest `NowPlaying` track alongside `roster` in `Guest` and re-emitted both immediately after `Event::Connected`, and stopped `Event::Connected` from clearing already-arrived roster/track on initial join so the last-joined guest always sees the full member list and active track immediately.
- **Core & GUI — Instant Client-Side Kick & Clean Kicked-Guest Handling (`core/src/host.rs`, `core/src/guest.rs`, `gui/src/state.rs`):**
  - Optimistically removed kicked peers immediately from the Host Dashboard (`confirm_kick`), notified the kicked guest with a `"kicked"` control message before closing WebRTC in the background, emitted `Event::PeerLeft` + `broadcast_peers()` immediately, and prevented kicked guests from auto-reconnecting back into the room.

### Changed
- **GUI — Host Always Visible in Room List (`gui/src/main.rs`, `gui/ui/dashboard.slint`):**
  - Unified the Host and Guest Room cards so the host always sees themselves at the top of the Room list (`Room (N)` with the `HOST` badge) even before listeners join, with an inline invite hint when alone.
- **GUI — Volume-Independent Full-Height Waveform (`gui/ui/dashboard.slint`, `gui/src/state.rs`):**
  - Made all 20 waveform bars react at full height regardless of the guest volume slider (using color alone to show volume fill) and lowered the adaptive reference floor so low-volume source apps still produce full lively waveform motion.

---

## [v0.1.7] — 2026-12-19

### Added
- **Core & GUI — Live Room Member Roster for Guests (`core/src/protocol.rs`, `core/src/host.rs`, `core/src/guest.rs`, `gui/`):**
  - Broadcast a wire-compatible `peers` control message from the host whenever members join, leave, get kicked, or have media permissions toggled, emitting `Event::Peers` on guests (with the host as `id: 0, state: "host"` and sorted listeners).
  - Updated the Guest Dashboard Room card to display live member counts and rows with `HOST` badge / media indicator while keeping host-only actions hidden and recovering cleanly on disconnect or host handoff.
- **GUI — Animated Landing Page Logo (`gui/ui/brand.slint`, `gui/ui/welcome.slint`):**
  - Animated the 15 neon SoundLane logo bars smoothly on the Welcome screen inside a fixed-height container (keeping compact header logos static).

### Fixed
- **GUI — Preserve Pre-Mute Volume on Unmute (`gui/src/state.rs`, `gui/ui/dashboard.slint`):**
  - Tracked `pre_mute_volume` and added `toggle_volume_mute()` so unmuting restores the user's previous volume level instead of resetting to `100%`.

---

## [v0.1.6] — 2026-12-19

### Changed
- **Core — Self-update (`core/src/update.rs`):** Linux builds installed under `/usr` (e.g. the AUR `soundlane-bin` package) no longer self-update; the package manager handles updates.
- **Naming:** The desktop GUI is now the default `soundlane` package and binary (was `soundlane-gui`). Release assets are now `soundlane-windows-x64.exe` and `soundlane-linux-x64`. v0.1.5 and older installs can't self-update to it; download it once by hand.

---

## [v0.1.5] — 2026-12-17

### Fixed
- **Core — Faster & More Reliable WebRTC NAT Punch-Through (`core/src/guest.rs`, `core/src/code.rs`, `core/src/rtc.rs`):**
  - Deferred applying remote ICE candidates on guest join until after the guest's answer is gathered and published (`split_sdp_candidates` + `prepare_pc_deferred` / `apply_remote_candidates`), preventing premature ICE pair exhaustion so host and guest punch through their NATs in the same window.
  - Added `has_ipv6_route()` in `core/src/rtc.rs` to skip `Udp6` on IPv4-only networks, eliminating `webrtc-ice`'s 5-second IPv6 STUN gather timeout.

### Changed
- **Core & GUI — Single-Line Connection Diagnostics (`core/src/code.rs`, `gui/src/state.rs`):**
  - Replaced multi-line CLI connection failure dumps with concise, actionable single-line UI diagnostics and normalized toast messages to single-line whitespace.

---

## [v0.1.4] — 2026-12-17

### Added
- **GUI — Scrolling Track Title Marquee (`gui/`):**
  - Added smooth scrolling marquee animation (`marquee_time`) for long Now Playing track titles on the Dashboard, automatically resetting when tracks or sources change.

### Changed
- **Public Repo Badges & Docs (`README.md`, `AGENTS.md`, `CONTRIBUTING.md`, `gui/README.md`):**
  - Restored live dynamic CI and Release badges in `README.md` now that the repository is public and updated docs to match the streamlined feature set.

### Removed
- **Guest Streaming (`core/`, `gui/`):** Removed legacy guest-to-room audio streaming (`Permission::Stream`, `Command::StartStream`, `Command::StopStream`, `PeerInfo.can_stream`, and `b'S'`/`b'B'` relay paths), now superseded by full Host Handoff.
- **Sync Trim (`core/`, `gui/`):** Removed pre-join and runtime manual sync trim (`JoinOptions.trim_ms`, `Command::SetTrim`, `SyncPlayer::set_trim`, and the Join Setup trim card) while keeping automatic sub-millisecond clock synchronization intact.
- **Mock Core (`core/src/mock.rs`, `gui/`):** Removed the mock backend and `--mock` CLI flag.
- **Dead Code & Unused UI Assets (`core/`, `gui/`):** Removed unused helpers (`audio::list_devices`, `media::media_playpause`, `Permission::parse`), unused icons (`PlayPauseIcon`, `ChevronUpIcon`, `SwitchIcon`), and unused theme tokens (`Theme.radius-sm`, `Theme.radius-lg`).

---

## [v0.1.3] — 2026-12-17

### Changed
- **GUI — Adaptive-Peak Waveform Sensitivity (`gui/src/state.rs`):**
  - Added an adaptive reference peak ceiling (`audio_peak`) so the 60 Hz waveform reaches full bar travel even at low-to-moderate listening volumes while retaining dynamic headroom on loud tracks without flat-clipping.
- **GUI — Context-Aware Media Controls (`gui/`):**
  - Hid and disabled Prev / Play-Pause / Next controls on the Dashboard when streaming non-music voice/comms or capture apps (Discord, Teams, Zoom, OBS, etc.) via `supports_media_controls()`.

---

## [v0.1.2] — 2026-12-17

### Added
- **GUI — Automatic Guest Reconnect & Drop Recovery (`gui/`):**
  - Added automatic guest reconnect with cooldown and retry limit when a connection drops, paired with a soft-red connection-lost state, manual retry button, and leave-disconnected action.
- **GUI — Dynamic Play/Pause State & Metadata Filtering (`gui/`):**
  - Added separate `PlayIcon` and `PauseIcon` states driven by live playback activity (`is_playing`).
  - Added `supports_track_metadata` to suppress leaked OS Now Playing metadata when streaming voice/comms or capture apps (Discord, Vesktop, Teams, Zoom, Slack, Skype, OBS, Streamlabs).

### Changed
- **GUI — Streamlined Dashboard & Theme Polish (`gui/`):**
  - Simplified the Dashboard by removing the redundant sync metrics drawer and restoring balanced dark surface contrast (`#1D1D20` canvas / `#141416` surface).

---

## [v0.1.1] — 2026-12-17

### Added
- **GUI — Host Handoff UI (`gui/`):**
  - Added host handoff controls on the Dashboard peer list with confirmation modal (`ConfirmHandoff`) and incoming handoff modal (`IncomingHandoff`) with audio source picker so guests can accept or decline host transfer without leaving the session.
  - Added state transitions and unit tests covering host→guest demotion, guest→host promotion, and handoff decline/cancel recovery.

### Changed
- **Licensing & Release Automation (`LICENSE`, `Cargo.toml`, `README.md`, `CONTRIBUTING.md`, `.github/workflows/build.yml`):**
  - Switched from MIT to **All Rights Reserved (Source-Available / Personal Use Only)** license.
  - Automated per-tag changelog extraction for GitHub Release notes and updated README badges for private repo visibility.

---

## [v0.1.0] — 2026-12-17

### Added
- **GUI — 60 Hz Live Waveform & Dark Theme Polish (`gui/`):**
  - Switched dashboard event/waveform polling to 16 ms (~60 Hz), added `live-wave-bar` immediate reaction, improved waveform sensitivity beyond beat peaks, and refined dark theme surface colors.
- **Core — GitHub Releases Self-Update Engine (`core/src/update.rs`, `core/src/api.rs`):**
  - Added `Command::CheckForUpdates`, `Command::InstallUpdate`, `Event::Update`, `UpdateInfo`, and `UpdateStatus` to `core/src/api.rs`, supporting both rolling `latest` builds (`0.1.0-<sha>`) and numbered `v*` semver releases.
  - Implemented streaming download with progress updates, SHA-256 verification against `SHA256SUMS.txt`, executable magic-byte checks (`MZ` / `\x7fELF`), safe Windows `.old` binary swap with rollback/startup cleanup, and atomic Unix replacement.
- **Core — Live Source Switching & Host Broadcast Mute (`core/src/api.rs`, `core/src/host.rs`, `core/src/guest.rs`, `core/src/protocol.rs`):**
  - Added `Command::SwitchSource(Source)`, `Event::SourceChanged { app }`, `Command::SetBroadcastMuted(bool)`, and `Event::BroadcastMuted(bool)` so hosts can switch apps or mute outgoing audio mid-session without closing the room or dropping peers.
- **GUI — In-App Updater & Live Host Controls (`gui/`):**
  - Wired automatic startup update checks (`--no-update-check` to skip), manual check/install/restart controls, and download progress UI into the Welcome screen and app state.
  - Added live app-switching modal and host broadcast mute toggle on the Dashboard.
- **CI/CD (`.github/workflows/build.yml`):**
  - Switched releases to permanent numbered `v*` tags (no longer wiping history with a single rolling `latest` tag), added `SHA256SUMS.txt` checksum generation, added Windows Defender exclusions to speed up Windows CI, skipped `--release` compiles on untagged `main` pushes, and supported hybrid local + CI artifact uploads.

### Removed
- **CLI (`cli/`):** Removed the terminal CLI crate (`soundlane-cli`) and updated workspace docs (`README.md`, `AGENTS.md`, `CONTRIBUTING.md`, `SECURITY.md`) accordingly.

---

## Earlier History (`main`)

### 2026-12-17 — Slint Desktop App, Encrypted Room Codes & Public Repo Polish (`f8cba79`..`61ea6a5`)
#### Added
- **Core — Short Room Codes & Signalling (`core/src/signal.rs`):**
  - Added encrypted, one-step short room codes (`XXX-XXX`, e.g. `K7M-4QP`) backed by a pluggable `SignalBroker` trait using `ntfy.sh` (`DEFAULT_SIGNAL`) over HTTPS by default, with ChaCha20-Poly1305 AEAD payload encryption, hashed topics, and `X-Cache: no`.
  - Added `NetOptions.signal`, `Command::SetRoomLocked(bool)`, `Command::RegenerateRoomCode`, and `Event::RoomCode { code, locked }` to `core/src/api.rs`.
  - Auto-detected manual `O-...` invites vs. short room codes in `Command::Join`, preserving offline/serverless manual handshakes.
  - Added local end-to-end tests in `core/src/e2e.rs` and mock support in `core/src/mock.rs` for the short room code flow.
- **Core — Audio Level Events:**
  - Added `Event::AudioLevel(f32)` (`0.0..=1.0`) to `core/src/api.rs` for real-time frontend audio visualizers.
- **Core — Now Playing Metadata & Improved Per-App Detection (`core/src/media.rs`, `core/src/capture.rs`):**
  - Added `TrackInfo` and `Event::NowPlaying(Option<TrackInfo>)` to `core/src/api.rs`, reading live track title, artist, and album art via Windows SMTC / Linux MPRIS (`playerctl`) and relaying them to guests.
  - Upgraded Windows app discovery in `core/src/capture.rs` to prioritize active and open WASAPI audio sessions alongside known audio apps.
- **GUI — Cross-Platform Slint Desktop App (`gui/`):**
  - Added `soundlane-gui` crate to the workspace (`Cargo.toml`) using Slint for Windows and Linux, strictly separated from networking/audio logic via `soundlane-core`.
  - Implemented Welcome, Host Setup, Join Setup, Exchange, Dashboard (Now Playing with album art, 20-bar audio-reactive waveform, short room code controls, peer media permissions, sync drawer), and Session Ended screens (`gui/ui/`), app icon set, custom fonts, and local JSON settings persistence (`gui/src/config.rs`).
  - Embedded the custom SoundLane application icon into the compiled Windows executable (`winresource` + `gui/ui/assets/icon.ico`) and desktop window (`gui/ui/assets/icon.png`).
  - Added CLI flags (`--mock`, `--name`, `--stun`, `--no-stun`, `--signal`, `--no-signal`, `--version`) and `gui/README.md`.
- **Public Repo Readiness (`README.md`, `LICENSE`, `assets/`):**
  - Added public `README.md` with custom Remotion-rendered hero banner, looping animated product showcase GIF, and P2P architecture diagram in `assets/`.
  - Added MIT `LICENSE`, `CONTRIBUTING.md`, `SECURITY.md`, `.gitattributes`, and ignored local `.serena/` directory in `.gitignore`.
- **CI/CD (`.github/workflows/build.yml`):**
  - Added Windows format, clippy, and release build steps for `soundlane-gui` (`soundlane-gui-windows-x64.exe`).
  - Added a `build-linux` job on `ubuntu-latest` to test, lint, and build `soundlane-gui-linux-x64`, publishing Windows and Linux artifacts to releases.
  - Optimized CI with `paths-ignore` for docs/assets, `concurrency` cancellation, `CARGO_INCREMENTAL: 0`, `cache-on-failure: true`, fail-fast `rustfmt`, PR release-build skipping, and scoped `SOUNDLANE_VERSION` stamping.

#### Changed
- **Repo Docs, Lints & Build Profile:**
  - Renamed `CLAUDE.md` to `AGENTS.md` and added multi-chat ownership guidelines.
  - Configured `[profile.dev]` (`debug = "line-tables-only"`), `[profile.dev.package."*"]` (`debug = false`), and `[profile.release]` (`strip = true`) in `Cargo.toml` to keep `target/` disk usage, Windows link times, and release binaries small.
  - Fixed 15 clippy warnings in `soundlane-core` (including 3 `await_holding_lock` hazards in `host.rs` and `guest.rs`) and upgraded Windows CI to enforce `cargo clippy --workspace --all-targets --no-deps -- -D warnings`.

#### Removed
- **Chat Feature (`core/`, `cli/`, `gui/`):** Removed `Command::SendChat`, `Event::ChatMessage`, chat relay/wire helpers, CLI chat commands, and unused GUI event match arm.
- **TUI (`tui/`):** Removed the Ratatui TUI frontend (`soundlane-tui`) from the workspace and CI workflow (shelved for now; remains recoverable from git history if revisited later).

### 2026-11-30 — Media Track Controls (`c3addec`)
#### Added
- **Core, TUI, and CLI:** Added previous-track and next-track media control commands and events alongside play/pause (`core/src/api.rs`, `core/src/media.rs`, `core/src/host.rs`, `core/src/guest.rs`, `core/src/mock.rs`, `core/src/e2e.rs`, `tui/`, `cli/`).

### 2026-11-29 — TUI UX Polish & Guest Chat Echo (`368a888`, `167a0bc`)
#### Added
- **TUI:** Enabled STUN by default, auto-copy of handshake codes, audio/latency gauges, local chat echo, and mouse interaction support (`tui/`).
#### Fixed
- **Core:** Emitted own `Event::ChatMessage` when a guest sends a chat message so frontends consistently render outgoing guest chat (`core/src/guest.rs`, `core/src/e2e.rs`).

### 2026-11-28 — TUI Bug Fixes & Layout Polish (`94ea1e0`, `4594831`)
#### Fixed
- **TUI:** Resolved input handling, state synchronization, responsive layout, and terminal cleanup issues across screens and modals (PR #5).

### 2026-11-06 — Ratatui TUI Frontend (`2a49d40`, `839c16b`)
#### Added
- **TUI (`tui/`):** Implemented full `ratatui` + `crossterm` terminal frontend (`soundlane-tui`) with Welcome, Host Setup, Join, Exchange, Dashboard, Modal, and Ended screens, theme support, and `--dump-screens` inspection output (PR #4).
- **CI/CD:** Added TUI tests, clippy/fmt checks, Windows release binary (`soundlane-tui-windows-x64.exe`), and screen dump artifact.

### 2026-11-02 — Initial Rust Core, CLI & CI (`17868f3`, `019e300`)
#### Added
- **Core (`core/`):** Initial Rust library (`soundlane-core`) implementing serverless WebRTC P2P audio streaming, per-process WASAPI (Windows) and PulseAudio/PipeWire (Linux) audio capture, Opus encoding/decoding, clock-synchronized playout buffering, invite/answer code codec (wire-compatible with the Python prototype), chat relay, peer permissions, host handoff, mock core, and end-to-end tests.
- **CLI (`cli/`):** 1:1 Rust port of the original Python prototype terminal interface (`soundlane-cli`).
- **Versioning & CI:** Added `--version` flag stamped by GitHub Actions, Windows release builds, and automatic rolling `latest` / tagged `v*` GitHub Releases.
