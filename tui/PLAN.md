# SoundLane TUI: plan

Planner: Claude (reviews every phase). Executor: Beam, in Cline Desktop.
Read this file fully before doing any phase. Read `CLAUDE.md` at the repo root too.

## Goal
A `ratatui` terminal frontend for `soundlane-core`, with full parity with `cli/`:
host and join, invite/answer exchange, chat, peers, permissions, handoff, guest streaming,
volume, trim, play/pause. Windows first. Binary name: `soundlane-tui`.

## Hard rules (never break these)
1. Only edit files under `tui/`, plus the two shared files named in prompt 00:
   root `Cargo.toml` (add the workspace member) and `.github/workflows/build.yml` (additive only).
   **Never edit `core/` or `cli/`.** If the core API is missing something you need, stop and write
   it in `tui/API_GAPS.md` (what you need, why, the smallest suggested change). Do not work around it
   with hacks and do not change core.
2. `tui/Cargo.toml` depends on `soundlane-core` and UI crates only. Never add `webrtc`, `cpal`,
   `opus`, `wasapi`, or any networking/audio crate. Never import `soundlane_core::capture`,
   `::audio`, `::sync`, `::protocol` or `::code`. Use only `api` types, `CoreHandle`, `spawn`,
   `mock::spawn`, `VERSION`, `DEFAULT_STUN`.
3. The core API is frozen. Do not wrap it in a way that changes meaning.
4. No `unwrap()`/`expect()` on anything that can fail at runtime (terminal I/O, clipboard, channels).
5. **Integration branch: `tui/plan`. Nothing goes to `main` until the whole TUI is built.**
   One phase = one branch created FROM `tui/plan` = one draft PR with base `tui/plan`
   (`gh pr create --draft --base tui/plan`). Never open a PR against `main`, never push to `main`.
   Do not start the next phase until the PR is green, approved by the planner (through the user), and merged into `tui/plan`.
   At the start of each phase also run `git fetch origin && git merge origin/main` into `tui/plan`'s phase branch only if
   the user says `main` changed (the core API may have moved); resolve conflicts outside `tui/` by taking `main`'s version.

## How we build: there is NO local Rust toolchain
The user does not build locally. **GitHub Actions is the compiler.** Therefore:
- Write small, conservative Rust. Prefer simple owned types and `String` over clever lifetimes.
- Every phase ends with a green CI run on its PR. Loop:
  1. commit and push the branch, `gh pr create --draft --base tui/plan` (CI runs on pull requests to any base and on `main`,
     not on bare branch pushes),
  2. `gh run list --branch <branch> --limit 1`, then `gh run watch <run-id> --exit-status`,
  3. on failure: `gh run view <run-id> --log-failed`, fix, push, repeat.
- If you are about to guess at a crate API you are not sure about, look it up in the crate's docs
  (docs.rs) or `~/.cargo/registry` if present, or keep the usage to the simplest well-known calls.
  Do not invent method names.
- Do not mass-reformat. Run formatting through CI's `cargo fmt --check` output: if it fails,
  the fix is `cargo fmt -p soundlane-tui` equivalent edits to your own files only.

## Architecture
Crate `tui/` (package `soundlane-tui`, bin `soundlane-tui`).

```
tui/src/
  main.rs      arg parsing (clap), core selection (--mock), terminal setup/teardown, panic hook
  runner.rs    the loop: poll keys (~50 ms), drain core events, tick, draw
  app.rs       App state + the pure transition functions (NO terminal, NO I/O)
  screens.rs   Screen enum + per-screen state structs
  input.rs     key -> Action mapping, text-field editing helper
  ui/          one render fn per screen: welcome.rs host_setup.rs join.rs exchange.rs dashboard.rs modal.rs
  theme.rs     all colours/styles in one place
  dump.rs      headless "--dump-screens" renderer (used by CI and by the planner to review layouts)
```

### The one design rule that makes this testable without a terminal
`App` is a plain state machine:
```rust
impl App {
    pub fn on_key(&mut self, key: KeyEvent) -> Vec<Out>;   // user input
    pub fn on_core(&mut self, ev: Event) -> Vec<Out>;      // event from soundlane-core
    pub fn on_tick(&mut self);                             // ~20 Hz, animation/toast expiry
}
pub enum Out { Core(Command), CopyToClipboard(String), PasteFromClipboard, Quit }
```
`runner.rs` is the only place that touches the terminal, the clipboard and the `CoreHandle`.
Rendering is `fn draw(frame, &App)` and must not mutate `App`.
Unit tests drive `App` directly and render into `ratatui::backend::TestBackend`.

### Windows terminal facts (cause of classic bugs; follow exactly)
- crossterm on Windows reports key **Press and Release**: ignore everything except `KeyEventKind::Press`.
- Bracketed paste is **not** reported on Windows. A paste arrives as a burst of individual key events
  (including `Enter`s). Rules: (a) drain all pending events before each redraw, (b) in a code field
  `Enter` submits only if the field is non-empty, (c) strip whitespace/newlines from pasted codes, and
  (d) provide `Ctrl+V` that reads the clipboard through the `arboard` crate and inserts it as one string.
- Always restore the terminal (raw mode off, alternate screen left, cursor shown) on normal exit,
  on error, and in a panic hook.
- Ctrl+C is a normal key event in raw mode: map it to quit (with confirmation if in a session).

