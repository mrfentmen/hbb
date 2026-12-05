# hbb — Product Specification

Status: research and scaffold complete; both interfaces are unimplemented.
Date: 2026-12-05.
Repository: `https://github.com/mrfentmen/hbb` (public).
Binary: `hb`.
Owners: Buffy (integrator/research), Lyra (backend/protocol), Rowan (CLI/TUI/release).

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
installation. It ships **two frontends over one backend**:

- **CLI** — the default, line-oriented interface: normal scrollback, stdin and
  stdout, line prompts. Scriptable and fast.
- **TUI** — an opt-in full-screen terminal UI: transcript, composer, status
  line, overlays, session tabs, mouse support, and live agent view.

Both use the same `hb-core`, `hb-protocol`, and `hb-rpc` crates, the same
gateway session, the same tools, and the same approvals. A session started in
one interface can be resumed in the other through the gateway.

The installed `hermes` binary remains the source of truth for the agent,
gateway, providers, tools, skills, sessions, storage, messaging adapters, and
updates. `hb` owns the terminal frontends and the gateway client.

## 2. Goals

- One binary that runs either interface; no Node.js or Python frontend at
  runtime.
- CLI default with fast cold start, clean stdout/stderr separation, and stable
  exit codes.
- TUI opt-in with streaming transcript, tool cards, approvals, clarify,
  reasoning, usage, session tabs, and agent view.
- Switch interfaces per invocation, by config, or by env var, with a clear
  fallback when the TUI cannot start.
- The same session, history, approvals, and tool events in both interfaces.
- One-shot mode for scripts: final text only, or stream JSON.
- Native coverage for the commands used daily: chat, sessions, config display,
  model, tools, skills, MCP, cron, doctor, status, logs.
- Full compatibility with `hermes-gateway-v1` as implemented by the installed
  gateway.
- Explicit, lossless passthrough to `hermes <command>` for everything not yet
  native.
- No writes to Hermes `state.db`, `config.yaml`, or `.env` in v1.
- Frontend patterns copied from the best terminal harnesses, implemented as
  clean-room Rust, not copied code or assets.

## 3. Non-goals

- Rewriting the Python agent loop, tools, providers, prompt engine, memory,
  compression, Kanban, or messaging adapters.
- Reimplementing gateway-owned session persistence.
- Replacing install, update, auth, OAuth, service management, or uninstall
  flows in v0.1.
- Supporting a Hermes version that does not advertise `hermes-gateway-v1`.
- Becoming a second source of truth for config schema or credentials.
- A GUI, web UI, IDE extension, mobile client, or desktop app.
- Remote gateway/app-server attach in v0.1. Local attach only; remote
  TLS/token behavior is unverified and is a research task.
- Runtime features that belong to Hermes or its plugins: LSP tooling, MCP
  channels, multi-model routing, share-link hosting, IDE context acquisition.
  `hbb` may expose them later only when the gateway/CLI exposes a contract.

## 4. Users and jobs

| User | Job | Success |
|---|---|---|
| Script author | Run one prompt and parse output | `hb -z`, stable stdout, JSONL, exit codes |
| Daily terminal user | Chat with the agent without leaving scrollback | CLI default, streaming text, line approvals |
| Interactive user | Watch tools, diffs, subagents, and sessions live | TUI with transcript, overlays, tabs, agent view |
| Multi-session user | Switch between sessions and projects | TUI session tabs; CLI `--resume` |
| Config debugger | Inspect profile and effective config | Masked values, correct precedence |
| Operator | Check gateway, logs, model state | Real state, no fake success |
| IDE user | Use ACP instead | Out of scope; ACP remains the fallback |

## 5. System boundary

```text
┌──────────────── hb (Rust) ────────────────┐
│ frontends                                 │
│   hb-cli  line CLI (default)              │
│   hb-tui  ratatui full-screen (opt-in)    │
│                                           │
│ shared                                    │
│   hb-rpc       attach, WebSocket, JSON-RPC│
│   hb-protocol  wire types, events         │
│   hb-core      paths, config, errors      │
│   hb-compat    hermes passthrough         │
└───────────────┬───────────────────────────┘
                │ WS hermes-gateway-v1
┌───────────────▼───────────────────────────┐
│ Hermes (Python, unchanged)                │
│ gateway · agent loop · providers · tools  │
│ sessions/state.db · cron · MCP · messaging│
└───────────────────────────────────────────┘
```

`hb` never opens `state.db`. It reads `config.yaml` and `.env` for display and
profile resolution; it writes neither in v1.

## 6. Architecture

