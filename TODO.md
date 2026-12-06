# Backlog — Option B

Status: `[x]` done, `[ ]` open. Ordered by active dependency.
Owner tags (active): `[buffy/B]`, `[opencode-1/O1]`,
`[opencode-2/O2]`, `[hermes/H]`, `[vibe-1/V]`, `[vibe-2/W]`. Every active open
task has exactly one active owner. Legacy labels in the tag legend are history;
no open milestone uses a retired owner. Active milestone target: 80 tasks.
Sections B–E and H plus J79 were reactivated when Buffy adopted the closed
Lyra, Rowan, and Lapis lanes; no milestone line is excluded. Granular active
12990-task work orders:
[`agents/TASK-INDEX.md`](agents/TASK-INDEX.md). Ownership map:
[`agents/ASSIGNMENTS.md`](agents/ASSIGNMENTS.md).
**Execution disabled:** every agent reads `RULES.md` in full at the start of
every task and does not run project code (RULES §0.1). CI or Buffy verifies.
Contract: [`SPEC.md`](SPEC.md). Week one:
[`research/option-b/week-one.md`](research/option-b/week-one.md).

## A. Base, retarget, and contracts (1–8)

- [x] 1. Record the Option B decision and reject the client-only scope. [buffy/B]
- [x] 2. Select the parity base and verify its MIT license. [buffy/B]
- [x] 3. Define the week-one vertical slice and non-goals. [buffy/B]
- [x] 4. Define non-overlapping agent lanes and branches. [buffy/B]
- [x] 5. Import the parity base at a pinned commit; preserve MIT/NOTICE. [buffy/B]
- [x] 6. Retarget the oracle from `5d59366` to local `a6d60ed`; regenerate the ledger. [buffy/B]
- [x] 7. Add `rust-toolchain.toml` and a macOS/Linux CI matrix. CI runs fmt, clippy `-D warnings`, and tests on macOS and Ubuntu. [buffy/B]
- [ ] 8. Freeze and merge the eight interfaces in `research/option-b/week-one.md`. Shapes frozen; compile-time drift tests remain blocked because the real types do not exist. [buffy/B]

## B. Foundation and config (9–16) — adopted by Buffy

- [ ] 9. Keep `hermes-constants`, `hermes-time`, `hermes-utils`, and `hermes-logging` green after retarget. [buffy/B]
- [ ] 10. Verify path, platform, and timezone behavior against the new pin. [buffy/B]
- [ ] 11. Create `hermes-config` with `HermesHome`, `Profile`, and `Config`. [buffy/B]
- [ ] 12. Implement `HERMES_HOME`, named profiles, and sticky `active_profile`. [buffy/B]
- [ ] 13. Parse `config.yaml` with unknown-key tolerance and masked display. [buffy/B]
- [ ] 14. Load `.env` and auth presence without logging values. [buffy/B]
- [ ] 15. Add a config write guard: backup, atomic replace, confirmation. [buffy/B]
- [ ] 16. Test precedence, missing profile, malformed YAML, and redaction. [buffy/B]

## C. State and sessions (17–24) — adopted by Buffy

- [ ] 17. Read the local schema version and required tables. [buffy/B]
- [ ] 18. Open the live DB read-only; refuse writes on a newer schema. [buffy/B]
- [ ] 19. Implement `sessions list` with id, title, model, updated time. [buffy/B]
- [ ] 20. Implement `sessions show <id>` and message decoding. [buffy/B]
- [ ] 21. Create a session on a disposable DB using the compatible schema. [buffy/B]
- [ ] 22. Append user/assistant/tool messages with correct roles and metadata. [buffy/B]
- [ ] 23. Resume by id and report usage/token counts. [buffy/B]
- [ ] 24. Add compatibility and corruption tests; no live DB writes in M1. [buffy/B]

## D. Providers (25–32) — adopted by Buffy

- [ ] 25. Define `Provider`, `ChatRequest`, `ChatEvent`, and typed errors. [buffy/B]
- [ ] 26. Implement the first real transport for the locally configured provider. [buffy/B]
- [ ] 27. Resolve base URL, key, model, headers, proxy, and TLS from config. [buffy/B]
- [ ] 28. Parse streaming text deltas, finish reason, and usage. [buffy/B]
- [ ] 29. Handle auth, rate limit, payment, context, and transport errors. [buffy/B]
- [ ] 30. Read the model catalog; no stale hard-coded list. [buffy/B]
- [ ] 31. Add timeout, cancellation, and bounded retry. [buffy/B]
- [ ] 32. Test against a local HTTP server; record live evidence separately. [buffy/B]

