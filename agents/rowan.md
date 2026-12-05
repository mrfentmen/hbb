# Rowan — 60 tasks

Owner: Rowan. Branch prefix: `agent/rowan/`.
Read [`RULES.md`](../RULES.md), [`ASSIGNMENTS.md`](ASSIGNMENTS.md), [`SPEC.md`](../SPEC.md),
and [`research/option-b/week-one.md`](../research/option-b/week-one.md) first.

Owned paths: `crates/hermes-cli/**`, `crates/hermes-tui/**` (TUI only after M1),
`crates/hermes-agent/src/prompt*`, `context*`, `compression*`.

No agent loop or tool code. No TUI in week one. No fake command output. No
Python passthrough in production.

Tasks 31–60 are the prompt/context lane.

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

## R5 — Prompt slots (31–36)

Branch: `agent/rowan/r5-prompt-slots`

- [ ] 31. Define `PromptInput` and the ordered prompt slot list.
- [ ] 32. Implement the base system prompt in upstream order.
- [ ] 33. Load `SOUL.md` with the documented precedence.
- [ ] 34. Load `MEMORY.md` and `USER.md` with size caps.
- [ ] 35. Load `AGENTS.md` and `.hermes.md` with the correct scope.
- [ ] 36. Implement nested project discovery and stop rules.

Acceptance: prompt snapshot matches the oracle for a fixed home fixture.

## R6 — Prompt safety (37–42)

Branch: `agent/rowan/r6-prompt-safety`

- [ ] 37. Cap every file read; report truncation.
- [ ] 38. Skip binary files and invalid UTF-8 safely.
- [ ] 39. Filter secret-looking lines from prompt logs.
- [ ] 40. Handle missing files without failing the turn.
- [ ] 41. Preserve file order and stable slot boundaries.
- [ ] 42. Add tests for missing, oversized, binary, and secret files.

Acceptance: no unbounded read; no secret in prompt output.

## R7 — Tools and history (43–48)

Branch: `agent/rowan/r7-context`

- [ ] 43. Inject real tool schemas from the registry.
- [ ] 44. Inject toolset descriptions from the real distribution.
- [ ] 45. Add skills/memory injection only when the oracle includes it.
- [ ] 46. Assemble conversation history with correct roles.
- [ ] 47. Preserve tool-call/tool-result pairing.
- [ ] 48. Build a deterministic system-prompt snapshot for tests.

Acceptance: the loop receives a complete, ordered context; no orphan tool result.

## R8 — Budget and truncation (49–54)

Branch: `agent/rowan/r8-budget`

- [ ] 49. Implement a real token counter for the selected model.
- [ ] 50. Enforce the context budget before the provider call.
- [ ] 51. Implement deterministic truncation from the oldest eligible messages.
- [ ] 52. Report what was truncated and why.
- [ ] 53. Research the upstream compression contract; do not fake it.
- [ ] 54. Add a compression feature flag that is off until the real port lands.

Acceptance: no over-budget request; truncation is visible and reproducible.

## R9 — Prompt tests and evidence (55–60)

Branch: `agent/rowan/r9-prompt-tests`

- [ ] 55. Add prompt unit tests for every slot.
- [ ] 56. Add oversized-file and nested-AGENTS tests.
- [ ] 57. Add redaction tests for prompt and debug output.
- [ ] 58. Compare the Rust prompt to the Python oracle for the same fixture.
- [ ] 59. Research prompt caching behavior; record, do not implement blind.
- [ ] 60. Publish prompt/context evidence and known gaps.

Acceptance: oracle comparison passes or the diff is documented.
