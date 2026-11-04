# Phase 01: App state machine, Welcome / HostSetup / JoinSetup, screen dump

Read `CLAUDE.md` and `tui/PLAN.md` first. Branch `tui/01-state-screens` FROM an up-to-date `tui/plan`; draft PR with `--base tui/plan`.

## Do
1. Introduce the architecture from PLAN.md: `app.rs`, `screens.rs`, `input.rs`, `theme.rs`, `ui/` (`welcome.rs`,
   `host_setup.rs`, `join.rs`), and make `runner.rs` use them. `App` has `on_key`, `on_core`, `on_tick`, returns `Vec<Out>`
   (`Out::Core(Command)`, `Out::CopyToClipboard(String)`, `Out::PasteFromClipboard`, `Out::Quit`; the clipboard variants may be
   unused until phase 02, silence warnings with a targeted `#[allow(dead_code)]` on the enum only).
2. `input.rs`: a small `TextField` (value, cursor, insert char, backspace, delete, left/right/home/end, `set`, `clear`,
   `value()`), with unit tests. Single-line only.
3. Screens implemented now:
   - **Welcome**: as in PLAN.md (name field editable with `n`, STUN toggle `s`, `H`/`J`/`Q`).
   - **HostSetup**: fields: source (selectable list fed by `Command::ListApps`/`Event::Apps`, plus free text), bitrate
     (digits only, default 128, clamp 16..=510), toggles mute_host / monitor / direct (direct only `cfg!(target_os = "linux")`),
     TURN text. Up/Down or Tab moves between fields; Enter on the last field or `F5` sends `Command::Host(HostOptions)`
     built from the fields and moves to a `Starting` state (spinner text "Starting..."). `Event::Error` while Starting returns to
     HostSetup and shows the error inline. `Event::Hosting` stores app/delay/monitored/note and moves on (the next screen
     is built in phase 02: for now show a placeholder "Hosting <app> - exchange screen comes next" screen).
   - **JoinSetup**: invite field (single line), name, trim (signed integer), TURN text. Enter/F5 sends `Command::Join`.
     `Event::Error` shows inline and stays. `Event::AnswerReady` shows a placeholder for now.
   - `Esc` goes back one screen; on Welcome it asks nothing and quits.
4. `theme.rs`: one place for all styles. Restrained palette; must be readable on light and dark terminals
   (use `Color::Reset` backgrounds, accent via foreground colour + bold, no full-screen background fills).
5. `dump.rs` + flag `--dump-screens`: renders every screen with canned mock data into a `TestBackend` of 100x30
   and prints each buffer as plain text under a `=== <screen name> ===` heading, then exits 0. No terminal needed.
6. Tests (in-crate `#[cfg(test)]`): TextField editing; Welcome -> HostSetup -> Start produces exactly one
   `Out::Core(Command::Host(..))` with the right fields; Error while Starting returns to HostSetup with message;
   JoinSetup builds `Command::Join` with trim parsed (including negative); Esc navigation; bitrate clamp.
7. CI: add a step that runs `target/release/soundlane-tui.exe --dump-screens > tui-screens.txt` and uploads it
   as artifact `tui-screens` (use `shell: bash`).

## Do not
Add exchange/dashboard screens, clipboard, or new dependencies. Put any `Command`-sending or terminal code in `app.rs`'s
render path. Use `unwrap`/`expect` outside tests.

## Done when
CI green; `tui-screens` artifact shows Welcome, HostSetup, JoinSetup, Starting. Report PR number and paste the
`tui-screens.txt` content in your final message so the planner can review the layout.
