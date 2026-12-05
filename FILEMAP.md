# hbb — planned file map

Status: Option B pivot. The parity base is not imported yet. `exists` means the
file is in this repo today; `base` means it comes from the pinned parity base;
`planned` means an agent creates it.

Ownership follows [`agents/ASSIGNMENTS.md`](agents/ASSIGNMENTS.md). One file,
one owner. Do not create a file outside your lane.

## Root

| Path | State | Owner | Purpose |
|---|---|---|---|
| `Cargo.toml` | exists | Buffy | Workspace membership and dependency policy |
| `Cargo.lock` | exists | generated | Locked graph; never hand-edit |
| `rust-toolchain.toml` | planned | Buffy | Pin the compiler for the parity base |
| `SPEC.md` | exists | Buffy | Product contract |
| `PLAN.md` | exists | Buffy | Architecture and parity process |
| `TODO.md` | exists | Buffy | 80-task backlog |
| `RULES.md` | exists | Buffy | Engineering and branch rules |
| `FILEMAP.md` | exists | Buffy | This map |
| `AGENTS.md` | exists | Buffy | Agent entry point |
| `README.md`, `LICENSE`, `NOTICE` | README exists; rest planned | Buffy | Public docs and attribution |
| `.github/workflows/ci.yml` | planned | Buffy | fmt, clippy, test, secret scan |
| `.github/pull_request_template.md` | planned | Buffy | Gate evidence template |
| `upstream/PINNED` | planned | Buffy | Upstream commit and base commit |
| `tools/inventory.sh` | base | Buffy | Regenerate the module inventory |
| `tools/port_status.json` | base | Buffy | Per-module status ledger |
| `CONVERSION-LEDGER.md` | base | generated | Strict parity ledger |
| `GATES.md` | base | Buffy | Executable parity gates |
| `HANDOFF.md` | base | Buffy | Checkpoint and next unit |
| `verification/**` | exists | Buffy | Merge, security, performance, acceptance |
| `research/option-b/**` | exists | Buffy | Base decision and week-one plan |
| `research/frontend/**` | exists | Buffy | TUI survey, later |

## `crates/hermes-constants/` — Lyra

| Path | State | Purpose |
|---|---|---|
| `src/lib.rs` | base | Paths, platform, values, reasoning constants |
| `src/home.rs` | base | `HERMES_HOME` and profile-home helpers |
| `src/platform.rs` | base | OS/WSL/container/Termux helpers |
| `src/values.rs` | base | Shared constants |
| `tests/` | base | Upstream-derived parity tests |

## `crates/hermes-time/` — Lyra

| Path | State | Purpose |
|---|---|---|
| `src/lib.rs` | base | Time parsing, timezone, epoch coercion |
| `tests/` | base | Oracle tests |

## `crates/hermes-utils/` — Lyra

| Path | State | Purpose |
|---|---|---|
| `src/atomic.rs` | base | Atomic replace/write, fsync |
| `src/yaml.rs` | base | Safe YAML and round-trip updates |
| `src/json.rs` | base | Safe JSON load |
| `src/env.rs` | base | Env helpers and truthy values |
| `src/urls.rs` | base | Base URL and host checks |
| `tests/` | base | Oracle tests |

## `crates/hermes-logging/` — Lyra

| Path | State | Purpose |
|---|---|---|
| `src/lib.rs` | base | Logging setup and profile routing |
| `src/redact.rs` | base | Secret redaction |
| `src/rotating.rs` | base | Rotating file handler |
| `tests/` | base | Redaction and rotation tests |

## `crates/hermes-state/` — Lyra

| Path | State | Purpose |
|---|---|---|
| `src/lib.rs` | base | SQLite state facade |
| `src/schema.rs` | base | Schema init and migrations |
| `src/crud.rs` | base | Session/message CRUD |
| `src/search.rs` | base | FTS5 search |
| `src/portability.rs` | base | Export/import |
| `src/session.rs` | planned | `SessionStore` trait for the loop/CLI |
| `tests/` | base | State parity tests |

## `crates/hermes-config/` — Lyra

| Path | State | Purpose |
|---|---|---|
| `src/lib.rs` | planned | Public config API |
| `src/home.rs` | planned | Root/profile/sticky resolution |
| `src/load.rs` | planned | YAML, `.env`, auth presence |
| `src/write.rs` | planned | Backup and atomic write guard |
| `src/mask.rs` | planned | Masked display and redaction |
| `tests/` | planned | Precedence and redaction tests |

## `crates/hermes-providers/` — Muse-A

