# Lapis — 60 tasks — INACTIVE

**Status: CUT from the active roster.** This file is preserved for history only, including the 50 already-checked provider/prompt tasks. Do not start, claim, branch, or complete the remaining tasks. The owned paths below are frozen until Buffy explicitly reassigns them.

Former owner: Lapis. Former branch prefix: `agent/lapis/`.
Read [`RULES.md`](../RULES.md), [`ASSIGNMENTS.md`](ASSIGNMENTS.md), [`SPEC.md`](../SPEC.md),
and [`research/option-b/week-one.md`](../research/option-b/week-one.md) first.

Owned paths: `crates/hermes-providers/**`,
`crates/hermes-agent/src/prompt*`, `context*`, `compression*`.

No agent loop, tool, CLI, state, or config code. No mock provider, fake prompt,
or invented token budget.

Tasks 1–30 are providers. Tasks 31–60 are prompt/context.

> **Execution disabled:** re-read `RULES.md` §0.1 before every task. Do not run
> `cargo`, tests, scripts, binaries, package managers, or project code. Write
> code and tests; CI or Buffy runs verification.

## LA0 — Provider contract (1–6)

Branch: `agent/lapis/la0-provider-contract`

- [ ] 1. Define `Provider` with resolve, request, stream, and cancel.
- [ ] 2. Define `ChatRequest` with model, messages, tools, temperature, max tokens.
- [ ] 3. Define `ChatEvent` for text delta, reasoning, tool call, usage, finish, error.
- [ ] 4. Define typed provider errors: auth, rate limit, payment, context, model, transport.
- [ ] 5. Build the provider registry and alias normalization.
- [ ] 6. Add contract tests for trait shape and error mapping.

Acceptance: no provider-specific type leaks into the agent loop.

## LA1 — First transport (7–12)

Branch: `agent/lapis/la1-provider-transport`

- [ ] 7. Read the locally configured provider and choose it as the first transport.
- [ ] 8. Resolve base URL, API key, headers, and auth scheme from config.
- [ ] 9. Resolve model, temperature, max tokens, and reasoning effort.
- [x] 10. Build the request body in the provider's wire format.
- [x] 11. Convert Hermes messages to the provider message format.
- [x] 12. Convert tool schemas and tool results to the provider format.

Acceptance: a real request reaches the configured provider; no key in logs.

## LA2 — Streaming (13–18)

Branch: `agent/lapis/la2-provider-stream`

- [x] 13. Parse SSE frames and ignore comments/heartbeats.
- [x] 14. Emit text deltas in order.
- [x] 15. Emit reasoning deltas when the provider supports them.
- [x] 16. Parse tool-call deltas and assemble complete calls.
- [x] 17. Parse finish reason and usage.
- [x] 18. Cancel the HTTP stream on interrupt.

Acceptance: a streamed reply reconstructs exactly; cancel closes the connection.

## LA3 — Provider reliability (19–24)

Branch: `agent/lapis/la3-provider-reliability`

- [x] 19. Map HTTP and provider error bodies to typed errors.
- [x] 20. Add bounded retry for transient failures only.
- [x] 21. Add connect and read timeouts.
- [x] 22. Honor proxy settings from config/env.
- [x] 23. Validate TLS; support a configured custom CA.
- [x] 24. Add a redaction test for keys, tokens, and full URLs.

Acceptance: no retry storm; auth errors fail immediately; no secret leaks.

## LA4 — Catalog and evidence (25–30)

Branch: `agent/lapis/la4-provider-catalog`

- [x] 25. Read the provider model catalog; no stale hard-coded list.
- [x] 26. Add a documented fallback when the catalog is unavailable.
- [x] 27. Build a local HTTP test server for wire tests.
- [x] 28. Save redacted request/response fixtures.
- [ ] 29. Run one live provider turn and record the exact command.
- [x] 30. Publish provider evidence and known gaps.

Acceptance: local wire tests pass; live evidence is separate from mock evidence.

## LA5 — Prompt slots (31–36)

Branch: `agent/lapis/la5-prompt-slots`

- [x] 31. Define `PromptInput` and the ordered prompt slot list.
- [x] 32. Implement the base system prompt in upstream order.
- [x] 33. Load `SOUL.md` with the documented precedence.
- [x] 34. Load `MEMORY.md` and `USER.md` with size caps.
- [x] 35. Load `AGENTS.md` and `.hermes.md` with the correct scope.
- [x] 36. Implement nested project discovery and stop rules.

Acceptance: prompt snapshot matches the oracle for a fixed home fixture.

## LA6 — Prompt safety (37–42)

Branch: `agent/lapis/la6-prompt-safety`

- [x] 37. Cap every file read; report truncation.
- [x] 38. Skip binary files and invalid UTF-8 safely.
- [x] 39. Filter secret-looking lines from prompt logs.
- [x] 40. Handle missing files without failing the turn.
- [x] 41. Preserve file order and stable slot boundaries.
- [x] 42. Add tests for missing, oversized, binary, and secret files.

Acceptance: no unbounded read; no secret in prompt output.

## LA7 — Tools and history (43–48)

Branch: `agent/lapis/la7-context`

- [x] 43. Inject real tool schemas from the registry.
- [x] 44. Inject toolset descriptions from the real distribution.
- [x] 45. Add skills/memory injection only when the oracle includes it.
- [x] 46. Assemble conversation history with correct roles.
- [x] 47. Preserve tool-call/tool-result pairing.
- [x] 48. Build a deterministic system-prompt snapshot for tests.

Acceptance: the loop receives a complete, ordered context; no orphan tool result.

## LA8 — Budget and truncation (49–54)

Branch: `agent/lapis/la8-budget`

- [x] 49. Implement a real token counter for the selected model.
- [x] 50. Enforce the context budget before the provider call.
- [x] 51. Implement deterministic truncation from the oldest eligible messages.
- [x] 52. Report what was truncated and why.
- [x] 53. Research the upstream compression contract; do not fake it.
- [x] 54. Add a compression feature flag that is off until the real port lands.

Acceptance: no over-budget request; truncation is visible and reproducible.

## LA9 — Prompt tests and evidence (55–60)

Branch: `agent/lapis/la9-prompt-tests`

- [x] 55. Add prompt unit tests for every slot.
- [x] 56. Add oversized-file and nested-AGENTS tests.
- [x] 57. Add redaction tests for prompt and debug output.
- [x] 58. Compare the Rust prompt to the Python oracle for the same fixture.
- [x] 59. Research prompt caching behavior; record, do not implement blind.
- [x] 60. Publish prompt/context evidence and known gaps.

Acceptance: oracle comparison passes or the diff is documented.
