# Rust CLI rewrite — verified requirements

> Historical: captured for the client-only plan. Retained as protocol and CLI
> reference for M2/M4. The runtime contract is [`../SPEC.md`](../SPEC.md).

Status: transport, profile/config, P0 method, event, and approval contracts verified
against the installed Hermes tree and a live gateway on 2026-12-05.

Scope: replace the **classic terminal front-end** with a Rust CLI plus an
opt-in Rust TUI over one shared backend. The Python agent runtime, gateway,
storage, tools, providers, and platform adapters stay. This is a client
rewrite, not a runtime rewrite.

Source of truth:

- `~/.hermes/hermes-agent/tui_gateway/contracts/*.py` — 265 declared RPC methods,
  74 event names, 16 server-to-client requests.
- `apps/shared/src/json-rpc-channel.ts` — framing, heartbeat, server requests.
- `apps/shared/src/gateway-canonical.ts` — session option translation.
- `~/.hermes/hermes-agent/gateway/session_controls.py` — canonical authority.
- `hermes_cli/main.py::_apply_profile_override` — profile precedence.
- `hermes_cli/gateway_runtime_cli.py` — attach JSON and exit codes.

---

## 1. Replacement boundary

```text
hb (Rust)                         Hermes (Python, unchanged)
  profile/config resolution  --->  reads the same ~/.hermes files
  attach discovery           --->  `hermes gateway attach --json`
  WebSocket JSON-RPC client   --->  hermes-gateway-v1 session authority
  CLI/TUI renderer + input    <---  events + server requests
  command dispatch            --->  gateway RPCs, or `hermes <cmd>` passthrough
```

Rules:

- Rust never writes `state.db`, `config.yaml`, or `.env` in v1.
- Rust never reimplements agent turns, tools, providers, memory, or session
  persistence.
- Install/update/uninstall/auth/service/OAuth commands stay delegated to
  `hermes` until their flows are individually ported and tested.
- The Rust client must be able to run against a gateway it did not start.

The existing Python CLI is already a gateway client. The replacement seam is
therefore proven; the work is protocol completeness and terminal UX.

---

## 2. Paths and profile resolution

### 2.1 Roots

```text
default root       = $HERMES_HOME, else $HOME/.hermes
profile root       = <root>/profiles/<name>
sticky profile     = <root>/active_profile      # one name, no YAML
config             = <selected-home>/config.yaml
secrets            = <selected-home>/.env
sessions DB        = <selected-home>/state.db
saved sessions     = <selected-home>/sessions/saved
logs               = <selected-home>/logs
```

Sticky selection is **not** stored in `profile.yaml`; that file is per-profile
metadata (description, display name, bot title, previous names) and is not a
config or selection layer. The sticky selector is `<root>/active_profile`.

### 2.2 Resolution order (highest priority first)

1. `--profile NAME` / `-p NAME` (also accept `--profile=NAME`).
2. `HERMES_HOME` when its immediate parent directory is named `profiles`
   (it points directly at `<root>/profiles/<name>`).
3. Sticky `<root>/active_profile`, unless the process is a gateway supervisor,
   desktop SSH backend, or s6-supervised gateway.
4. Default root.

Then:

```text
if name == "default": home = root
else:                 home = <root>/profiles/<name>
```

A named profile must exist/live. Missing profile is an error and exits `1`;
never silently fall back to default. If the sticky profile disappeared, the
only recovery command allowed to run in default is Hermes' explicit recovery
set; otherwise the error tells the user to run `hermes profile use default`.

`HERMES_HOME` semantics:

```text
HERMES_HOME=/Users/x/.hermes                     -> root
HERMES_HOME=/Users/x/.hermes/profiles/work       -> root=/Users/x/.hermes,
                                                    selected=work
```

The explicit flag is consumed before clap/argparse sees it. Rust must do the
same pre-parse, because every later path and child process depends on it.

### 2.3 Process environment

