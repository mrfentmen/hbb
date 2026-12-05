# Muse-A — 30 tasks

Owner: Muse-A. Branch prefix: `agent/muse-a/`.
Read [`RULES.md`](../RULES.md), [`ASSIGNMENTS.md`](ASSIGNMENTS.md), [`SPEC.md`](../SPEC.md),
and [`research/option-b/week-one.md`](../research/option-b/week-one.md) first.

Owned paths: `crates/hermes-providers/**`.

No Python SDK. No shelling out to `hermes`. Real HTTP in production; local
HTTP doubles only in tests.

## MA0 — Provider contract (1–6)

Branch: `agent/muse-a/ma0-contract`

- [ ] 1. Define `Provider` with resolve, request, stream, and cancel.
- [ ] 2. Define `ChatRequest` with model, messages, tools, temperature, max tokens.
- [ ] 3. Define `ChatEvent` for text delta, reasoning, tool call, usage, finish, error.
- [ ] 4. Define typed provider errors: auth, rate limit, payment, context, model, transport.
- [ ] 5. Build the provider registry and alias normalization.
- [ ] 6. Add contract tests for trait shape and error mapping.

Acceptance: no provider-specific type leaks into the agent loop.

## MA1 — First transport (7–12)

Branch: `agent/muse-a/ma1-transport`

- [ ] 7. Read the locally configured provider and choose it as the first transport.
- [ ] 8. Resolve base URL, API key, headers, and auth scheme from config.
- [ ] 9. Resolve model, temperature, max tokens, and reasoning effort.
- [ ] 10. Build the request body in the provider's wire format.
- [ ] 11. Convert Hermes messages to the provider message format.
- [ ] 12. Convert tool schemas and tool results to the provider format.

Acceptance: a real request reaches the configured provider; no key in logs.

## MA2 — Streaming (13–18)

Branch: `agent/muse-a/ma2-stream`

- [ ] 13. Parse SSE frames and ignore comments/heartbeats.
- [ ] 14. Emit text deltas in order.
- [ ] 15. Emit reasoning deltas when the provider supports them.
- [ ] 16. Parse tool-call deltas and assemble complete calls.
- [ ] 17. Parse finish reason and usage.
- [ ] 18. Cancel the HTTP stream on interrupt.

Acceptance: a streamed reply reconstructs exactly; cancel closes the connection.

## MA3 — Reliability (19–24)

Branch: `agent/muse-a/ma3-reliability`

- [ ] 19. Map HTTP and provider error bodies to typed errors.
- [ ] 20. Add bounded retry for transient failures only.
- [ ] 21. Add connect and read timeouts.
- [ ] 22. Honor proxy settings from config/env.
- [ ] 23. Validate TLS; support a configured custom CA.
- [ ] 24. Add a redaction test for keys, tokens, and full URLs.

Acceptance: no retry storm; auth errors fail immediately; no secret leaks.

## MA4 — Catalog and evidence (25–30)

Branch: `agent/muse-a/ma4-catalog`

- [ ] 25. Read the provider model catalog; no stale hard-coded list.
- [ ] 26. Add a documented fallback when the catalog is unavailable.
- [ ] 27. Build a local HTTP test server for wire tests.
- [ ] 28. Save redacted request/response fixtures.
- [ ] 29. Run one live provider turn and record the exact command.
- [ ] 30. Publish provider evidence and known gaps.

Acceptance: local wire tests pass; live evidence is separate from mock evidence.
