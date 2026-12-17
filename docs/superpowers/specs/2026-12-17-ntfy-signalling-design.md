# Short Room Codes via Public Signalling Broker (`ntfy.sh`) — Design

## Intent & Why

Soundlane currently exchanges WebRTC SDP handshakes manually via two ~95–130 character base64url strings (`O-...` and `A-...`) pasted both ways between host and guest. Because Soundlane has no signalling server, those strings cannot be shortened much without a relay.

This change adds a lightweight signalling layer to `soundlane-core` backed by a public message broker (`ntfy.sh` by default) so hosts get **one short, uniform, easy-to-spell reusable room code** (e.g. `K7M-4QP`) per session, and guests can join in one step by entering that code—with no answer code pasted back and zero server hosting/ops required. All audio, chat, and media control remain 100% peer-to-peer over WebRTC.

If `ntfy.sh` later proves unreliable or rate-limited, the signalling layer is isolated behind an internal broker trait and configurable URL so it can be pointed at a self-hosted `ntfy` instance or swapped for a custom relay (e.g., Cloudflare Worker) with minimal changes.

## Goals, Non-Goals, and Anti-Goals

### Goals
- Hosts automatically receive one reusable short room code (`XXX-XXX`) when starting a room with signalling enabled.
- Multiple guests can join the same room concurrently using that single room code, going straight to `Event::Connected` without pasting an answer code back.
- Hosts can lock/unlock the room code (stopping new joins) or regenerate a fresh code at any time.
- Signalling messages sent through the public `ntfy.sh` broker are private: topics are hashed from the room code, payloads are AEAD-encrypted with a key derived from the room code, and `X-Cache: no` prevents server-side persistence.
- Manual `O-...` / `A-...` serverless codes continue to work unchanged as an offline fallback (and remain wire-compatible with the Python prototype).
- End-to-end tests verify the full room-code flow locally without contacting the public internet.

### Non-Goals
- Redesigning unrelated screens, visual themes, or audio/chat features in `gui/` or `tui/` (we only adjust what is needed for short room codes to work cleanly in both frontends).
- Building or deploying a custom hosted signalling server right now.
- Replacing WebRTC media transport or changing the wire protocol in `core/src/protocol.rs` or `core/src/code.rs`.
- Room discovery, public lobbies, user accounts, or persistent room names.

### Anti-Goals
- Breaking offline / pure-LAN / manual `O-...` invite workflows when `ntfy.sh` is unreachable or disabled.
- Leaking raw IPs, SDPs, or room codes in plaintext in `ntfy.sh` URLs or cached messages.
- Making existing `cargo test` runs depend on `ntfy.sh` uptime or internet access.

## Constraints

- **Architecture boundary:** All networking/signalling logic lives strictly in `core/`. Frontends (`cli/`, `gui/`, `tui/`) only interact with signalling via `core/src/api.rs` (`NetOptions.signal`, `Command`, and `Event`).
- **Frozen wire compatibility:** `core/src/code.rs` (`O-...` / `A-...` format) and `core/src/protocol.rs` remain unchanged. The signalling broker transports the existing compact `O-...` / `A-...` strings inside encrypted envelopes.
- **Cross-platform CI (Windows primary):** HTTP/TLS dependencies must use pure-Rust `rustls` (no native OpenSSL build dependency) so Windows CI builds cleanly.
- **Public broker limits (`ntfy.sh`):** 4 KB max text message body, 250 messages/day/IP on the free tier, periodic keepalive frames on long-lived streams. Each join uses ~3 messages (~200–350 bytes each).

## Approaches Considered

1. **Pluggable `SignalBroker` trait + `NtfyBroker` over HTTPS streaming (`reqwest` + `rustls`) — Chosen**
   - Subscribes via `GET <base>/<topic>/json` (NDJSON stream with automatic reconnect) and publishes via `POST <base>/<topic>` with `X-Cache: no`.
   - Uses `chacha20poly1305` + `sha2` for payload encryption and topic derivation.
   - Trade-offs: Adds pure-Rust HTTP/crypto dependencies (`reqwest`, `chacha20poly1305`, `sha2`), modest first-build cost. Plain HTTPS works reliably through firewalls/proxies, Windows CI stays OpenSSL-free, tests run against a local HTTP test double or in-memory broker, and swapping `ntfy.sh` later is isolated to `core/src/signal.rs`.
2. **WebSockets (`tokio-tungstenite`) for subscribe + HTTP (`reqwest`) for publish**
   - Rejected: `ntfy` publishes over HTTP anyway, so this pulls in both a WebSocket stack and an HTTP client while being more prone to proxy/firewall blocking than plain HTTPS.