## Screens (wizard, then dashboard)
```
Welcome ──H──> HostSetup ──Enter──> Starting ──Hosting──> Exchange(host) ──PeerJoined──> Dashboard(host)
        └─J──> JoinSetup ──Enter──> Exchange(guest: show answer) ──Connected──> Dashboard(guest)
                                         any ──Ended / fatal Error──> Ended
```
1. **Welcome**: logo text, version (`soundlane_core::VERSION`), `[H] Host  [J] Join  [Q] Quit`,
   display-name field (default from `USERNAME`/`USER`), STUN toggle (`s`).
2. **HostSetup**: source (list from `Command::ListApps` -> `Event::Apps`, selectable, or type a process
   name/PID), bitrate (default 128), toggles `mute_host`, `monitor`, `direct` (direct only shown on Linux),
   optional TURN string. Enter sends `Command::Host`.
3. **Exchange (host)**: on `Event::Hosting` the TUI **itself sends `Command::NewInvite`** (the core does not
   do it for you, verified in core/src/host.rs and mock.rs). On `Event::InviteReady` show the invite code,
   `c` copies, and an answer input (`Ctrl+V` pastes, `Enter` sends `Command::SubmitAnswer`,
   `Esc` sends `Command::CancelInvite` and returns to the dashboard). After `PeerJoined` go to the dashboard
   and allow `i` to create another invite.
4. **JoinSetup / Exchange (guest)**: invite code field (paste), name, trim ms, STUN/TURN. Enter sends
   `Command::Join`. On `Event::AnswerReady` show the answer code with `c` to copy and the text
   "send this to the host, then wait". On `Event::Connected` go to the dashboard.
   `Event::Error` while joining = bad invite code: show it inline and stay on the form (the CLI quits;
   the TUI is friendlier). `Event::ConnectFailed{diagnosis}` shows the diagnosis in a panel.
5. **Dashboard** (host and guest share the layout):
   - header: role, app, `host: <app>` / `listening: <app>`, delay.
   - left column: **Peers** list (host: selectable, shows `[stream]`/`[media]` tags and state;
     guest: just "you" and the host).
   - centre: **Chat** log (scrollable, own messages styled differently) and input line.
   - right: **Health** (guest: delay, trim, rtt, offset, sync error with a signed bar, buffered ms, resyncs,
     gaps, frames; host: "broadcasting" + peer count) and a **Volume** gauge.
   - bottom: toast line for `Info`/`Error`/`MediaResult`/`HandoffStatus` (expires after ~6 s) and a key-hint bar.
   - modals: Help (`?`), Confirm quit, Handoff-requested (guest: pick source or decline),
     Stream-source (guest), Handoff target (host), Kick confirm.
6. **Ended**: shows `Event::Ended{reason}` (reason `"bye"` = "Session closed"), `Enter` exits.

### Key bindings
Global: `Ctrl+C` quit (confirm in a session), `?` help (when not typing), `Tab` cycle focus (Peers/Chat/Health).
Chat focus: typing goes to the input; `Enter` sends `SendChat`; `PgUp/PgDn` scroll. Lines starting with `/`
are NOT parsed as commands (everything typed is chat); commands have keys instead.
Dashboard (when focus is not the chat input; `Esc` leaves the input):
| key | host | guest |
|---|---|---|
| `i` | new invite | |
| `a` / `d` | allow / deny selected peer for **stream**; `A` / `D` for **media** | |
| `k` | kick selected (confirm) | |
| `h` | hand off to selected (confirm) | |
| `s` | | start streaming (source modal) |
| `S` | | stop streaming |
| `[` `]` | | trim -/+ 10 ms (`Command::SetTrim`) |
| `space` | `PlayPause` | `PlayPause` |
| `+` `-` | volume +/- 5 (`SetVolume`) | same |
| `r` | `ListPeers` | `Status` |
| `q` | quit (confirm) | quit (confirm) |

## Phases
| # | prompt | result (verified by CI) |
|---|---|---|
| 00 | `prompts/00-scaffold-and-ci.md` | crate builds, runs on mock, Welcome renders, CI builds and uploads `soundlane-tui-windows-x64.exe` |
| 01 | `prompts/01-state-and-setup-screens.md` | `App` state machine, Welcome/HostSetup/JoinSetup, `--dump-screens`, tests |
| 02 | `prompts/02-exchange-and-clipboard.md` | invite/answer screens, paste + clipboard, tests |
| 03 | `prompts/03-dashboard.md` | dashboard: peers, chat, health, volume, toasts |
| 04 | `prompts/04-host-guest-controls.md` | permissions, kick, handoff, streaming, trim, play/pause, modals |
| 05 | `prompts/05-polish-and-real-core.md` | `--mock` off by default, errors, resize, help, README, release asset |

## Reviewing (planner's checklist)
For every phase the user brings back: the PR diff (`gh pr diff <n>`), the CI result, and the text from
`soundlane-tui --dump-screens` (CI uploads it as the artifact `tui-screens.txt`). The planner checks:
API usage matches `core/src/api.rs`, no forbidden dependencies, state machine stays pure, no unwraps on
runtime failures, tests cover the transitions added in the phase, layout reads well in the dump.

## Finish line
When phase 05 is merged into `tui/plan` and the user's real two-machine test passes, the user opens ONE PR `tui/plan` -> `main`
for the repo owner to review. Only then does the rolling `latest` release (built from `main`) include the TUI. Until then the
Windows exe comes from the CI run artifacts.

## Manual testing (user)
Download the Windows artifact from the PR's CI run (Actions -> run -> Artifacts) and run
`soundlane-tui.exe --mock` in Windows Terminal. Real-network testing (phase 05 onward) needs a second person;
use `--stun` across networks.
