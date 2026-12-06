# Verification evidence

Integrator-owned. One file per gate, written from real runs only:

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
