# hbb — Product Specification

Status: scaffold and verified research complete; chat is not implemented.
Date: 2026-12-05.
Repository: `https://github.com/mrfentmen/hbb` (public).
Binary: `hb`.
Owners: Buffy (integrator), Lyra (backend/protocol), Rowan (CLI/TUI/release).

This document is the product contract. When code and this document disagree,
the verified wire contract in
[`research/cli-rewrite-requirements.md`](research/cli-rewrite-requirements.md)
wins for protocol behavior, and this document wins for product behavior.
Changes to either require a pull request and a `CHANGELOG.md` entry.

Requirement words: **MUST** is required for the named milestone, **SHOULD** is
expected unless a documented reason blocks it, **MAY** is optional.

---

## 1. Product

`hbb` is a native Rust terminal client for an existing Hermes Agent
installation. It replaces the Python terminal front-end, not the agent runtime.

The installed `hermes` binary remains the source of truth for the agent,
gateway, providers, tools, skills, sessions, storage, messaging adapters, and
updates. `hb` owns the terminal experience and the gateway client.

## 2. Goals

- One native binary with fast cold start and predictable memory use.
- A TUI that streams replies, tool progress, approvals, clarify prompts,
  reasoning, usage, and errors without raw JSON walls.
- One-shot mode that scripts can consume: final text only, or stream JSON.
- Native coverage for the commands used daily: chat, sessions, config display,
  model, tools, skills, MCP, cron, doctor, status, logs.
- Full compatibility with `hermes-gateway-v1` as implemented by the installed
  gateway.
- Explicit, lossless passthrough to `hermes <command>` for everything not yet
  native.
- No writes to Hermes `state.db`, `config.yaml`, or `.env` in v1.
- A public repository that another developer can build and verify from a clean
  checkout.

## 3. Non-goals

- Rewriting the Python agent loop, tools, providers, prompt engine, memory,
  compression, Kanban, or messaging adapters.
- Reimplementing gateway-owned session persistence.
- Replacing install, update, auth, OAuth, service management, or uninstall
  flows in v0.1.
- Supporting a Hermes version that does not advertise `hermes-gateway-v1`.
- Becoming a second source of truth for config schema or credentials.
- Supporting remote gateways in v0.1. Local attach only; remote TLS/token
  behavior is unverified.
- A GUI, web UI, IDE extension, or mobile client.

## 4. Users and jobs

| User | Job | Success |
|---|---|---|
| Daily terminal user | Chat with the agent and see tool work | One command, streaming reply, approve safely |
| Script author | Run one prompt and parse output | Stable stdout, JSONL records, exit codes |
| Multi-session user | Find, resume, rename, export sessions | No SQLite access, gateway-backed |
| Config debugger | Inspect profile and effective config | Masked values, correct precedence |
| Operator | Check gateway, logs, and model state | Real state, no fake success |
| IDE user | Use ACP instead | Out of scope; ACP remains the fallback |

## 5. System boundary

```text
┌──────────── hb (Rust) ────────────┐        ┌──── Hermes (Python) ────┐
│ hb-cli      clap, exit codes      │        │ gateway JSON-RPC server │
│ hb-tui      ratatui, input        │  WS    │ agent loop, providers   │
│ hb-rpc      attach, JSON-RPC      │◄──────►│ tools, skills, memory   │
│ hb-protocol wire types, fixtures  │        │ sessions, state.db      │
│ hb-core     paths, config, errors │        │ cron, MCP, messaging    │
│ hb-compat   hermes subprocess     │──exec─►│ hermes CLI              │
└───────────────────────────────────┘        └─────────────────────────┘
```

`hb` never opens `state.db`. It reads `config.yaml` and `.env` for display and
profile resolution; it writes neither in v1.

## 6. Architecture

| Crate | Owner | Responsibility |
|---|---|---|
| `hb-cli` | Rowan | clap surface, global flags, dispatch, exit codes, passthrough wiring |
| `hb-core` | Lyra | paths, profile resolution, config read, `.env`, typed errors |
| `hb-protocol` | Lyra | P0 params/results, event enums, server-request types, fixtures |
| `hb-rpc` | Lyra | attach discovery, WebSocket, JSON-RPC, heartbeat, reconnect, replay |
| `hb-tui` | Rowan | layout, markdown, diffs, editor, keymap, overlays, themes |
| `hb-compat` | Rowan | `hermes` subprocess delegation and argv propagation |

