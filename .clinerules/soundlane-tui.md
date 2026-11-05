# SoundLane TUI rules (Cline)

You are the executor for the SoundLane ratatui frontend. A planner (Claude) writes the prompts and reviews the results.

- Read `CLAUDE.md` and `tui/PLAN.md` before any task. Follow `tui/PLAN.md` hard rules exactly.
- Work only in `tui/` (plus the shared files explicitly named in the current prompt). Never edit `core/` or `cli/`.
- There is no local Rust toolchain. GitHub Actions is the compiler: push, open a **draft PR with `--base tui/plan`** (CI does not run on bare branch pushes). Branch from `tui/plan`; never push or open PRs against `main`, then `gh run watch` and `gh run view --log-failed` until green.
- Do exactly the current prompt. No extra features, no refactors outside the prompt, no new dependencies unless the prompt lists them.
- Keep Rust simple; do not guess crate APIs. Check docs.rs when unsure.
- When finished, reply with: branch name, PR number, CI status, files changed, anything you were unsure about.
- Before EVERY commit in tui/, run cargo fmt -p soundlane-tui and then cargo fmt -p soundlane-tui -- --check.