After resolution, export `HERMES_HOME=<selected-home>` to every child process
and to `hermes gateway attach`. Do not inherit a stale `HERMES_HOME` that points
at another profile.

---

## 3. Config precedence

Verified against `website/docs/user-guide/configuration.md` and
`hermes_cli/config.py`:

1. CLI arguments / per-invocation overrides.
2. `<home>/config.yaml`.
3. `<home>/.env` (fallback for env vars; required for secrets).
4. Built-in defaults.

`config.yaml` values are deep-merged over `DEFAULT_CONFIG`, then `${VAR}` /
`${env:VAR}` references are expanded from the process environment / `.env`.
Hermes also applies a managed-scope overlay for administrators. Rust must not
reproduce the merge algorithm for writes.

Rust v1 policy:

- Read `config.yaml` for display and for offline `doctor` / `config path`.
- Use `config.get`, `config.show`, and `config.set` RPCs for UI-supported
  keys. These setters exist for a fixed getter/setter map, not every one of
  the 345 config paths.
- Delegate arbitrary `config get/set/unset/migrate` to `hermes` until a
  schema-compatible reader/writer exists.
- Never print or log `.env` values, API keys, tokens, or expansion results.

Rust must not treat `.env` as a generic override for every YAML key. The
documented precedence applies to normal config vs. environment fallback;
specific `HERMES_*` runtime overrides are separate and must be read where
Hermes reads them.

---

## 4. Attach and connect

### 4.1 Discovery

Call:

```bash
hermes gateway attach --json [--start] [--recover] [--timeout SECONDS]
```

The JSON is the contract, not the endpoint fields. Example with the ticket
redacted:

```json
{
  "client_code_sha": "<sha>",
  "detail": null,
  "endpoint": {
    "api_origin": "http://127.0.0.1:54293",
    "authority_epoch": 15,
    "capabilities": ["durable-admission-v1", "event-replay-v1", "session-authority-v1"],
    "code_sha": "<sha>",
    "control_home": null,
    "instance_id": "<id>",
    "profile_id": "/Users/test/.hermes",
    "runtime_protocol": 1,
    "supervisor": "launchd"
  },
  "protocol": "hermes-gateway-v1",
  "protocols": ["hermes-gateway-v1", "hermes-gateway-ticket.<one-use-ticket>"],
  "reason_code": null,
  "start_context": { "windows_service_session": false },
  "state": "ready",
  "ticket": "<one-use-ticket>",
  "url": "ws://127.0.0.1:54293/api/ws"
}
```

Use `url` and `protocols` verbatim. Do not reconstruct the URL from
`endpoint.api_origin`. The ticket is a WebSocket **subprotocol**, not a bearer
header; it is single-use and must never be logged.

Attach exit codes:

| Code | Meaning |
|---:|---|
| 0 | ready |
| 2 | invalid invocation |
| 3 | incompatible |
| 4 | authorization / profile mismatch / elevated / other session |
| 5 | absent, starting, or deadline |
| 6 | draining |
| 7 | inaccessible or conflict |

These are discovery exit codes, not turn exit codes.

If `state != "ready"` or no ticket is present, print `message`/reason and stop.
If `client_code_sha != endpoint.code_sha`, the gateway outlived an update:
restart it rather than attaching to mismatched code.

### 4.2 WebSocket handshake

1. Dial `url` offering `protocols`; require the negotiated subprotocol to be
   `hermes-gateway-v1`.
2. Read the first frame: `event` / `gateway.ready`.
3. Send `client.capabilities` once per connection:
   `{"server_requests": true}`. Do **not** send `desktop_local: true` from a
   terminal client.
4. Call `runtime.describe`; store `capabilities`, `session_create.sources`,
   `session_create.parameters`, and `skin`.
5. Start heartbeat only if `gateway.ready.payload.heartbeat == true`.
6. Do not submit a prompt until both `client.capabilities` and
   `runtime.describe` have answered.

`gateway.ready` payload fields:

