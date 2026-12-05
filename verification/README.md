# Verification evidence

Integrator-owned. One file per gate, written from real runs only:

| File | Gate |
|---|---|
| `merge-log.md` | PRs, gate results, merge order |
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
