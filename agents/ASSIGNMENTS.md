# Agent assignments — Option B

Status: authoritative for path ownership. Granular work orders live in
[`TASK-INDEX.md`](TASK-INDEX.md): 3570 active tasks — Buffy 70, Hermes 700,
Vibe-2 650, OpenCode-1 750, OpenCode-2 700, Vibe-1 700. The expanded
lanes are independent: no task waits on another active lane's unmerged branch.
Lyra, Rowan, Lapis, and Codex are cut; their 420 tasks are archived and excluded
from the active 100% target.

**Execution disabled:** read/edit files and use git only on your own branch.
Do not run `cargo`, tests, scripts, binaries, package managers, or project
code (RULES §0.1). CI or Buffy runs verification. Read `RULES.md` in full at
the start of every task.

Read [`RULES.md`](../RULES.md), [`SPEC.md`](../SPEC.md),
[`TASK-INDEX.md`](TASK-INDEX.md), and
[`research/option-b/week-one.md`](../research/option-b/week-one.md) first.

## Ownership map

One active path, one active owner. Do not edit another lane's files. Lyra,
Rowan, Lapis, and Codex paths are INACTIVE and frozen. If an interface must change
there, propose it in a PR comment; Buffy reassigns or merges the contract
change first. No active lane may stub an inactive path.

| Path | Owner | Scope |
|---|---|---|
| `Cargo.toml`, `Cargo.lock`, `rust-toolchain.toml` | Buffy | Workspace membership, toolchain, dependency policy |
| `SPEC.md`, `PLAN.md`, `TODO.md`, `RULES.md`, `FILEMAP.md`, `AGENTS.md` | Buffy | Product contract, backlog, rules |
| `agents/**`, `verification/**`, `research/**`, `upstream/**`, `tools/**` | Buffy | Coordination, evidence, pin, parity scripts |
| `tools/port_status.json` (status writes only) | Port driver | Ledger row status in the same commit as each ported module |
| `PLAN.md` (§7 divergence notes only) | Port driver | Document each intentional module divergence |
| `.github/**` | Buffy | CI, PR template, branch protection |
| `crates/hermes-constants/**` | INACTIVE | Paths, platform values, reasoning constants |
| `crates/hermes-time/**` | INACTIVE | Time and timezone behavior |
| `crates/hermes-utils/**` | Port driver | Ledger-driven `utils.*` ports; reassigned from INACTIVE 2026-12-07 for the P1 rows |
| `crates/hermes-logging/**` | INACTIVE | Logging, rotation, redaction |
| `crates/hermes-state/**` | INACTIVE | SQLite schema, sessions, messages, FTS, portability |
| `crates/hermes-config/**` | INACTIVE | `HERMES_HOME`, profiles, config, `.env`, auth presence |
| `crates/hermes-providers/**` | INACTIVE | Provider registry, transport, model catalog, streaming |
| `crates/hermes-agent/src/prompt*`, `context*`, `compression*` | INACTIVE | Prompt slots, context assembly, safe truncation/compression |
| `crates/hermes-agent/src/loop*`, `turn*`, `event*`, `approval*`, `dispatch*` | Vibe-2 | Agent loop, turn lifecycle, event bus, approval handoff |
| `crates/hermes-tools/src/terminal.rs`, `read.rs`, `write.rs`, `edit.rs`, `search.rs`, `todo.rs`, `guard.rs`; local tool tests | OpenCode-1 | Local tool implementations and guards |
| `crates/hermes-tools/src/lib.rs`, `registry.rs`, `schema.rs`, `mcp.rs`, `web.rs`, `browser.rs`, `skill.rs`; `crates/hermes-toolsets/**`; registry/MCP tests | OpenCode-2 | Registry, schemas, toolsets, MCP, later tools |
| `crates/hermes-batch/**` | Vibe-1 | Batch/trajectory helpers |
| `crates/hermes-platforms/**` | Vibe-1 | Messaging platform adapters, later |
| `crates/hermes-cli/**` | Port driver | Pure CLI helpers with ledger rows; reassigned from INACTIVE 2026-12-07. Binary/command-tree/TUI paths stay frozen |
| `crates/hermes-tui/**` | INACTIVE | TUI, later; not week one |
| `crates/hermes-gateway/**` | Hermes | Gateway server and protocol, later |
| `crates/hermes-cron/**` | Hermes | Scheduler, later |
| `crates/hermes-acp/**` | Hermes | ACP server, later |
| `crates/hermes-desktop/**` | Unassigned | Desktop, last |