```json
{
  "skin": { "name": "...", "colors": {}, "..." : "..." },
  "change_events": true,
  "replay_epoch": "<process epoch>",
  "heartbeat": true,
  "session_authority": true
}
```

`runtime.describe` returns:

```json
{
  "instance_id": "...",
  "profile_id": "...",
  "authority_epoch": 15,
  "capabilities": ["durable-admission-v1", "event-replay-v1", "..."],
  "session_create": { "sources": ["acp", "cli", "desktop", "tui"], "parameters": ["..."] },
  "skin": {}
}
```

Feature-gate every optional field on `capabilities` or
`session_create.parameters`. The gateway rejects unknown params with `4000`;
an older gateway must fail loudly, not silently ignore a field.

### 4.3 Heartbeat

After `gateway.ready.heartbeat`:

- Send `gateway.ping` every 15 s with a fresh JSON-RPC id.
- A `{ "pong": true }` response resets liveness.
- Drop the socket after 45 s without an acknowledged ping.
- `gateway.ping` is answered by the WebSocket reader even while the agent is
  busy. It is not the same method as the ordinary `ping` RPC.

Use a monotonic clock and allow one late tick; do not declare death because a
local renderer stalled.

---

## 5. JSON-RPC wire

Frames are JSON-RPC 2.0 over one WebSocket text frame each.

Client request:

```json
{"jsonrpc":"2.0","id":"r1","method":"session.history","params":{"session_id":"..."}}
```

Success:

```json
{"jsonrpc":"2.0","id":"r1","result":{...}}
```

Error:

```json
{"jsonrpc":"2.0","id":"r1","error":{"code":4018,"message":"...","data":{"reason":"..."}}}
```

Event notification:

```json
{"jsonrpc":"2.0","method":"event","params":{
  "type":"message.delta","session_id":"...","seq":42,"payload":{"text":"..."}
}}
```

Server-to-client request:

```json
{"jsonrpc":"2.0","id":"req-7","method":"approval","params":{
  "session_id":"...","request_id":"...","command":"...","choices":["once","session","always","deny"]
}}
```

The client answers with a normal response frame using the same **string** id:

```json
{"jsonrpc":"2.0","id":"req-7","result":{"choice":"once"}}
```

Rules:

- Request ids are unique per connection; do not reuse an id while pending.
- Default request timeout: 120 s, with per-call overrides for long operations.
- `-32601` means the backend does not implement the method. Feature-detect and
  degrade; do not retry it as a transient error.
- Keep `error.data.reason`; it is the stable refusal code.
- Preserve numeric code and reason in user-facing errors. Do not collapse
  "not found", "permission denied", and "transport lost" into one message.
- Never answer a server request by staying silent. Unknown methods get
  `-32601`; handler crashes get `-32603`.

Common error codes observed in the gateway:

```text
-32700 parse error        -32601 method not found
-32602 invalid params     -32603 internal error
4000 unknown key          4001 invalid params
4006 missing session      4018 refused / not available
4404 session not shown    5000-5095 domain failures
```

---

## 6. Minimum P0 method set

These are the methods needed for `hb chat`, `hb -z`, sessions, config display,
and the first command families. The full OpenRPC document has 265 methods; do
not hand-write all of them for the first slice.