| Crate | Owner | Responsibility |
|---|---|---|
| `hb-cli` | Rowan | clap surface, interface selection, dispatch, exit codes, CLI I/O, passthrough |
| `hb-core` | Lyra | paths, profile resolution, config read, `.env`, typed errors |
| `hb-protocol` | Lyra | P0 params/results, event enums, server-request types, fixtures |
| `hb-rpc` | Lyra | attach discovery, WebSocket, JSON-RPC, heartbeat, reconnect, replay |
| `hb-tui` | Rowan | ratatui app, layout, transcript, input, overlays, tabs, agent view |
| `hb-compat` | Rowan | `hermes` subprocess delegation and argv propagation |

Dependency direction: `hb-cli` → `hb-tui` / `hb-rpc` / `hb-core` /
`hb-compat`; `hb-tui` → `hb-protocol` / `hb-core`; `hb-rpc` →
`hb-protocol` / `hb-core`; no cycles. `hb-core` depends on none of the
frontends.

The gateway event stream is renderer-agnostic. `hb-rpc` publishes typed events;
each frontend decides how to render them. A frontend must never be required for
protocol correctness.

Async model: one Tokio runtime in `hb-cli`. The RPC task owns the socket and
pending map. The active frontend receives events over a channel and never
blocks the socket. Shutdown cancels the RPC task and restores terminal state.

## 7. Interface selection

Precedence, highest first:

1. `--tui` or `--cli` on the command line.
2. `HB_INTERFACE=cli|tui`.
3. `display.interface: cli|tui` in the selected profile's `config.yaml`.
4. Default: `cli`.

Commands:

```bash
hb                 # CLI (unless config/env says tui)
hb --tui           # TUI for this invocation
hb tui             # explicit TUI subcommand
hb --cli           # force CLI when config says tui
hb chat --tui      # TUI chat
hb -z "prompt"     # one-shot, always CLI output
```

- `-z` and `--format stream-json` MUST never launch the TUI.
- `--tui` with non-TTY stdin or stdout MUST print a diagnostic and fall back to
  CLI; if a prompt is present, one-shot.
- A TUI crash MUST not lose the session; print the session id and fall back on
  the next invocation.
- `hb --tui` and `hb --cli` MUST share the same session store and propagation
  rules.

## 8. Lifecycle and flows

### 8.1 Startup

1. Parse global flags: `--profile`, `--tui`, `--cli`, `--log-file`, `--format`,
   version/help.
2. Resolve the interface: flag → env → config → CLI.
3. Resolve Hermes home and profile. A missing named profile is an error.
4. Read `config.yaml` and `.env` for display values; never print secrets.
5. Offline commands (`doctor`, `config path`, version, help, completion,
   passthrough) run without a gateway and without a TUI.
6. Otherwise discover the gateway with `hermes gateway attach --json`.
7. Connect, handshake, describe runtime, then create or resume a session.
8. Start the chosen frontend.

### 8.2 First interactive turn