Dependency direction: `hb-cli` → `hb-tui` / `hb-rpc` / `hb-core` /
`hb-compat`; `hb-rpc` → `hb-protocol` / `hb-core`; `hb-tui` → `hb-protocol` /
`hb-core`; no cycles. `hb-core` depends on neither `hb-rpc` nor `hb-tui`.

Async model: one Tokio runtime in `hb-cli`. The RPC task owns the socket and
pending map. The TUI receives typed events over a channel and never blocks on
I/O. Shutdown cancels the RPC task and restores the terminal.

## 7. Lifecycle and flows

### 7.1 Startup

1. Parse global flags: `--profile`, `--log-file`, `--format`, version/help.
2. Resolve Hermes home and profile. A missing named profile is an error.
3. Read `config.yaml` and `.env` for display values; never print secrets.
4. If the command is offline (`doctor`, `config path`, version, help,
   completion, passthrough), run it without a gateway.
5. Otherwise discover the gateway with `hermes gateway attach --json`.
6. Connect, handshake, describe runtime, then create or resume a session.

### 7.2 First interactive turn

```text
hb
  -> hermes gateway attach --json
  -> WS connect using returned url + protocols (ticket is a subprotocol)
  -> gateway.ready
  -> client.capabilities {server_requests:true}
  -> runtime.describe
  -> session.create {source, cwd, request_id, ...}
  -> prompt.submit {session_id, text}
  <- message.start / message.delta / tool.* / message.complete
```

No prompt is sent before `client.capabilities` and `runtime.describe` complete.

### 7.3 Streaming

- Text deltas append to the active assistant segment.
- A `message.delta` with `text: null` closes the segment; it is not empty text.
- Replayed deltas are deduplicated by `(turn_id, segment, offset)`, where offset
  is UTF-16 code units.
- Tool events update a compact card; `tool.complete` replaces the running state
  with summary, duration, result text, and inline diff when present.
- `message.complete` finalizes usage, status, and the turn outcome.

### 7.4 Interrupt

- First Ctrl-C during a turn sends `session.interrupt` and marks the turn as
  interrupting.
- Second Ctrl-C exits immediately with code 130 after terminal restore.
- Dismissing an approval or clarify prompt counts as deny / cancel-all.

### 7.5 Reconnect

1. Re-run attach; never reuse the ticket.
2. Connect and repeat `gateway.ready` → `client.capabilities` →
   `runtime.describe`.
3. For each active session call `session.events.since {last_seen}`.
4. Buffer live frames during replay; apply only `seq > last_seen`.
5. Redeliver `open_requests` with the same ids.
6. On epoch change or `truncated: true`, clear watermarks and refetch
   `session.history`.

Backoff is 1–30 s with jitter. Close codes `4401`/`4403` are auth/profile
failures, not transient. Recovery is bounded to 3 attempts in 60 s.

### 7.6 Shutdown

- Leave alternate screen and raw mode on normal exit, error, panic, and signal.
- Send no fake completion; an in-flight turn is reported as unknown.
- Flush logs, close the socket, exit with the mapped code.

### 7.7 One-shot

```bash
hb -z "prompt"                          # final text only
hb chat -q "prompt" --format stream-json # JSONL records
```

One-shot still performs the full attach/handshake/session flow. It prints no
banner, spinner, or tool noise unless `--format stream-json` is selected.

## 8. Protocol contract

The complete evidence is in
[`research/cli-rewrite-requirements.md`](research/cli-rewrite-requirements.md).
This section fixes the client's obligations.

### 8.1 Attach discovery

Command: `hermes gateway attach --json [--start] [--recover]`, run with the
selected `HERMES_HOME`.

Parse at least `url`, `protocols`, ticket, `state`, and `message`. Use `url`
and `protocols` verbatim; never rebuild the WebSocket URL. The ticket is a
single-use WebSocket subprotocol: obtain a new one for every connect, never
cache it, never log it.