| Method | Params | Result / use |
|---|---|---|
| `runtime.describe` | `{}` | capabilities, `session_create`, skin |
| `client.capabilities` | `{server_requests:true}` | server-request methods, feature flags |
| `session.create` | `{source, cwd, model?, provider?, reasoning_effort?, title?, request_id, ...}` | `session_id`, `stored_session_id`, `messages`, `info` |
| `session.resume` | `{session_id, lazy?, defer_history?, omit_messages?, inline_images?}` | live snapshot; canonical `display_messages` |
| `session.list` | `{limit?, include_hidden?, title?}` | stored session rows |
| `session.history` | `{session_id}` | durable display transcript |
| `prompt.submit` | `{session_id, text}` | `streaming` / `queued` / `steered` / `redirected` |
| `session.interrupt` | `{session_id}` | stop current turn |
| `session.steer` | `{session_id, text}` | correct a running turn |
| `session.events.since` | `{session_id, last_seen?}` | replay events + `open_requests` |
| `approval.pending` | `{session_id}` | pending approvals after reconnect |
| `approval.respond` | `{session_id, choice?, request_id?, all?, reason?}` | resolve approval |
| `clarify.respond` | `{session_id, execution_generation, prompt_id, answer}` | canonical clarify answer |
| `config.get` | `{key, session_id?, cwd?}` | normalised UI value |
| `config.set` | `{key, value, session_id?, scope?}` | change UI setting |
| `config.show` | `{}` | masked display sections |
| `model.options` | contract-defined | provider/model inventory |
| `tools.list` / `tools.show` | `{session_id?}` | toolsets and tools |
| `tools.configure` | `{action, names, session_id?, profile?}` | enable/disable |
| `skills.manage` | `{action, query?, page?}` | list/search/install/browse/inspect |
| `mcp.servers.*` | contract-defined | list/add/remove/test/OAuth |
| `commands.catalog` | `{session_id?}` | slash metadata for completion |
| `complete.slash` | `{text, session_id?}` | slash completion |
| `complete.path` | `{text, session_id?}` | path completion |
| `command.dispatch` | `{name, arg?, session_id?}` | run quick/plugin/bundle/skill/builtin slash command |
| `slash.exec` | `{session_id, command}` | execute against the session slash worker |
| `cron.manage` | `{action, ...}` | list/add/remove/pause/resume |
| `session.delete` | `{session_id}` | delete a stored session |
| `session.title` | `{session_id, title?}` | read/set title |
| `session.export` | contract-defined | transcript export |
| `terminal.resize` | `{session_id, cols}` | server-side render width |

Important canonical translations (`gateway-canonical.ts`):

- `session.create` adds a client-generated `request_id` (UUID). Reuse the same
  id when a create may have committed but the response was lost; otherwise a
  retry can create a duplicate.
- `session.resume` / `session.activate` become `session.resume` with
  `display_projection: true` unless messages are omitted. The result may carry
  `display_messages`; map it to rendered `messages` and keep raw
  `stored_messages` for rewind targeting.
- `prompt.submit`, `session.steer`, and `session.redirect` map a client
  `submission_id` to `input_id`. Omit both for the simple P0 path.
- Strip `cols` before `session.create`; the canonical create does not accept it.

`session.history` is the correct transcript method. `session.transcript` does
not exist in the canonical contract; references to it are stale.

---

## 7. Server-to-client requests

Because the client sends `server_requests: true`, it must handle these.

| Method | Params | Client result |
|---|---|---|
| `approval` | `request_id`, `command`, `description`, `choices`, `kind`, `path`/`host`, `risk` | `{choice:"once"|"session"|"always"|"deny", reason?}` |
| `clarify` | `questions:[{qid,question,choices?,multi_select?}]`, `owner?` | `{answers:{qid:string|null}, outcome?}` |
| `sudo` | `command` | `{value:string}`; empty = skipped |
| `secret` | `env_var`, `prompt` | `{value:string}`; empty = skipped |
| `vault.unlock_prompt` | `backend`, `display_name` | `{value:string}` |
| `vault.code` | `site?`, `hint?` | `{value:string}` |
| `vault.save_login` | `origin`, `site` | `{value: JSON string}` |

Terminal-only policy:

- Approval defaults to **deny** if the prompt is dismissed, times out, or the
  process is interrupted. Never auto-allow.
- Show the redacted command/description, the offered choices, and the risk line.
- Clarify with multiple questions: answer all, or return cancel-all. A `null`
  answer means skipped.
- Implement `sudo`, `secret`, and vault prompts behind a no-echo input. If not
  implemented in v1, answer `-32601` immediately; never let the backend wait.