```text
hb [--tui]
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

### 8.3 Streaming

- Text deltas append to the active assistant segment.
- A `message.delta` with `text: null` closes the segment; it is not empty text.
- Replayed deltas are deduplicated by `(turn_id, segment, offset)`, where offset
  is UTF-16 code units.
- CLI: tool events print single-line summaries to stderr.
- TUI: tool events update cards with name, args, status, duration, result, and
  inline diff.
- `message.complete` finalizes usage, status, and the turn outcome.

### 8.4 Interrupt

- First Ctrl-C during a turn sends `session.interrupt`.
- Second Ctrl-C exits with code 130 after terminal restore.
- In the CLI, Ctrl-C on a non-empty line clears the draft first.
- In the TUI, Ctrl-C on a non-empty draft clears it first; approval/clarify
  dismissal denies/cancels.

### 8.5 Reconnect

1. Re-run attach; never reuse the ticket.
2. Repeat `gateway.ready` → `client.capabilities` → `runtime.describe`.
3. For each active session call `session.events.since {last_seen}`.
4. Buffer live frames during replay; apply only `seq > last_seen`.
5. Redeliver `open_requests` with the same ids.
6. On epoch change or `truncated: true`, clear watermarks and refetch
   `session.history`.

Backoff is 1–30 s with jitter. Close codes `4401`/`4403` are auth/profile
failures, not transient. Recovery is bounded to 3 attempts in 60 s.

### 8.6 Shutdown

- CLI: leave scrollback intact; restore echo/cursor after secret prompts.
- TUI: leave alternate screen, disable raw mode and mouse capture, restore the
  cursor.
- Send no fake completion; an in-flight turn is reported as unknown.
- Flush logs, close the socket, exit with the mapped code.

### 8.7 One-shot

```bash
hb -z "prompt"                          # final text only
hb chat -q "prompt" --format stream-json # JSONL records
```

One-shot still performs the full attach/handshake/session flow. It prints no
banner, spinner, TUI frame, or tool noise unless `--format stream-json` is
selected.

### 8.8 Switching interfaces

- The gateway session is shared. `hb --tui --resume <id>` attaches the TUI to a
  CLI session and vice versa.
- Switching is per invocation; a live in-process handoff is not required in
  v0.1.
- Session options are frozen at creation by the gateway; a switch cannot change
  model/provider/toolsets for an existing session.
- The TUI MUST name the session id on fatal error so the user can resume in the
  CLI.

## 9. Protocol contract

The complete evidence is in
[`research/cli-rewrite-requirements.md`](research/cli-rewrite-requirements.md).
This section fixes the client's obligations.

### 9.1 Attach discovery

Command: `hermes gateway attach --json [--start] [--recover]`, run with the
selected `HERMES_HOME`.

Parse at least `url`, `protocols`, ticket, `state`, and `message`. Use `url`
and `protocols` verbatim; never rebuild the WebSocket URL. The ticket is a
single-use WebSocket subprotocol: obtain a new one for every connect, never
cache it, never log it.

If `state != "ready"` or the ticket is absent, print the upstream message and
stop. Do not start a gateway on a Windows service session where the client
cannot see the user desktop (`start_context.windows_service_session`).

### 9.2 Handshake

1. Receive `gateway.ready` (skin, replay epoch, heartbeat, authority).
2. Send `client.capabilities {server_requests:true}`.
3. Call `runtime.describe`; use its capabilities and `session_create`
   parameters to gate optional fields.
4. Start `gateway.ping` only when advertised: every 15 s, 45 s deadline.

### 9.3 Framing

JSON-RPC 2.0 over one WebSocket. Requests carry monotonically increasing ids;
responses may arrive out of order. Notifications carry no id. Events arrive as
`event` notifications with `{type, payload, session_id, seq, replay_epoch}`.

- Params are closed: unknown keys are rejected by the gateway with `4000`.
- Results are open: ignore unknown fields; never use `deny_unknown_fields` on
  results.
- Answer every server request exactly once.
- Unknown server method: `-32601`. Handler failure: `-32603`.
- Preserve `error.data.reason`; never collapse distinct refusals.

### 9.4 P0 methods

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
  retry. Strip `cols` before create.
- `session.resume` / `session.activate` become `session.resume` with
  `display_projection: true` unless messages are omitted. Map
  `display_messages` for rendering; keep `stored_messages` for rewind.
- `prompt.submit`, `session.steer`, and `session.redirect` map an optional
  client `submission_id` to `input_id`.
- `session.history` is the transcript method. `session.transcript` does not
  exist.

Methods outside P0 stay `serde_json::Value` until a command family is ported.

### 9.5 Events

Required: `gateway.ready`, `message.start`, `message.delta`, `message.interim`,
`reasoning.delta`, `reasoning.available`, `message.complete`, `tool.generating`,
`tool.start`, `tool.progress`, `tool.complete`, `tool.output_risk`,
`status.update`, `session.usage`, `session.title`, `session.info`, `error`,
`notice`, `approval.cancelled`, `request.cancel`, `session.reclaimed`,
`sessions.changed`, `skin.changed`, `todo.updated`.

Unknown event types are ignored and logged at debug level; they must not crash
either frontend or drop the socket.

### 9.6 Server-to-client requests

| Method | Client response |
|---|---|
| `approval` | `{choice:"once"|"session"|"always"|"deny", reason?}` |
| `clarify` | `{answers:{qid:string|null}, outcome?}` |
| `sudo` | `{value:string}`; empty = skipped |
| `secret` | `{value:string}`; empty = skipped |
| `vault.unlock_prompt` | `{value:string}` |
| `vault.code` | `{value:string}` |
| `vault.save_login` | `{value: JSON string}` |

Shared policy:

- Approval defaults to deny on dismiss, timeout, EOF, empty input, or interrupt.
- Show the redacted command, description, offered choices, and risk line.
- Clarify with multiple questions answers all or returns cancel-all; null means
  skipped.
- `sudo`, `secret`, and vault prompts use no-echo input. If unimplemented,
  answer `-32601` immediately.
- Desktop-only requests (`setup_beat`, `preview.*`, `terminal.read`,
  `window.read`, `theme.*`, `tour`, `display.install.sudo`) always get
  `-32601`.
- `request.cancel` withdraws an open prompt by id.
- On reconnect, redeliver `open_requests` with the same ids.

### 9.7 Error codes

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

### 9.8 Version and code SHA

Attach reports `endpoint.code_sha`. Do not attach to a gateway whose SHA differs
from the client's expected code SHA after an update; ask the user to restart the
gateway. Feature-gate protocol additions on `runtime.describe`; an older
gateway must fail loudly.

## 10. Data ownership

| Data | Read | Write |
|---|---|---|
| `state.db` | never directly | never |
| `config.yaml` | yes, for display and profile selection | no in v1 |
| `.env` | yes, for display and credential presence | no |
| `active_profile` | yes | no in v1 |
| `profile.yaml` | yes, as metadata only | no |
| Logs | append to selected log file | redacted only |
| Gateway ticket | in memory only | never |
| TUI history/layout state | local cache only | no secrets |

Sessions are created, resumed, renamed, exported, and deleted through the
gateway. `hb` does not become a second persistence layer.

## 11. Profiles and config

Resolution order, highest priority first:

1. CLI `--profile`.
2. `HERMES_PROFILE` / environment (as implemented by Hermes).
3. `<root>/active_profile`.
4. Default profile.

Root: `$HERMES_HOME`, else `$HOME/.hermes`. Named profile root:
`<root>/profiles/<name>`. `profile.yaml` is per-profile metadata; it is not the
sticky selector. A missing named profile is an error.

Config precedence: CLI → `<home>/config.yaml` → `<home>/.env` → defaults.
Export the selected `HERMES_HOME` to every child process.

`hb config show` and `get` mask values. `set`/`unset`/`edit` delegate in v1
unless the gateway getter/setter map supports the key. No Rust path writes
`config.yaml`, `.env`, or credentials.

## 12. Functional requirements

### 12.1 Offline commands

- **OFF-1** `hb --version` MUST print the workspace version and exit 0.
- **OFF-2** help for both interfaces MUST work with no gateway.
- **OFF-3** `hb doctor` MUST check home path, config presence, gateway
  discovery, and credential presence by name only; no repair.
- **OFF-4** `hb config path` MUST use `hb-core` resolution.
- **OFF-5** Completion and man pages MUST generate without a gateway.
- **OFF-6** Unknown commands MUST delegate to `hermes` with inherited stdio.

### 12.2 Connection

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

### 12.3 Chat and streaming

- **CHAT-1** `hb` and `hb chat` MUST start the selected interface on a TTY.
- **CHAT-2** Both interfaces MUST render streamed assistant text incrementally.
- **CHAT-3** Reasoning, usage, status, notices, and errors MUST be renderable.
- **CHAT-4** Tool start, progress, complete, result, and inline diff MUST render
  as single-line summaries in the CLI and cards in the TUI.
- **CHAT-5** Raw JSON MUST NOT be the default rendering for tool results.
- **CHAT-6** A null delta MUST close the segment, not print an empty token.
- **CHAT-7** Replayed deltas MUST NOT duplicate text.
- **CHAT-8** `message.complete` MUST set the final turn status and usage.
- **CHAT-9** Ctrl-C MUST send `session.interrupt`; a second Ctrl-C MUST exit.
- **CHAT-10** An interrupted ambiguous turn MUST be reported as unknown.
- **CHAT-11** Queue, steer, and redirect MUST use the verified RPCs.
- **CHAT-12** A turn with no text MUST NOT exit 0.

### 12.4 Sessions

- **SESS-1** Create MUST send a UUID `request_id` and reuse it on ambiguous
  retry.
- **SESS-2** List, show, resume, history, delete, title, and export MUST use
  gateway RPCs.
- **SESS-3** Resume MUST map `display_messages` and retain stored messages.
- **SESS-4** History MUST be fetched with `session.history`.
- **SESS-5** Session IDs and titles MUST be printed exactly as returned.
- **SESS-6** Delete MUST require confirmation unless `--yes` is passed.
- **SESS-7** Export MUST use the captured canonical format.
- **SESS-8** `sessions.changed` MUST invalidate the local list cache.
- **SESS-9** Both interfaces MUST be able to resume the same session.

### 12.5 Approvals, clarify, secrets

- **APPR-1** Approval MUST default to deny.
- **APPR-2** Dismiss, timeout, EOF, empty input, and interrupt MUST deny.
- **APPR-3** The prompt MUST show redacted command, choices, and risk.
- **APPR-4** The response MUST use the same request id.
- **APPR-5** `approval.pending` and `open_requests` MUST be redelivered after
  reconnect.
- **APPR-6** Clarify MUST answer all questions or cancel-all; null = skipped.
- **APPR-7** `sudo`, `secret`, and vault input MUST be no-echo or `-32601`.
- **APPR-8** Desktop-only requests MUST get `-32601`.

### 12.6 Commands and parity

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
- **CMD-10** Human output MUST be stable enough to script.

### 12.7 Output

- **OUT-1** `hb -z` MUST print final text only.
- **OUT-2** `--format stream-json` MUST emit one JSON object per line.
- **OUT-3** Records MUST include `system`, `text`, `tool_use`, `tool_result`,
  and terminal `result`.
- **OUT-4** `result.exit_code` MUST equal the process exit code.
- **OUT-5** stdout carries payload; diagnostics go to stderr.
- **OUT-6** No ANSI escapes in one-shot output when stdout is not a TTY.

### 12.8 CLI behavior

- **CLI-1** The CLI MUST be line-oriented: no alternate screen, raw mode, mouse
  tracking, panes, or full-screen layout.
- **CLI-2** Assistant text MUST stream to stdout; prompt, status, tool progress,
  and diagnostics MUST go to stderr.
- **CLI-3** Markdown, fenced code, and unified diffs MUST render as ANSI on a
  TTY and plain text otherwise.
- **CLI-4** The line editor MUST support history, paste, and slash/path
  completion.
- **CLI-5** Key handling MUST match the CLI key table.
- **CLI-6** Terminal width MUST drive wrapping; SIGWINCH MUST send
  `terminal.resize` when a session is attached.
- **CLI-7** `NO_COLOR`, `TERM=dumb`, and non-TTY output MUST disable color.
- **CLI-8** Approvals MUST be line prompts on stderr with deny as the default.
- **CLI-9** Clarify MUST be numbered line prompts; all answers or cancel-all.
- **CLI-10** Terminal state MUST be unchanged on exit; echo and cursor MUST be
  restored after secret prompts, panic, or signal.
- **CLI-11** Interactive CLI MUST not start when stdin or stdout is not a TTY;
  use one-shot or passthrough instead.
- **CLI-12** No mouse interaction may be required.

### 12.9 TUI behavior

- **TUI-1** TUI MUST be opt-in through flag, env, or config.
- **TUI-2** Alternate screen and raw mode ONLY when stdin and stdout are TTYs.
- **TUI-3** Terminal MUST be restored on normal exit, error, panic, and signal.
- **TUI-4** Layout MUST include session tabs, transcript, composer, status line,
  and overlay layer.
- **TUI-5** Markdown, fenced code, unified diffs, and LaTeX SHOULD render.
- **TUI-6** The composer MUST support multiline input, history, paste,
  slash/path completion, and `@` file references with optional line ranges.
- **TUI-7** Keybindings MUST match the documented TUI table and SHOULD be
  user-configurable.
- **TUI-8** Resize MUST send `terminal.resize` with columns.
- **TUI-9** Skins/themes MUST load from config and `~/.hermes/skins`.
- **TUI-10** `skin.changed` MUST repaint without restart.
- **TUI-11** Approvals, clarify, model picker, session picker, rewind, help, and
  command palette MUST render as overlays.
- **TUI-12** Session tabs and a background agent view MUST show live state and
  allow attach/stop/steer.
- **TUI-13** Transcript search MUST find prompts, replies, and tool text.
- **TUI-14** `!` shell mode SHOULD run a real local PTY so interactive commands
  work; it MUST be opt-in and approved.
- **TUI-15** Notifications and auto-recap MUST be optional.
- **TUI-16** Mouse MUST be optional; keyboard-only MUST reach every action.
- **TUI-17** A TUI launch failure MUST print a diagnostic and fall back to CLI
  without losing the session id.

### 12.10 Security

- **SEC-1** Never log tickets, tokens, API keys, passwords, or `.env` values.
- **SEC-2** Never write `state.db`, `config.yaml`, `.env`, or credentials in v1.
- **SEC-3** Approval is fail-closed in both interfaces.
- **SEC-4** `sudo`/`secret` input is no-echo.
- **SEC-5** Server requests are answered; no backend wait.
- **SEC-6** Tool/model output is untrusted text, never executed.
- **SEC-7** Control characters and escape sequences MUST be sanitized before
  terminal rendering.
- **SEC-8** Logs and fixtures MUST pass the secret scan in CI.
- **SEC-9** The TUI mouse mode MUST NOT leak selected text or clipboard data.

### 12.11 Reliability

- **REL-1** Reconnect uses fresh attach and a new ticket every attempt.
- **REL-2** Replay deduplicates by `(session_id, seq)` and delta offset.
- **REL-3** Epoch change and truncation refetch history.
- **REL-4** Auth close codes are not retried as transient failures.
- **REL-5** Recovery is bounded; no reconnect storm.
- **REL-6** Owner lost while queued exits 3.
- **REL-7** A dropped in-flight turn is reported as unknown, never silently
  resent.
- **REL-8** Every failure path restores terminal state and closes the socket.

### 12.12 Interface switching

- **SW-1** `--tui` and `--cli` MUST override env and config.
- **SW-2** `HB_INTERFACE` MUST override config.
- **SW-3** `display.interface` MUST be read from `hb-core`, not a local copy.
- **SW-4** `-z`/stream-json MUST ignore TUI selection.
- **SW-5** Non-TTY TUI selection MUST fall back with a diagnostic.
- **SW-6** Both interfaces MUST resume the same session id.
- **SW-7** A TUI fatal error MUST print the session id.
- **SW-8** Selection MUST NOT mutate `config.yaml`.

## 13. Frontend specifications

### 13.1 CLI interaction

```text
$ hb
profile: default  model: ...  gateway: ready
> explain this repo
...assistant text streams here...
[tool] terminal: git status  ok  0.2s
> /sessions
...
```

- Prompt, status, tool progress, and diagnostics go to stderr.
- Assistant text goes to stdout as it arrives.
- No boxed layout, transcript pane, composer pane, or status bar.

CLI input:

| Key | Behavior |
|---|---|
| Enter | send |
| Ctrl-J | newline |
| Ctrl-C | clear line; during turn interrupt; second exits |
| Ctrl-D | exit on empty line |
| Ctrl-G | open `$EDITOR` for a multiline prompt |
| Tab | complete slash/path |
| Esc Esc | clear the current line |
| `!` at start | shell mode (v1) |

CLI output:

- Markdown, fenced code, and unified diffs render as ANSI when stdout is a TTY.
- Tool results show summary, result text, and inline diff; raw JSON only with
  `--verbose`.
- Long output is truncated with a hint; no scrolling pane.
- Links are printed as text; opening is explicit.

### 13.2 TUI layout

```text
┌ session tabs: 1 main · 2 review · + ────────────────────────┐
│ transcript                                                   │
│   user / assistant / reasoning / tool cards / diffs          │
│                                                              │
├──────────────────────────────────────────────────────────────┤
│ composer                                                     │
└ model · ctx · cost · branch · queue · agents · hints ────────┘
```

Overlays: approval, clarify, model picker, session picker, rewind, help,
command palette, transcript search, agent view. One overlay owns input at a
time.

### 13.3 TUI keymap

| Key | Behavior |
|---|---|
| Enter | send |
| Alt/Ctrl+J, Shift+Enter | newline |
| Alt+V, Ctrl+V | text paste, image fallback |
| Ctrl+B | voice input when enabled |
| Ctrl+G | `$EDITOR` |
| Ctrl+S | stash/restore draft |
| Ctrl+C | clear draft; during turn interrupt; second exits |
| Esc Esc | backtrack/rewind when empty; clear draft when non-empty |
| Ctrl+T | live work monitor / agent view |
| Ctrl+R | toggle work dock |
| Ctrl+X | session switcher |
| Ctrl+P | command palette |
| Ctrl+O | transcript viewer |
| Ctrl+F | transcript search |
| Ctrl+D | exit |
| Ctrl+Z | suspend |
| Tab | accept completion or queue while busy |
| `!` at start | shell mode |
| `@` | file reference |

The keymap SHOULD be user-configurable. Any key not available in the terminal
MUST have a command-palette action.

### 13.4 TUI rendering

- Assistant text: markdown, fenced code, unified diffs, LaTeX fallback.
- Tool cards: name, args, status, duration, summary; expand for result, diff,
  todos, risk.
- Thinking: dimmed, collapsible, never interleaved into final text.
- Errors: redacted, actionable, one line plus detail.
- Long output: virtualized or bounded; never freeze the render loop.
- Inline images where the terminal supports them; text fallback otherwise.
- Control characters sanitized.
- Light/dark detection with explicit override.

### 13.5 TUI overlays and productivity

- Command palette: every action reachable without memorizing a key.
- `@` file references: fuzzy path search, optional `#start-end` range.
- Transcript search: prompts, replies, tool names, and tool text.
- Rewind/fork: use gateway session operations; never mutate `state.db`.
- Session tabs: live sessions in this process, attach/close/new.
- Agent view: subagent and background task state, attach/stop/steer.
- Shell drawer: local PTY, explicit approval, not a model turn.
- Notifications: OSC 9 / BEL / native, opt-in.
- Auto-recap: opt-in, only while unfocused.

