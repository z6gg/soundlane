# SoundLane TUI

A high-performance, terminal user interface (TUI) for SoundLane, built with [Ratatui](https://ratatui.rs) and [Crossterm](https://github.com/crossterm-rs/crossterm).

SoundLane TUI provides serverless peer-to-peer shared listening with real-time audio synchronization directly from your terminal.

---

## Features

- **P2P Audio Streaming**: Broadcast audio from any desktop application (e.g. Spotify, browser, media player) or audio input device.
- **Clock Synchronized Playout**: Precision synchronized playout buffer with sub-millisecond drift compensation.
- **Invite & Answer Exchange**: Effortless 2-step WebRTC handshake with automatic STUN NAT traversal (works on both LAN and internet out of the box) and auto-copied invite/answer codes (`Ctrl+V` to paste, `c` to re-copy).
- **Interactive Dashboard**:
  - Live **Peers** list with connection states and streaming / media control permission tags.
  - Full-featured **Chat** panel with local timestamps, line-aware wrapped scrollback, inline system notices (joins/leaves/handoffs), and clear visual distinction between your messages and peers.
  - Real-time **Health & Sync** metrics: RTT, clock offset, signed sync-error balance bar, buffer fill gauge, resyncs, and frame counters.
  - Interactive **Volume** progress gauge.
  - **Mouse Support**: click panels to focus, click peers to select, and scroll wheel through chat and logs.
- **Host & Guest Controls**:
  - Host: create new invites (`i`), allow/deny streaming (`a`/`d`), allow/deny play/pause controls (`A`/`D`), kick peers (`k`), and seamlessly hand off the party (`h`).
  - Guest: stream application audio when permitted (`s`), fine-tune playout trim (`[` / `]`), toggle play/pause (`Space`).
- **Resilient**: Graceful degradation on narrow terminals (down to 60 columns), automatic terminal restoration on exit or panic, and support for the `NO_COLOR` standard.
- **Demo / Mock Mode**: Launch with `--mock` to simulate sessions and explore the interface without requiring audio capture or network peers.

---

## Getting Started

### Download Release Binary
Download the pre-built Windows x64 binary `soundlane-tui-windows-x64.exe` from the [Latest Release](https://github.com/z6gg/soundlane/releases/latest).

### Building from Source
Prerequisites: Rust stable and a C toolchain (for libopus).
```bash
cargo build --release -p soundlane-tui
```
The compiled binary will be located at `target/release/soundlane-tui.exe`.

---

## Usage

### 1. Host a Room
Launch SoundLane TUI:
```bash
soundlane-tui
```
1. On the Welcome screen, press **`e`** if you want to edit your display name (`Enter`/`Esc` to finish), then press **`H`** to configure hosting.
2. Select an active application from the detected audio applications list using **Left/Right** arrows, or type a process name (e.g., `spotify.exe`) or PID.
3. Configure bitrate (default: 128 kbps) and monitoring if desired, then press **Enter** or **F5** to open the room.
4. Your invite code is auto-copied to your clipboard (`c` copies again anytime) — send it to your friend.
5. When your friend sends back their answer code, paste it with **`Ctrl+V`** and press **Enter**.
6. The session connects and opens the Dashboard!

### 2. Join a Room
1. Press **`J`** on the Welcome screen.
2. Paste the host's invite code with **`Ctrl+V`**.
3. Adjust trim (if compensating for Bluetooth headphone delay) and press **Enter** or **F5**.
4. Your answer code is auto-copied to your clipboard (`c` copies again anytime) — send it back to the host.
5. Once the host submits your answer, you are connected and listening in real-time!

*(Tip: STUN is enabled dynamically by default so LAN and internet connections both work automatically. Pass `--no-stun` for completely offline LANs, or `--stun <URL>` for a custom STUN server.)*

### 3. Demo / Mock Mode
To test or explore the TUI without real audio or network dependencies:
```bash
soundlane-tui --mock
```

### 4. Headless Screen Verification
Generate text snapshots of all UI screens:
```bash
soundlane-tui --dump-screens
```

---

## Keyboard Shortcuts

### Global (when Chat input is not focused)
| Key / Input | Action |
| --- | --- |
| `Tab` / `BackTab` | Cycle focus between visible panels (Peers, Chat, Health) |
| `/` | Focus Chat input |
| `Mouse` | Click panel to focus, click peer to select, wheel to scroll |
| `Space` | Toggle Play / Pause on host's media player |
| `p` / `n` (`<` / `>`) | Skip to previous / next track on host's media player |
| `+` / `-` | Increase / decrease volume by 5% |
| `l` | Open core diagnostic logs viewer |
| `?` | Open Help cheat sheet |
| `q` / `Ctrl+C` | Leave session (opens confirmation modal) |

### Host Controls (Peers panel focused)
| Key | Action |
| --- | --- |
| `i` | Generate new invite code for an additional guest |
| `Up` / `Down` | Select peer in the list |
| `a` / `d` | Allow / Deny selected peer to stream audio |
| `A` / `D` | Allow / Deny selected peer to control play/pause |
| `k` | Kick selected peer (with confirmation) |
| `h` | Hand off party host role to selected peer |
| `r` | Refresh peers list |

### Guest Controls
| Key | Action |
| --- | --- |
| `s` | Open audio application picker to stream to room |
| `S` | Stop streaming |
| `[` / `]` | Decrease / increase playout trim by 10 ms |
| `r` | Refresh latency & synchronization metrics |

### Chat Controls (Chat panel focused)
| Key | Action |
| --- | --- |
| `Enter` | Send typed message |
| `Ctrl+V` | Paste text into chat input |
| `PgUp` / `PgDn` | Scroll chat message history |
| `Esc` | Unfocus chat input and return to panel navigation |
