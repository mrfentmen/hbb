# Codex — 100 tasks

Owner: Codex. Branch prefix: `agent/codex/`.
Read [`RULES.md`](../RULES.md), [`ASSIGNMENTS.md`](ASSIGNMENTS.md), [`SPEC.md`](../SPEC.md),
and [`research/option-b/week-one.md`](../research/option-b/week-one.md) first.

Owned paths: `crates/hermes-agent/src/loop*`, `turn*`, `event*`, `approval*`,
`dispatch*`, and the loop tests.

## Independence rule

Every task below must compile against crates already on `main`:
`hermes-config`, `hermes-providers` (`Provider`, `ChatRequest`, `ChatEvent`),
`hermes-agent` prompt (`PromptInput`), `hermes-state`, and the existing
`hermes-tools` `ToolHandler`/`ToolRegistry`. Use test doubles only inside
`tests/` or `#[cfg(test)]`. Do not wait for another lane's unmerged branch.

No provider transport, prompt builder, tool implementation, or CLI code.

## C0 — Event contract depth (1–10)

- [ ] 1. Add a typed event id and monotonically increasing sequence per turn.
- [ ] 2. Add `message.delta` coalescing metadata without changing event order.
- [ ] 3. Add a `tool.call` event carrying call id, name, and redacted arguments.
- [ ] 4. Add a `tool.result` event carrying output size and truncation flag.
- [ ] 5. Add a `turn.start` and `turn.end` event pair.
- [ ] 6. Add a `turn.cancelled` event distinct from `error`.
- [ ] 7. Add a `retry` event with attempt, delay, and reason class.
- [ ] 8. Add a `usage` event validation test for missing and zero counts.
- [ ] 9. Add serde round-trip tests for every event variant.
- [ ] 10. Document the stable wire names in `event.rs` module docs.

## C1 — Turn lifecycle (11–20)

- [ ] 11. Implement `TurnState::new` with a generated id and running outcome.
- [ ] 12. Add a turn input struct carrying prompt, attachments, and budget.
- [ ] 13. Add a turn phase enum: queued, prompting, streaming, tools, done.
- [ ] 14. Reject a second active turn on the same session.
- [ ] 15. Add a turn registry keyed by `TurnId` with explicit remove.
- [ ] 16. Add turn state transitions with invalid-transition tests.
- [ ] 17. Add a terminal outcome for provider transport failure.
- [ ] 18. Add a terminal outcome for tool failure versus denial.
- [ ] 19. Add a snapshot method for diagnostics without secrets.
- [ ] 20. Add lifecycle tests for success, failure, cancel, and unknown.

## C2 — Provider turn (21–30)

- [ ] 21. Build a `ChatRequest` from prompt, history, and tool schemas.
- [ ] 22. Call `Provider::request` and map typed errors to `AgentEvent::Error`.
- [ ] 23. Consume `ChatEvent::TextDelta` and emit `message.delta`.
- [ ] 24. Consume `ChatEvent::ReasoningDelta` and emit `reasoning.delta`.
- [ ] 25. Consume `ChatEvent::Usage` and emit `usage`.
- [ ] 26. Consume finish reasons and emit `message.complete`.
- [ ] 27. Handle an empty stream as a typed error, never empty success.
- [ ] 28. Handle provider cancellation without emitting completion.
- [ ] 29. Add a test provider double that streams a scripted sequence.
- [ ] 30. Add a test for interleaved text and reasoning deltas.

## C3 — Tool dispatch (31–40)

- [ ] 31. Define a dispatch seam over the existing `ToolHandler` trait.
- [ ] 32. Parse one tool call from the provider response.
- [ ] 33. Validate arguments before dispatch and return a typed error.
- [ ] 34. Dispatch through `ToolRegistry` and capture `ToolResult`.
- [ ] 35. Append the tool result message with correct role and call id.
- [ ] 36. Continue the turn after a successful tool result.
- [ ] 37. Stop the turn after a denied tool call.
- [ ] 38. Stop the turn after a tool transport error.
- [ ] 39. Support multiple sequential tool calls with stable ordering.
- [ ] 40. Add dispatch tests with a temp-directory tool handler.

## C4 — Budgets and limits (41–50)