3. **Hand-rolled HTTP/1.1 client over `tokio-rustls`**
   - Rejected: Fragile handling of chunked encoding, redirects, proxies, and TLS root stores for negligible binary-size savings next to `webrtc-rs`.

## Detailed Design

### 1. Room Code Format (`core/src/signal.rs`)
- **Alphabet:** 32 unambiguous uppercase ASCII characters: `ABCDEFGHJKLMNPQRSTUVWXYZ23456789` (omits `0`, `O`, `1`, `I`).
- **Length:** 6 characters (30 bits of entropy, ~1.07 billion combinations), displayed as `XXX-XXX` (e.g. `K7M-4QP`).
- **Parsing & normalization:** Trim whitespace, remove `-` and internal whitespace, uppercase ASCII, validate length == 6 and every char is in the alphabet. Return a clean error otherwise.
- **Join auto-detection:** In `Command::Join { invite, options }`:
  - Trim whitespace. If `invite` starts with `"O-"` (exact manual prefix), run the existing manual serverless flow (emits `Event::AnswerReady`).
  - Otherwise, parse as a short room code and run the signalling broker join flow. If `options.net.signal` is `None`, emit `Event::Error("short room codes require signalling (do not pass --no-signal)")`.

### 2. Topic & Encryption Scheme (`core/src/signal.rs`)
Given the normalized 6-character code `C` (e.g. `K7M4QP`):
- **Topic name:** `soundlane-v1-<hex(SHA256("soundlane-v1-topic:" || C))[0..24]>` (24 hex chars = 96 bits). Prevents collisions with other `ntfy.sh` users and hides the room code from URLs/access logs.
- **AEAD key:** `SHA256("soundlane-v1-key:" || C)` (32 bytes, ChaCha20-Poly1305).
- **Wire envelope:**
  - Plaintext is compact UTF-8 JSON (see Section 3).
  - Encrypt with a fresh random 12-byte nonce and `topic.as_bytes()` as Associated Authenticated Data (AAD).
  - Encode as `"SL1:" || base64url_nopad(nonce || ciphertext_with_tag)`.
  - Publish with `POST <base_url>/<topic>`, header `X-Cache: no`, body = envelope string.
  - Receivers ignore any incoming `ntfy` message that is not `"event": "message"`, does not start with `"SL1:"`, or fails AEAD decryption.

### 3. Signalling Protocol Flow
All messages are JSON objects inside the encrypted `SL1:` envelope on the room's single topic.

1. **Host opens room:**
   - Generates a random `XXX-XXX` code and subscribes to `<base>/<topic>/json`.
   - Waits until `ntfy` sends `{"event": "open", ...}` (timeout 10s).
   - On success, emits `Event::RoomCode { code, locked: false }`.
   - If initial connection fails (e.g. offline or broker down), hosting still stays active; core emits `Event::Error(...)` explaining that manual `/invite` can still be used (and `RegenerateRoomCode` retries).
   - While unlocked and hosting, a background task reads incoming `message` events (ignoring `keepalive` and own messages) and automatically reconnects with exponential backoff (1s → 2s → 5s → 10s cap) if the stream drops.

2. **Guest joins (`Command::Join { invite: "K7M-4QP", options }`):**
   - Generates a random 16-hex-char guest nonce `g`.
   - Subscribes to `<base>/<topic>/json` and waits for `{"event": "open", ...}` (timeout 10s).
   - Publishes `{"t": "knock", "g": "<g>"}`.
   - Waits for `{"t": "offer", "g": "<g>", "code": "O-..."}` (or `{"t": "reject", "g": "<g>", "reason": "..."}`).
   - Re-sends `knock` every 4 seconds up to 3 total attempts (~15s total wait) in case the host was mid-reconnect.
   - If `reject` arrives, emits `Event::Error(reason)` and aborts the join.
   - If timeout expires without an offer, emits `Event::Error("room not found or host is not accepting joins")` and aborts the join.
   - Once `offer` arrives:
     - Calls existing `guest.prepare_pc(&offer_code)` to gather ICE candidates and build `A-...`.
     - Publishes `{"t": "answer", "g": "<g>", "code": "A-..."}`.
     - Drops the `ntfy` subscription (no longer needed once answer is sent).
     - Enters existing `guest.wait_connected()` -> `guest.begin_session()` -> emits `Event::Connected { app }` (or `Event::ConnectFailed { diagnosis }` if WebRTC ICE fails).
     - **Does not emit `Event::AnswerReady`.**

