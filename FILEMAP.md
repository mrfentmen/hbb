# hbb — planned file map

Status: specification only. `exists` means the file is in the repo today;
`planned` means an agent creates it in the named package.

Ownership follows [`agents/README.md`](agents/README.md). One file, one owner.
No agent creates a file outside its owned crate.

## Root

| Path | State | Owner | Purpose |
|---|---|---|---|
| `Cargo.toml` | exists | Lyra | Workspace members and shared dependency policy |
| `Cargo.lock` | exists | generated | Locked dependency graph; never hand-edited |
| `SPEC.md` | exists | Buffy | Product and interface contract |
| `PLAN.md` | exists | Buffy | System architecture and research plan |
| `TODO.md` | exists | Buffy | Ordered 70-task backlog with owners |
| `RULES.md` | exists | Buffy | Engineering, branch, mock, and interface rules |
| `CHANGELOG.md` | exists | Buffy | User-visible change log |
| `FILEMAP.md` | exists | Buffy | This file map |
| `AGENTS.md` | exists | Buffy | Agent entry point |
| `README.md`, `LICENSE`, `CONTRIBUTING.md` | README exists; rest planned | Rowan | Public project docs and license (R1) |
| `.github/workflows/ci.yml` | planned | Rowan | fmt, clippy, test, secret scan (R1) |
| `.github/pull_request_template.md` | planned | Rowan | Gate evidence template (R1) |
| `verification/**` | exists | Buffy | Merge, conformance, security, performance, acceptance evidence |
| `research/**` | exists | Lyra | Verified protocol and Hermes inventories |
| `research/frontend/**` | planned | Buffy | Harness survey, gap triage, investigation backlog |

## `crates/hb-cli/` — Rowan

| Path | State | Purpose | Task |
|---|---|---|---|
| `Cargo.toml` | exists | Binary `hb` manifest | — |
| `src/main.rs` | exists | Entry point, Tokio runtime, exit mapping | R2 |
| `src/cli.rs` | planned | clap root, global flags, subcommand tree | R2 |
| `src/interface.rs` | planned | `--tui`/`--cli`/env/config precedence and fallback | R8 |
| `src/dispatch.rs` | planned | Route command to native, gateway, delegate, passthrough | R2 |
| `src/passthrough.rs` | planned | `hermes` argv exec, env, status propagation | R2 |
| `src/prompt.rs` | planned | Shared CLI approval/clarify/secret line prompts | R5 |
| `src/commands/mod.rs` | planned | Command registration | R3 |
| `src/commands/chat.rs` | planned | CLI chat loop and slash dispatch | R5 |
| `src/commands/oneshot.rs` | planned | `-z` and stream-json | R5 |
| `src/commands/doctor.rs` | planned | Read-only diagnostics | R3 |
| `src/commands/config.rs` | planned | path/show/get/set/unset/edit | R3 |
| `src/commands/sessions.rs` | planned | list/show/resume/history/delete/title/export | R6 |
| `src/commands/model.rs` | planned | list/use | R6 |
| `src/commands/tools.rs` | planned | list/show/enable/disable | R6 |
| `src/commands/skills.rs` | planned | list/search/install/inspect | R6 |
| `src/commands/mcp.rs` | planned | list/add/remove/test/login | R6 |
| `src/commands/cron.rs` | planned | list/add/remove/pause/resume | R6 |
| `src/commands/gateway.rs` | planned | status/logs/service delegation | R6 |
| `src/commands/profile.rs` | planned | profile delegation | R3 |
| `src/commands/auth.rs` | planned | auth/secrets/setup delegation | R7 |
| `src/commands/completion.rs` | planned | shell completion and man pages | R2 |
| `src/output/mod.rs` | planned | Output facade | R5 |
| `src/output/render.rs` | planned | ANSI/plain markdown, code, diffs | R4 |
| `src/output/stream_json.rs` | planned | JSONL records and terminal result | R5 |
| `src/output/table.rs` | planned | Stable tables and empty states | R6 |
| `src/output/redact.rs` | planned | Secret and control-character redaction | R2 |
| `src/tui_launch.rs` | planned | Construct and run the TUI without leaking gateway state | R8 |
| `tests/cli.rs` | planned | clap and exit-code tests | R2 |
| `tests/passthrough.rs` | planned | argv/env/status propagation | R2 |