- Desktop-only requests (`setup_beat`, `preview.*`, `terminal.read`,
  `window.read`, `theme.*`, `tour`, `display.install.sudo`) must be answered
  `-32601` by the terminal client.
- `request.cancel` (event) withdraws an open prompt by request id; remove the
  card and stop waiting.
- On reconnect, `session.events.since` returns `open_requests`; redeliver them
  with the same ids so a stale answer is a no-op.

`approval.respond` is the RPC path for a pending approval restored from
`approval.pending`. Live `approval` frames are answered directly on the server
request id.

---

## 8. Events both frontends must handle

Event envelope:

```json
{"type":"...", "payload":{...}, "session_id":"...", "seq":42, "replay_epoch":"..."}
```

P0 event set:

| Event | Payload / rendering |
|---|---|
| `gateway.ready` | skin, replay epoch, heartbeat, authority |
| `message.start` | `text?`, `display_kind?`, `turn_id?` |
| `message.delta` | `text` (null = segment boundary), `rendered?`, `turn_id?`, `segment?`, `offset?` |
| `message.interim` | `text`, `already_streamed`, `turn_id?`, `segment?` |
| `reasoning.delta` | `text`, `verbose?` |
| `reasoning.available` | completed reasoning block |
| `message.complete` | `text`, `usage?`, `status: complete|error|interrupted`, `error?`, `failure_reason?`, `partial?` |
| `tool.generating` | `name` |
| `tool.start` | `tool_id`, `name`, `args?`, `context?`, `preview?`, `labels?` |
| `tool.progress` | `tool_id`, `name`, `progress`, `total?`, `percent?`, `message?` |
| `tool.complete` | `tool_id`, `name`, `duration_s?`, `result`, `summary?`, `result_text?`, `inline_diff?`, `todos?` |
| `tool.output_risk` | `tool_id`, `name`, `risk`, `findings`, `redacted` |
| `status.update` | `kind`, `text` |
| `session.usage` | `usage?`, token/cost counters (mid-turn tick) |
| `session.title` | `session_id`, `title` |
| `session.info` | live session snapshot update |
| `error` | `message` |
| `notice` | `message` |
| `approval.cancelled` | dismiss approval UI |
| `request.cancel` | withdraw an open server request |
| `session.reclaimed` | authority lost; reattach/resume |
| `sessions.changed` | invalidate session-list cache |
| `skin.changed` | repaint theme |
| `todo.updated` | `todos`, `revision` |

Do not render raw JSON for tool results by default. Use `summary`, `result_text`,
and `inline_diff` when present; fall back to compact JSON with a detail view.

`message.delta.offset` is UTF-16 code units in that segment. If replayed, drop
chunks already applied by `(turn_id, segment, offset)`. A `text: null` closes
the current reply segment; it is not an empty token.

---

## 9. Reconnect and replay

The ticket is single-use. Every reconnect repeats discovery and gets a new
ticket.

```text
attach -> connect -> gateway.ready -> client.capabilities -> runtime.describe
       -> for each active session: session.events.since {last_seen}
       -> redeliver open_requests
```

Replay rules:

- Track `last_seen` per `session_id` from event `seq`.
- While a replay is in flight, buffer live frames for that session; after the
  replay, dispatch buffered frames only when `seq > last_seen`.
- Compare the replay result's `epoch` with `gateway.ready.replay_epoch`. A
  changed epoch means the backend restarted and per-process seqs reset. Clear
  watermarks and refetch `session.history`.
- `truncated: true` means the replay window is incomplete: refetch the
  transcript instead of assuming continuity.
- Use exponential backoff 1 s to 30 s with jitter. Re-run attach each time.
- Treat close codes `4401`/`4403` as authentication/profile failures, not
  transient network errors.
- Bound owner-recovery attempts (the TS client uses 3 attempts in 60 s) to
  avoid a reconnect storm.

A dropped socket with an in-flight prompt is ambiguous: tell the user the turn
outcome is unknown and print the session id. Do not silently resend.