If `state != "ready"` or the ticket is absent, print the upstream message and
stop. Do not start a gateway on a Windows service session where the client
cannot see the user desktop (`start_context.windows_service_session`).

### 8.2 Handshake

1. Receive `gateway.ready` (skin, replay epoch, heartbeat, authority).
2. Send `client.capabilities {server_requests:true}`.
3. Call `runtime.describe`; use its capabilities and `session_create`
   parameters to gate optional fields.
4. Start `gateway.ping` only when advertised: every 15 s, 45 s deadline.

### 8.3 Framing

JSON-RPC 2.0 over one WebSocket. Requests carry monotonically increasing ids;
responses may arrive out of order. Notifications carry no id. Events arrive as
`event` notifications with `{type, payload, session_id, seq, replay_epoch}`.

- Params are closed: unknown keys are rejected by the gateway with `4000`.
- Results are open: ignore unknown fields; never use `deny_unknown_fields` on
  results.
- Answer every server request exactly once.
- Unknown server method: `-32601`. Handler failure: `-32603`.
- Preserve `error.data.reason`; never collapse distinct refusals.

### 8.4 P0 methods

| Area | Methods |
|---|---|
| Runtime | `runtime.describe`, `client.capabilities` |
| Session | `session.create`, `session.resume`, `session.activate`, `session.list`, `session.history`, `session.delete`, `session.title`, `session.export` |
| Prompt | `prompt.submit`, `session.steer`, `session.interrupt`, `session.redirect` |
| Replay | `session.events.since`, `approval.pending` |
| Approval | `approval.respond` |
| Clarify | `clarify.respond` |
| Config | `config.get`, `config.set`, `config.show` |
| Inventory | `model.options`, `tools.list`, `tools.show`, `tools.configure`, `skills.manage` |
| MCP | `mcp.servers.*` (exact shape captured per fixture) |
| Slash | `commands.catalog`, `complete.slash`, `complete.path`, `command.dispatch`, `slash.exec` |
| Cron | `cron.manage` |
| Terminal | `terminal.resize` |

Canonical translations:

- `session.create` needs a client UUID `request_id`; reuse it on an ambiguous
  retry to avoid duplicate sessions. Strip `cols` before create.
- `session.resume` / `session.activate` become `session.resume` with
  `display_projection: true` unless messages are omitted. Map
  `display_messages` for rendering; keep `stored_messages` for rewind.
- `prompt.submit`, `session.steer`, and `session.redirect` map an optional
  client `submission_id` to `input_id`. Omit both for the simple path.
- `session.history` is the transcript method. `session.transcript` does not
  exist.

The remaining 200+ methods stay `serde_json::Value` until a command family is
ported. Only the P0 set gets typed structs.

### 8.5 Events

Required: `gateway.ready`, `message.start`, `message.delta`, `message.interim`,
`reasoning.delta`, `reasoning.available`, `message.complete`, `tool.generating`,
`tool.start`, `tool.progress`, `tool.complete`, `tool.output_risk`,
`status.update`, `session.usage`, `session.title`, `session.info`, `error`,
`notice`, `approval.cancelled`, `request.cancel`, `session.reclaimed`,
`sessions.changed`, `skin.changed`, `todo.updated`.

Unknown event types are ignored and logged at debug level; they must not crash
the TUI or drop the socket.

### 8.6 Server-to-client requests

| Method | Client response |
|---|---|
| `approval` | `{choice:"once"|"session"|"always"|"deny", reason?}` |
| `clarify` | `{answers:{qid:string|null}, outcome?}` |
| `sudo` | `{value:string}`; empty = skipped |
| `secret` | `{value:string}`; empty = skipped |
| `vault.unlock_prompt` | `{value:string}` |
| `vault.code` | `{value:string}` |
| `vault.save_login` | `{value: JSON string}` |

Terminal policy:

- Approval defaults to deny on dismiss, timeout, or interrupt. Never auto-allow.
- Show the redacted command, description, offered choices, and risk line.
- Clarify with multiple questions answers all or returns cancel-all; null means
  skipped.
- `sudo`, `secret`, and vault prompts use no-echo input. If not implemented,
  answer `-32601` immediately; never leave the backend waiting.
