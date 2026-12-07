# Backlog — Option B

Status: `[x]` done, `[ ]` open. Ordered by active dependency.
Owner tags (active): `[buffy/B]`, `[opencode-1/O1]`,
`[opencode-2/O2]`, `[hermes/H]`, `[vibe-1/V]`, `[vibe-2/W]`. Every active open
task has exactly one active owner. Inactive tags `[lyra/L]`, `[rowan/R]`,
`[lapis/LA]`, and `[codex/C]` are preserved for history only. Active milestone
target: 39 tasks. Sections B–E and H plus J79 are CUT; those 41 milestone
lines are excluded from the active 100% target. Granular active 3570-task work
orders:
[`agents/TASK-INDEX.md`](agents/TASK-INDEX.md). Ownership map:
[`agents/ASSIGNMENTS.md`](agents/ASSIGNMENTS.md).
**Execution disabled:** every agent reads `RULES.md` in full at the start of
every task and does not run project code (RULES §0.1). CI or Buffy verifies.
Contract: [`SPEC.md`](SPEC.md). Week one:
[`research/option-b/week-one.md`](research/option-b/week-one.md).

## Production push order (2026-12-07 — overrides numeric order)

CUT sections B–E, H, and J79 stay excluded from the 39-task percentage, but
their runtime paths are required for a shippable binary. Buffy reassigns those
paths to active lanes before work starts. Work lowest-open first inside each
step; never batch a lane's PRs.

1. **Merge queue first.** Land every green `MERGEABLE` PR one at a time under
   [`verification/slow-merge-protocol.md`](verification/slow-merge-protocol.md).
   Red/conflicting PRs get rebased or a root-cause fix before merge.
2. **Runtime core (reassigned from CUT lanes).** `hermes-config`, state/session
   reads and writes, provider transport, prompt assembly, and the `hbb` binary.
   Owners: Hermes = providers/prompt, Vibe-2 = config/state, OpenCode-1 = CLI,
   OpenCode-2 = tool registry adapter.
3. **Agent loop.** Task 49 (tool trait/schema/error), then 41–48.
4. **Oracle evidence.** Tasks 65–72. Live-evidence items need a named execution
   owner and credentials; blocked stays blocked, never silently skipped.
5. **Later.** Tasks 73, 75, 78.

## A. Base, retarget, and contracts (1–8)

- [x] 1. Record the Option B decision and reject the client-only scope. [buffy/B]
- [x] 2. Select the parity base and verify its MIT license. [buffy/B]
- [x] 3. Define the week-one vertical slice and non-goals. [buffy/B]
- [x] 4. Define non-overlapping agent lanes and branches. [buffy/B]
- [x] 5. Import the parity base at a pinned commit; preserve MIT/NOTICE. [buffy/B]
- [x] 6. Retarget the oracle from `5d59366` to local `a6d60ed`; regenerate the ledger. [buffy/B]
- [x] 7. Add `rust-toolchain.toml` and a macOS/Linux CI matrix. CI runs fmt, clippy `-D warnings`, and tests on macOS and Ubuntu. [buffy/B]
- [ ] 8. Freeze and merge the eight interfaces in `research/option-b/week-one.md`. Shapes frozen; compile-time drift tests remain blocked because the real types do not exist. [buffy/B]

## B. Foundation and config (9–16) — CUT (inactive Lyra lane)

- [ ] 9. Keep `hermes-constants`, `hermes-time`, `hermes-utils`, and `hermes-logging` green after retarget. [lyra/L]
- [ ] 10. Verify path, platform, and timezone behavior against the new pin. [lyra/L]
- [ ] 11. Create `hermes-config` with `HermesHome`, `Profile`, and `Config`. [lyra/L]
- [ ] 12. Implement `HERMES_HOME`, named profiles, and sticky `active_profile`. [lyra/L]
- [ ] 13. Parse `config.yaml` with unknown-key tolerance and masked display. [lyra/L]
- [ ] 14. Load `.env` and auth presence without logging values. [lyra/L]
- [ ] 15. Add a config write guard: backup, atomic replace, confirmation. [lyra/L]
- [ ] 16. Test precedence, missing profile, malformed YAML, and redaction. [lyra/L]

## C. State and sessions (17–24) — CUT (inactive Lyra lane)

- [ ] 17. Read the local schema version and required tables. [lyra/L]
- [ ] 18. Open the live DB read-only; refuse writes on a newer schema. [lyra/L]
- [ ] 19. Implement `sessions list` with id, title, model, updated time. [lyra/L]
- [ ] 20. Implement `sessions show <id>` and message decoding. [lyra/L]
- [ ] 21. Create a session on a disposable DB using the compatible schema. [lyra/L]
- [ ] 22. Append user/assistant/tool messages with correct roles and metadata. [lyra/L]
- [ ] 23. Resume by id and report usage/token counts. [lyra/L]
- [ ] 24. Add compatibility and corruption tests; no live DB writes in M1. [lyra/L]

## D. Providers (25–32) — CUT (inactive Lapis lane)

