# Verification evidence

Integrator-owned. One file per gate, written from real runs only. The full set
is whatever `ls verification` shows; the table below is the map, not a promise
that every gate has landed.

| Files | Gate |
|---|---|
| `merge-log.md`, `merge-queue.md` | PRs, gate results, merge order, open-PR audit |
| `b9-review.md`, `b10-review.md` | Buffy static task matrices (1–60, 61–70) |
| `status-matrix.md`, `week-one.md`, `known-gaps.md` | Hermes pass/blocked/fail, week-one status, named gaps |
| `h0-h1.md`, `h2.md`, `m0.md`, `m1-status.md` | oracle harness, Rust-vs-oracle, M0/M1 milestones |
| `h8-gateway-log-audit.md`, `h8-cron-log-audit.md`, `h8-acp-log-audit.md` | secret-leakage audits per surface |
| `h9-audit.md`, `h9-gates-rerun.md`, `release-checklist.md` | H9 static audit, gate rerun record, release checklist |
| `wire-flake.md` | macOS wire-test flake evidence, controlled reproduction, CI guard |
| `acp-contract.md`, `cron-contract.md`, `gateway-contract.md` | frozen surface contracts |
| `acp-*.md`, `h11`–`h48` files | ACP hardening and Hermes probe waves 11–48 |
| `compatibility-notes.md`, `compatibility-notes-wave2.md`, `redaction-wave2.md` | client/adapter notes and wave-two audits |
| `live-*.md`, `run_gates.sh` | live evidence checklists and the one-command gate script |
| `b2-clippy.md`, `cache-cleanup.md`, `utils-alias-map.md` | build/clippy record, cache state, utils mapping |
| `oracle/`, `fixtures/`, `probes/` | oracle captures, redacted fixtures, probe outputs |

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