- Desktop-only requests (`setup_beat`, `preview.*`, `terminal.read`,
  `window.read`, `theme.*`, `tour`, `display.install.sudo`) always get
  `-32601`.
- `request.cancel` withdraws an open prompt by id; remove the card and stop
  waiting.
- On reconnect, redeliver `open_requests` with the same ids so a stale answer
  is a no-op.

### 8.7 Error codes

| Code | Meaning |
|---:|---|
| `-32700` | parse error |
| `-32601` | method not found |
| `-32602` | invalid params |
| `-32603` | internal error |
| `4000` | unknown key |
| `4001` | invalid params |
| `4006` | missing session |
| `4018` | refused / not available |
| `4404` | session not shown |
| `5000–5095` | domain failures |

Map to typed errors (`Unavailable`, `Busy`, `TruncateRejected`,
`ApprovalTimeout`, `OwnerLost`, `Protocol`), never string matching.

### 8.8 Version and code SHA

Attach reports `endpoint.code_sha`. Do not attach to a gateway whose SHA differs
from the client's expected code SHA after an update; ask the user to restart the
gateway. Feature-gate protocol additions on `runtime.describe`; an older
gateway must fail loudly, not silently ignore a field.

## 9. Data ownership

| Data | Read | Write |
|---|---|---|
| `state.db` | never directly | never |
| `config.yaml` | yes, for display and profile selection | no in v1 |
| `.env` | yes, for display and credential presence | no |
| `active_profile` | yes | no in v1 |
| `profile.yaml` | yes, as metadata only | no |
| Logs | append to selected log file | redacted only |
| Gateway ticket | in memory only | never |

Sessions are created, resumed, renamed, exported, and deleted through the
gateway. `hb` does not become a second persistence layer.

## 10. Profiles and config

Resolution order, highest priority first:

1. CLI `--profile`.
2. `HERMES_PROFILE` / environment (as implemented by Hermes).
3. `<root>/active_profile`.
4. Default profile.

Root: `$HERMES_HOME`, else `$HOME/.hermes`. Named profile root:
`<root>/profiles/<name>`. `profile.yaml` is per-profile metadata (description,
display name, bot title, previous names); it is not the sticky selector. A
missing named profile is an error, never a silent fallback.

Config precedence: CLI → `<home>/config.yaml` → `<home>/.env` → defaults.
Export the selected `HERMES_HOME` to every child process.

`hb config show` and `get` mask values. `set`/`unset`/`edit` delegate in v1
unless the gateway getter/setter map explicitly supports the key. No Rust path
writes `config.yaml`, `.env`, or credentials.

## 11. Functional requirements

### 11.1 Offline commands

- **OFF-1** `hb --version` MUST print the workspace version and exit 0.
- **OFF-2** `hb --help` and every subcommand help MUST work with no gateway.
- **OFF-3** `hb doctor` MUST check home path, config presence, gateway
  discovery, and credential presence by name only; it MUST NOT repair or write.
- **OFF-4** `hb config path` MUST use `hb-core` resolution.
- **OFF-5** Completion and man pages MUST generate without a gateway.
- **OFF-6** Unknown commands MUST delegate to `hermes` with inherited stdio.

### 11.2 Connection

- **CON-1** Discovery MUST use `hermes gateway attach --json`.
- **CON-2** The client MUST use the returned `url` and `protocols` verbatim.
- **CON-3** Every connect and reconnect MUST obtain a fresh ticket.
- **CON-4** No ticket value may appear in logs, errors, debug output, or panic
  messages.
- **CON-5** `gateway.ready` MUST be received before capabilities are sent.
- **CON-6** `client.capabilities {server_requests:true}` MUST be sent before
  the first prompt.
- **CON-7** `runtime.describe` MUST complete before the first prompt.
- **CON-8** Optional fields MUST be gated on advertised capabilities.
- **CON-9** Heartbeat MUST run only when advertised and MUST stop on close.
- **CON-10** Non-ready attach states MUST fail with the upstream message.
- **CON-11** Windows service sessions MUST NOT start a gateway.
- **CON-12** Code SHA mismatch MUST fail with a restart instruction.

### 11.3 Chat and streaming

