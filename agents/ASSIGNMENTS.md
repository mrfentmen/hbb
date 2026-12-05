# Agent assignments — Option B

Status: authoritative for path ownership. Granular work orders live in
[`TASK-INDEX.md`](TASK-INDEX.md): 1020 tasks, with 200 each for OpenCode-1,
OpenCode-2, and Vibe, 150 for Codex, and 100 for Hermes. The expanded lanes are
independent: no task waits on another lane's unmerged branch.

**Execution disabled:** read/edit files and use git only on your own branch.
Do not run `cargo`, tests, scripts, binaries, package managers, or project
code (RULES §0.1). CI or Buffy runs verification. Read `RULES.md` in full at
the start of every task.

Read [`RULES.md`](../RULES.md), [`SPEC.md`](../SPEC.md),
[`TASK-INDEX.md`](TASK-INDEX.md), and
[`research/option-b/week-one.md`](../research/option-b/week-one.md) first.

## Ownership map

One path, one owner. Do not edit another lane's files. If an interface must
change, propose it in a PR comment; Buffy merges the contract change first.

| Path | Owner | Scope |
|---|---|---|
| `Cargo.toml`, `Cargo.lock`, `rust-toolchain.toml` | Buffy | Workspace membership, toolchain, dependency policy |
| `SPEC.md`, `PLAN.md`, `TODO.md`, `RULES.md`, `FILEMAP.md`, `AGENTS.md` | Buffy | Product contract, backlog, rules |
| `agents/**`, `verification/**`, `research/**`, `upstream/**`, `tools/**` | Buffy | Coordination, evidence, pin, parity scripts |
| `.github/**` | Buffy | CI, PR template, branch protection |
| `crates/hermes-constants/**` | Lyra | Paths, platform values, reasoning constants |
| `crates/hermes-time/**` | Lyra | Time and timezone behavior |
| `crates/hermes-utils/**` | Lyra | Atomic writes, YAML/JSON, env, paths |
| `crates/hermes-logging/**` | Lyra | Logging, rotation, redaction |
| `crates/hermes-state/**` | Lyra | SQLite schema, sessions, messages, FTS, portability |
| `crates/hermes-config/**` | Lyra | `HERMES_HOME`, profiles, config, `.env`, auth presence |
| `crates/hermes-providers/**` | Lapis | Provider registry, transport, model catalog, streaming |
| `crates/hermes-agent/src/prompt*`, `context*`, `compression*` | Lapis | Prompt slots, context assembly, safe truncation/compression |
| `crates/hermes-agent/src/loop*`, `turn*`, `event*`, `approval*`, `dispatch*` | Codex | Agent loop, turn lifecycle, event bus, approval handoff |
| `crates/hermes-tools/src/terminal.rs`, `read.rs`, `write.rs`, `edit.rs`, `search.rs`, `todo.rs`, `guard.rs`; local tool tests | OpenCode-1 | Local tool implementations and guards |
| `crates/hermes-tools/src/lib.rs`, `registry.rs`, `schema.rs`, `mcp.rs`, `web.rs`, `browser.rs`, `skill.rs`; `crates/hermes-toolsets/**`; registry/MCP tests | OpenCode-2 | Registry, schemas, toolsets, MCP, later tools |
| `crates/hermes-batch/**` | Vibe | Batch/trajectory helpers |
| `crates/hermes-platforms/**` | Vibe | Messaging platform adapters, later |
| `crates/hermes-cli/**` | Rowan | `hbb` binary, command tree, output, CLI chat |
| `crates/hermes-tui/**` | Rowan | TUI, later; not week one |
| `crates/hermes-gateway/**` | Hermes | Gateway server and protocol, later |
| `crates/hermes-cron/**` | Hermes | Scheduler, later |
| `crates/hermes-acp/**` | Hermes | ACP server, later |
| `crates/hermes-desktop/**` | Unassigned | Desktop, last |

## Branches

Format: `agent/<name>/<package-id>-<slug>`. Cut from `origin/main`.

```bash
git fetch origin
git switch -c agent/<name>/<package> origin/main
```

Never commit to `main`. Never rebase, reset, amend, or force-push another
agent's branch. Use a separate worktree if the main worktree is occupied:

```bash
git worktree add ../hbb-<name> -b agent/<name>/<package> origin/main
```

Push with `git push -u origin <branch>` and open a PR into `main`. Only Buffy
merges.

## Week-one packages

### Buffy — base, contracts, integration

Branch: `agent/buffy/b0-base-retarget`
Tasks: `buffy.md` 1–50 (B0–B8).

- Import the parity base at a pinned commit; keep MIT notices.
- Pin upstream `a6d60ed` and regenerate the ledger.
- Add `rust-toolchain.toml` and a macOS/Linux CI matrix.
- Freeze the eight interfaces in `research/option-b/week-one.md`.
- Own the merge train and reject overlapping PRs.
- Do not write provider, prompt, loop, tool, or CLI implementation code.

Acceptance: base builds; ledger regenerates; contracts merged; CI green.

### Lyra — foundation, config, state

Branch: `agent/lyra/l1-config-state`
Tasks: `lyra.md` 1–30 (L0–L4).

- Keep `hermes-constants`, `hermes-time`, `hermes-utils`, `hermes-logging`,
  and `hermes-state` green after retarget.
- Add `hermes-config` if the base does not have it.
- Resolve `HERMES_HOME`, profiles, `active_profile`, `config.yaml`, `.env`, and
  auth presence.
- Open `state.db` read-only for week one; writes go to a disposable DB.
- Implement `sessions list`, `sessions get`, and session creation behind a
  compatibility gate.