**Reassignment for production push (2026-12-07).** Buffy reassigns the CUT
runtime paths to active lanes for this run: `hermes-config/**` and
`hermes-state/**` to Vibe-2; `hermes-providers/**` and
`hermes-agent/src/prompt*`, `context*`, `compression*` to Hermes;
`hermes-cli/**` to OpenCode-1. The old INACTIVE entries above stay as history;
do not edit a reassigned path outside its new owner's branch.

## Branches

Format: `agent/<name>/<package-id>-<slug>`. Cut from `origin/main`.

```bash
git fetch origin
git switch -c agent/<name>/<package> origin/main
```

Never commit to `main`. Never rebase, reset, amend, or force-push another
agent's branch. Every worktree lives inside the repo under
`.worktrees/<name>/<package>/`; never create one outside the repo. Use a
separate worktree if the main worktree is occupied:

```bash
git worktree add .worktrees/<name>/<package> -b agent/<name>/<package> origin/main
```

Push with `git push -u origin <branch>` and open a PR into `main`. The owning
agent merges its own PR under
[`verification/slow-merge-protocol.md`](../verification/slow-merge-protocol.md):
one PR at a time, lock, 10-minute cooldown, all CI checks green.
Historical note: until 2026-12-07, Only Buffy merged; that rule is superseded.

## Week-one packages

### Buffy — base, contracts, integration

Branch: `agent/buffy/b0-base-retarget`
Tasks: `buffy.md` 1–70 (B0–B10; B10 10/10 done).

- Import the parity base at a pinned commit; keep MIT notices.
- Pin upstream `a6d60ed` and regenerate the ledger.
- Add `rust-toolchain.toml` and a macOS/Linux CI matrix.
- Freeze the eight interfaces in `research/option-b/week-one.md`.
- Own the merge train and reject overlapping PRs.
- Do not write provider, prompt, loop, tool, or CLI implementation code.

Acceptance: base builds; ledger regenerates; contracts merged; CI green.

### Port driver — ledger porting

Branch: `agent/port/<module-slug>`. Work order: `agents/port.md` and
`CONVERSION-LEDGER.md` § "Recommended next production units".

- Reassigned `crates/hermes-utils/**` from INACTIVE to Port driver above; the
  `utils.*` P1 rows are active under this lane.
- Reassigned the pure-helper surface of `crates/hermes-cli/**` from INACTIVE to
  Port driver for ledger rows with a real upstream function; the binary,
  command tree, and TUI paths stay frozen.
- Narrow exceptions: `tools/port_status.json` status writes and `PLAN.md` §7
  divergence notes only. Inventory and ledger regeneration stay with CI/Buffy.
- Every other frozen path stays frozen. Do not stub or squat another lane.
- Ground truth is the ledger; a row earns credit only at `done`.

Acceptance: pinned upstream module and tests read, parity tests written first,
contract implemented, divergences documented, row status set in the same
commit, branch pushed and PR open. All executable checks deferred to CI.

### Lyra — CUT (inactive)

Former branch: `agent/lyra/l1-config-state`. Former tasks: `lyra.md` 1–30.
No active owner. Foundation/config/state paths are frozen; do not claim or
edit them unless Buffy reactivates the lane.

### Rowan — CUT (inactive)

Former branch: `agent/rowan/r1-cli-slice`. Former tasks: `rowan.md` 1–30.
No active owner. CLI/TUI paths are frozen; do not claim or edit them unless
Buffy reactivates the lane.

### Lapis — CUT (inactive)

Former branches: `agent/lapis/la0-provider-contract` and
`agent/lapis/la5-prompt-slots`. Former tasks: `lapis.md` 1–60, including the
50 already-checked provider/prompt tasks. No active owner. Provider and
prompt/context paths are frozen; do not claim or edit them unless Buffy
reactivates the lane.

### Codex — CUT