- **CHAT-1** `hb` and `hb chat` MUST start the TUI on a TTY.
- **CHAT-2** The TUI MUST render streamed assistant text incrementally.
- **CHAT-3** Reasoning, usage, status, notices, and errors MUST be renderable.
- **CHAT-4** Tool start, progress, complete, result, and inline diff MUST render
  as compact cards with a detail view.
- **CHAT-5** Raw JSON MUST NOT be the default rendering for tool results.
- **CHAT-6** A null delta MUST close the segment, not print an empty token.
- **CHAT-7** Replayed deltas MUST NOT duplicate text.
- **CHAT-8** `message.complete` MUST set the final turn status and usage.
- **CHAT-9** Ctrl-C MUST send `session.interrupt`; a second Ctrl-C MUST exit.
- **CHAT-10** An interrupted ambiguous turn MUST be reported as unknown.
- **CHAT-11** Queue, steer, and redirect MUST use the verified RPCs.
- **CHAT-12** A turn with no text MUST NOT exit 0.

### 11.4 Sessions

- **SESS-1** Create MUST send a UUID `request_id` and reuse it on ambiguous
  retry.
- **SESS-2** List, show, resume, history, delete, title, and export MUST use
  gateway RPCs.
- **SESS-3** Resume MUST map `display_messages` for rendering and retain stored
  messages for rewind.
- **SESS-4** History MUST be fetched with `session.history`.
- **SESS-5** Session IDs and titles MUST be printed exactly as returned.
- **SESS-6** Delete MUST require confirmation unless `--yes` is passed.
- **SESS-7** Export MUST use the captured canonical format; no invented shape.
- **SESS-8** `sessions.changed` MUST invalidate the local list cache.

### 11.5 Approvals, clarify, secrets

- **APPR-1** Approval MUST default to deny.
- **APPR-2** Dismiss, timeout, and interrupt MUST deny.
- **APPR-3** The prompt MUST show redacted command, choices, and risk.
- **APPR-4** The response MUST use the same request id.
- **APPR-5** `approval.pending` and `open_requests` MUST be redelivered after
  reconnect.
- **APPR-6** Clarify MUST answer all questions or cancel-all; null = skipped.
- **APPR-7** `sudo`, `secret`, and vault input MUST be no-echo or `-32601`.
- **APPR-8** Desktop-only requests MUST get `-32601`.

### 11.6 Commands and parity

- **CMD-1** `sessions`, `model`, `tools`, `skills`, `mcp`, `cron`, and `config`
  MUST call the gateway or delegate; no placeholder data.
- **CMD-2** Slash commands MUST use `commands.catalog`, `complete.slash`,
  `complete.path`, `command.dispatch`, and `slash.exec`.
- **CMD-3** The client MUST NOT parse slash command semantics in Rust.
- **CMD-4** Unknown or unported commands MUST passthrough, not fake success.
- **CMD-5** Passthrough MUST exec argv directly, never through a shell string.
- **CMD-6** Passthrough MUST propagate the child exit code.
- **CMD-7** `auth`, `secrets`, `setup`, OAuth, install, update, service, and
  backup MUST delegate in v0.1.
- **CMD-8** `config set`/`unset`/`edit` MUST delegate unless the gateway map
  supports the key.
- **CMD-9** `doctor` MUST stay read-only; repair actions delegate.
- **CMD-10** Human output MUST be stable enough to script; table columns and
  empty states are specified.

### 11.7 Output

- **OUT-1** `hb -z` MUST print final text only.
- **OUT-2** `--format stream-json` MUST emit one JSON object per line.
- **OUT-3** Records MUST include `system`, `text`, `tool_use`, `tool_result`,
  and terminal `result`.
- **OUT-4** `result.exit_code` MUST equal the process exit code.
- **OUT-5** stdout carries payload; diagnostics go to stderr.
- **OUT-6** No ANSI escapes in one-shot output when stdout is not a TTY.

### 11.8 TUI behavior

- **TUI-1** Alternate screen and raw mode only when stdin and stdout are TTYs.
- **TUI-2** Terminal MUST be restored on normal exit, error, panic, and signal.
- **TUI-3** Layout MUST include transcript, composer, status line, and overlay
  layer.
- **TUI-4** Markdown, fenced code, and unified diffs MUST render.
- **TUI-5** The composer MUST support multiline input, history, paste, and
  slash/path completion.
