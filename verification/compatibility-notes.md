# Compatibility notes — clients and adapters

> Superseded for wave two by
> [`compatibility-notes-wave2.md`](compatibility-notes-wave2.md). Kept for the
> original client surface and the 2026-12-05 pin; do not add rows here.

Date: 2026-12-05. Lane: Hermes (verification only). Branch:
`agent/hermes/h9-release-docs`. Task: hermes.md #94.

Sources: upstream pin `a6d60ed` (`.upstream-pin/a6d60ed`, gitignored), plus
this repo's contract evidence (`verification/gateway-contract.md`,
`verification/cron-contract.md`, `verification/acp-contract.md`) — those
files are published by their own packages; where a file does not exist yet
at reading time, the note says so and cites the upstream source directly.

## ACP clients (Zed, Codex, Claude Code, OpenCode, Pi)

- `session/load` and `session/resume` must stream prior history via
  `session/update` notifications BEFORE the RPC response. Deferring the
  replay via `loop.call_soon` broke every spec-compliant client that
  measures notifications synchronously against the load response
  (upstream `acp_adapter/server.py:634-651`, #12285 follow-up). A Rust
  implementation must replay in-call, not scheduled.
- Agent capabilities advertised at `initialize`: `load_session: true`,
  `prompt_capabilities.image: true`, session `fork`/`list`/`resume`
  (`server.py:585-596`). Clients feature-detect on these; do not widen
  without a client-side check.
- Unknown methods: JSON-RPC `-32601` is the correct answer and clients
  treat it as "agent alive" for liveness probes (`ping`, `health`,
  `healthcheck` are probe methods, not ACP methods —
  `acp_adapter/entry.py:57-62`). Keep answering `-32601`; never close the
  connection on a probe.
- Permission options: ids are stable across the `allow_permanent`
  variants; `deny` is the default outcome, and a gate that re-asks every
  time collapses to the two-option list (`acp_adapter/permissions.py:12-44`,
  #81887). Option ids are part of the client-visible contract.
- Fork failure is signaled as `ForkSessionResponse(session_id: "")`, not a
  JSON-RPC error (`server.py:721-723`). Clients must handle the empty id.
- Unknown `session/load` id returns `null` result (logged, not an error —
  `server.py:682-684`), while unknown `session/resume` falls back to a
  brand-new session (`server.py:691-696`). Different failure modes; a
  client resuming a pruned session gets a fresh one, not an error.

## Gateway clients (desktop, TUI, platform adapters)

- Contract freeze pending in `verification/gateway-contract.md` (package
  H4). Until it lands, the compatibility rule is: clients pin
  `protocolVersion` at handshake and must tolerate unknown message types
  with a typed error rather than disconnecting (hermes.md #45/#49
  requirements). No upstream client code is cited yet — TBD at package
  merge.
- Platform adapters (qqbot and friends) already live in
  `crates/hermes-gateway` on main; they are parity-ported, not part of the
  new server contract (see `crates/hermes-gateway/src/qqbot/` and the
  `tests/parity_qqbot*.rs` suite).

## Cron

- Internal scheduler surface only; no external clients. Compatibility
  limited to the on-disk job schema and run-history format — frozen in
  `verification/cron-contract.md` (package H6) once merged; schema is the
  contract, schedule syntax must round-trip.

## Upstream pin

- Pin `a6d60ed`; `agent-client-protocol==0.9.0` (`pyproject.toml:468`).
  A client SDK bump that changes the schema (e.g. permission option kinds,
  capability structs) invalidates the option-id and capability notes above;
  re-verify against the new pin before release.