---

## 10. Command ownership

### Native offline (no gateway)

- `hb --version`, help, completion, man pages.
- `hb doctor` — path, config presence, gateway discovery, credential presence
  (names only, never values).
- `hb config path`.
- `hb` unknown-command passthrough to `hermes`.

### Native through the gateway (P0)

- `hb` / `hb chat` — interactive line-oriented CLI.
- `hb --tui` / `hb tui` — interactive full-screen TUI.
- `hb -z` / `--query` — one-shot final text.
- `--format stream-json`.
- `hb sessions list|show|resume|history|delete|title|export`.
- `hb model list|use` for UI-supported model switching.
- `hb tools list|show|enable|disable`.
- `hb skills list|search|install|inspect`.
- `hb mcp list|add|remove|test|login`.
- `hb cron list|add|remove|pause|resume`.
- `hb config show`, plus `config get/set` only for keys the gateway getter /
  setter map supports.
- Slash commands via `commands.catalog`, `command.dispatch`, `slash.exec`,
  `complete.slash`, `complete.path`.

### Delegate to `hermes` in v1

- `auth`, `secrets`, `setup`, OAuth flows.
- `profile create|delete|use|rename` (use can become native later; creation
  copies credentials and templates).
- `gateway install|start|stop|restart|status|logs`.
- `update`, `uninstall`, `backup`, `migrate`, `sessions import|prune|repair`.
- Arbitrary `config get/set/unset` paths outside the RPC map.
- Any command whose only implementation is a local SQLite/transactional
  operation not exposed by `session.*`.
- `doctor` repair actions, not the read-only checks.

`cli.exec` is not a general replacement for the CLI: it runs
`hermes <argv>` non-interactively, captures at most 48k of output, blocks
interactive/TTY behavior, and has its own refusal list. Use it only for a
non-interactive command with no RPC and no better API.

`command.dispatch` handles quick commands, plugins, bundles, skills, and
built-ins. `slash.exec` runs the session's slash worker. Use both; do not parse
slash commands in Rust.

---

## 11. Output and exit contracts

One-shot:

```text
hb -z "prompt"                       final text only to stdout
hb chat -q "prompt" --format stream-json   JSONL records
```

Stream JSON records must include at least:

```text
system, text, tool_use, tool_result, result
```

The terminal `result` record carries the outcome; its `exit_code` must match
the process exit code.

Exit codes:

| Code | Meaning |
|---:|---|
| 0 | turn completed |
| 1 | failed, partial, budget exhausted, or no text |
| 2 | usage / invocation error |
| 75 | transient provider failure for a Kanban worker (`EX_TEMPFAIL`) |
| 130 | interrupted by Ctrl-C |

Do not use `75` for ordinary interactive failures. Do not return `0` for a
turn that produced no text.

Interactive:

- CLI: line-oriented, no alternate screen, raw mode, mouse capture, panes, or
  overlays. Assistant text to stdout; prompt/status/tool progress to stderr.
- TUI: alternate screen and raw mode only on a TTY; restore on every exit;
  mouse optional; transcript, composer, status, overlays, tabs, agent view.
- Ctrl-C during a turn sends `session.interrupt`; a second Ctrl-C exits.
- Ctrl-D exits; Esc Esc clears the draft or opens rewind when empty; Ctrl-G
  opens `$EDITOR`; Tab completes slash/path commands.
- Resize sends `terminal.resize` with the new column count.
- Never print the gateway ticket, `.env` contents, or tool secrets.

---

## 12. Rust workspace

Recommended shape:

```text
crates/
  hb-cli/       clap surface, passthrough, exit codes
  hb-core/      paths, profile resolution, config read, errors
  hb-rpc/       attach discovery, WebSocket transport, JSON-RPC channel,
                heartbeat, reconnect, replay
  hb-protocol/  typed P0 params/results, event enums, OpenRPC fixtures
  hb-tui/       ratatui app, transcript, overlays, tabs, agent view
  hb-compat/    `hermes` subprocess delegation and `cli.exec` fallback
```

