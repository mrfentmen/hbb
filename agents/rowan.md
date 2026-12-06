# Rowan lane — 30 tasks — ADOPTED by Buffy

**Status: ACTIVE under Buffy.** Adopted 2026-12-06; the former Rowan lane is
closed and all 30 boxes below are Buffy-owned. Branch prefix: `agent/buffy/`.
The paths below are Buffy-owned from adoption; no other lane edits them.

Former owner: Rowan. Former branch prefix: `agent/rowan/`.
Read [`RULES.md`](../RULES.md), [`ASSIGNMENTS.md`](ASSIGNMENTS.md), [`SPEC.md`](../SPEC.md),
and [`research/option-b/week-one.md`](../research/option-b/week-one.md) first.

Owned paths: `crates/hermes-cli/**`, `crates/hermes-tui/**` (TUI only after M1).

No agent loop, prompt/context, or tool code. No TUI in week one. No fake command
output. No Python passthrough in production.

> **Execution disabled:** re-read `RULES.md` §0.1 before every task. Do not run
> `cargo`, tests, scripts, binaries, package managers, or project code. Write
> code and tests; CI or Buffy runs verification.

## R0 — Binary and shell (1–6)

Branch: `agent/rowan/r0-cli-shell`

- [ ] 1. Add `[[bin]] name = "hbb"` to `hermes-cli`; keep `hermes` as a later alias.
- [ ] 2. Implement `main` with typed error-to-exit-code mapping.
- [ ] 3. Build the clap root and global flags: `--profile`, `--help`, `--version`.
- [ ] 4. Implement `hbb --version` without opening config or state.
- [ ] 5. Implement `hbb doctor` as read-only checks.
- [ ] 6. Implement `hbb config path` from the real resolver.

Acceptance: the binary runs with no Python and no provider.

## R1 — Offline commands (7–12)

Branch: `agent/rowan/r1-offline`

- [ ] 7. Implement `hbb config show --masked`.
- [ ] 8. Implement `hbb config show --json` with the same mask.
- [ ] 9. Implement `hbb sessions list` from the real state store.
- [ ] 10. Implement `hbb sessions show <id>` with stable columns.
- [ ] 11. Implement help and no-argument behavior without hanging.
- [ ] 12. Implement non-TTY behavior: error or one-shot, never a stuck REPL.

Acceptance: offline commands work against a copied DB; secrets stay masked.

## R2 — One-shot and chat (13–18)

Branch: `agent/rowan/r2-chat`

- [ ] 13. Implement `hbb -z "<prompt>"` final-text-only output.
- [ ] 14. Implement `-z` error paths with non-zero exit codes.
- [ ] 15. Implement the line-oriented `chat` loop over the real runtime.
- [ ] 16. Implement Ctrl-C interrupt and second Ctrl-C exit.
- [ ] 17. Add history, bracketed paste, and Ctrl-D exit.
- [ ] 18. Add the approval prompt on stderr with deny default.

Acceptance: one real turn streams; denial stops the tool; terminal state unchanged.

## R3 — Output and exit codes (19–24)

Branch: `agent/rowan/r3-output`

- [ ] 19. Add an output facade for human, plain, and JSON modes.
- [ ] 20. Keep assistant text on stdout; prompt/status/tool/errors on stderr.
- [ ] 21. Render markdown, code, and diffs as ANSI on a TTY, plain otherwise.
- [ ] 22. Honor `NO_COLOR` and `TERM=dumb`.
- [ ] 23. Implement exit codes 0, 1, 2, 3, 75, and 130.
- [ ] 24. Make every error message actionable and free of secrets.

Acceptance: stdout is script-safe; exit codes match `SPEC.md` §14.3.

## R4 — Tests and evidence (25–30)

Branch: `agent/rowan/r4-cli-tests`

- [ ] 25. Add CLI tests for version, doctor, config, and sessions.
- [ ] 26. Add a PTY test proving no alternate-screen or raw-mode escape.
- [ ] 27. Add a PTY test for Ctrl-C during a turn.
- [ ] 28. Add a PTY test for approval deny and allow.
- [ ] 29. Update README commands to match the real binary.
- [ ] 30. Publish week-one CLI evidence with exact commands and output.

Acceptance: PTY suite passes; no command claims an unimplemented feature.
