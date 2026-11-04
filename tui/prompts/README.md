# Running a prompt with Beam (Cline Desktop)

1. Open the **repo root** as the Cline workspace (so `.clinerules/` is picked up).
2. Start a **new task** in Cline for each phase (fresh context). Start in **Plan** mode, paste the prompt,
   let Beam state its plan, then switch to **Act**.
3. Paste the prompt file's contents, or just say: `Do tui/prompts/NN-name.md exactly.`
4. When Beam reports done, bring back to the planner (Claude): the PR number, CI status, and
   `gh pr diff <n>` output (or attach it). For layout phases also the `tui-screens.txt` artifact.
5. Merge the phase PR into `tui/plan` (not `main`) only after the planner approves. Then start the next phase from an up-to-date `tui/plan`.
   `main` is touched once, at the very end, by one PR `tui/plan` -> `main`.

If Beam gets stuck in a CI-fix loop (same error 3 times), stop it and paste the failing log to the planner.
