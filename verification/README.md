# Verification evidence

Integrator-owned. One file per gate, written from real runs only.

| File | Gate |
|---|---|
| `merge-log.md` | PRs, gate results, merge order |
| `merge-queue.md` | open-PR audit, one-PR merge order, branch/worktree cleanup |
| `utils-alias-map.md` | `utils` package mapping, completed rows, next-module queue |
| `cache-cleanup.md` | cache sizes and cleanup status |
| `m1-status.md` | M1 status with pin, date, ledger percentage |
| `live-gateway.md` | real attach, handshake, methods, events, replay |
| `integration.md` | cross-crate chat path and dead-end audit |
| `security.md` | secret scan, redaction, write-path, approval audit |
| `performance.md` | startup, RSS, binary, render, session latency |
| `acceptance.md` | first-slice and command-matrix sign-off |
| `repo.md` | public readiness and settings audit |
| `decisions.md` | scope and interface decisions |

Rules:

- Record the exact command, machine, date, and raw result.
- Never paste a ticket, token, API key, `.env` value, or unredacted prompt.
- A missing measurement is `TBD`, never a pass.
- A failed gate blocks release until the cause is fixed.

## Execution limitation

Agents must not run project code ([`RULES.md`](../RULES.md) §0.1). An evidence
file written in an agent session records code, tests, and the command as
“deferred — agent execution disabled”; it never claims a check passed. CI or
Buffy supplies the executable result. Files that predate this rule are
historical and keep their original result.

## Full evidence index (refreshed 2026-12-06, `main` `3a8ca15`)

Every `verification/*.md` file, grouped by the lane block that produced it.
This list is the G4 fix: the gate table above is a summary, this is the index.

**Merge train and queue**

- `merge-log.md` — merged rows, wave records, blocked set, close rules.
- `merge-queue.md` — pre-merge audit table and one-PR order.
- `ci-flakes.md` — flake patterns, run ids, retry decisions.
- `docs-gate.md` — docs-gate behavior and broken-link history.
- `changelog-drafts.md` — per-surface changelog drafts (H9 95).
- `release-checklist.md` — gateway/cron/ACP release steps.
- `auto-merge-policy.md` — eligibility, blocklist, throttle, rollback (B11–B12).

**Buffy review matrices**

- `b2-clippy.md` — clippy wave at B2.
- `b9-review.md` — tasks 51–110 review + matrix index.
- `b10-review.md` — tasks 61–70.
- `b11-b14-review.md` — tasks 71–110.
- `b15-b19-review.md` — tasks 111–160.
- `b20-b24-review.md` — tasks 161–210.
- `b25-b29-review.md` — tasks 211–260.
- `b30-review.md` — tools upkeep 261–270 (gap G3).
- `b31-review.md` — verification upkeep 271–280 (gaps G4–G6).
- `b32-b35-review.md` — H/O/V/W rollups and archive 281–320 (gaps G7–G9).
- `b36-b40-review.md` — percent, blockers, enforcement, matrices, release 321–370.

**Hermes contracts and fixtures**

- `gateway-contract.md` — H4 handshake/session/stream/approval contract.
- `cron-contract.md` — H6 schema, next-fire, overlap, retry contract.
- `acp-contract.md` — H7 method surface.
- `acp-error-catalog.md` — ACP error codes.
- `acp-fixture-tests.md` — IDE client and permission-denied fixture halves.
- `acp-hardening.md` — ACP hardening 121–130.
- `acp-hardening-transcript-audit.md` — transcript audit for the same wave.
- `redaction-wave2.md` — wave-two redaction audit.
- `compatibility-notes.md` — original client/adapter notes (superseded).
- `compatibility-notes-wave2.md` — wave-two adapter versions and skew matrix.

**Hermes evidence waves**

- `h0-h1.md` — oracle harness and fixtures (H0/H1).
- `h2.md` — Rust versus oracle comparison (H2).
- `h8-gateway-log-audit.md` — gateway log leak audit.
- `h8-cron-log-audit.md` — cron log and run-history leak audit.
- `h8-acp-log-audit.md` — ACP prompt/credential leak audit.
- `h9-audit.md` — H9 secret + no-mock audit at `cda074f` (superseded).
- `h9-gates-rerun.md` — clean-clone gate rerun (97/98/100).
- `h11-cron-hardening.md` — cron hardening 111–120.
- `h14-rollup.md` — first Hermes rollup 141–150.
- `h15-gateway-probes.md` — gateway probes 151–160.
- `h18-ledger-audit.md` — ledger audit 181–190.
- `week-one.md` — H3 week-one live-evidence rollup.
- `known-gaps.md` — gap index and reconciliation.
- `status-matrix.md` — pass/blocked/fail per surface (H9 92).
- `live-one-shot.md` — one-shot turn command and blocker.
- `live-approval-turns.md` — approval deny/allow turns.
- `live-sessions.md` — disposable-DB session probe.
- `live-errors.md` — error mapping variants.
- `live-rerun-checklist.md` — ordered rerun steps.

**Milestone and decision records**

- `m0.md` — M0 exit record.
- `m1-status.md` — M1 status at the pinned tree.

## Index maintenance

Adding a `verification/*.md` file without a line here is a G4 recurrence. The
docs gate checks links, not this list; the review matrices check the list per
wave.