Likely dependencies:

```text
tokio                 async runtime and process control
tokio-tungstenite     WebSocket (rustls; no OpenSSL requirement)
serde, serde_json     protocol and config
serde_yaml            read-only config inspection
clap                  CLI and completion
ratatui, crossterm    TUI
pulldown-cmark        markdown
similar               unified diffs
unicode-width         terminal layout
tracing               structured logs
thiserror, anyhow     typed errors + context
dirs                  home paths
dotenvy               read-only .env loading
uuid                  request_id / idempotency keys
```

Do not add a SQLite dependency in v1. Session reads and writes go through the
gateway.

Protocol types: generate the P0 structs from
`apps/shared/src/gateway-contract.openrpc.json` with a small `xtask`, or
hand-write them and keep unknown results as `serde_json::Value`. Either way,
commit golden fixtures so schema drift is visible in CI. Do not use
`#[serde(deny_unknown_fields)]` on results; the backend adds fields. Params are
the opposite: the gateway rejects unknown keys, so keep params structs closed.

---

## 13. Acceptance tests for the first slice

1. Offline: `hb --version`, `hb doctor`, `hb config path` work with no gateway.
2. Attach: parse `hermes gateway attach --json`, reject non-ready states, never
   log the ticket.
3. Handshake: mock server sends `gateway.ready`; assert `client.capabilities`
   and `runtime.describe` are sent before the first prompt.
4. Chat: create a session, submit "hello", render streamed text, send
   `session.interrupt` on Ctrl-C, exit 130.
5. One-shot: `hb -z` prints only final text; `--format stream-json` emits a
   valid JSONL terminal `result` record.
6. Approval: mock `approval` request; deny by default, allow on explicit
   choice, respond with the same id.
7. Clarify: multi-question answer and skip path.
8. Reconnect: drop the socket, obtain a new ticket, replay from `last_seen`,
   deduplicate a live delta, refetch history on `truncated`/epoch change.
9. Sessions: list, resume, history, delete, title against a fixture store.
10. Config: `config get model.default` matches `hermes config get model.default`
    for a supported key; arbitrary paths delegate.
11. Contract: every emitted event/request in the fixture set deserializes into
    the Rust type; every client request validates against the OpenRPC schema.
12. Passthrough: unknown command runs `hermes <argv>` with the selected
    `HERMES_HOME` and propagates its exit code.

PTY tests cover CLI chat/line approval and TUI alternate-screen restore,
overlays, resize, tabs, Ctrl-C, and interface switching. The real-gateway test
is opt-in; CI uses the mock and fixtures.

---

## 14. Risks and open gaps

- **Protocol drift.** `hermes-gateway-v1` is versioned, but fields are added.
  Feature-gate on `runtime.describe.capabilities`; keep `-32601` handling.
- **Ticket handling.** Single-use and short-lived. Never cache or log it. A
  stale ticket is not a reason to reuse the old socket.
- **Code SHA mismatch.** After `hermes update`, restart the gateway instead of
  attaching to old code.
- **Config surface.** 345 key paths; gateway getters cover only UI keys.
  Delegation is deliberate, not a missing feature.
- **Remote gateways.** TLS/auth/control-home behavior was not verified on this
  machine. v1 targets a local gateway launched by `hermes gateway attach`.
- **Windows service sessions.** Attach reports
  `start_context.windows_service_session`; do not start a gateway from a
  client that cannot see the user desktop.
- **Performance baseline.** Startup, RSS, session-open latency, and render
  latency were not measured; task 6 is still open.
- **Typed coverage.** Only P0 methods need structs. The remaining 200+ methods
  can stay `Value` until a command family is ported.
- **ACP.** It remains the narrower IDE fallback; it is not the primary
  terminal transport.
- **Session export formats.** The canonical export contract exists, but its
  exact formats and file semantics still need fixture coverage.
