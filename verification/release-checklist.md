# Release checklist — gateway, cron, ACP

Date: 2026-12-05. Lane: Hermes (verification only). Branch:
`agent/hermes/h9-release-docs`. Task: hermes.md #96.

Scope: pre-release checks for the three Hermes-owned surfaces
(`hermes-gateway`, `hermes-cron`, `hermes-acp`). This checklist is the
written contract for what a release run must show; nothing here has been
executed (agent execution disabled, RULES §0.1). Every `[ ]` below is a
check a release owner runs and records, or marks blocked with the reason.

## Common (all three surfaces)

- [ ] Gate green on the release commit: `cargo fmt --check`,
  `cargo clippy --all-targets -- -D warnings`, `cargo test` (CI or Buffy;
  record run URL or raw output).
- [ ] Gates via xtask clean: `cargo run -q -p xtask -- docs`,
  `cargo run -q -p xtask -- scan-secrets`, `cargo run -q -p xtask -- scan-no-mock`.
- [ ] `CHANGELOG.md` has an entry per shipped surface (task #95's
  per-surface entries are prerequisites).
- [ ] Evidence docs current: `verification/gateway-contract.md`,
  `verification/cron-contract.md`, `verification/acp-contract.md`,
  `verification/compatibility-notes.md` — each names its pin and date; a
  doc older than the release pin is refreshed or the gap is recorded.
- [ ] State parity percentage in the release notes comes from the ledger
  with the exact pin and date (RULES §11). Surfaces without merged
  production modules are listed as gaps, never "1:1".

## Gateway

- [ ] Contract verdicts in `verification/gateway-contract.md`: no
  message family still `BLOCKED` unless the gap is restated in the
  release notes.
- [ ] Live attach: one real client (desktop or TUI) attaches, opens a
  session, streams one prompt, and disconnects; command + redacted output
  recorded (tasks #51–#60 acceptance).
- [ ] Malformed-frame, oversized-frame, slow-consumer, and reconnect
  tests pass (recorded run, not claimed).
- [ ] Auth failure and replay tests pass (#85); max-frame/max-payload
  numbers recorded (#84, #86, #90).
- [ ] No secret leakage in gateway logs (#81 audit recorded).

## Cron

- [ ] Contract verdicts in `verification/cron-contract.md`: schema and
  schedule syntax frozen; DST/leap-day/timezone fixtures show
  upstream-cited expected values (#67, #68).
- [ ] Real local job fires on a short schedule (#69) — recorded command
  and output, or named blocker if the runtime is absent.
- [ ] Scheduling jitter measured and recorded (#87); run-history
  persistence shows status + duration with no payload leakage (#82, #65).

## ACP

- [ ] Method surface matches `verification/acp-contract.md` (frozen from
  pin `a6d60ed`, `agent-client-protocol==0.9.0`); any SDK bump re-verifies
  the permission option ids and capability structs per
  `verification/compatibility-notes.md`.
- [ ] History replay before `session/load` response is in-call, never
  scheduled (compatibility requirement, upstream
  `acp_adapter/server.py:634-651`).
- [ ] Real-client fixture test and permission-denied test pass (#78, #79);
  session-open latency recorded (#88).
- [ ] No prompt or credential leakage in ACP logs (#83 audit recorded).