Former branch prefix: `agent/codex/`. Former tasks: `codex.md` 1–300.
No active owner. Loop/turn/event/approval/dispatch paths are frozen; Vibe-2
continues the work (`vibe-2.md` 1–300, W0–W29). Do not claim or edit unless
Buffy reactivates the lane. Open Codex PRs (#69, #71, #73, #75, #102, #103)
stay open for the maintainer to close or hand to Vibe-2 for re-cut.

### Vibe-2 — agent loop

Branch: `agent/vibe-2/`
Tasks: `vibe-2.md` 1–650 (W0–W64).

- Turn lifecycle: accept prompt, build context, call provider, stream, tool
  calls, finalize, persist.
- Event bus: `message.start`, `message.delta`, `message.complete`, `tool.*`,
  `usage`, `error`, `status`.
- One tool call loop, then multiple sequential calls.
- Interrupt/cancel: abort HTTP, mark unknown if completion is ambiguous.
- Approval handoff: deny by default; no auto-allow.
- Budget/turn limits; no infinite loop.
- Tests with a local provider double and a temp tool sandbox.
- W0–W5 re-cut the six conflicted Codex PRs against current `main`.

Acceptance: one prompt with one tool call completes end to end without Python;
interrupt test passes; approval-denied turn stops safely.

### OpenCode-1 — local tools

Branch: `agent/opencode-1/o10-terminal`
Tasks: `opencode-1.md` 1–750 (O10–O19, O1A–O1BM).

- Terminal argv, cwd, environment allowlist, timeout, output cap.
- Read/write/edit, search, todo.
- Path, symlink, device, and secret-file guards.
- Approval metadata and local tool tests.

Acceptance: local tool tests pass; no shell string, path escape, or unbounded output.

### OpenCode-2 — registry, toolsets, MCP

Branch: `agent/opencode-2/o20-registry`
Tasks: `opencode-2.md` 1–700 (O20–O29, O2A–O2BH).

- Tool trait, schema validation, and registry.
- Toolsets and per-session enable/disable.
- MCP stdio/HTTP discovery and calls.
- Later skill/web/browser/delegation schemas only when real.

Acceptance: registry, toolset, and MCP tests pass; no fake server or hidden tool.

### Hermes — oracle and verification

Branch: `agent/hermes/h1-oracle`
Tasks: `hermes.md` 1–700 (H0–H69).

- Extract upstream tests and fixtures for the week-one modules.
- Run the Python oracle and record exact commands and versions.
- Redact secrets from fixtures.
- Compare Rust outputs to Python outputs; report diffs, do not patch around
  them.
- Own `verification/week-one.md` evidence.
- Do not write production Rust code; test harness and fixtures only.

Acceptance: every week-one behavior has an oracle or a documented reason it
cannot be oracle-tested.

### Vibe-1 — batch and platforms

Branch: `agent/vibe/v1-batch`
Tasks: `vibe.md` 1–700 (V0–V9, V10–V69).

- Week one: idle unless `hermes-batch` is needed for fixture generation.
- Next: batch/trajectory helpers, then messaging platform adapters.
- Do not start messaging before the gateway contract is frozen.

Acceptance: no work merged without a real caller and test.

## Next open ranges (after #70 — start here, max 3 boxes per PR)

- OpenCode-1: lowest open box from 1 up (O10–O19 first). Already merged,
  do not redo: 260, 262, 280–282, 284, 285, 290.
- OpenCode-2: lowest open box from 1 up. Already merged, do not redo:
  131, 136, 162, 166, 170, 192, 198, 218, 226, 262–264.
- Hermes: H3 live evidence (31–38) stays blocked except 39/40 (done).
  Next verifiable: H5 gateway server (51–60), H7 remainder (80),
  H8 remainder (84–90). ACP 72–77 merged, do not redo.
- Vibe-1: start at box 1 (V0 batch contract).
- Vibe-2: start at box 1 (W0); W0–W5 overlap open PRs #136/#137 —
  coordinate there first, do not duplicate those branches. W30–W34
  (301–350) already have open PRs #206/#207/#208/#209; do not duplicate.
- Fresh boxes per lane (lowest open from 1 still first): O1 O1AJ–O1BM
  (451–750), O2 O2AE–O2BH (401–700), Hermes H40–H69 (401–700),
  Vibe-1 V40–V69 (401–700), Vibe-2 W35–W64 (351–650). Work lowest-open
  first so lanes stay independent; each block is same-file batchable,
  max 3 boxes per PR.

## Integration order

1. Buffy B0–B12: base import, retarget, contracts, drift tests, CI.
2. Vibe-2 W0–W29: loop, turn, events, approval, dispatch; W0–W5 supersede
   the conflicted Codex PRs. Use `ToolHandler` until the new `Tool` adapter
   lands in OpenCode-2.
3. OpenCode-2 O20–O29 and OpenCode-1 O10–O19 proceed independently; both
   target the merged `ToolHandler` contract.
4. Hermes H0–H3 writes oracle evidence and CI/Buffy executes it (agents do
   not run the oracle).
5. Hermes H4–H9 and Vibe-1 V0–V14 own their crates and start independently.
6. Buffy merges in this order; no lane waits by stubbing another lane.
7. Lyra, Rowan, Lapis, and Codex are out of the active order; their paths
   stay frozen unless Buffy reassigns them.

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