### 13.6 Shared approval behavior

CLI prompt:

```text
approval required
command: rm -rf build
risk: destructive
[a]llow once  [s]ession  [A]lways  [d]eny (default)
>
```

TUI overlay: same content and choices, arrow/key navigation, default deny.

Empty input, EOF, Ctrl-C, unknown choice, dismiss, or timeout denies. Clarify
uses one numbered question at a time in the CLI and a multi-question overlay in
the TUI. `sudo`/`secret` uses no-echo input in both.

### 13.7 Terminal behavior

- CLI: no alternate screen, raw mode, or mouse capture.
- TUI: alternate screen and raw mode only on TTY; mouse optional and off by
  default in tmux/SSH unless enabled.
- Honor `NO_COLOR`, `TERM=dumb`, and non-TTY stdout for both.
- Use terminal width for wrapping; send `terminal.resize` on SIGWINCH.
- Restore echo and cursor after secret prompts, panic, or signal.
- Color is never the only signal.

### 13.8 States

| State | CLI | TUI |
|---|---|---|
| disconnected | stderr status | status line |
| attaching | status line | banner/progress |
| ready | prompt | composer active |
| streaming | text on stdout | transcript grows |
| awaiting approval | line prompt | modal |
| awaiting clarify | numbered prompts | modal |
| reconnecting | status line | banner, buffered input |
| failed | error + exit code | error card + exit code |
| exiting | no screen clear | alternate screen restored |