## `crates/hb-core/` — Lyra

| Path | State | Purpose | Task |
|---|---|---|---|
| `Cargo.toml` | exists | Manifest | — |
| `src/lib.rs` | exists | Public module surface | L1 |
| `src/error.rs` | planned | `HbError` and exit-code mapping | L1 |
| `src/exit.rs` | planned | Process exit constants and conversion | L1 |
| `src/paths.rs` | planned | Home, profile, config, log paths | L2 |
| `src/profile.rs` | planned | `--profile`, env, `active_profile`, metadata | L2 |
| `src/config.rs` | planned | Read-only YAML parse and defaults | L2 |
| `src/env.rs` | planned | Read-only `.env` load and substitution | L2 |
| `src/credentials.rs` | planned | Presence-by-name checks, no values | L2 |
| `src/write_guard.rs` | planned | Backup + atomic replace guard, unused in v1 | L2 |

## `crates/hb-protocol/` — Lyra

| Path | State | Purpose | Task |
|---|---|---|---|
| `Cargo.toml` | exists | Manifest | — |
| `src/lib.rs` | exists | Public module surface | L4 |
| `src/attach.rs` | planned | Attach JSON types | L3 |
| `src/runtime.rs` | planned | `runtime.describe`, capabilities | L4 |
| `src/session.rs` | planned | create/resume/list/history/title/export | L6 |
| `src/prompt.rs` | planned | submit/steer/interrupt/redirect | L6 |
| `src/events.rs` | planned | Event envelope and P0 event enum | L5 |
| `src/server_requests.rs` | planned | approval, clarify, sudo, secret, vault | L6 |
| `src/config.rs` | planned | config get/set/show params | L7 |
| `src/inventory.rs` | planned | model/tools/skills/MCP/cron types | L7 |
| `src/slash.rs` | planned | command catalog and completion types | L7 |
| `src/error.rs` | planned | JSON-RPC error mapping | L4 |
| `tests/fixtures/*.json` | planned | Redacted recorded frames | L7 |

## `crates/hb-rpc/` — Lyra

| Path | State | Purpose | Task |
|---|---|---|---|
| `Cargo.toml` | exists | Manifest | — |
| `src/lib.rs` | exists | Public client and event API | L4 |
| `src/client.rs` | planned | Renderer-agnostic client facade | L4 |
| `src/attach.rs` | planned | Run attach and parse discovery | L3 |
| `src/transport.rs` | planned | WebSocket, protocols, ticket redaction | L3 |
| `src/jsonrpc.rs` | planned | ids, pending map, request/response | L4 |
| `src/heartbeat.rs` | planned | `gateway.ping` cadence and deadline | L3 |
| `src/reconnect.rs` | planned | backoff, fresh ticket, bounded attempts | L5 |
| `src/replay.rs` | planned | watermarks, epoch, truncation, buffer | L5 |
| `src/server_requests.rs` | planned | Dispatch and answer every server request | L6 |
| `src/event_bus.rs` | planned | Typed events for CLI and TUI consumers | L8 |
| `tests/transport.rs` | planned | Handshake and ticket tests | L7 |
| `tests/replay.rs` | planned | Replay and dedupe tests | L7 |

## `crates/hb-tui/` — Rowan