- Never log secrets or full config values.

Acceptance: `cargo test -p hermes-config -p hermes-state`; a real read-only
session list against a copy of the local DB.

### Rowan — CLI

Branch: `agent/rowan/r1-cli-slice`
Tasks: `rowan.md` 1–30 (R0–R4).

- Add a real `hbb` binary; `hermes` compatibility is a later alias.
- Command tree: `--version`, `doctor`, `config path|show`, `sessions list`,
  `-z`, `chat`.
- Output: assistant text on stdout, prompt/status/tool/errors on stderr.
- `-z` final text only; no banner, spinner, or tool noise.
- Line chat loop, history, paste, interrupt, exit codes.
- Do not implement the TUI in week one.

Acceptance: `cargo test -p hermes-cli`; PTY test passes; a real one-shot turn
works once the loop merges.

### Lapis — providers and prompt/context

Branch: `agent/lapis/la0-provider-contract` (providers),
`agent/lapis/la5-prompt-slots` (prompt/context)
Tasks: `lapis.md` 1–60 (LA0–LA9).

- Provider registry, real transport, streaming, model catalog.
- Typed provider errors; bounded retry, timeout, cancellation, redaction.
- Prompt slots, `SOUL.md`, `MEMORY.md`, `USER.md`, `AGENTS.md` discovery.
- History assembly, tool-call/result pairing, token budget, real truncation.
- Own `hermes-providers` and `hermes-agent/src/prompt*`, `context*`,
  `compression*`.
- Do not edit the loop, tools, CLI, state, or config.

Acceptance: provider wire tests pass; prompt snapshot matches the oracle; live
evidence is separate from local test evidence.

### Codex — agent loop

Branch: `agent/codex/c1-loop`
Tasks: `codex.md` 1–150 (C0–C14).

- Turn lifecycle: accept prompt, build context, call provider, stream, tool
  calls, finalize, persist.
- Event bus: `message.start`, `message.delta`, `message.complete`, `tool.*`,
  `usage`, `error`, `status`.
- One tool call loop, then multiple sequential calls.
- Interrupt/cancel: abort HTTP, mark unknown if completion is ambiguous.
- Approval handoff: deny by default; no auto-allow.
- Budget/turn limits; no infinite loop.
- Tests with a local provider double and a temp tool sandbox.

Acceptance: one prompt with one tool call completes end to end without Python;
interrupt test passes; approval-denied turn stops safely.

### OpenCode-1 — local tools

Branch: `agent/opencode-1/o10-terminal`
Tasks: `opencode-1.md` 1–200 (O10–O19, O1A–O1J).

- Terminal argv, cwd, environment allowlist, timeout, output cap.
- Read/write/edit, search, todo.
- Path, symlink, device, and secret-file guards.
- Approval metadata and local tool tests.

Acceptance: local tool tests pass; no shell string, path escape, or unbounded output.

### OpenCode-2 — registry, toolsets, MCP

Branch: `agent/opencode-2/o20-registry`
Tasks: `opencode-2.md` 1–200 (O20–O29, O2A–O2J).

- Tool trait, schema validation, and registry.
- Toolsets and per-session enable/disable.
- MCP stdio/HTTP discovery and calls.
- Later skill/web/browser/delegation schemas only when real.

Acceptance: registry, toolset, and MCP tests pass; no fake server or hidden tool.

### Hermes — oracle and verification

Branch: `agent/hermes/h1-oracle`
Tasks: `hermes.md` 1–100.

- Extract upstream tests and fixtures for the week-one modules.
- Run the Python oracle and record exact commands and versions.
- Redact secrets from fixtures.
- Compare Rust outputs to Python outputs; report diffs, do not patch around
  them.
- Own `verification/week-one.md` evidence.
- Do not write production Rust code; test harness and fixtures only.

Acceptance: every week-one behavior has an oracle or a documented reason it
cannot be oracle-tested.

### Vibe — batch and platforms

Branch: `agent/vibe/v1-batch`
Tasks: `vibe.md` 1–200 (V0–V9, V10–V19).

- Week one: idle unless `hermes-batch` is needed for fixture generation.
- Next: batch/trajectory helpers, then messaging platform adapters.
- Do not start messaging before the gateway contract is frozen.

Acceptance: no work merged without a real caller and test.

## Integration order

1. Buffy B0–B2: base import, retarget, contracts, CI.
2. Lyra L0–L2 and Rowan R0–R1 can start after contracts.
3. Lapis LA0 and LA5 start after config contracts.
4. Codex C0–C9 starts now: provider and prompt contracts are merged; use
   `ToolHandler` until the new `Tool` adapter lands in OpenCode-2.
5. OpenCode-2 O20–O29 and OpenCode-1 O10–O19 proceed independently; both
   target the merged `ToolHandler` contract.
6. Rowan R2–R4 integrates the loop; Hermes H0–H3 writes oracle evidence and
   CI/Buffy executes it (agents do not run the oracle).
7. Hermes H4–H9 and Vibe V0–V14 own their crates and start independently.
8. Buffy merges in this order; no lane waits by stubbing another lane.

## Definition of done per package

- Changes only in owned paths.
- Code and tests are written; CI or Buffy runs `cargo fmt --check`,
  `cargo clippy --all-targets -- -D warnings`, and the relevant `cargo test`.
  The agent does not execute them (RULES §0.1).
- No mock code in production; test doubles only in tests.
- Real provider, real filesystem, real config, or a documented blocker.
- Branch pushed, PR open, body lists task IDs, checks expected, explicit
  “not run (agent execution disabled)”, and gaps.
- Buffy updates `TODO.md` and `CHANGELOG.md` after merge.