## 14. Command surface

Legend: **N** native, **G** gateway, **D** delegate, **P** passthrough.

| Command | v0.1 | v1.0 | Transport |
|---|---|---|---|
| `hb`, `hb chat` (CLI) | N | N | G |
| `hb --tui`, `hb tui` | N | N | G |
| `hb --cli` override | N | N | G |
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

`cli.exec` is a non-interactive fallback, not a general CLI replacement.

## 15. Output contracts

### 15.1 One-shot

```text
hb -z "prompt"                              final text only
hb chat -q "prompt" --format stream-json    JSONL
```

Record shapes: `system`, `text`, `tool_use`, `tool_result`, `result`. The
terminal `result` includes `exit_code`, `session_id`, `status`, and optional
usage.

### 15.2 Exit codes

| Code | Meaning |
|---:|---|
| 0 | turn or command completed |
| 1 | failed, partial, budget exhausted, or no text |
| 2 | usage / invocation error |
| 3 | session owner lost while queued |
| 75 | transient provider failure for a Kanban worker |
| 130 | interrupted by Ctrl-C |

Do not use 75 for ordinary failures. Do not return 0 for a turn with no text.

## 16. Performance budgets

Targets, not claims. Every release report records the machine, command, and
numbers.

| Metric | Target | Gate |
|---|---:|---|
| Cold `hb --version` | < 30 ms | release |
| CLI first prompt after attach | measure first | task 6 |
| TUI first frame | measure first | task 49 |
| Idle CLI RSS | < 30 MB | release |
| Idle TUI RSS | measure first | task 49 |
| Stripped release binary | < 15 MB | release |
| Event-to-render p95 (both) | < 16 ms | release |
| Session-open latency | measure first | task 6 |

