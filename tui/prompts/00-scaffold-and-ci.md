# Phase 00: scaffold the crate and wire CI

Read `CLAUDE.md` and `tui/PLAN.md` first. Create branch `tui/00-scaffold` FROM `tui/plan` (`git checkout tui/plan && git pull && git checkout -b tui/00-scaffold`).
Draft PR: `gh pr create --draft --base tui/plan --title "tui: scaffold + CI"`.

## Do
1. Root `Cargo.toml`: add `"tui"` to `members`. Nothing else.
2. Create `tui/Cargo.toml`: package `soundlane-tui` (`version.workspace = true`, `edition.workspace = true`),
   `[[bin]] name = "soundlane-tui" path = "src/main.rs"`. Dependencies: `soundlane-core = { path = "../core" }`,
   `ratatui` (look up the current stable version on crates.io/docs.rs and use it; default features),
   `clap = { version = "4", features = ["derive"] }`. No other crates.
3. Create `tui/src/main.rs` and `tui/src/runner.rs` (keep it small):
   - clap flags: `--mock` (use `soundlane_core::mock::spawn()`, otherwise `soundlane_core::spawn()`),
     `--name <NAME>` (default from `USERNAME` or `USER`, else `"me"`), `--stun [URL]` (optional value, default
     `soundlane_core::DEFAULT_STUN`, same behaviour as `cli/src/main.rs`), `--version` showing `soundlane_core::VERSION`.
   - Terminal: use `ratatui::init()` and `ratatui::restore()` (they also install a panic hook). Restore on every exit path.
   - Loop: poll input with a ~50 ms timeout, handle only `KeyEventKind::Press`, drain `core.try_recv()` each iteration,
     redraw. For now draw one centred bordered block titled ` soundlane ` showing the version, the text
     `[Q] quit`, and the last core event as `{:?}`.
   - `q` or `Ctrl+C` sends `Command::Quit` and exits when `Event::Ended` arrives (or after 2 s, whichever comes first).
   - On start in `--mock` mode send `Command::ListApps` once so there is a visible event.
4. `.github/workflows/build.yml` — **additive changes only; do not alter existing steps**. In the `build` job add,
   after the existing `Test` step:
   - `cargo fmt -p soundlane-tui -- --check`
   - `cargo clippy -p soundlane-tui --all-targets -- -D warnings`
   after the existing release build step:
   - `cargo build --release -p soundlane-tui`
   - copy `target/release/soundlane-tui.exe` to `soundlane-tui-windows-x64.exe` and upload it with `actions/upload-artifact@v4`
     (artifact name `soundlane-tui-windows-x64.exe`)
   - upload `Cargo.lock` as an artifact named `Cargo.lock` (we have no local Rust, so CI-resolved lock changes come from here).
5. Cargo.lock: after the first CI run, `gh run download <run-id> -n Cargo.lock`, copy it over the repo's `Cargo.lock`,
   commit `tui: update Cargo.lock`, push, and confirm CI is green again. Do not hand-edit `Cargo.lock`.
6. Add `tui/README.md` (5 lines: what it is, `soundlane-tui --mock`, link to `PLAN.md`).

## Do not
Touch `core/`, `cli/`, or any existing CI step. Add other dependencies. Add screens (that is phase 01).

## Done when
Draft PR exists, CI is green (tests, fmt, clippy, both release builds), the `soundlane-tui-windows-x64.exe` artifact exists,
`Cargo.lock` is committed. Report: PR number, run URL, and the exact ratatui version you used.
