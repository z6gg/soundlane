## Summary

<!-- Briefly describe what this PR changes and why. -->

## Changes

- 

## Verification

- [ ] `cargo test --workspace -- --test-threads=1` passes
- [ ] `cargo clippy --workspace --all-targets --no-deps -- -D warnings` passes
- [ ] `cargo fmt -p soundlane-gui -- --check` passes (if `gui/` changed)
- [ ] Frontends (`gui/`, `cli/`) remain free of networking/audio dependencies (communicate only via `soundlane-core`)
- [ ] Updated `CHANGELOG.md` under `[Unreleased]` (for notable user-facing changes)
