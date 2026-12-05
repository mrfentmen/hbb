# Hermes but better

A native Rust terminal client for an existing [Hermes Agent](https://hermes-agent.nousresearch.com/) installation.

- Specification: [`SPEC.md`](SPEC.md)
- Engineering rules: [`RULES.md`](RULES.md)
- Agent work orders: [`agents/README.md`](agents/README.md)
- Changelog: [`CHANGELOG.md`](CHANGELOG.md)
- Full plan: [`PLAN.md`](PLAN.md)
- 50-task backlog: [`TODO.md`](TODO.md)
- Verified client contract: [`research/cli-rewrite-requirements.md`](research/cli-rewrite-requirements.md)
- Captured CLI contracts: [`research/cli-help.txt`](research/cli-help.txt)
- Research notes: [`research/notes.md`](research/notes.md)

## What this is

`hb` replaces the Python terminal front-end, not the Python agent runtime. It
connects to the local Hermes gateway over `hermes-gateway-v1` (JSON-RPC /
WebSocket) and reuses sessions, models, tools, skills, approvals, and MCP
servers. The existing `hermes` binary stays installed and is used for gateway
attach and for any command `hb` has not ported yet.

## Status

Research and scaffold only. `hb doctor` and `hb config path` work; chat is not implemented. Build output is ignored and cleaned per [`RULES.md`](RULES.md).

```bash
cargo run -p hb -- doctor
cargo run -p hb -- config path
```

## Non-goal

Rewriting the agent runtime (3.1M Python LOC, 9k tests, 60+ commands) in Rust.
That would be a multi-year parity project and would lose upstream updates.
