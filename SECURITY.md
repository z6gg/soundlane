# Security Policy

## Security & Privacy Model

SoundLane is designed so that **audio never passes through a central server**:

- **Peer-to-Peer Audio & Control:** All audio streams, clock-sync pings, Now Playing metadata, and control messages flow directly between peers over WebRTC DataChannels encrypted with DTLS.
- **Encrypted Short Room Codes (`ntfy.sh` signalling):**
  - The 6-character room code (`XXX-XXX`) is never sent in plaintext in URLs or payloads.
  - The signalling topic is derived via `SHA-256("soundlane-v1-topic:" || code)` (truncated to 96 bits).
  - Signalling envelopes are authenticated and encrypted with **ChaCha20-Poly1305** using a key derived via `SHA-256("soundlane-v1-key:" || code)`, fresh random 12-byte nonces, and the topic bound as AAD.
  - Publish requests include `X-Cache: no` to prevent server-side message caching.
- **Offline / Self-Hosted Alternatives:** Users can point `--signal` at a self-hosted `ntfy` instance or disable signalling completely (`--no-signal`) to use manual serverless `O-` / `A-` codes.

## Reporting a Vulnerability

If you discover a security vulnerability in SoundLane, **please do not open a public GitHub issue**.

Instead, report it privately using **GitHub Private Vulnerability Reporting** (`Security` → `Advisories` → `Report a vulnerability` on this repository). If private reporting is unavailable, open a minimal issue asking for a private contact channel without disclosing exploit details.

Please include:
- A clear description of the issue and affected component (`core`, `gui`, signalling, or updater).
- Steps to reproduce or a minimal proof of concept.
- Potential impact and any suggested remediation.