- [ ] 25. Define `Provider`, `ChatRequest`, `ChatEvent`, and typed errors. [lapis/LA]
- [ ] 26. Implement the first real transport for the locally configured provider. [lapis/LA]
- [ ] 27. Resolve base URL, key, model, headers, proxy, and TLS from config. [lapis/LA]
- [ ] 28. Parse streaming text deltas, finish reason, and usage. [lapis/LA]
- [ ] 29. Handle auth, rate limit, payment, context, and transport errors. [lapis/LA]
- [ ] 30. Read the model catalog; no stale hard-coded list. [lapis/LA]
- [ ] 31. Add timeout, cancellation, and bounded retry. [lapis/LA]
- [ ] 32. Test against a local HTTP server; record live evidence separately. [lapis/LA]

## E. Prompt and context (33–40) — CUT (inactive Lapis lane)

- [ ] 33. Build the system prompt in upstream slot order. [lapis/LA]
- [ ] 34. Load `SOUL.md`, `MEMORY.md`, and `USER.md` with documented discovery. [lapis/LA]
- [ ] 35. Load `AGENTS.md`/`.hermes.md` with the correct scope and precedence. [lapis/LA]
- [ ] 36. Inject real tool schemas and toolset descriptions. [lapis/LA]
- [ ] 37. Assemble conversation history with tool-call/result pairing. [lapis/LA]
- [ ] 38. Implement deterministic truncation with a reported budget. [lapis/LA]
- [ ] 39. Measure token counts; do not guess. [lapis/LA]
- [ ] 40. Add prompt snapshot tests and secret-redaction tests. [lapis/LA]

## F. Agent loop (41–48)

- [ ] 41. Implement the turn lifecycle and typed `AgentEvent` stream. [codex/C]
- [ ] 42. Integrate the real provider call and streamed text. [codex/C]
- [ ] 43. Parse one tool call and dispatch it through the registry. [codex/C]
- [ ] 44. Append the tool result and continue the turn. [codex/C]
- [ ] 45. Support sequential tool calls and a turn/tool budget. [codex/C]
- [ ] 46. Implement interrupt/cancel; mark ambiguous turns unknown. [codex/C]
- [ ] 47. Hand off approvals with deny as the default. [codex/C]
- [ ] 48. Add loop tests with a provider double and a temp tool sandbox. [codex/C]

## G. Tools and toolsets (49–56)

- [ ] 49. Define the tool trait, JSON schema, and error model. [opencode-2/O2]
- [x] 50. Implement terminal argv execution with cwd, env, timeout, output cap. [opencode-1/O1]
- [x] 51. Implement read with binary detection, line range, and size cap. [opencode-1/O1]
- [x] 52. Implement atomic write and exact-match edit. [opencode-1/O1]
- [x] 53. Implement file name/content search with caps. [opencode-1/O1]
- [x] 54. Implement session-scoped todo with real persistence. [opencode-1/O1]
- [x] 55. Enforce path traversal, symlink, device, and secret-file guards. [opencode-1/O1]
- [x] 56. Test traversal, timeout, output cap, and approval metadata. [opencode-1/O1]

## H. CLI (57–64) — CUT (inactive Rowan lane)

- [ ] 57. Add the real `hbb` binary and thin dispatch. [rowan/R]
- [ ] 58. Implement `--version`, `doctor`, and `config path`. [rowan/R]
- [ ] 59. Implement `config show --masked` and `--json`. [rowan/R]
- [ ] 60. Implement `sessions list` and `sessions show`. [rowan/R]
- [ ] 61. Implement `-z` final-text-only output. [rowan/R]
- [ ] 62. Implement the line-oriented `chat` loop and interrupts. [rowan/R]
- [ ] 63. Implement stable exit codes and stdout/stderr separation. [rowan/R]
- [ ] 64. Add PTY tests for no alternate screen, clean stdout, approval. [rowan/R]

## I. Oracle and verification (65–72)

- [ ] 65. Extract upstream tests and fixtures for the M1 modules. [hermes/H]
- [ ] 66. Redact secrets from every fixture; scan before commit. [hermes/H]
- [ ] 67. Compare prompt snapshots: Rust vs Python oracle. [hermes/H]
- [ ] 68. Compare provider wire shapes and streaming events. [hermes/H]
- [ ] 69. Compare tool inputs, outputs, and error text. [hermes/H]
- [ ] 70. Record one live one-shot turn with command and redacted output. [hermes/H]
- [ ] 71. Record approval-denied and approval-allowed evidence. [hermes/H]
- [ ] 72. Publish `verification/week-one.md` with pass/blocked/fail. [hermes/H]

## J. After M1 (73–80)

- [ ] 73. Port batch/trajectory helpers needed for fixtures. [vibe/V]
- [x] 74. Freeze the `hermes-gateway-v1` server contract. [hermes/H] Evidence: `verification/gateway-contract.md` (PR #107).
- [ ] 75. Implement the gateway server for existing clients. [hermes/H] Server core merged (#160); client compatibility unverified.
- [x] 76. Port cron scheduling and run history. [hermes/H] Evidence: `crates/hermes-cron` (PR #138, #152).
- [x] 77. Port the ACP server. [hermes/H] Evidence: `crates/hermes-acp` (PR #145, #162).
- [ ] 78. Port one messaging platform with a live test. [vibe/V]
- [ ] 79. CUT (inactive Rowan lane). Former task: build the opt-in TUI over the same runtime. [rowan/R]
- [x] 80. Decide Python plugin compatibility: sidecar, native ABI, or gap. Decision: gap through M4; opt-in sidecar at M5; native ABI rejected. [buffy/B] See [`research/option-b/plugin-compatibility.md`](research/option-b/plugin-compatibility.md).
