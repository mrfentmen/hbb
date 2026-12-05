# Muse-B — 30 tasks

Owner: Muse-B. Branch prefix: `agent/muse-b/`.
Read [`RULES.md`](../RULES.md), [`ASSIGNMENTS.md`](ASSIGNMENTS.md), [`SPEC.md`](../SPEC.md),
and [`research/option-b/week-one.md`](../research/option-b/week-one.md) first.

Owned paths: `crates/hermes-agent/src/prompt*`, `context*`, `compression*`.

No agent loop, tool execution, or provider transport code. No fake compression
summary.

## MB0 — Prompt slots (1–6)

Branch: `agent/muse-b/mb0-slots`

- [ ] 1. Define `PromptInput` and the ordered prompt slot list.
- [ ] 2. Implement the base system prompt in upstream order.
- [ ] 3. Load `SOUL.md` with the documented precedence.
- [ ] 4. Load `MEMORY.md` and `USER.md` with size caps.
- [ ] 5. Load `AGENTS.md` and `.hermes.md` with the correct scope.
- [ ] 6. Implement nested project discovery and stop rules.

Acceptance: prompt snapshot matches the oracle for a fixed home fixture.

## MB1 — Prompt safety (7–12)

Branch: `agent/muse-b/mb1-safety`

- [ ] 7. Cap every file read; report truncation.
- [ ] 8. Skip binary files and invalid UTF-8 safely.
- [ ] 9. Filter secret-looking lines from prompt logs.
- [ ] 10. Handle missing files without failing the turn.
- [ ] 11. Preserve file order and stable slot boundaries.
- [ ] 12. Add tests for missing, oversized, binary, and secret files.

Acceptance: no unbounded read; no secret in prompt output.

## MB2 — Tools and history (13–18)

Branch: `agent/muse-b/mb2-context`

- [ ] 13. Inject real tool schemas from the registry.
- [ ] 14. Inject toolset descriptions from the real distribution.
- [ ] 15. Add skills/memory injection only when the oracle includes it.
- [ ] 16. Assemble conversation history with correct roles.
- [ ] 17. Preserve tool-call/tool-result pairing.
- [ ] 18. Build a deterministic system-prompt snapshot for tests.

Acceptance: the loop receives a complete, ordered context; no orphan tool result.

## MB3 — Budget and truncation (19–24)

Branch: `agent/muse-b/mb3-budget`

- [ ] 19. Implement a real token counter for the selected model.
- [ ] 20. Enforce the context budget before the provider call.
- [ ] 21. Implement deterministic truncation from the oldest eligible messages.
- [ ] 22. Report what was truncated and why.
- [ ] 23. Research the upstream compression contract; do not fake it.
- [ ] 24. Add a compression feature flag that is off until the real port lands.

Acceptance: no over-budget request; truncation is visible and reproducible.

## MB4 — Tests and evidence (25–30)

Branch: `agent/muse-b/mb4-tests`

- [ ] 25. Add prompt unit tests for every slot.
- [ ] 26. Add oversized-file and nested-AGENTS tests.
- [ ] 27. Add redaction tests for prompt and debug output.
- [ ] 28. Compare the Rust prompt to the Python oracle for the same fixture.
- [ ] 29. Research prompt caching behavior; record, do not implement blind.
- [ ] 30. Publish prompt/context evidence and known gaps.

Acceptance: oracle comparison passes or the diff is documented.