| Path | State | Purpose | Task |
|---|---|---|---|
| `Cargo.toml` | exists | Manifest | — |
| `src/lib.rs` | exists | Public app entry | R8 |
| `src/app.rs` | planned | App state machine and event loop | R8 |
| `src/state.rs` | planned | Transcript, sessions, agents, queue state | R8 |
| `src/event.rs` | planned | Map protocol events to UI updates | R8 |
| `src/layout.rs` | planned | Tabs, transcript, composer, status, overlay layers | R8 |
| `src/term.rs` | planned | Alternate screen, raw mode, restore, resize | R8 |
| `src/theme.rs` | planned | Skins, light/dark, NO_COLOR | R9 |
| `src/input/mod.rs` | planned | Input facade | R9 |
| `src/input/keymap.rs` | planned | Default and configurable bindings | R9 |
| `src/input/editor.rs` | planned | Multiline composer | R9 |
| `src/input/completion.rs` | planned | Slash/path/`@` completion | R10 |
| `src/input/history.rs` | planned | Prompt history | R9 |
| `src/input/paste.rs` | planned | Bracketed paste and image paste | R10 |
| `src/render/mod.rs` | planned | Render facade | R9 |
| `src/render/transcript.rs` | planned | Conversation rows | R9 |
| `src/render/markdown.rs` | planned | Markdown, code, LaTeX | R9 |
| `src/render/diff.rs` | planned | Unified diffs | R9 |
| `src/render/tool.rs` | planned | Tool cards and detail view | R9 |
| `src/render/status.rs` | planned | Model, context, cost, branch, queue | R9 |
| `src/render/banner.rs` | planned | Startup banner | R9 |
| `src/render/overlay.rs` | planned | Overlay frame and focus | R9 |
| `src/overlays/mod.rs` | planned | Overlay registry | R9 |
| `src/overlays/approval.rs` | planned | Approval modal, deny default | R9 |
| `src/overlays/clarify.rs` | planned | Multi-question clarify | R9 |
| `src/overlays/model.rs` | planned | Model picker | R9 |
| `src/overlays/session.rs` | planned | Session picker | R9 |
| `src/overlays/help.rs` | planned | Help and keymap | R9 |
| `src/overlays/rewind.rs` | planned | Rewind/fork browser | R10 |
| `src/overlays/palette.rs` | planned | Command palette | R10 |
| `src/overlays/search.rs` | planned | Transcript search | R10 |
| `src/overlays/agent_view.rs` | planned | Subagent/background task view | R10 |
| `src/session_tabs.rs` | planned | Live session tab rail | R10 |
| `src/shell.rs` | planned | Local PTY shell drawer | R10 |
| `src/notify.rs` | planned | OSC/BEL/native notifications | R10 |
| `tests/render.rs` | planned | Markdown, diff, tool, and overlay snapshots | R11 |
| `tests/keymap.rs` | planned | Key table and configurability | R11 |
| `tests/pty.rs` | planned | Alternate-screen restore, resize, overlays | R11 |

## `crates/hb-compat/` — Rowan

| Path | State | Purpose | Task |
|---|---|---|---|
| `Cargo.toml` | exists | Manifest | — |
| `src/lib.rs` | exists | Delegation API | R2 |
| `src/hermes.rs` | planned | Locate `hermes`, build child env | R2 |
| `src/exec.rs` | planned | Argv exec, stdio inheritance, exit code | R2 |

## Research and evidence

| Path | State | Owner | Purpose |
|---|---|---|---|
| `research/cli-rewrite-requirements.md` | exists | Lyra | Verified protocol contract |
| `research/cli-help.txt` | exists | Lyra | Captured Hermes help |
| `research/frontend/harness-survey.md` | exists | Buffy | Codex/Claude/Gemini/OpenCode/Crush survey |
| `research/frontend/gaps.md` | exists | Buffy | Gap triage and decisions |
| `research/frontend/investigation-backlog.md` | exists | Buffy | Open questions and methods |
| `research/frontend/keymap-inventory.md` | planned | Buffy | Hermes + harness keymap inventory |
| `research/frontend/terminal-matrix.md` | planned | Rowan | macOS/Linux/Windows/tmux/SSH results |
| `verification/merge-log.md` | planned | Buffy | PR and merge gate evidence |
| `verification/live-gateway.md` | planned | Buffy | Real gateway conformance |
| `verification/integration.md` | planned | Buffy | Cross-crate path audit |
| `verification/security.md` | planned | Buffy | Secret, redaction, write-path audit |
| `verification/performance.md` | planned | Buffy | CLI and TUI measurements |
| `verification/acceptance.md` | planned | Buffy | Milestone sign-off |
| `verification/repo.md` | planned | Buffy | Public repo and branch protection |
| `verification/decisions.md` | planned | Buffy | Scope and interface decisions |
