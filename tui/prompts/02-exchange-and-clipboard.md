# Phase 02: invite/answer exchange, paste and clipboard

Read `CLAUDE.md` and `tui/PLAN.md` first (especially "Windows terminal facts"). Branch `tui/02-exchange` FROM an up-to-date `tui/plan`; draft PR with `--base tui/plan`.

## Do
1. Add dependency `arboard` (current stable, default-features = false only if that still compiles on Windows; otherwise defaults).
   It is used ONLY in `runner.rs` to handle `Out::CopyToClipboard` and `Out::PasteFromClipboard`. Clipboard errors become a toast
   ("clipboard unavailable: ..."), never a panic. A paste result is delivered back as a new `App::on_paste(String) -> Vec<Out>`.
2. **Exchange (host)**: after `Event::Hosting`, `App` returns `Out::Core(Command::NewInvite)` itself. On `Event::InviteReady{code, stun}`
   show the code in a bordered, wrapping block (it is long: wrap, do not truncate), the hint
   "send this line to your friend", `c` copies it, and a warning if `!stun`:
   "pure mode: works on the same LAN/VPN/IPv6 only; restart both sides with --stun for other networks".
   Below it, an answer `TextField`: `Ctrl+V` pastes, typed/pasted text is stripped of whitespace, `Enter` (non-empty) sends
   `Command::SubmitAnswer`, `Esc` sends `Command::CancelInvite`. On `Event::PeerJoined` show a toast and go to the (placeholder)
   dashboard. `Event::Error` shows inline and keeps the answer field.
3. **Exchange (guest)**: invite field gets `Ctrl+V` too. After `Event::AnswerReady{code}` show the answer code (wrapped),
   `c` copies it, text "send this to the host and wait". `Event::Connected` goes to the placeholder dashboard.
   `Event::ConnectFailed{diagnosis}` shows the diagnosis in a scrollable panel with `Esc` back to JoinSetup.
4. Paste burst handling: in `runner.rs`, drain ALL available key events before drawing, and follow rules (a)-(d) in PLAN.md
   ("Windows terminal facts"). Add a unit test that feeds 400 `KeyCode::Char` events and one `Enter` to the answer field and
   asserts exactly one `SubmitAnswer` containing the whole string.
5. Extend `--dump-screens` with the host exchange (with a long mock code) and guest exchange screens.
6. Update `Cargo.lock` from the CI artifact as in phase 00 (new dependency).

## Do not
Build the real dashboard. Parse the codes in any way (they are opaque strings; never import `soundlane_core::code`).

## Done when
CI green; unit tests cover: Hosting -> NewInvite sent once, InviteReady shown, whitespace stripping, SubmitAnswer/CancelInvite,
PeerJoined transition, AnswerReady -> Connected transition, ConnectFailed handling. `tui-screens` shows both exchange screens
with a wrapped long code. Report PR number and paste the new parts of `tui-screens.txt`.