3. **Host handles knocks & answers:**
   - Maintains a map of pending broker peers: `HashMap<String, PendingBrokerPeer>` (keyed by guest nonce `g`), capped at **8 concurrent pending handshakes** (excess knocks receive `reject` with `"room is busy, try again"`).
   - Pending entries older than **45 seconds** are pruned and their `RTCPeerConnection` closed.
   - On `knock` with nonce `g`:
     - If locked: host is unsubscribed while locked (or if a race occurs, replies `{"t": "reject", "g": "<g>", "reason": "room is locked"}`).
     - If `g` already exists in pending map (guest retried knock): re-publishes the existing `offer` for `g` without creating a second `RTCPeerConnection`.
     - Otherwise: calls `self.new_peer().await`, stores `PendingBrokerPeer { peer, offer_code, local_sdp, created_at }`, and publishes `{"t": "offer", "g": "<g>", "code": offer_code}`.
   - On `answer` with nonce `g`:
     - Removes `g` from pending map (ignores unknown `g`).
     - Calls `self.finish_peer(&peer, &answer_code).await` and spawns the same 45s ready-check used by `submit_answer` (emitting `Event::ConnectFailed { diagnosis }` on failure).

4. **Locking, Regenerating, Shutdown, and Handoff:**
   - `Command::SetRoomLocked(true)`: Cancels the active broker subscriber task (closing the HTTP stream), closes any pending unanswered broker peers, and emits `Event::RoomCode { code, locked: true }`. Existing connected peers are unaffected.
   - `Command::SetRoomLocked(false)`: Re-subscribes on the same room code's topic and emits `Event::RoomCode { code, locked: false }`.
   - `Command::RegenerateRoomCode`: Cancels the old subscriber task, closes pending unanswered broker peers, generates a brand new `XXX-XXX` code, subscribes to its new topic, and emits `Event::RoomCode { code: new_code, locked: false }`.
   - Host shutdown (`Host::shutdown`): Cancels the broker subscriber task and closes all pending broker peers.
   - Handoff (`Internal::SwitchHost`): The promoted guest's `Host` inherits `opts.net` (including `signal`), so `start()` automatically opens a new room code and emits `Event::RoomCode { code, locked: false }` for the new host.

### 4. Public API Changes (`core/src/api.rs`)

These are the exact changes frontends (`gui/`, `tui/`) will need to adapt to:

1. **New constant:**
   ```rust
   pub const DEFAULT_SIGNAL: &str = "https://ntfy.sh";
   ```
2. **`NetOptions` field addition:**
   ```rust
   pub struct NetOptions {
       pub stun: Option<String>,
       pub turn: Option<String>,
       /// Signalling broker base URL (e.g. `DEFAULT_SIGNAL`). `None` = manual O-/A- codes only.
       pub signal: Option<String>,
       pub output: Option<u32>,
   }
   ```
   - `NetOptions::default()` keeps `signal: None` (matching `stun: None`), so offline tests never hit the network. Frontends should set `signal: Some(DEFAULT_SIGNAL.into())` by default (with an option to disable/override).
3. **New `Command` variants (host only):**
   - `Command::SetRoomLocked(bool)`
   - `Command::RegenerateRoomCode`
4. **New `Event` variant:**
   - `Event::RoomCode { code: String, locked: bool }`
5. **Existing `Command::Join { invite, options }` behavior:**
   - Unchanged signature. When `invite` is a short room code (`K7M-4QP`), `core` skips `Event::AnswerReady` and emits `Event::Connected` directly once connected (or `Event::Error` / `Event::ConnectFailed` on failure).
   - Existing `Command::NewInvite` / `Command::SubmitAnswer` / `Event::InviteReady` / `Event::AnswerReady` remain fully functional for manual fallback.

### 5. Mock Core (`core/src/mock.rs`) & Frontends (`cli/`, `gui/`, `tui/`)

- **`core/src/mock.rs`:**
  - On `Command::Host(o)`: if `o.net.signal.is_some()`, emits `Event::RoomCode { code: "K7M-4QP".into(), locked: false }`.
  - Handles `Command::SetRoomLocked(locked)` and `Command::RegenerateRoomCode`.
  - On `Command::Join { invite, .. }`: if `!invite.trim().starts_with("O-")`, skips `Event::AnswerReady` and goes straight to `Event::Connected`.
- **`cli/src/main.rs`:**
  - Add `--signal [URL]` (defaults to `DEFAULT_SIGNAL`) and `--no-signal` on `Common`.
  - Default STUN on when signalling is enabled (unless `--no-stun` is passed), matching `gui/` and `tui/`, so two friends running `soundlane host` and `soundlane join` over the internet connect out of the box.
  - Display the room code prominently when `Event::RoomCode` arrives; add `/lock`, `/unlock`, and `/newcode` host commands while keeping `/invite` for manual fallback.
  - Update the guest prompt to `"Enter room code (or paste an O-... invite code): "`.