- **TUI-6** Keybindings MUST match the documented inventory.
- **TUI-7** Resize MUST send `terminal.resize` with columns.
- **TUI-8** Skins/themes MUST load from config and `~/.hermes/skins`.
- **TUI-9** `skin.changed` MUST repaint without restart.
- **TUI-10** Color MUST NOT be the only signal; `NO_COLOR` and ASCII fallback
  MUST work.
- **TUI-11** Empty, loading, streaming, error, and reconnecting states MUST be
  distinguishable.
- **TUI-12** No mouse interaction may be required.

### 11.9 Security

- **SEC-1** Never log tickets, tokens, API keys, passwords, or `.env` values.
- **SEC-2** Never write `state.db`, `config.yaml`, `.env`, or credentials in v1.
- **SEC-3** Approval is fail-closed.
- **SEC-4** `sudo`/`secret` input is no-echo.
- **SEC-5** Server requests are answered; no backend wait.
- **SEC-6** Tool output is treated as untrusted text, never executed.
- **SEC-7** Markdown links and escape sequences MUST NOT inject terminal control
  codes; sanitize control characters.
- **SEC-8** Logs and fixtures MUST pass the secret scan in CI.

### 11.10 Reliability

- **REL-1** Reconnect uses fresh attach and a new ticket every attempt.
- **REL-2** Replay deduplicates by `(session_id, seq)` and delta offset.
- **REL-3** Epoch change and truncation refetch history.
- **REL-4** Auth close codes are not retried as transient failures.
- **REL-5** Recovery is bounded; no reconnect storm.
- **REL-6** Owner lost while queued exits 3.
- **REL-7** A dropped in-flight turn is reported as unknown, never silently
  resent.
- **REL-8** Every failure path restores the terminal and closes the socket.

## 12. Command surface

Legend: **N** native, **G** gateway, **D** delegate, **P** passthrough.

| Command | v0.1 | v1.0 | Transport |
|---|---|---|---|
| `hb`, `hb chat` | N | N | G |
| `hb -z`, `--format stream-json` | N | N | G |
| `--version`, `--help` | N | N | offline |
| `doctor` | N read-only | N read-only | offline + attach probe |
| `config path`, `show` | N | N | offline / G |
| `config get/set/unset/edit` | G or D | G or D | G / D |
| `sessions list/show/resume/history/delete/title/export` | N | N | G |
| `model list/use` | — | N | G |
| `tools list/show/enable/disable` | — | N | G |
| `skills list/search/install/inspect` | — | N | G |
| `mcp list/add/remove/test/login` | — | N | G |
| `cron list/add/remove/pause/resume` | — | N | G |
| `status`, `logs` | — | N | G / D |
| `gateway install/start/stop/restart/status/logs` | D | D | D |
| `profile create/delete/use/rename` | D | D | D |
| `auth`, `secrets`, `setup`, OAuth | D | D | D |
| `update`, `uninstall`, `backup`, `migrate` | D | D | D |
| `sessions import/prune/repair` | D | D | D |
| completion, man pages | N | N | offline |
| unknown command | P | P | D |

`cli.exec` is a non-interactive fallback, not a general CLI replacement. Do not
use it where an RPC exists.

## 13. TUI specification

### 13.1 Layout

```text
┌ status: profile · model · session · gateway ────────────────┐
│ transcript                                                   │
│   user / assistant / reasoning / tool cards / diffs          │
│                                                              │
├──────────────────────────────────────────────────────────────┤
│ composer                                                     │
└ tokens · cost · queue · mode · hints ────────────────────────┘
```

Overlays: approval, clarify, slash palette, path completion, tool detail,
session switcher, help, fatal error. One overlay owns input at a time.

### 13.2 Keymap

| Key | Behavior |
|---|---|
| Enter | send |
| Alt/Ctrl+J, Shift+Enter | newline |
| Alt+V, Ctrl+V | image paste where supported |
| Ctrl+B | voice input (v1) |
| Ctrl+G | `$EDITOR` |
| Ctrl+S | stash composer (v1) |
| Ctrl+C | clear input; during turn interrupt; second press exits |
| Esc Esc | clear composer (v0.1); rewind is v1 and needs a pinned contract |
| Ctrl+T | live work monitor (v1) |
| Ctrl+R | dock toggle (v1) |
| Ctrl+D | exit |
| Ctrl+Z | suspend |
| Tab | accept / queue completion |
| `!` at start | shell mode (v1) |

