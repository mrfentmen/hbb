# hbb — Product Specification

Status: Option B pivot. Parity base imported at `09c3003`; contracts frozen
and drift-tested; M1 runtime slice in progress. `main` at `5ec601e`.
Date: 2026-12-06.
Repository: `https://github.com/mrfentmen/hbb` (public).
Binary: `hbb`; a `hermes` compatibility alias is added after the command
surface is stable.
Parity target: Hermes Agent **v0.23.6** (2026.9.24), commit
`a6d60eda2aa6d0bf59189a79647ca8e35600a141`.
Base: [`1deat0r/hermes-agent-rust`](https://github.com/1deat0r/hermes-agent-rust),
MIT, pinned upstream `5d59366`, retargeted to the local install.

This document is the product contract. When code and this document disagree,
the parity ledger and the upstream oracle win for behavior, and this document
wins for product scope. Changes require a pull request and a `CHANGELOG.md`
entry.

Requirement words: **MUST** is required for the named milestone, **SHOULD** is
expected unless a documented reason blocks it, **MAY** is optional.

---

## 1. Product

`hbb` is a native Rust reimplementation of Hermes Agent. It is not a gateway
client and not a frontend wrapper. The Rust process owns:

- configuration, profiles, and credentials;
- SQLite session state and search;
- provider selection and streaming;
- prompt assembly and context budgeting;
- the agent loop, tool dispatch, approvals, and interrupts;
- the CLI;
- later, the gateway server, cron, ACP, TUI, and messaging adapters.

The Python `hermes` tree is used to generate oracles and compare behavior
during development. It is not a runtime dependency. A user installs `hbb` and
does not need Python, `uv`, Node, or a virtual environment for the core agent.

## 2. Fidelity contract

“1:1” is defined at the observable-contract level:

1. **CLI surface** — same commands, flags, help, output shape, and exit codes.
2. **On-disk formats** — `~/.hermes`, `config.yaml`, `.env`, `auth.json`,
   `state.db` schema, session files, skills/plugins directories.
3. **Wire protocols** — provider APIs, gateway protocol, MCP, ACP, and platform
   APIs.
4. **Provider behavior** — same endpoints, model routing, message shapes,
   streaming, retries, and error classes.
5. **Tool behavior** — same names, JSON schemas, inputs, outputs, and error
   text.
6. **Behavioral equivalence** — path resolution, environment precedence,
   timezone handling, fail-open/fail-closed choices, and lifecycle semantics.

Non-goals of fidelity:

- reproducing Python docstrings, Pydantic internals, or line-for-line code;
- reproducing the Python packaging stack (`uv`, `npm`, Electron) in the core;
- exact Ink TUI pixels;
- Python plugin runtime compatibility in the core (see §15.5);
- hidden internal error types that are not observable.

## 3. Scope

### 3.1 First milestone (M1)

A real, no-Python vertical slice:

- `hbb --version`, `doctor`, `config path`, `config show --masked`;
- `sessions list` against a read-only copy of the existing `state.db`;
- one real provider transport and streaming text;
- prompt assembly with the documented Hermes files and tool schemas;
- one agent turn with one tool call and an approval prompt;
- session creation, message append, list, and resume on a disposable DB;
- line-oriented `hbb chat` and `hbb -z`;
- stable exit codes and no secret leakage.

### 3.2 Later milestones

- M2: core command parity, config writes with backup, real session writes,
  approvals/clarify, interrupt/steer.
- M3: tool parity, MCP client, skills, memory, search, web/browser tools.
- M4: gateway server (`hermes-gateway-v1`), cron, ACP.
- M5: messaging platform adapters, plugins, batch/trajectory.
- M6: TUI, desktop, install/update.
- M7: full ledger closure and release hardening.

### 3.3 Non-goals for M1

- all 70 CLI commands;
- gateway, cron, ACP, messaging, TUI, desktop;
- plugin marketplace, skills marketplace, voice, browser automation;
- full compression/subagents/kanban/checkpoints;
- a GUI or web UI;
- remote multi-user hosting.

## 4. Users and jobs

| User | Job | Success |
|---|---|---|
| Daily terminal user | Chat with the agent without Python | `hbb chat`, streaming text, approvals |
| Script author | Run one prompt and parse output | `hbb -z`, clean stdout, stable exit codes |
| Existing Hermes user | Keep sessions/config/skills | same `~/.hermes` layout and compatible DB |
| Operator | Diagnose config, provider, state | `hbb doctor`, real errors, no fake success |
| IDE user | Use the agent over a protocol | ACP later, not M1 |
| Team | Run the agent on a server | single binary, no Python runtime |

## 5. System boundary

```text
┌──────────────────── hbb (Rust) ────────────────────┐
│ CLI (M1)                    TUI (M6)               │
│   │                           │                    │
│   └──────────── runtime ──────┘                    │
│        config · state · prompt · loop · tools      │
│        providers · approvals · events              │
│        gateway server (M4) · cron · ACP · platforms│
└───────────────┬────────────────────────────────────┘
                │ provider HTTP/SSE, MCP, platform APIs
┌───────────────▼────────────────────────────────────┐
│ External services: model providers, messaging, MCP │
└────────────────────────────────────────────────────┘

Python Hermes: CI/oracle only, never in the runtime path.
```

The runtime is one process for the CLI. The gateway is a server mode of the
same runtime, not a separate Python process.

## 6. Crate map

> The Owner column records the original M1 assignment. Lyra, Rowan, Lapis, and
> Codex are cut; active path ownership is in
> [`agents/ASSIGNMENTS.md`](agents/ASSIGNMENTS.md).

| Crate | Owner | Responsibility |
|---|---|---|
| `hermes-constants` | Lyra | Paths, platform, values, reasoning constants |
| `hermes-time` | Lyra | Time and timezone behavior |
| `hermes-utils` | Lyra | Atomic writes, YAML/JSON, env, paths |
| `hermes-logging` | Lyra | Logging, rotation, redaction |
| `hermes-state` | Lyra | SQLite schema, sessions, messages, FTS, portability |
| `hermes-config` | Lyra | `HERMES_HOME`, profiles, config, `.env`, auth presence |
| `hermes-providers` | Lapis | Provider registry, transport, model catalog |
| `hermes-agent` | Lapis + Codex | Prompt/context and loop/turn/event/approval |
| `hermes-toolsets` | OpenCode | Tool schemas, distributions, enablement |
| `hermes-tools` | OpenCode | Tool implementations and sandbox guards |
| `hermes-batch` | Vibe | Batch/trajectory helpers |
| `hermes-cli` | Rowan | `hbb` binary, command tree, output, chat |
| `hermes-tui` | Rowan | TUI over the same runtime (later) |
| `hermes-gateway` | Hermes | Gateway server and protocol (later) |
| `hermes-platforms` | Vibe | Messaging adapters (later) |
| `hermes-cron` | Hermes | Scheduler (later) |
| `hermes-acp` | Hermes | ACP server (later) |
| `hermes-contracts` | Buffy | Compile-time drift tests for the frozen interfaces |
| `hermes-jev` | INACTIVE | Base-imported efficiency helpers; no active owner |
| `xtask` | Buffy | Repo gates, inventory/ledger, oracle harness |
| `hermes-desktop` | Unassigned | Desktop shell (last) |

Dependency direction is bottom-up. `hermes-agent` does not depend on
`hermes-cli`; the CLI depends on the runtime. `hermes-tools` does not depend on
a frontend. No cycles.

The old `hb-*` crates are the rejected client scaffold. They are removed or
replaced when the base is imported; new work must not extend them.

## 7. Runtime flow

```text
parse argv
  -> resolve HERMES_HOME and profile
  -> load config + .env + auth presence
  -> open state (read-only until compatibility gate)
  -> resolve provider, model, toolsets
  -> build system prompt + history
  -> call provider (stream)
  -> parse tool calls
  -> approval (deny default)
  -> execute tool in sandbox
  -> append tool result
  -> repeat until final or limit
  -> persist messages and usage
  -> render final/stream to CLI
```

Every step has a typed error and a stable exit code. No step prints fake
progress or fabricates success.

## 8. Configuration and profiles

### 8.1 Paths

- Root: `$HERMES_HOME`, else `$HOME/.hermes`.
- Named profile: `<root>/profiles/<name>`.
- Sticky selector: `<root>/active_profile`; it is not `profile.yaml`.
- `profile.yaml` is per-profile metadata.
- The selected `HERMES_HOME` is exported to child processes and tools.

### 8.2 Precedence

Highest to lowest:

1. CLI flags.
2. Environment variables.
3. `<home>/config.yaml`.
4. `<home>/.env`.
5. Built-in defaults.

A missing explicitly named profile is an error, never a silent fallback.

### 8.3 Reads and writes

- Reads tolerate unknown keys and preserve them on write.
- `config show` and `get` mask secrets; `--json` uses the same mask.
- Writes require a timestamped backup, atomic replace, and a confirmation for
  destructive changes.
- Never write secrets to logs, stdout, or error messages.
- The M1 path is read-only for config. Writes land in M2.

## 9. State and sessions

### 9.1 Compatibility

- The SQLite schema is the upstream schema, not a new one.
- Read the schema version and required tables before writing.
- If the database is newer than the port supports, open read-only and refuse
  writes with a clear message.
- Migrations run only after a backup and only for known versions.
- Use WAL where the upstream uses it; checkpoint on close.
- Never open the live database writable during M1 tests.

### 9.2 Session operations

M1:

- list sessions with id, title, model, updated time, and message count;
- get one session and its messages;
- create a session on a disposable DB;
- append user/assistant/tool messages;
- resume by id;
- report usage.

Later:

- title changes, delete, export/import, search, compression lineage, rewind,
  fork, archive, prune, reactions, gateway routing.

### 9.3 Message format

Preserve roles, content parts, tool calls, tool results, reasoning blocks,
timestamps, token counts, and display metadata. Do not flatten rich content to
plain text on write.

## 10. Providers

- `Provider` trait: resolve credentials, build request, stream events, cancel.
- One real transport in M1. OpenAI-compatible and Anthropic are the first
  candidates; choose the one configured in the local profile.
- Support base URL, API key, model, headers, proxy, custom CA, timeout, retries,
  and streaming SSE.
- Preserve provider-specific message conversion and tool-call formats.
- Typed errors: auth, rate limit, payment, context length, model not found,
  transport, timeout, cancelled, malformed response.
- No Python SDK. No shelling out to `hermes`.
- Model catalog comes from the provider/config; do not hard-code a stale list
  beyond upstream defaults.
- Logs never contain keys, full URLs with tokens, or full request bodies.

## 11. Prompt assembly

- Build the system prompt in upstream order.
- Load `SOUL.md`, `MEMORY.md`, `USER.md`, and the applicable `AGENTS.md` /
  `.hermes.md` using the documented discovery rules.
- Inject tool schemas and toolset descriptions from the real registry.
- Include skills/memory only when the upstream prompt includes them.
- Preserve role ordering and tool-result pairing.
- Enforce a token/character budget; truncate deterministically and report the
  truncation.
- No fake compression summary. Compression lands only with the real contract.
- Prompt logs are opt-in and redacted.

## 12. Agent loop

Turn phases:

1. Accept a prompt.
2. Build context.
3. Call the provider and stream.
4. Parse tool calls.
5. Request approval if needed.
6. Execute tools with limits.
7. Append results and repeat.
8. Finalize text, usage, and status.
9. Persist.

Requirements:

- Emit typed events for message, reasoning, tool, usage, status, error, and
  approval.
- Default approval is deny; dismissal, EOF, timeout, and interrupt deny.
- Interrupt cancels the HTTP request and the running tool. If completion is
  ambiguous, mark the turn unknown; never silently resend.
- Enforce turn, tool-call, token, and wall-clock budgets.
- One tool call at a time in M1; parallel tools later only when the upstream
  contract is ported.
- No infinite loop. A provider error either retries per policy or ends the turn
  with a typed error.

## 13. Tools and approvals

M1 tools:

- terminal: argv, cwd, env allowlist, timeout, output cap, no shell string;
- read: text/binary detection, line range, size cap;
- write: atomic write, parent creation rules, mode preservation;
- edit: exact-match replacement with conflict detection;
- search: file name/content search with caps;
- todo: session-scoped list with real persistence.

Tool rules:

- JSON schema matches the upstream name and shape.
- Path traversal, symlink escape, device files, and secret files are denied
  unless an explicit approval path allows them.
- Tool output is capped and sanitized; raw JSON is not the default rendering.
- Approval shows the redacted command, risk, and choices.
- A denied tool returns a denial result to the model, not a fake success.
- Tools never run a shell string; no `sh -c` with model-controlled text.
- MCP, browser, web, image, voice, and delegation land after M1.

## 14. CLI

### 14.1 Interface

- Line-oriented; normal scrollback; no alternate screen, raw mode, or mouse.
- Assistant text on stdout; prompt, status, tool progress, diagnostics, and
  approvals on stderr.
- `hbb -z` prints final text only.
- `hbb chat` starts the interactive loop on a TTY.
- Non-TTY interactive mode errors or falls back to one-shot; it does not hang.
- Markdown/code/diff rendering is ANSI on a TTY, plain otherwise.
- `NO_COLOR` and `TERM=dumb` disable color.

### 14.2 M1 commands

- `hbb --version`
- `hbb doctor`
- `hbb config path`
- `hbb config show [--masked] [--json]`
- `hbb sessions list`
- `hbb sessions show <id>`
- `hbb -z "<prompt>"`
- `hbb chat`

Everything else is an explicit “not implemented” error in M1, never a fake
success and never a silent passthrough to Python.

### 14.3 Exit codes

| Code | Meaning |
|---:|---|
| 0 | success |
| 1 | command failed / partial turn / budget exhausted |
| 2 | usage error or unsupported option |
| 3 | session owner lost while queued |
| 75 | transient provider failure where documented |
| 130 | interrupted |

### 14.4 Later command surface

The full `hermes` command surface is ported in M2–M5. Until a command is
native, `hbb` must say so. A temporary `--hermes-fallback` flag may delegate to
the installed Python binary for development, but it is off by default, prints
the exact command, and is removed before release.

## 15. Later subsystems

### 15.1 Gateway

The gateway is a **server** mode of the Rust runtime. Existing TUI, desktop, and
web clients must be able to attach using `hermes-gateway-v1`. The server owns
sessions, prompts, tool requests, approvals, and events. It is not a client for
the Python gateway.

### 15.2 Cron

Port the scheduler semantics, job storage, timezone handling, and run history.
No fake timer loop.

### 15.3 ACP

Implement the Agent Client Protocol server for IDE clients. It shares the same
runtime and tool registry.

### 15.4 Messaging

Port one platform at a time with real credentials and a live test. No adapter
is “done” because it compiles.

### 15.5 Plugins and skills

Bundled skills are data and should load compatibility. Python plugins are a
known gap: a pure Rust runtime cannot execute Python plugin code without an
optional sidecar or embedded interpreter. The core must work without Python;
Python plugin compatibility, if added, is an explicit optional feature with its
own security model. Do not claim plugin parity before that decision.

### 15.6 TUI and desktop

The TUI is a later Rust frontend over the same runtime. It is not required for
1:1 CLI parity and must not delay M1. The desktop shell is last.

## 16. Security

- Secrets never appear in logs, errors, fixtures, or test output.
- Approval is fail-closed.
- Terminal and file tools enforce path and command policy.
- Network calls validate TLS; no insecure mode.
- Tool output is untrusted; sanitize control characters.
- Database and config writes are atomic and backed up.
- No telemetry without explicit opt-in.
- Release artifacts are built from a clean tree with a committed lockfile.

## 17. Performance

Measure, do not claim:

| Metric | Target |
|---|---:|
| Cold `hbb --version` | < 30 ms |
| Idle RSS (CLI) | < 40 MB |
| Stripped binary | < 25 MB |
| First streamed token overhead | report, no target until measured |
| Session list (10k sessions) | report, no target until measured |

Record machine, OS, command, sample count, and raw output. A release note without
numbers is not evidence.

## 18. Milestones

| Milestone | Scope | Exit criterion |
|---|---|---|
| M0 | Base import, retarget, contracts, CI | workspace builds; ledger regenerates; contracts merged |
| M1 | No-Python vertical slice | one real provider turn + one tool + approval + session |
| M2 | Command parity core, config writes, sessions | daily CLI usable without Python |
| M3 | Tool parity, MCP, skills, memory, search | core toolset parity |
| M4 | Gateway server, cron, ACP | existing clients attach; cron fires |
| M5 | Messaging, plugins, batch | one live platform + plugin decision |
| M6 | TUI, desktop, install/update | opt-in TUI and packaged release |
| M7 | Ledger closure | no missing production rows; documented divergences only |

No schedule estimate for M7. M1 is a week-scale target only with the parallel
lanes in `agents/ASSIGNMENTS.md`.

## 19. M1 acceptance tests

1. `hbb --version` exits 0 and prints the version without Python.
2. `hbb doctor` resolves home/profile and reports config/state/provider status.
3. `hbb config path` matches the selected profile.
4. `hbb config show --masked` never prints a secret.
5. `hbb sessions list` reads a copy of the real DB read-only.
6. `hbb -z "Reply with exactly: ok"` reaches a real provider and prints `ok`.
7. `hbb chat` streams a reply and exits on Ctrl-D.
8. A prompt triggers one terminal tool call; approval shows the command.
9. Denying approval stops the tool and returns a denial result.
10. Allowing approval executes the tool and continues the turn.
11. A session is created on a disposable DB, listed, and resumed.
12. Logs and error output contain no API key, token, or `.env` value.

Tests 1–5, 7, 11, and 12 run without a provider. Test 6 needs a configured
provider; if unavailable, record it as blocked. Tests 8–10 use a real local
tool and the provider double only for the surrounding turn.

## 20. Risks and open questions

| Risk | Impact | Mitigation |
|---|---|---|
| Upstream retarget drift | “Done” rows reopen | Regenerate ledger first; do not trust old percentages |
| State schema drift | Corrupt or unreadable sessions | Read-only gate; backup; refuse newer schema |
| Provider divergence | Wrong tool calls/streams | Wire fixtures from upstream tests; live comparison |
| Python plugin incompatibility | Not full Hermes parity | Decide sidecar vs native ABI before claiming plugin parity |
| Parallel agent overlap | Merge conflicts and fake interfaces | Frozen contracts; one owner per path; merge train |
| Scope creep to TUI/gateway | M1 never ships | CLI slice first; later milestones explicit |
| License/provenance | Public repo risk | MIT base only; no code from unclear repos |

Open questions:

- Which provider is configured locally and should be first?
- Does the local `state.db` schema match the base pin, and what is the exact
  schema version?
- How much of `hermes_cli.main` is required for `chat`/`-z` versus the full
  command tree?
- Do we support Python plugins at all, and if so, sidecar or embedded?
- Is Windows in M1 or later?
- What is the retarget cadence: every Hermes release, or a fixed pin per
  milestone?

## 21. Ownership

- Buffy: spec, plan, backlog, base/retarget, contracts, CI, merge train.
- Vibe-2: agent loop, turn, events, approvals, dispatch.
- OpenCode-1: local tools (terminal, read, write, edit, search, todo, guards).
- OpenCode-2: registry, schemas, toolsets, MCP.
- Hermes: oracle, verification, gateway/cron/ACP later.
- Vibe-1: batch, platforms later.

Lyra (foundation/config/state), Rowan (CLI), Lapis (providers), and Codex
(loop) are cut; their historical assignments are frozen in `agents/*.md` and
are not active owners.

Path ownership is in [`agents/ASSIGNMENTS.md`](agents/ASSIGNMENTS.md). One file,
one owner.