No performance claim ships without a measurement in
`verification/performance.md`. Builds stay single-`target/`, and `cargo clean`
runs after packaging.

## 17. Testing strategy

| Layer | Scope | Gate |
|---|---|---|
| Unit | errors, config precedence, argv mapping, key handling, markdown | every PR |
| Contract | attach, ready, describe, methods, events, approvals, replay | every PR |
| CLI PTY | prompt, line approval, cancel, Ctrl-C, width, no alternate screen | every PR touching CLI I/O |
| TUI PTY | alternate screen restore, resize, overlays, tabs, mouse-off path | every PR touching TUI |
| Switch | flag/env/config precedence, non-TTY fallback, session resume | every PR touching interface selection |
| Live smoke | real local gateway, one CLI turn, one TUI turn | opt-in / release |
| Security | secret scan, ticket redaction, config write audit, escape sanitize | every PR |
| Performance | startup, RSS, binary, render latency per interface | release |
| Passthrough | argv, env, exit code, stdio | every PR touching compat |

Acceptance for the first slice:

1. `hb --version`, `hb doctor`, and `hb config path` work offline.
2. Attach parses ready state and rejects non-ready; no ticket in output.
3. Handshake order is ready → capabilities → describe before prompt.
4. CLI creates a session, streams text, interrupts, exits 130.
5. `hb -z` prints final text only; stream-json has a valid terminal record.
6. Approval denies by default and allows only on explicit choice.
7. Clarify answers all questions and skips correctly.
8. Reconnect gets a new ticket, replays, deduplicates, refetches on truncation.
9. Sessions list/resume/history/delete/title pass against fixtures.
10. `config get` matches `hermes config get` for a supported key.
11. Every fixture deserializes; every request validates against the schema.
12. Passthrough propagates argv and exit code.
13. `hb --tui` starts the TUI on a TTY and restores the terminal on exit.
14. `HB_INTERFACE=tui` selects the TUI; `--cli` overrides it.
15. TUI resumes a CLI session and CLI resumes a TUI session.
16. Non-TTY `--tui` prints a diagnostic and falls back.

