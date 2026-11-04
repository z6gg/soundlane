# Phase 03: the dashboard (peers, chat, health, volume, toasts)

Read `CLAUDE.md` and `tui/PLAN.md` first (Dashboard section). Branch `tui/03-dashboard` FROM an up-to-date `tui/plan`; draft PR with `--base tui/plan`.

## Do
1. Replace the placeholder with the real `Dashboard` screen in `ui/dashboard.rs`, same layout for host and guest:
   header (role, app, delay), left **Peers**, centre **Chat** + input, right **Health** + **Volume**, bottom toast line + key-hint bar.
   Layout must degrade: below 80 columns hide the right column; below 60 columns show only Chat with the header.
2. State: peers `Vec<PeerInfo>` (update on `Event::Peers`, `PeerJoined`, `PeerLeft`; host sends `Command::ListPeers` on entering the
   dashboard and after join/leave), chat `Vec<ChatLine>` capped at 500 lines, `latency: Option<LatencyInfo>`, `volume: u8` (starts 100),
   toast queue (text, kind Info/Error/Ok, expiry tick), focus enum (Peers/Chat/Health).
3. Chat: typing goes to the input in Chat focus; `Enter` -> `Command::SendChat` (ignore empty); echoed own messages come back as
   `ChatMessage{own:true}`, do not add the line locally. Word-wrap long messages. `PgUp/PgDn` scroll; autoscroll to bottom unless scrolled up.
4. Health (guest): all `LatencyInfo` fields, sync error drawn as a centred signed bar (clamp +/-10 ms), buffered ms as a gauge of the delay.
   Host: "Broadcasting <app>" and peer count. Handle `rtt_ms`/`offset_ms` being `None` as "?".
5. Volume: `+`/`-` change by 5 (0..=100) and send `Command::SetVolume`. Gauge shown in Health column.
6. Toasts from `Event::Info`, `Error`, `MediaResult`, `HandoffStatus`, `PermissionChanged`, `PeerJoined`, `PeerLeft` (text like the CLI).
   `on_tick` expires them after ~6 s (tick = ~20 Hz; use a counter, not wall-clock, so tests are deterministic).
7. `Event::Ended{reason}` -> Ended screen (`"bye"` shown as "Session closed"); `Enter` quits. `q`/`Ctrl+C` on the dashboard opens a confirm
   modal (`y`/`n`), `y` sends `Command::Quit`.
8. `--dump-screens`: add dashboard as host (3 peers, some chat, a toast) and as guest (latency populated, volume 70) at 100x30 and at 70x20.
9. Tests: chat cap and scroll, peers updated by events, volume clamp, toast expiry by ticks, quit confirm, Ended transition.

## Do not
Implement permissions/kick/handoff/streaming (phase 04). Add dependencies.

## Done when
CI green; `tui-screens` shows host and guest dashboards at both sizes; layout reads cleanly. Paste the new dump in your report.