## E. Prompt and context (33–40) — adopted by Buffy

- [ ] 33. Build the system prompt in upstream slot order. [buffy/B]
- [ ] 34. Load `SOUL.md`, `MEMORY.md`, and `USER.md` with documented discovery. [buffy/B]
- [ ] 35. Load `AGENTS.md`/`.hermes.md` with the correct scope and precedence. [buffy/B]
- [ ] 36. Inject real tool schemas and toolset descriptions. [buffy/B]
- [ ] 37. Assemble conversation history with tool-call/result pairing. [buffy/B]
- [ ] 38. Implement deterministic truncation with a reported budget. [buffy/B]
- [ ] 39. Measure token counts; do not guess. [buffy/B]
- [ ] 40. Add prompt snapshot tests and secret-redaction tests. [buffy/B]

## F. Agent loop (41–48)

- [ ] 41. Implement the turn lifecycle and typed `AgentEvent` stream. [opencode-1/O1]
- [ ] 42. Integrate the real provider call and streamed text. [opencode-1/O1]
- [ ] 43. Parse one tool call and dispatch it through the registry. [opencode-2/O2]
- [ ] 44. Append the tool result and continue the turn. [opencode-2/O2]
- [ ] 45. Support sequential tool calls and a turn/tool budget. [opencode-2/O2]
- [ ] 46. Implement interrupt/cancel; mark ambiguous turns unknown. [opencode-2/O2]
- [ ] 47. Hand off approvals with deny as the default. [opencode-2/O2]
- [ ] 48. Add loop tests with a provider double and a temp tool sandbox. [vibe-1/V]

## G. Tools and toolsets (49–56)

- [ ] 49. Define the tool trait, JSON schema, and error model. [opencode-2/O2]
- [x] 50. Implement terminal argv execution with cwd, env, timeout, output cap. [opencode-1/O1]
- [x] 51. Implement read with binary detection, line range, and size cap. [opencode-1/O1]
- [x] 52. Implement atomic write and exact-match edit. [opencode-1/O1]
- [x] 53. Implement file name/content search with caps. [opencode-1/O1]
- [x] 54. Implement session-scoped todo with real persistence. [opencode-1/O1]
- [x] 55. Enforce path traversal, symlink, device, and secret-file guards. [opencode-1/O1]
- [x] 56. Test traversal, timeout, output cap, and approval metadata. [opencode-1/O1]

## H. CLI (57–64) — adopted by Buffy

- [ ] 57. Add the real `hbb` binary and thin dispatch. [buffy/B]
- [ ] 58. Implement `--version`, `doctor`, and `config path`. [buffy/B]
- [ ] 59. Implement `config show --masked` and `--json`. [buffy/B]
- [ ] 60. Implement `sessions list` and `sessions show`. [buffy/B]
- [ ] 61. Implement `-z` final-text-only output. [buffy/B]
- [ ] 62. Implement the line-oriented `chat` loop and interrupts. [buffy/B]
- [ ] 63. Implement stable exit codes and stdout/stderr separation. [buffy/B]
- [ ] 64. Add PTY tests for no alternate screen, clean stdout, approval. [buffy/B]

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

- [ ] 73. Port batch/trajectory helpers needed for fixtures. [vibe-1/V]
- [ ] 74. Freeze the `hermes-gateway-v1` server contract. [hermes/H]
- [ ] 75. Implement the gateway server for existing clients. [hermes/H]
- [ ] 76. Port cron scheduling and run history. [hermes/H]
- [ ] 77. Port the ACP server. [hermes/H]
- [ ] 78. Port one messaging platform with a live test. [vibe-1/V]
- [ ] 79. Build the opt-in TUI over the same runtime (after M1). [buffy/B]
- [x] 80. Decide Python plugin compatibility: sidecar, native ABI, or gap. Decision: gap through M4; opt-in sidecar at M5; native ABI rejected. [buffy/B] See [`research/option-b/plugin-compatibility.md`](research/option-b/plugin-compatibility.md).