Key handling must be identical across macOS, Linux, and Windows terminals; the
keymap table is the test oracle.

### 13.3 Rendering rules

- Assistant text: markdown with fenced code and unified diffs.
- Tool cards: name, one-line args, status, duration, summary; expand for full
  result, diff, todos, and risk findings.
- Thinking: dimmed, collapsible, never interleaved into final text.
- Errors: redacted, actionable, one line plus detail view.
- Long output: virtualized or bounded; never freeze the render loop.
- Control characters in model/tool output are sanitized.
- Links are shown as text; opening them is explicit.

### 13.4 States

| State | UI |
|---|---|
| disconnected | status shows gateway down; chat disabled |
| attaching | status spinner + cancel |
| ready | composer active |
| streaming | reply grows; Ctrl-C available |
| awaiting approval | modal, deny default |
| awaiting clarify | modal, all questions listed |
| reconnecting | banner, buffered input, no fake progress |
| failed | error card + exit code |
| exiting | restore terminal, no flicker |

## 14. Output contracts

### 14.1 One-shot

```text
hb -z "prompt"                              final text only
hb chat -q "prompt" --format stream-json    JSONL
```

Record shapes: `system`, `text`, `tool_use`, `tool_result`, `result`. The
terminal `result` includes `exit_code`, `session_id`, `status`, and optional
usage. Text records contain only model text, not tool noise.

### 14.2 Exit codes

| Code | Meaning |
|---:|---|
| 0 | turn or command completed |
| 1 | failed, partial, budget exhausted, or no text |
| 2 | usage / invocation error |
| 3 | session owner lost while queued |
| 75 | transient provider failure for a Kanban worker |
| 130 | interrupted by Ctrl-C |

Do not use 75 for ordinary failures. Do not return 0 for a turn with no text.
Discovery exit codes from `hermes gateway attach` are upstream failures, not
turn codes; print the message and map to 1 unless a more specific code applies.

## 15. Performance budgets

Targets, not claims. Every release report records the machine, command, and
numbers.

| Metric | Target | Gate |
|---|---:|---|
| Cold `hb --version` | < 30 ms | release |
| Idle RSS (attached, idle) | < 30 MB | release |
| Stripped release binary | < 15 MB | release |
| Event-to-render p95 | < 16 ms | release |
| Session-open latency | measure first | task 6 |
| Session list (100 rows) | measure first | task 6 |

No performance claim ships without a measurement in `verification/performance.md`.
Builds stay single-`target/`, and `cargo clean` runs after packaging.

## 16. Testing strategy

| Layer | Scope | Gate |
|---|---|---|
| Unit | errors, config precedence, argv mapping, keymap, markdown | every PR |
| Contract | attach, ready, describe, methods, events, approvals, replay | every PR |
| PTY | alternate screen restore, resize, approval, cancel, Ctrl-C | every PR touching TUI |
| Live smoke | real local gateway, one turn, one tool event | opt-in / release |
| Security | secret scan, ticket redaction, config write audit | every PR |
| Performance | startup, RSS, binary, render latency | release |
| Passthrough | argv, env, exit code, stdio | every PR touching compat |

Acceptance for the first slice:

1. `hb --version`, `hb doctor`, and `hb config path` work offline.
2. Attach parses ready state and rejects non-ready; no ticket in output.
3. Handshake order is ready → capabilities → describe before prompt.
4. Chat creates a session, streams text, interrupts, exits 130.
5. `hb -z` prints final text only; stream-json has a valid terminal record.
6. Approval denies by default and allows only on explicit choice.
7. Clarify answers all questions and skips correctly.
8. Reconnect gets a new ticket, replays, deduplicates, refetches on truncation.
9. Sessions list/resume/history/delete/title pass against fixtures.
10. `config get` matches `hermes config get` for a supported key.
11. Every fixture deserializes; every request validates against the schema.
12. Passthrough propagates argv and exit code.