- **`gui/` (`main.rs`, `state.rs`, `app.slint`, `dashboard.slint`, `join_setup.slint`):**
  - Add `--signal <URL>` and `--no-signal` CLI flags (defaulting to `DEFAULT_SIGNAL`, matching `--stun` / `--no-stun`), passing `signal` into `NetOptions`.
  - When signalling is enabled, `Event::Hosting` opens `Screen::Dashboard` directly instead of forcing `Screen::ExchangeHost` + `NewInvite` (when `--no-signal` is passed, preserve the manual `ExchangeHost` flow).
  - On `Event::RoomCode { code, locked }`, store the room code & lock state, auto-copy the code on initial open / regeneration, and render a compact room-code bar on the Host Dashboard (code display + copy button, lock/unlock toggle, regenerate button) while keeping the `+` manual invite modal intact.
  - Update `JoinSetupScreen` wording/placeholder for `"Room code or invite"` (`e.g. K7M-4QP or O-...`) and show `"Joining room..."` on `Screen::Starting` for short codes (transitioning directly to `Screen::Dashboard` on `Event::Connected`, or `Screen::ExchangeGuest` if an `O-...` manual code was entered).
  - Update existing `gui` unit tests and add tests for the room-code host/join/lock/regenerate flows.
- **`tui/` (`main.rs`, `app.rs`, `dump.rs`, `ui/dashboard.rs`, `ui/join.rs`):**
  - Add `--signal <URL>` and `--no-signal` CLI flags (defaulting to `DEFAULT_SIGNAL`, matching `--stun` / `--no-stun`), passing `signal` into `NetOptions`.
  - When signalling is enabled, `Event::Hosting` opens `Screen::Dashboard` directly instead of forcing `Screen::ExchangeHost` + `NewInvite` (when `--no-signal` is passed, preserve the manual `ExchangeHost` flow).
  - On `Event::RoomCode { code, locked }`, store the room code & lock state, auto-copy on initial open / regeneration, and show the room code (and `[LOCKED]` badge if locked) in the Dashboard header and Peers panel hint.
  - Add host dashboard keybindings (outside chat focus): `c` copy room code, `L` lock/unlock (`SetRoomLocked`), `R` regenerate (`RegenerateRoomCode`), keeping `i` for manual invite fallback.
  - Update `ui/join.rs` hint/placeholder to cover both short room codes (`K7M-4QP`) and manual `O-...` invite codes.
  - Update `tui` unit tests and `dump.rs` to reflect the room-code flow.

### 6. Testing Strategy (`core/src/signal.rs`, `core/src/e2e.rs`)

- **Unit tests (`core/src/signal.rs`):**
  - Code generation format & alphabet checks.
  - Normalization & validation (`"k7m 4qp"`, `"K7M-4QP"`, invalid chars `0/O/1/I`, wrong length).
  - Topic derivation determinism & non-leakage of raw code.
  - AEAD encrypt/decrypt roundtrip, wrong-code rejection, tampered ciphertext rejection, non-`SL1:` noise ignored.
- **Local E2E tests (`core/src/e2e.rs`):**
  - Spin up a minimal in-process fake `ntfy` HTTP server on `127.0.0.1:0` implementing `GET /<topic>/json` (sending `open`, `keepalive`, and `message` NDJSON lines) and `POST /<topic>` (broadcasting to active subscribers).
  - Test full multi-guest join using a single reusable room code (no manual `NewInvite`/`SubmitAnswer`, no `AnswerReady`), verifying audio + chat flow.
  - Test `SetRoomLocked(true)` blocking new joins and `SetRoomLocked(false)` re-allowing them.
  - Test `RegenerateRoomCode` invalidating the old code and allowing joins on the new code.
  - Keep all existing manual `O-...` / `A-...` E2E tests passing unchanged.

### 7. What's Left to the Builder

- Exact internal module decomposition inside `core/src/signal.rs` (e.g., `SignalBroker` trait signature, `NtfyBroker` reconnect loop details, NDJSON line reader).
- Exact `reqwest` feature flags (`rustls-tls`, `stream`, disabling default native-tls) and crate versions compatible with the workspace's MSRV and `Cargo.lock`.
- Exact error message phrasing and CLI help text formatting.
- Exact task cancellation mechanism (`tokio_util::sync::CancellationToken` or `watch`/`oneshot` channel / `JoinHandle::abort()`).
