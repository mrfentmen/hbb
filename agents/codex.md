# Codex — 30 tasks

Owner: Codex. Branch prefix: `agent/codex/`.
Read [`RULES.md`](../RULES.md), [`ASSIGNMENTS.md`](ASSIGNMENTS.md), [`SPEC.md`](../SPEC.md),
and [`research/option-b/week-one.md`](../research/option-b/week-one.md) first.

Owned paths: `crates/hermes-agent/src/loop*`, `turn*`, `event*`, `approval*`,
`dispatch*`, and the loop tests.

No provider transport, prompt builder, tool implementation, or CLI code. The
loop consumes their contracts.

## C0 — Turn state and events (1–6)

Branch: `agent/codex/c0-events`

- [ ] 1. Define `TurnState` with prompt, messages, budget, and outcome.
- [ ] 2. Define `AgentEvent` for message, reasoning, tool, usage, status, error.
- [ ] 3. Build an event channel that never blocks the provider stream.
- [ ] 4. Accept a prompt and create a turn id.
- [ ] 5. Call the prompt/context contract before the provider.
- [ ] 6. Add event contract tests.

Acceptance: every event has a stable type and payload; no frontend types.

## C1 — Provider turn (7–12)

Branch: `agent/codex/c1-turn`

- [ ] 7. Call the provider with the assembled context.
- [ ] 8. Stream text and reasoning deltas as events.
- [ ] 9. Handle `message.complete` and final text.
- [ ] 10. Parse tool calls from the provider response.
- [ ] 11. Dispatch one tool call through the registry.
- [ ] 12. Append the tool result and continue the turn.

Acceptance: one prompt with one tool call completes end to end.

## C2 — Loop limits (13–18)

Branch: `agent/codex/c2-limits`

- [ ] 13. Enforce a maximum turn count.
- [ ] 14. Enforce a maximum tool-call count.
- [ ] 15. Enforce a token budget.
- [ ] 16. Enforce a wall-clock timeout.
- [ ] 17. Stop on repeated identical tool calls.
- [ ] 18. Return a typed budget error, not a fake final answer.

Acceptance: no infinite loop; every limit has a test.

## C3 — Interrupt and approval (19–24)

Branch: `agent/codex/c3-safety`

- [ ] 19. Handle interrupt: cancel the HTTP stream and running tool.
- [ ] 20. Mark an ambiguous turn unknown; never silently resend.
- [ ] 21. Create an approval request with redacted args and risk.
- [ ] 22. Default to deny on timeout, EOF, empty input, and dismissal.
- [ ] 23. Handle allow-once, allow-session, allow-always, and deny.
- [ ] 24. Handle approval cancellation and request-cancel events.

Acceptance: denial stops the tool; interrupt restores a usable state.

## C4 — Persistence and evidence (25–30)

Branch: `agent/codex/c4-integration`

- [ ] 25. Save user, assistant, tool-call, and tool-result messages.
- [ ] 26. Save usage and final turn status.
- [ ] 27. Add loop tests with a provider double and temp tool sandbox.
- [ ] 28. Add interrupt, approval, and budget tests.
- [ ] 29. Run one real provider + real terminal tool integration.
- [ ] 30. Publish loop evidence with exact commands and known gaps.

Acceptance: session transcript matches the turn; no mock in production.
