# Vibe — 30 tasks

Owner: Vibe. Branch prefix: `agent/vibe/`.
Read [`RULES.md`](../RULES.md), [`ASSIGNMENTS.md`](ASSIGNMENTS.md), [`SPEC.md`](../SPEC.md),
and [`research/option-b/week-one.md`](../research/option-b/week-one.md) first.

Owned paths: `crates/hermes-batch/**`, `crates/hermes-platforms/**`.

Week one is idle unless batch helpers are needed. Do not start messaging before
the gateway contract is frozen. No fake platform adapter.

## V0 — Batch (1–6)

Branch: `agent/vibe/v0-batch`

- [ ] 1. Freeze the batch runner contract from upstream.
- [ ] 2. Implement batch input parsing and job ids.
- [ ] 3. Implement trajectory capture with redaction.
- [ ] 4. Implement checkpoint and resume.
- [ ] 5. Add batch tests for success, failure, and resume.
- [ ] 6. Save batch fixtures and exact commands.

Acceptance: a batch runs, resumes, and produces redacted trajectories.

## V1 — Platform contract (7–12)

Branch: `agent/vibe/v1-platform-contract`

- [ ] 7. Freeze the platform adapter trait: send, receive, edit, delete, media.
- [ ] 8. Implement the adapter base and registry.
- [ ] 9. Implement auth/credential loading from config.
- [ ] 10. Implement message conversion for text and replies.
- [ ] 11. Implement media upload/download boundaries.
- [ ] 12. Define typed platform errors and rate-limit handling.

Acceptance: the gateway can load one adapter without provider-specific types.

## V2 — Adapters (13–20)

Branch: `agent/vibe/v2-adapters`

- [ ] 13. Implement Telegram adapter against the real Bot API.
- [ ] 14. Implement Discord adapter against the real API.
- [ ] 15. Implement Slack adapter against the real API.
- [ ] 16. Implement WhatsApp adapter against the real API.
- [ ] 17. Implement Signal adapter against the real bridge.
- [ ] 18. Implement Matrix adapter against the real homeserver.
- [ ] 19. Implement per-adapter rate limits and backoff.
- [ ] 20. Add adapter unit and fixture tests.

Acceptance: each adapter compiles and has a real auth path; no fake sends.

## V3 — Delivery (21–26)

Branch: `agent/vibe/v3-delivery`

- [ ] 21. Run one live Telegram message round trip.
- [ ] 22. Run one live Discord message round trip.
- [ ] 23. Run one live Slack message round trip.
- [ ] 24. Implement delivery retries and dead-letter handling.
- [ ] 25. Implement webhook signature verification.
- [ ] 26. Save redacted platform fixtures for every adapter.

Acceptance: one live platform is proven; others are explicitly blocked, not passed.

## V4 — Evidence and release (27–30)

Branch: `agent/vibe/v4-evidence`

- [ ] 27. Add secret-redaction tests for platform logs.
- [ ] 28. Add platform packaging and service documentation.
- [ ] 29. Add observability: delivery counts, errors, latency, no payloads.
- [ ] 30. Publish the M5 platform report with live/blocked/fail per adapter.

Acceptance: every adapter status is evidence-backed; no “supported” claim without a live test.