| Path | State | Purpose |
|---|---|---|
| `src/lib.rs` | base | Registry and public provider API |
| `src/base.rs` | base | Provider profile base |
| `src/transport.rs` | planned | Real HTTP/SSE transport |
| `src/openai_compat.rs` | planned | OpenAI-compatible wire |
| `src/anthropic.rs` | planned | Anthropic wire, later |
| `src/catalog.rs` | planned | Model catalog |
| `tests/` | planned | Local HTTP and wire tests |

## `crates/hermes-agent/` — Muse-B + Codex

| Path | State | Owner | Purpose |
|---|---|---|---|
| `src/lib.rs` | base | Codex | Runtime facade |
| `src/prompt.rs` | planned | Muse-B | System prompt slots |
| `src/context.rs` | planned | Muse-B | History and token budget |
| `src/compression.rs` | planned | Muse-B | Real compression, later |
| `src/loop.rs` | planned | Codex | Turn loop |
| `src/turn.rs` | planned | Codex | Turn state and finalization |
| `src/event.rs` | planned | Codex | `AgentEvent` stream |
| `src/approval.rs` | planned | Codex | Approval request/decision |
| `src/dispatch.rs` | planned | Codex | Provider/tool dispatch |
| `tests/` | planned | both | Loop, prompt, approval tests |

## `crates/hermes-toolsets/` — OpenCode

| Path | State | Purpose |
|---|---|---|
| `src/lib.rs` | base | Toolset schemas and distributions |
| `src/schema.rs` | planned | Tool JSON schemas |
| `tests/` | base | Schema parity |

## `crates/hermes-tools/` — OpenCode

| Path | State | Purpose |
|---|---|---|
| `src/lib.rs` | base | Tool registry and trait |
| `src/terminal.rs` | planned | argv, cwd, env, timeout, cap |
| `src/read.rs` | planned | File read and binary detection |
| `src/write.rs` | planned | Atomic write |
| `src/edit.rs` | planned | Exact-match edit |
| `src/search.rs` | planned | Name/content search |
| `src/todo.rs` | planned | Session-scoped todo |
| `src/guard.rs` | planned | Path/symlink/secret guards |
| `tests/` | planned | Tool behavior and guards |

## `crates/hermes-cli/` — Rowan

| Path | State | Purpose |
|---|---|---|
| `Cargo.toml` | base | Manifest; add `[[bin]] name = "hbb"` |
| `src/main.rs` | planned | Thin entry point and exit mapping |
| `src/cli.rs` | planned | clap root and command tree |
| `src/dispatch.rs` | planned | Route version/doctor/config/sessions/chat |
| `src/doctor.rs` | planned | Read-only diagnostics |
| `src/config_cmd.rs` | planned | path/show/masked |
| `src/sessions_cmd.rs` | planned | list/show |
| `src/oneshot.rs` | planned | `-z` |
| `src/chat.rs` | planned | Line-oriented loop |
| `src/output.rs` | planned | stdout/stderr split and ANSI |
| `src/exit.rs` | planned | Stable exit codes |
| `tests/` | planned | CLI and PTY tests |

## `crates/hermes-batch/` — Vibe

| Path | State | Purpose |
|---|---|---|
| `src/lib.rs` | planned | Batch/trajectory helpers, later |
| `tests/` | planned | Fixture and resume tests |

## Later crates

| Path | State | Owner | Purpose |
|---|---|---|---|
| `crates/hermes-tui/**` | planned | Rowan | TUI over the runtime, M6 |
| `crates/hermes-gateway/**` | planned | Hermes | Gateway server, M4 |
| `crates/hermes-platforms/**` | planned | Vibe | Messaging adapters, M5 |
| `crates/hermes-cron/**` | planned | Hermes | Scheduler, M4 |
| `crates/hermes-acp/**` | planned | Hermes | ACP server, M4 |
| `crates/hermes-desktop/**` | planned | unassigned | Desktop, last |

## Old scaffold

| Path | State | Action |
|---|---|---|
| `crates/hb-cli/**` | exists | Remove after `hermes-cli` imports |
| `crates/hb-core/**` | exists | Remove or replace with `hermes-config`/`hermes-state` |
| `crates/hb-protocol/**` | exists | Keep only if the CLI/gateway protocol needs it; rename later |
| `crates/hb-rpc/**` | exists | Keep only for the gateway client tests; not the runtime |
| `crates/hb-tui/**` | exists | Remove; TUI is later and uses ratatui |
| `crates/hb-compat/**` | exists | Remove; no Python passthrough in production |
