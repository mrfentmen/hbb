# Lyra — 60 tasks

Owner: Lyra. Branch prefix: `agent/lyra/`.
Read [`RULES.md`](../RULES.md), [`ASSIGNMENTS.md`](ASSIGNMENTS.md), [`SPEC.md`](../SPEC.md),
and [`research/option-b/week-one.md`](../research/option-b/week-one.md) first.

Owned paths: `crates/hermes-constants/**`, `crates/hermes-time/**`,
`crates/hermes-utils/**`, `crates/hermes-logging/**`,
`crates/hermes-state/**`, `crates/hermes-config/**`,
`crates/hermes-providers/**`.

No prompt, loop, tool, or CLI code. No live-DB writes in M1.

Tasks 31–60 are the provider lane.

## L0 — Foundation retarget (1–6)

Branch: `agent/lyra/l0-foundation`

- [ ] 1. Re-certify `hermes-constants` against upstream `a6d60ed`.
- [ ] 2. Re-certify `hermes-time`; cover timezone and epoch edge cases.
- [ ] 3. Re-certify `hermes-utils`; keep atomic write and YAML behavior.
- [ ] 4. Re-certify `hermes-logging`; keep rotation and redaction behavior.
- [ ] 5. Run the four crates' oracle tests and record exact pass/fail.
- [ ] 6. Document every reopened or intentionally diverged row.

Acceptance: four crates green; no silent status promotion.

## L1 — Config and profile core (7–12)

Branch: `agent/lyra/l1-config-core`

- [ ] 7. Create `hermes-config` with `HermesHome`, `Profile`, and `Config`.
- [ ] 8. Resolve `HERMES_HOME`, default root, named profiles, and sticky `active_profile`.
- [ ] 9. Parse `config.yaml`; tolerate unknown keys and preserve them on write.
- [ ] 10. Apply defaults for the keys the runtime needs; do not invent schema.
- [ ] 11. Load `.env` and auth presence with correct precedence.
- [ ] 12. Implement masked display and secret redaction for every config path.

Acceptance: precedence matrix passes; no secret appears in debug output.

## L2 — Config writes (13–16)

Branch: `agent/lyra/l2-config-write`

- [ ] 13. Add timestamped backup before any config write.
- [ ] 14. Add atomic replace with fsync and mode preservation.
- [ ] 15. Require confirmation for destructive config changes.
- [ ] 16. Test malformed YAML, read-only files, interrupted writes, and rollback.

Acceptance: a failed write leaves the original file intact.

## L3 — State read and schema gate (17–22)

Branch: `agent/lyra/l3-state-read`

- [ ] 17. Read the local schema version and required table list.
- [ ] 18. Open the live DB read-only; refuse writable mode on a newer schema.
- [ ] 19. Validate required columns for sessions and messages.
- [ ] 20. Implement `sessions list` with id, title, model, updated time, count.
- [ ] 21. Implement `sessions show <id>` with message decoding.
- [ ] 22. Add corruption, missing-table, and newer-schema tests.

Acceptance: a copy of the local DB lists sessions without writes.

## L4 — Session writes on disposable DB (23–30)

Branch: `agent/lyra/l4-session-write`

- [ ] 23. Create a session on a disposable DB using the compatible schema.
- [ ] 24. Append user, assistant, and tool messages with correct roles.
- [ ] 25. Preserve tool calls, tool results, reasoning, and display metadata.
- [ ] 26. Resume by id and reconstruct the model conversation.
- [ ] 27. Record usage and token counts.
- [ ] 28. Implement FTS read/search for M1 session lookup.
- [ ] 29. Add a fixture DB and compatibility test; no live DB writes.
- [ ] 30. Record config/state integration evidence and exact commands.

Acceptance: create, append, list, resume passes on a disposable DB; live DB untouched.

## L5 — Provider contract (31–36)

Branch: `agent/lyra/l5-provider-contract`

- [ ] 31. Define `Provider` with resolve, request, stream, and cancel.
- [ ] 32. Define `ChatRequest` with model, messages, tools, temperature, max tokens.
- [ ] 33. Define `ChatEvent` for text delta, reasoning, tool call, usage, finish, error.
- [ ] 34. Define typed provider errors: auth, rate limit, payment, context, model, transport.
- [ ] 35. Build the provider registry and alias normalization.
- [ ] 36. Add contract tests for trait shape and error mapping.

Acceptance: no provider-specific type leaks into the agent loop.

## L6 — First transport (37–42)

Branch: `agent/lyra/l6-provider-transport`

- [ ] 37. Read the locally configured provider and choose it as the first transport.
- [ ] 38. Resolve base URL, API key, headers, and auth scheme from config.
- [ ] 39. Resolve model, temperature, max tokens, and reasoning effort.
- [ ] 40. Build the request body in the provider's wire format.
- [ ] 41. Convert Hermes messages to the provider message format.
- [ ] 42. Convert tool schemas and tool results to the provider format.

Acceptance: a real request reaches the configured provider; no key in logs.

## L7 — Streaming (43–48)

Branch: `agent/lyra/l7-provider-stream`

- [ ] 43. Parse SSE frames and ignore comments/heartbeats.
- [ ] 44. Emit text deltas in order.
- [ ] 45. Emit reasoning deltas when the provider supports them.
- [ ] 46. Parse tool-call deltas and assemble complete calls.
- [ ] 47. Parse finish reason and usage.
- [ ] 48. Cancel the HTTP stream on interrupt.

Acceptance: a streamed reply reconstructs exactly; cancel closes the connection.

## L8 — Provider reliability (49–54)

Branch: `agent/lyra/l8-provider-reliability`

- [ ] 49. Map HTTP and provider error bodies to typed errors.
- [ ] 50. Add bounded retry for transient failures only.
- [ ] 51. Add connect and read timeouts.
- [ ] 52. Honor proxy settings from config/env.
- [ ] 53. Validate TLS; support a configured custom CA.
- [ ] 54. Add a redaction test for keys, tokens, and full URLs.

Acceptance: no retry storm; auth errors fail immediately; no secret leaks.

## L9 — Catalog and evidence (55–60)

Branch: `agent/lyra/l9-provider-catalog`

- [ ] 55. Read the provider model catalog; no stale hard-coded list.
- [ ] 56. Add a documented fallback when the catalog is unavailable.
- [ ] 57. Build a local HTTP test server for wire tests.
- [ ] 58. Save redacted request/response fixtures.
- [ ] 59. Run one live provider turn and record the exact command.
- [ ] 60. Publish provider evidence and known gaps.

Acceptance: local wire tests pass; live evidence is separate from mock evidence.
