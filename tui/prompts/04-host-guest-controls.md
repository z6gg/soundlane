# Phase 04: permissions, kick, handoff, streaming, trim, play/pause

Read `CLAUDE.md` and `tui/PLAN.md` first (Key bindings table). Branch `tui/04-controls` FROM an up-to-date `tui/plan`; draft PR with `--base tui/plan`.

## Do
Implement every row of the key-binding table, using `core/src/api.rs` as the source of truth for the commands:
1. Host: `i` -> `NewInvite` (goes to the exchange screen on `InviteReady`, returns to dashboard after `PeerJoined` or `Esc`/`CancelInvite`).
   Peers list is selectable (Up/Down, Peers focus). `a`/`d` -> `Allow`/`Deny{permission: Stream}`, `A`/`D` -> `Media`; the peers list
   shows `[stream]`/`[media]` tags from `Event::Peers` (send `ListPeers` after each change).
   `k` -> confirm modal -> `Kick(id)`. `h` -> confirm modal -> `Handoff(id)`; show `HandoffStatus` text in a modal/toast until
   `RoleChanged` arrives, then switch the dashboard to the guest variant.
2. Guest: `s` opens a **source modal** (list from `ListApps`, or type a name/PID; Enter -> `StartStream(Source::App(..))`; digits-only
   on non-Windows/non-Linux -> `Source::Device(n)` exactly as `parse_source` in `cli/src/main.rs`). `S` -> `StopStream`.
   `[`/`]` -> `SetTrim` +-10 ms (track current trim; show it in Health). `Event::PermissionChanged` updates a "you may stream / control"
   indicator in the header and toasts.
3. Both: `space` -> `PlayPause`; `Event::MediaResult` toast (error style when `ok == false`). `r` -> `ListPeers` (host) / `Status` (guest).
4. `Event::HandoffRequested{from}` opens a **modal** on top of whatever is showing: "<from> wants you to be the party host":
   pick source (same picker as streaming) -> `AcceptHandoff(source)`, or `Esc`/`n` -> `DeclineHandoff`. On `RoleChanged(r)` update role
   and layout; keep chat history.
5. Help overlay `?` listing the bindings valid for the current role. Key-hint bar adapts to role and focus.
6. Tests with the pure `App`: each binding produces exactly the expected `Command`; kick/handoff need confirmation; HandoffRequested
   modal accept/decline; RoleChanged switches variants; PermissionChanged updates state; trim accumulates and sends absolute values.
7. `--dump-screens`: help overlay (host and guest), source modal, handoff-requested modal, kick confirm.

## Do not
Change `core/` or `cli/`. If something needed is missing from the API, write `tui/API_GAPS.md` and stop.

## Done when
CI green; unit tests above pass; dump shows modals. Report PR number and the dump additions.
