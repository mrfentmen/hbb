# Option B — week one

Date: 2026-12-05. Refreshed 2026-12-06 against `main` `383ed62` + this
branch.
Goal: **one real Rust agent turn with no Python process**, not 1:1 parity.

## What “done” means after seven days

A developer can run:

```bash
hbb --version
hbb doctor
hbb config path
hbb config show --masked
hbb sessions list
hbb -z "Reply with exactly: ok"
hbb chat
```

and get:

- Version, home, profile, config path, and config summary from Rust.
- Existing `~/.hermes/state.db` read without Python; no writes to the live DB.
- A real provider call whose base URL, model, key, and headers come from the
  existing Hermes config.
- Streamed assistant text in `-z` and in the line-oriented `chat` loop.
- One terminal tool call and one file read, with an approval prompt.
- One session written to a disposable DB using the compatible schema, then
  listed and resumed.
- Tests that prove the no-Python path; live provider evidence recorded.

This is roughly 25–40 upstream modules, not 8,895.

## Explicitly not in week one

- All 70 CLI commands.
- Gateway server, Telegram/Discord/Slack, cron, ACP, desktop, web UI.
- MCP servers, plugin catalog, skills marketplace, voice, browser automation.
- Full context compression, subagents, kanban, checkpoints, update/uninstall.
- The TUI. CLI first. A TUI is a later frontend over the same runtime.
- 1:1 visual parity with Ink.

Do not mark any of these as “scaffolded” or “wired” unless a real path exists.

## Critical path

```text
base import + retarget
  -> interface freeze
  -> config/profile + state read
  -> provider transport + streaming
  -> prompt assembly
  -> agent loop + event bus
  -> tool registry + terminal/file tools + approval
  -> CLI one-shot + chat
  -> session persistence + resume
  -> oracle/live verification
```

No parallel work starts at a layer until its interface is merged. Agents can
write tests and oracle fixtures before the layer exists; they cannot invent the
interface in their own crate.

## Interface freeze

Buffy owns these shared contracts. They land before the parallel lanes open.

| Contract | File | Required shape |
|---|---|---|
| Config/profile | `crates/hermes-config/src/lib.rs` | `HermesHome`, `Profile`, `Config`, `resolve_home`, `load`, `masked_view` |
| State read/write | `crates/hermes-state/src/lib.rs` | open read-only and writable, session list/get/create/append, no schema fork |
| Provider | `crates/hermes-providers/src/lib.rs` | `Provider`, `ChatRequest`, `ChatEvent`, `stream_chat`; real HTTP only in production |
| Prompt | `crates/hermes-agent/src/prompt.rs` | `PromptInput`, `build_system_prompt`, stable slot order |
| Tool | `crates/hermes-tools/src/lib.rs` | `Tool`, `ToolCall`, `ToolResult`, `ToolError`, JSON schema |
| Approval | `crates/hermes-agent/src/approval.rs` | `ApprovalRequest`, `ApprovalDecision`, deny by default |
| Events | `crates/hermes-agent/src/event.rs` | `AgentEvent` enum consumed by CLI and later TUI |
| Session | `crates/hermes-state/src/session.rs` | `SessionStore` trait used by the loop and CLI |

Rules:

- No trait has a `todo!()`, `unimplemented!()`, or fake success path.
- A test double lives under `#[cfg(test)]` or `tests/` and is never selected by
  production code.
- A provider may be tested against a local HTTP server; the production path
  still uses `reqwest`.
- A tool may be tested against a temp directory; the production path still
  touches the real filesystem through the sandbox rules.

## Parallel lanes

Use `agents/ASSIGNMENTS.md` for ownership. This is the week-one cut.

| Lane | Owner | Week-one package | Branch |
|---|---|---|---|
| Base and parity | Buffy | Import base, retarget to `a6d60ed`, regenerate ledger, CI, interface freeze | `agent/buffy/b0-base-retarget` |
| Foundation, config, state | Buffy | `hermes-constants`, `hermes-time`, `hermes-utils`, `hermes-logging`, `hermes-state`, `hermes-config` | `agent/buffy/b41-foundation` |
| CLI | Buffy | `hbb` binary, command tree, output, `-z`, chat loop, PTY tests | `agent/buffy/b41-cli` |
| Providers | Buffy | Provider registry, transport, model catalog, streaming, credential resolution | `agent/buffy/b41-providers` |
| Prompt and context | Buffy | Prompt slots, `SOUL.md`/`MEMORY.md`/`USER.md`/`AGENTS.md`, context assembly, safe truncation | `agent/buffy/b41-prompt` |
| Agent loop | OpenCode-1 / OpenCode-2 / Vibe-1 | W0–W82 events/turn, W83–W165 approval/dispatch, W166–W249 loop | W ledger in `vibe-2.md` |
| Local tools | OpenCode-1 | Terminal, read, write, edit, search, todo, sandbox guards | `agent/opencode-1/o10-terminal` |
| Registry and toolsets | OpenCode-2 | Tool trait, schemas, toolsets, MCP, later tools | `agent/opencode-2/o20-registry` |
| Oracle and verification | Hermes | Upstream test extraction, redacted fixtures, live-vs-Rust comparison, no production code | `agent/hermes/h1-oracle` |
| Batch and platforms | Vibe-1 | Idle for week one unless batch helpers are needed; starts at M2 with messaging | `agent/vibe/v1-batch` |

