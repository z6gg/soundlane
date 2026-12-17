# soundlane

Serverless peer-to-peer shared listening. One host broadcasts ONE application's audio;
every guest plays it through a clock-synchronised buffer. No server: peers connect with
WebRTC data channels and the "signalling" is one short code pasted each way.

```
soundlane/
├─ core/   library: WebRTC, signalling, audio capture, Opus, sync, invites, handoff        (Rust)
├─ cli/    terminal client, 1:1 port of the original Python prototype                     (Rust)
└─ gui/    cross-platform desktop app built with Slint (Windows & Linux)                  (Rust)
```

*(A `tui/` crate previously existed in git history and has been removed/shelved for now; do not reference or build `soundlane-tui`.)*

The original Python prototype was the behaviour reference for the CLI.

## Multi-Chat Coordination

Active development is split across three chats:
- **Back-end chat:** owns `core/` and `cli/` (and `docs/` backend specs).
- **GUI chat:** owns `gui/`.
- **General chat:** owns repo-wide overview, `Cargo.toml` workspace config, `.github/workflows/`, `AGENTS.md`, `CHANGELOG.md`, and cross-track coordination.

Keep changes scoped to your chat's folder and avoid modifying `core/src/api.rs` in breaking ways without coordinating across tracks.

## Hard rules

1. **Frontends never contain networking or audio logic.** No `webrtc`, `cpal`, `opus`,
   `wasapi` dependency in `cli/` or `gui/`. They depend on `soundlane-core` only,
   send `Command`s and react to `Event`s.
2. The API is `core/src/api.rs` (+ `CoreHandle` in `core/src/lib.rs`). It is frozen:
   adding a variant/field is fine, renaming/removing/changing meaning is a breaking change
   that needs a PR reviewed by every frontend owner.
3. Each person owns their folder. Changes to `core/` go through a PR both people review.
4. Wire format (`core/src/protocol.rs`, `core/src/code.rs`) is identical to the Python prototype.
   Do not change it casually: old and new builds must still talk to each other.
5. Short-lived git branches; CI builds Windows on every push (Linux and macOS come at the very end).

## Using the core

```rust
let core = soundlane_core::spawn();          // real core, own thread + tokio runtime
// let core = soundlane_core::mock::spawn(); // same type, fake data, no network/audio
core.send(Command::Host(HostOptions::new(Source::App("spotify.exe".into()), "me")));
while let Some(ev) = core.recv() { /* or try_recv() / recv_timeout() from a UI tick */ }
```

`CoreHandle` is channel-based and thread-agnostic: `send` never blocks, events can be
polled from a Slint timer or a blocking thread.

### The mock
`soundlane_core::mock::spawn()` returns the same `CoreHandle`, answers every command with
plausible dummy events and never touches the network or sound card. Build and demo your
screen against it first, then change one line to `spawn()`.

### Flow (no signalling server)
- host: `Host(opts)` -> `Hosting` -> `NewInvite` -> `InviteReady{code}` -> (send code to friend)
  -> `SubmitAnswer(answer)` -> `PeerJoined`
- guest: `Join{invite}` -> `AnswerReady{code}` (send back to host) -> `Connected`, then
  `Latency` about once a second
- permissions: host `Allow/Deny{peer, stream|media}`; guest gets `PermissionChanged`
- handoff: host `Handoff(id)` -> that guest gets `HandoffRequested` -> `AcceptHandoff(source)`
  or `DeclineHandoff` -> everyone gets `RoleChanged`, or `HandoffStatus` explains the abort
- end: `Quit`, or `Ended{reason}` arrives (host left, connection failed...)

## Platform notes
- Windows: per-process WASAPI loopback (`wasapi` crate), pass `Source::App("spotify.exe")` or a PID.
- Linux: PulseAudio/PipeWire per-app capture via `pactl` + `parec` (null sink per session).
- Anything else: `Source::Device(index)` capture of an input device (virtual cable).
- Play/pause: Windows media key, Linux `playerctl`.

## Tests
`cargo test --workspace -- --test-threads=1`

- unit tests: invite codes, clock sync, playout buffer, Opus, protocol framing
- `core/src/e2e.rs`: several real cores in one process over real WebRTC (LAN address), driven
  only via Command/Event, with a synthetic sine source: join, audio flow, permissions,
  guest streaming, handoff (accepted and declined), room codes, bad codes.
  Needs a non-loopback network interface.

When you change `core/`, add or extend a test there; frontends rely on it staying stable.

## Build
`cargo build --release -p soundlane-cli` -> `target/release/soundlane(.exe)`.
Needs a C toolchain + CMake (libopus is built from source).