## 18. Milestones

| Milestone | Scope | Exit criterion |
|---|---|---|
| M0 | Research, plan, scaffold, rules, harness survey | done |
| M1 | Offline client: errors, config core, CLI shell, interface selector, doctor, passthrough | `hb doctor`, `hb config path`, switch precedence pass |
| M2 | Transport: attach, WS, JSON-RPC, capabilities, fixtures | handshake tests pass |
| M3 | CLI chat MVP: sessions, streaming, tools, approvals, clarify, one-shot | real local CLI turn streams and renders |
| M4 | TUI MVP: app shell, transcript, composer, overlays, switch, session resume | real local TUI turn streams and restores |
| M5 | Parity: commands, tabs, agent view, palette, search, shell drawer | command matrix and TUI productivity pass |
| M6 | Hardening: replay, PTY, security, performance, packaging | release candidate |

Dependency: M1 → M2 → M3 → M4 → M5 → M6. M4 needs M2/M3. M5 needs M4.

## 19. Work ownership

Every task has one owner. File ownership is in
[`agents/README.md`](agents/README.md); the planned file map is
[`FILEMAP.md`](FILEMAP.md).

| TODO | Owner | Package |
|---:|---|---|
| 6 | Rowan | R7 |
| 10 | Lyra | L1 |
| 11 | Rowan | R2 |
| 12, 14 | Rowan | R1 |
| 15, 16, 17, 20 | Lyra | L2 |
| 18, 19 | Rowan | R3 |
| 21, 22 | Lyra | L3 |
| 23, 25, 26, 28 | Lyra | L4 |
| 24, 27 | Lyra | L5 |
| 29, 30, 33 | Rowan | R5 |
| 31, 32 | Lyra | L6 |
| 34, 35 | Lyra wire; Rowan CLI/TUI prompts | L6 / R5 |
| 36–40 | Rowan | R4 |
| 41 | Rowan | R3 |
| 42, 43 | Rowan | R6 |
| 44 | Rowan | R7 |
| 45, 46 | Rowan | R2 |
| 47 | Lyra | L7 |
| 48, 49, 50 | Rowan | R7 |
| 51–54 | Rowan | R8 |
| 55–57 | Rowan | R9 |
| 58, 59, 60, 61 | Rowan | R10 |
| 62, 68, 70 | Rowan | R11 |
| 63, 65, 67 | Buffy | B11 |
| 64 | Buffy | B12 |
| 66 | Lyra | L8 |
| 69 | Lyra | L8 |

