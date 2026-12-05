# Hermes — 30 tasks

Owner: Hermes. Branch prefix: `agent/hermes/`.
Read [`RULES.md`](../RULES.md), [`ASSIGNMENTS.md`](ASSIGNMENTS.md), [`SPEC.md`](../SPEC.md),
and [`research/option-b/week-one.md`](../research/option-b/week-one.md) first.

Owned paths: `verification/**`, `crates/hermes-gateway/**`,
`crates/hermes-cron/**`, `crates/hermes-acp/**`.

No production code in the M1 lanes. Hermes runs the Python oracle and verifies
Rust behavior. Gateway/cron/ACP start after M1.

## H0 — Oracle harness (1–6)

Branch: `agent/hermes/h0-oracle`

- [x] 1. Build a repeatable oracle runner with the upstream pin and Python version.
- [x] 2. Run the upstream tests for the M1 modules and record pass/fail.
- [x] 3. Capture a prompt fixture for a fixed home and conversation.
- [x] 4. Capture a provider wire fixture from the oracle.
- [x] 5. Capture a tool input/output fixture from the oracle.
- [x] 6. Store fixtures under `verification/fixtures/` with provenance.

Acceptance: the oracle runs from one documented command; fixtures are reproducible.

## H1 — Fixture safety (7–8)

Branch: `agent/hermes/h1-fixtures`

- [x] 7. Redact API keys, tokens, cookies, paths, and user identifiers.
- [x] 8. Add a secret scan that fails on any fixture leak.

Acceptance: no secret in any fixture; the scan is part of CI.

## H2 — Rust vs oracle (9–12)

Branch: `agent/hermes/h2-compare`

- [ ] 9. Compare prompt snapshots and report the first diff.
- [ ] 10. Compare provider request/stream shapes and typed errors.
- [ ] 11. Compare tool inputs, outputs, and error text.
- [ ] 12. Compare CLI stdout, stderr, and exit codes for M1 commands.

Acceptance: diffs are reported, never patched away with test-only branches.

## H3 — Live evidence (13–18)

Branch: `agent/hermes/h3-live`

- [ ] 13. Run one live `hbb -z` turn; record command and redacted output.
- [ ] 14. Run one approval-denied turn; record the denial result.
- [ ] 15. Run one approval-allowed terminal turn; record the result.
- [ ] 16. Compare session persistence: create, list, resume, transcript.
- [ ] 17. Compare error mapping for auth, rate limit, timeout, and cancel.
- [ ] 18. Publish `verification/week-one.md` with pass/blocked/fail per test.

Acceptance: every claim has a command and raw output; blocked is not pass.

## H4 — Gateway server (19–24)

Branch: `agent/hermes/h4-gateway`

- [ ] 19. Freeze the `hermes-gateway-v1` server contract from the installed client.
- [ ] 20. Implement the gateway server handshake and capabilities.
- [ ] 21. Implement session create/resume/list/history.
- [ ] 22. Implement prompt submit, stream events, and interrupt.
- [ ] 23. Implement approvals, clarify, and server-request replies.
- [ ] 24. Add gateway tests with a real existing client.

Acceptance: an existing TUI/desktop client attaches and completes one turn.

## H5 — Cron and ACP (25–30)

Branch: `agent/hermes/h5-cron-acp`

- [ ] 25. Freeze the cron job schema and scheduling semantics.
- [ ] 26. Implement the scheduler and run history.
- [ ] 27. Add cron timing, timezone, overlap, and failure tests.
- [ ] 28. Freeze the ACP method surface from the installed adapter.
- [ ] 29. Implement the ACP server over the same runtime.
- [ ] 30. Add ACP session, prompt, tool, and permission tests.

Acceptance: cron fires a real job; ACP completes one IDE session.
