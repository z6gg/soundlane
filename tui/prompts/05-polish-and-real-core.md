# Phase 05: polish, real core by default, README, release

Read `CLAUDE.md` and `tui/PLAN.md` first. Branch `tui/05-polish` FROM an up-to-date `tui/plan`; draft PR with `--base tui/plan`.

## Do
1. Real core is the default (`soundlane_core::spawn()`); `--mock` stays for demos. Show a clear `MOCK` badge in the header when mock is active.
2. Robustness: handle terminal resize (redraw, no panic at tiny sizes: render a "terminal too small (min 60x16)" message instead),
   core channel closing unexpectedly (show Ended with reason "core stopped"), `Event::Error` outside any flow (toast, never exit),
   `Event::Info` lines from the core shown in a small scrollback accessible with `l` ("log" overlay, last 200 lines).
3. First-run hints: HostSetup shows a hint for the platform (Windows: process name like `spotify.exe` or PID; Linux: app name;
   other: device index). If `Event::Apps` is empty, say "nothing is playing audio right now".
4. Quit path: from any screen `Ctrl+C` always ends the program within 2 s, even if the core never answers (hard exit after timeout, terminal restored).
5. Accessibility: every status that uses colour also has a text/symbol (no colour-only meaning). Theme works with `NO_COLOR` set
   (check the env var and fall back to modifiers only).
6. `tui/README.md`: what it is, install (download from the repo's `latest` release), usage for host and guest (with the invite/answer
   flow in 6 numbered steps), key bindings table, `--stun` guidance for other networks, troubleshooting (paste on Windows, antivirus/firewall).
7. Release (takes effect only after the final `tui/plan` -> `main` merge; just verify the workflow logic, do not trigger it): confirm the rolling `latest` release will contain both `soundlane-windows-x64.exe` and `soundlane-tui-windows-x64.exe`
   (the existing release job uploads `dist/*`). Adjust only the release notes wording if needed ("CLI and TUI").
8. Final `--dump-screens` review pass: fix any truncation or misalignment visible in the dump.

## Done when
CI green; README complete; dump clean. Report PR number. Then the user does a real two-machine test (host + guest, different networks
with `--stun`) and brings the findings to the planner for a bugfix round.
