# Research notes

Captured 2026-12-05 from the live install at `~/.hermes/hermes-agent`.

## Install

```text
Hermes Agent v0.23.6 (2026.9.24) · stable · local a6d60eda2aa6
Install directory: /Users/test/.hermes/hermes-agent
Install method: git
Python: 3.14.9
OpenAI SDK: 2.54.0
```

Entry points:

```text
hermes        -> hermes_cli.main:main
hermes-agent  -> agent.legacy_cli:main
hermes-acp    -> acp_adapter.entry:main
```

## Size

| Item | Count |
|---|---:|
| Python files | 13,266 |
| Python LOC | 3,129,127 |
| Test files | 9,081 |
| TS/TSX files | 5,861 |
| Commits | 79,962 |
| Repo | 1.1 GB |
| `hermes_cli/` | 40 MB |
| `agent/` | 21 MB |
| Tool modules | 189 files |
| Platform plugins | 21 |
| Captured help sections | 67 |

## Startup baseline

`/usr/bin/time -p hermes --version` three runs:

```text
real 0.49 / 0.42 / 0.41
user 0.23 / 0.22 / 0.22
sys  0.31 / 0.31 / 0.30
```

## Config observed

`hermes config show`:

```text
Config:  /Users/test/.hermes/config.yaml
Install: /Users/test/.hermes/hermes-agent
Model:   zai-glm-5-3-flash (custom)
Max turns: 150
Terminal backend: local
Gateway: running
Profiles: default only
```

The active `config.yaml` is 109 KB. Its model block includes a custom Mistral
base URL and a `zai` model alias. Do not copy values into the new client; read
them at runtime. The redacted top-level shape and section keys are captured in
`config-shape.txt` (51 lines).

## Protocol map

| Protocol | Transport | Best for |
|---|---|---|
| ACP | JSON-RPC stdio | IDEs; narrower toolset (`hermes-acp`) |
| TUI gateway | JSON-RPC stdio/WebSocket | full interactive client; primary choice |
| API server | HTTP + SSE | OpenAI-compatible scripts/web |

Gateway handshake:

```bash
hermes gateway attach --json [--start] [--recover]
# -> { url, protocols, endpoint: { profile_id, instance_id } }
```

Then WebSocket `/api/ws`, protocol `hermes-gateway-v1`, single-use ticket.
After `gateway.ready`, send `client.capabilities {server_requests:true}` once.
Without that call, every server-to-client approval/clarify/sudo request is
refused immediately.

Key served methods (P0; full schema in `cli-rewrite-requirements.md`):

```text
runtime.describe / client.capabilities
session.create / session.resume / session.list / session.history
session.events.since / session.delete / session.title / session.export
prompt.submit / prompt.cancel / session.interrupt / session.steer
command.dispatch / commands.catalog / complete.slash / complete.path
approval.pending / approval.respond / clarify.respond
model.options / config.get / config.set / config.show
tools.list / tools.show / tools.configure
skills.manage / mcp.servers.* / cron.manage
```

Streamed events:

```text
message.delta / message.complete
tool.start / tool.generating / tool.complete
gateway.ready / request.cancel
```

Server-to-client requests:

```text
approval -> {choice}
clarify  -> {answers}
sudo / secret / vault.code / vault.unlock_prompt -> {value}
```

## Tool surface

- 70+ tools, ~28 toolsets.
- `hermes-cli` is the full default; `hermes-acp` drops clarify, cronjob,
  image_generate, text_to_speech, computer_use, kanban.
- MCP servers create dynamic `mcp-<server>` toolsets.
- Platform toolsets: `hermes-api-server`, `hermes-cron`, `hermes-telegram`,
  `hermes-discord`, `hermes-slack`, `hermes-whatsapp`, etc.

## Output contracts

```text
hermes -z "prompt"                  final text only
chat --format stream-json           JSONL: system, text, tool_use, tool_result, result
```

Exit codes: `0` complete, `1` failed/partial/budget, `130` interrupted,
`75` transient provider failure for kanban workers.

## Open research gaps

Resolved: sticky selection is `<root>/active_profile`; `profile.yaml` is per-profile metadata (description/display name), not a selection layer.
Resolved: P0 method, event, server-request, and attach contracts are captured in
`cli-rewrite-requirements.md`.

Still open: startup/RSS/render-latency baseline; remote gateway auth/TLS; the
full config getter/setter map; session export formats.