## 17. Milestones

| Milestone | Scope | Exit criterion |
|---|---|---|
| M0 | Research, plan, scaffold, rules | done |
| M1 | Offline client: errors, config core, CLI shell, doctor, passthrough | `hb doctor`, `hb config path`, passthrough pass |
| M2 | Transport: attach, WS, JSON-RPC, capabilities, fixtures | handshake tests pass |
| M3 | Chat MVP: sessions, streaming, tools, approvals, clarify, one-shot | real local turn streams and renders |
| M4 | Parity: sessions, model, tools, skills, MCP, cron, config | command matrix P0 complete |
| M5 | Hardening: replay, PTY, security, performance, packaging | release candidate |

Dependency: M1 → M2 → M3 → M4 → M5. M2 and Rowan's TUI shell may overlap.
M3 needs M2 and the TUI. M4 needs M2. M5 needs all.

## 18. Work ownership

Every task has one owner. File ownership is in
[`agents/README.md`](agents/README.md); this table assigns the backlog.

| TODO | Owner | Package |
|---:|---|---|
| 6 | Rowan | R7 |
| 10 | Lyra | L1 |
| 11 | Rowan | R2 |
| 12 | Rowan | R1 |
| 14 | Rowan | R1 |
| 15, 16, 17, 20 | Lyra | L2 |
| 18, 19 | Rowan | R3 |
| 21, 22 | Lyra | L3 |
| 23, 25, 26, 28 | Lyra | L4 |
| 24, 27 | Lyra | L5 |
| 29, 30, 33 | Rowan | R5 |
| 31, 32 | Lyra | L6 |
| 34, 35 | Lyra wire; Rowan UI | L6 / R5 |
| 36–40 | Rowan | R4 |
| 41 | Rowan | R3 |
| 42, 43 | Rowan | R6 |
| 44 | Rowan | R7 |
| 45, 46 | Rowan | R2 |
| 47 | Lyra | L7 |
| 48, 49, 50 | Rowan | R7 |

Integrator tasks are in [`agents/buffy.md`](agents/buffy.md): spec control, PR
gate, live conformance, integration audit, security audit, performance gate,
release, repo hygiene, agent coordination, acceptance sign-off.

Do not edit another owner's paths. Interface changes go through the integrator.

## 19. Definition of done

A package is done only when:

- Changes are confined to owned paths.
- `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, and
  `cargo test` pass; docs-only packages run a consistency check.
- No mock code, placeholder output, or production fixture path remains.
- The branch is pushed to `origin` and a pull request is open against `main`.
- The pull request lists package ID, task IDs, commands run, exact results, and
  known gaps.
- `TODO.md` is updated by the integrator, not by the package owner.
- `CHANGELOG.md` has an entry under `Unreleased`.

## 20. Risks and open questions

| Risk | Mitigation |
|---|---|
| Protocol drift | Feature-gate on `runtime.describe`; golden fixtures |
| Ticket leakage | Newtype with redacted `Debug`; secret scan |
| Code SHA mismatch | Refuse attach; restart instruction |
| Config surface (345 keys) | Delegate unsupported keys |
| Remote gateway unverified | v0.1 local only |
| Windows service session | Refuse to start a gateway |
| Performance baseline missing | Task 6 before any target claim |
| Session export shape unknown | Capture fixture before implementing |
| `Esc Esc` semantics differ between sources | Pin before rewind ships; v0.1 clears |
| Typed coverage only P0 | Keep other methods as `Value` |
| ACP remains fallback | Not a terminal replacement |

Open questions:

- Exact `session.export` formats and file semantics.
- Full gateway config getter/setter key map.
- Remote gateway token/TLS flow.
- Image rendering protocols supported by target terminals.
- Ctrl+T monitor and Ctrl+R dock behavior in the Rust client.
- Older-owner `client.capabilities` negotiation edge cases.

## 21. Change control

- Protocol changes require an updated fixture and a change to
  `research/cli-rewrite-requirements.md` in the same pull request.
- Product behavior changes require a `SPEC.md` change and a `CHANGELOG.md`
  entry.
- The integrator owns merges, `TODO.md`, and release tags.
- The Python `hermes` fallback stays documented and working for every release.