Providers and prompt/context, foundation/config/state, and the CLI are Buffy's
adopted B41 paths. The loop ledger is worked in place by OpenCode-1 (W0–W82
events/turn), OpenCode-2 (W83–W165 approval/dispatch), and Vibe-1 (W166–W249
loop); Vibe-2 ticks adopted boxes on merge. Local tools stay with OpenCode-1;
registry/toolsets/MCP with OpenCode-2.

## Day plan

### Day 0–1: base and contracts

- Clone the base into a working tree; do not vendor it into hbb docs.
- Pin upstream `a6d60ed` and the base commit in `upstream/PINNED`.
- Run `cargo build --workspace` once; if `hermes-desktop` breaks macOS, exclude
  it from the week-one workspace and record the exclusion.
- Regenerate the ledger against the new pin.
- Freeze the eight contracts.
- Merge the contract package before any provider, prompt, loop, or tool branch.

### Day 2: config, state, CLI skeleton

- Resolve `HERMES_HOME`, profiles, `active_profile`.
- Parse `config.yaml`, `.env`, and auth presence without logging values.
- Open `state.db` read-only; list sessions.
- Add `hbb --version`, `doctor`, `config path`, `config show --masked`,
  `sessions list`.
- No chat yet.

### Day 3: provider and prompt

- Implement one real provider first. Prefer the provider already configured in
  the local `config.yaml`; OpenAI-compatible and Anthropic are the two most
  likely.
- Stream text deltas and usage.
- Build the system prompt in the upstream order. No invented slots.
- Resolve model, temperature, max tokens, and reasoning effort from config.

### Day 4: loop

- Accept a prompt, build messages, call the provider, stream events.
- Handle one tool call: parse arguments, dispatch, return result, continue.
- Emit `message.start`, `message.delta`, `message.complete`, `tool.*`,
  `error`, and `usage`.
- Interrupt cancels the HTTP request and marks the turn unknown if completion is
  ambiguous.

### Day 5: tools and approval

- Terminal tool with a command allowlist/deny path and timeout.
- Read/write/edit with path traversal and secret-file guards.
- Approval prompt: redacted command, choices, deny default, no auto-allow.
- Tool output caps and control-character sanitization.

### Day 6: CLI integration and persistence

- `hbb -z` prints final text only; diagnostics on stderr.
- `hbb chat` streams to stdout, prompts on stderr.
- Write one session to a disposable DB, list it, resume it.
- Do not write the live `state.db` until a backup and compatibility test pass.

### Day 7: verification and packaging

- Run the full gate once.
- Run one live provider turn; record the exact command and redacted output.
- Run one approval-denied turn and one approval-allowed turn.
- Package a debug binary and document what is not implemented.
- Clean `target/` if no next build is needed.

## Acceptance commands

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test -p hermes-config -p hermes-state -p hermes-providers \
  -p hermes-agent -p hermes-tools -p hermes-cli
./target/debug/hbb --version
./target/debug/hbb doctor
./target/debug/hbb config path
./target/debug/hbb sessions list
./target/debug/hbb -z "Reply with exactly: ok"
```

The last command needs a configured provider. If no provider is available, mark
it **blocked**, not passed. A local HTTP test double proves the transport, not
the live provider.

## Why a week is not half of 1:1

The base has 3,481 production modules. The checkpoint did 192 in roughly three
months and 368 commits. The ledger is strict: partial rows get zero credit.

A rough 100-hour estimate:

- 2–5 modules/hour: 200–500 modules.
- 6–14% of production modules.
- Realistic integration, review, and test cost: 3–7%.
- Half of 3,481 is 1,740 modules. That is not a 100-hour outcome.

With eight agents at 40 hours each (320 agent-hours), the upper bound is still
dominated by shared interfaces, review, and test integration. A good week might
move 15–25% of production modules if every lane is independent. They are not.
The agent loop is a single critical path.

A week can produce a **working vertical slice**. That is the right target.