- [ ] 41. Enforce a maximum turn count with `TurnStopReason::TurnLimit`.
- [ ] 42. Enforce a maximum tool-call count with a typed stop reason.
- [ ] 43. Enforce a token budget from reported usage.
- [ ] 44. Enforce a wall-clock timeout without a busy wait.
- [ ] 45. Detect repeated identical tool calls and stop with a reason.
- [ ] 46. Return a typed budget error, never a fabricated final answer.
- [ ] 47. Add deterministic clock injection for timeout tests.
- [ ] 48. Add tests for each limit at the boundary and one past it.
- [ ] 49. Emit `status` before a budget stop.
- [ ] 50. Document precedence when several limits trip together.

## C5 — Approval contract (51–60)

- [ ] 51. Define `ApprovalRequest` with call id, tool, risk, and redacted args.
- [ ] 52. Define `ApprovalDecision`: allow-once, allow-session, allow-always, deny.
- [ ] 53. Default to deny on timeout.
- [ ] 54. Default to deny on EOF.
- [ ] 55. Default to deny on empty input.
- [ ] 56. Default to deny on dismissal.
- [ ] 57. Emit an approval-requested event with no secret values.
- [ ] 58. Emit an approval-resolved event with the chosen decision.
- [ ] 59. Add fail-closed tests for all five denial paths.
- [ ] 60. Add allow-once and allow-session state tests.

## C6 — Interrupt and cancel (61–70)

- [ ] 61. Add a cancellation token owned by the turn.
- [ ] 62. Cancel an in-flight provider request.
- [ ] 63. Cancel a running tool handler.
- [ ] 64. Mark an ambiguous turn `Unknown`; never silently resend.
- [ ] 65. Preserve partial assistant text with an interrupted outcome.
- [ ] 66. Emit `turn.cancelled` exactly once.
- [ ] 67. Reject a stale event from a cancelled turn.
- [ ] 68. Add a cancel-during-stream test.
- [ ] 69. Add a cancel-during-tool test.
- [ ] 70. Add a cancel-after-complete no-op test.

## C7 — Persistence (71–80)

- [ ] 71. Persist the user message before the provider call.
- [ ] 72. Persist assistant deltas as one final assistant message.
- [ ] 73. Persist tool-call and tool-result messages with call ids.
- [ ] 74. Persist usage and terminal outcome atomically.
- [ ] 75. Skip persistence for a turn that never started.
- [ ] 76. Add a persistence seam over the existing state crate.
- [ ] 77. Add a disposable-DB test for one complete turn.
- [ ] 78. Add a resume test that reconstructs turn history.
- [ ] 79. Refuse to persist into a newer schema.
- [ ] 80. Add a redaction test for persisted tool arguments.

## C8 — Test harness and hardening (81–90)

- [ ] 81. Add a scripted provider double with chunk boundaries.
- [ ] 82. Add a tool handler double that records calls.
- [ ] 83. Add a deterministic event collector for assertions.
- [ ] 84. Add a fuzz-style test for malformed provider chunks.
- [ ] 85. Add a test for duplicate tool-call ids.
- [ ] 86. Add a test for out-of-order tool results.
- [ ] 87. Add a test for a provider that returns no finish reason.
- [ ] 88. Add a test for a tool that panics; contain it.
- [ ] 89. Add a test for a dropped event receiver.
- [ ] 90. Run the loop suite serially and in parallel; record both.

## C9 — Evidence and docs (91–100)

- [ ] 91. Document the turn lifecycle with a state diagram.
- [ ] 92. Document the event wire contract and versioning rule.
- [ ] 93. Document approval defaults and risk levels.
- [ ] 94. Publish loop evidence with exact commands and results.
- [ ] 95. Record known gaps without marking them passed.
- [ ] 96. Add a no-`todo!()` audit note for loop modules.
- [ ] 97. Add a secret-redaction audit for event payloads.
- [ ] 98. Add a compatibility note for the CLI event consumer.
- [ ] 99. Add a changelog entry for the loop contract.
- [ ] 100. Re-run workspace fmt, clippy, and tests; record output.

Acceptance per task: its own test or documented evidence passes; no cross-lane
stub. Package acceptance: one prompt with one tool call completes end to end
against the existing provider and tool contracts.
