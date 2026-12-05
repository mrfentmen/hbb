# Hermes but better

A native Rust terminal client for an existing [Hermes Agent](https://hermes-agent.nousresearch.com/) installation.

It ships two frontends over one shared gateway client:

- **CLI** (default): line-oriented, normal scrollback, stdin/stdout, line prompts.
- **TUI** (opt-in): full-screen transcript, composer, overlays, session tabs, and
  agent view. Built in Rust, no Node.js runtime.

```bash
hb                 # CLI
hb --tui           # TUI
hb --cli           # force CLI when config says TUI
HB_INTERFACE=tui hb
```

Both use the same session, tools, approvals, and protocol.

- Specification: [`SPEC.md`](SPEC.md)
- Engineering rules: [`RULES.md`](RULES.md)
- Planned file map: [`FILEMAP.md`](FILEMAP.md)
- Agent work orders: [`agents/README.md`](agents/README.md)
- Changelog: [`CHANGELOG.md`](CHANGELOG.md)
- Full plan: [`PLAN.md`](PLAN.md)
- 70-task backlog: [`TODO.md`](TODO.md)
- Harness survey: [`research/frontend/harness-survey.md`](research/frontend/harness-survey.md)
- Frontend gaps: [`research/frontend/gaps.md`](research/frontend/gaps.md)
- Verified client contract: [`research/cli-rewrite-requirements.md`](research/cli-rewrite-requirements.md)
- Captured CLI contracts: [`research/cli-help.txt`](research/cli-help.txt)

## What this is

`hb` replaces the Python terminal front-end, not the Python agent runtime. It
connects to the local Hermes gateway over `hermes-gateway-v1` (JSON-RPC /
WebSocket) and reuses sessions, models, tools, skills, approvals, and MCP
servers. The existing `hermes` binary stays installed and is used for gateway
attach and for any command `hb` has not ported yet.

## Status

Research and scaffold only. `hb doctor` and `hb config path` work; neither chat
interface is implemented. Build output is ignored and cleaned per
[`RULES.md`](RULES.md).

```bash
cargo run -p hb -- doctor
cargo run -p hb -- config path
```

## Non-goal

Rewriting the agent runtime (3.1M Python LOC, 9k tests, 60+ commands) in Rust.
That would be a multi-year parity project and would lose upstream updates.