Integrator tasks are in [`agents/buffy.md`](agents/buffy.md): spec control, PR
gate, live conformance, integration audit, security audit, performance gate,
release, repo hygiene, agent coordination, acceptance sign-off, harness
research, frontend parity sign-off.

Do not edit another owner's paths. Interface changes go through the integrator.

## 20. Definition of done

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

## 21. Risks and open questions

| Risk | Mitigation |
|---|---|
| Protocol drift | Feature-gate on `runtime.describe`; golden fixtures |
| Ticket leakage | Newtype with redacted `Debug`; secret scan |
| Code SHA mismatch | Refuse attach; restart instruction |
| Config surface (345 keys) | Delegate unsupported keys |
| Remote gateway unverified | v0.1 local only |
| Windows service session | Refuse to start a gateway |
| Terminal escape injection | Sanitize before rendering |
| TUI scope creep | Frontend-only features; runtime gaps stay delegated |
| Two renderers diverge | Shared event/state contract and switch tests |
| TUI crash loses work | Gateway session survives; print session id |
| Terminal compatibility | Matrix test across macOS/Linux/Windows/tmux/SSH |
| Performance baseline missing | Task 6/49 before any target claim |
| Session export shape unknown | Capture fixture before implementing |
| `Esc Esc` semantics differ | Empty=rewind, draft=clear; pin before ship |
| Typed coverage only P0 | Keep other methods as `Value` |
| ACP remains fallback | Not a terminal replacement |

Open questions:

- Exact `session.export` formats and file semantics.
- Full gateway config getter/setter key map.
- Remote gateway token/TLS and app-server attach.
- TUI testing strategy: PTY golden frames vs. pure state snapshots.
- Keymap configuration format and conflict handling.
- `@` file reference semantics: read locally or via gateway tool.
- PTY shell drawer security boundary and approval model.
- Session tabs: one process, multiple gateway sessions; resource limits.
- Inline image protocols and fallback order.
- Windows ConPTY behavior for the TUI and shell drawer.
- Accessibility: screen-reader-safe mode and high-contrast themes.

## 22. Change control

- Protocol changes require an updated fixture and a change to
  `research/cli-rewrite-requirements.md` in the same pull request.
- Product behavior changes require a `SPEC.md` change and a `CHANGELOG.md`
  entry.
- Frontend patterns from other harnesses are clean-room; do not copy code,
  assets, or licensed text.
- The integrator owns merges, `TODO.md`, and release tags.
- The Python `hermes` fallback stays documented and working for every release.
