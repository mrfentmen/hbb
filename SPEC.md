# hbb — Product Specification

Status: scaffold and verified research complete. Chat is not implemented.
Date: 2026-12-05.
Repository: `mrfentmen/hbb`.

## 1. Product

`hbb` ("Hermes but better") is a native Rust terminal client for an existing
Hermes Agent installation. It replaces the Python terminal front-end, not the
agent runtime.

The installed `hermes` binary remains the source of truth for the agent,
gateway, providers, tools, skills, sessions, storage, messaging adapters, and
updates. `hbb` owns the terminal experience and the gateway client.

## 2. Goals

- Fast startup and a single native binary.
- Interactive terminal UI with streaming replies, tool progress, approvals,
  clarify prompts, session resume, and slash commands.
- One-shot mode for scripts: final text only, or `--format stream-json`.
- Native command surface for chat, sessions, models, config display, tools,
  skills, MCP, and cron where the gateway exposes the operation.
- Full compatibility with the `hermes-gateway-v1` protocol.
- No writes to Hermes `state.db`, `config.yaml`, or `.env` in v1.
- A clear passthrough to `hermes <command>` for everything not yet ported.

## 3. Non-goals

- Rewriting the Python agent runtime, tools, providers, prompt engine, memory,
  compression, or messaging adapters.
- Reimplementing gateway-owned session persistence.
- Replacing install, update, auth, OAuth, service management, or uninstall
  flows in v0.1.
- Supporting a Hermes version that does not advertise
  `hermes-gateway-v1`.
- Becoming a second source of truth for config schema or credentials.

## 4. Users and entry points

```text
hb                         interactive TUI
hb chat                    interactive TUI
hb -z "prompt"             one-shot, final text only
hb chat -q "prompt" --format stream-json
hb sessions ...            list / resume / history / delete / title / export
hb config ...              path / show / supported get/set
hb doctor                  offline environment and attach checks
hb <unknown>               passthrough to `hermes <unknown>`
```

## 5. Architecture

```text
hb-cli        clap surface, exit codes, passthrough
hb-core       paths, profile resolution, config read, typed errors
hb-rpc        attach discovery, WebSocket transport, JSON-RPC, heartbeat,
              reconnect, replay
hb-protocol   P0 params/results, event enums, golden fixtures
hb-tui        ratatui layout, markdown, diffs, input, approvals
hb-compat     `hermes` subprocess delegation and fallback
```

Primary transport:

1. Discover: `hermes gateway attach --json [--start] [--recover]`.
2. Connect to the returned `url` with the returned `protocols` verbatim.
3. The ticket is a single-use WebSocket subprotocol; never log or reuse it.
4. Read `gateway.ready`.
5. Send `client.capabilities {server_requests:true}`.
6. Call `runtime.describe` and feature-gate optional fields.
7. Start `gateway.ping` heartbeat only when advertised.
8. Create or resume a session, then submit prompts.

The complete verified wire contract, method table, event table, approval and
clarify shapes, replay rules, and exit codes are in
[`research/cli-rewrite-requirements.md`](research/cli-rewrite-requirements.md).

## 6. Profile and config contract

- Default root: `$HERMES_HOME`, else `$HOME/.hermes`.
- Profile root: `<root>/profiles/<name>`.
- Sticky selector: `<root>/active_profile`.
- `profile.yaml` is per-profile metadata (description, display name, bot title,
  previous names); it is not the sticky selector.
- Precedence: CLI arguments, then `<home>/config.yaml`, then `<home>/.env`,
  then built-in defaults.
- A missing named profile is an error. Never fall back to default silently.
- Export the selected `HERMES_HOME` to child processes.
- Never print or log `.env` values, API keys, tokens, or the gateway ticket.

## 7. Command ownership

Native offline:

- version, help, completion, man pages
- `doctor` read-only checks
- `config path`

Native through the gateway:

- chat and one-shot turns
- sessions: list, show, resume, history, delete, title, export
- model selection for UI-supported models
- tools and toolsets
- skills list/search/install/inspect
- MCP list/add/remove/test/login
- cron list/add/remove/pause/resume
- config show and supported config get/set keys
- slash commands and completion

Delegated to `hermes` in v0.1:

- auth, secrets, setup, OAuth
- profile create/delete/use/rename
- gateway install/start/stop/restart/status/logs
- update, uninstall, backup, migrate
- sessions import/prune/repair
- arbitrary config paths outside the gateway getter/setter map
- commands whose only implementation is a local transactional operation

`cli.exec` is a non-interactive fallback, not a general CLI replacement.

## 8. Output contract

```text
hb -z "prompt"                              final text only
hb chat -q "prompt" --format stream-json    JSONL records
```

Stream JSON must emit `system`, `text`, `tool_use`, `tool_result`, and a
terminal `result` record whose `exit_code` matches the process exit code.

| Exit | Meaning |
|---:|---|
| 0 | completed |
| 1 | failed, partial, budget exhausted, or no text |
| 2 | usage / invocation error |
| 75 | transient provider failure for a Kanban worker |
| 130 | interrupted by Ctrl-C |

## 9. TUI requirements

- Alternate screen and raw mode only on real TTYs.
- Restore the terminal on every exit path, including panic and signals.
- Render markdown, code blocks, unified diffs, tool start/progress/complete,
  reasoning, usage, and approval/clarify overlays.
- Ctrl-C interrupts the turn; a second Ctrl-C exits.
- Ctrl-D exits; Ctrl-G opens `$EDITOR`; Esc Esc clears; Tab completes.
- Resize sends `terminal.resize`.
- Approval defaults to deny. Never auto-allow a dangerous command.
- Unknown server requests answer `-32601` immediately.

## 10. Acceptance criteria

### v0.1

- `hb --version`, `hb doctor`, and `hb config path` work offline.
- `hb` attaches to a ready gateway, creates a session, streams one turn, and
  renders tool events.
- `hb -z` prints final text and returns the documented exit code.
- Approval, clarify, interrupt, reconnect, and replay pass fixture tests.
- Unknown commands delegate to `hermes` with the selected profile.
- `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, and
  `cargo test` pass.

### v1.0

- P0 command parity for the native surface above.
- PTY tests cover resize, approval, cancel, and terminal restore.
- Startup, RSS, and render latency meet the targets recorded in `PLAN.md`.
- Packaging, completion, man pages, and release checks are documented.

## 11. Versioning and updates

- Version source: workspace `Cargo.toml`.
- Every user-visible change updates [`CHANGELOG.md`](CHANGELOG.md) under
  `Unreleased`.
- Protocol changes are gated on `runtime.describe` capabilities and recorded
  in `research/cli-rewrite-requirements.md`.
- Do not attach to a gateway whose `endpoint.code_sha` differs from the
  client's code SHA; restart the gateway after an update.

## 12. Risks

- Gateway protocol drift: feature-gate and keep `-32601` handling.
- Config schema drift: delegate writes until a compatible reader/writer exists.
- Single-use tickets: obtain a fresh one for every reconnect.
- Remote gateway auth/TLS is not yet verified; v0.1 targets a local gateway.
- Build storage growth: see [`RULES.md`](RULES.md).
