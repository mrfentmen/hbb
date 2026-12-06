# Agent assignments — Option B

Status: authoritative for path ownership. Granular work orders live in
[`TASK-INDEX.md`](TASK-INDEX.md): 14500 active tasks — Buffy 2000, and 2500 each
for Hermes, Vibe-2 (merge desk; loop ledger adopted out), OpenCode-1,
OpenCode-2, and Vibe-1.
The expanded lanes are independent: no task waits on another active lane's
unmerged branch. Buffy absorbed the former Lyra, Rowan, and Lapis work as B41
(371–490); those three files are deleted. Codex's 300 seed boxes are superseded
by the W ledger in `vibe-2.md` and are not counted a second time.

**Execution disabled:** read/edit files and use git only on your own branch.
Do not run `cargo`, tests, scripts, binaries, package managers, or projectcode (RULES §0.1). CI or Buffy runs verification. Read `RULES.md` in full at the
start of every task.

Refreshed 2026-12-06 against `main` `383ed62` + this branch.

Read [`RULES.md`](../RULES.md), [`SPEC.md`](../SPEC.md),
[`TASK-INDEX.md`](TASK-INDEX.md), and
[`research/option-b/week-one.md`](../research/option-b/week-one.md) first.

## Ownership map

One active path, one active owner. Do not edit another lane's files. The former
Lyra, Rowan, and Lapis paths are Buffy's (blocks 371–490 in `buffy.md`). Codex
loop paths live only in the W ledger ranges. If an interface
must change on a Buffy-owned path, propose it in a PR comment; Buffy owns the
contract change. No lane may stub another lane's path.

| Path | Owner | Scope |
|---|---|---|
| `Cargo.toml`, `Cargo.lock`, `rust-toolchain.toml` | Buffy | Workspace membership, toolchain, dependency policy |
| `SPEC.md`, `PLAN.md`, `TODO.md`, `RULES.md`, `FILEMAP.md`, `AGENTS.md` | Buffy | Product contract, backlog, rules |
| `agents/**`, `verification/**`, `research/**`, `upstream/**`, `tools/**` | Buffy | Coordination, evidence, pin, parity scripts |
| `.github/**` | Buffy | CI, PR template, branch protection |
| `crates/hermes-constants/**` | Buffy | Paths, platform values, reasoning constants (B41) |
| `crates/hermes-time/**` | Buffy | Time and timezone behavior (B41) |
| `crates/hermes-utils/**` | Buffy | Atomic writes, YAML/JSON, env, paths (B41) |
| `crates/hermes-logging/**` | Buffy | Logging, rotation, redaction (B41) |
| `crates/hermes-state/**` | Buffy | SQLite schema, sessions, messages, FTS, portability (B41) |
| `crates/hermes-config/**` | Buffy | `HERMES_HOME`, profiles, config, `.env`, auth presence (B41) |
| `crates/hermes-providers/**` | Buffy | Provider registry, transport, model catalog, streaming (B41) |
| `crates/hermes-agent/src/prompt*`, `context*`, `compression*` | Buffy | Prompt slots, context assembly, safe truncation/compression (B41) |
| `crates/hermes-agent/src/event*`, `turn*` (W0–W82 boxes only) | OpenCode-1 | Adopted loop ledger ranges, worked in `vibe-2.md` |
| `crates/hermes-agent/src/approval*`, `dispatch*` (W83–W165 boxes only) | OpenCode-2 | Adopted loop ledger ranges, worked in `vibe-2.md` |
| `crates/hermes-agent/src/loop*` (W166–W249 boxes only) | Vibe | Adopted loop ledger ranges, worked in `vibe-2.md` |
| `crates/hermes-tools/src/terminal.rs`, `read.rs`, `write.rs`, `edit.rs`, `search.rs`, `todo.rs`, `guard.rs`; local tool tests | OpenCode-1 | Local tool implementations and guards |
| `crates/hermes-tools/src/lib.rs`, `registry.rs`, `schema.rs`, `mcp.rs`, `web.rs`, `browser.rs`, `browser_dialog_tool.rs`, `skill.rs`, `tool.rs`, `validate.rs`; `crates/hermes-toolsets/**`; registry/MCP tests | OpenCode-2 | Registry, schemas, toolsets, MCP, later tools |
| `verification/merge-log.md`, `verification/status-matrix.md`, `verification/merge-queue.md` (merge-desk rows only) | Vibe-2 | Merge-desk triage lines; no other `verification/**` or `agents/**` edits |
| `crates/hermes-batch/**` | Vibe | Batch/trajectory helpers |
| `crates/hermes-platforms/**` | Vibe | Messaging platform adapters, later |
| `crates/hermes-cli/**` | Buffy | `hbb` binary, command tree, output, CLI chat (B41) |
| `crates/hermes-tui/**` | Buffy | TUI, later; not week one (B41 79) |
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
git worktree add .worktrees/hbb-<name> -b agent/<name>/<package> origin/main
```

Push with `git push -u origin <branch>` and open a PR into `main`. Only Buffy
merges.

## Week-one packages

### Buffy — base, contracts, integration

Branch: `agent/buffy/b0-base-retarget`
Tasks: `buffy.md` 1–370 (B0–B40).

- Import the parity base at a pinned commit; keep MIT notices.
- Pin upstream `a6d60ed` and regenerate the ledger.
- Add `rust-toolchain.toml` and a macOS/Linux CI matrix.
- Freeze the eight interfaces in `research/option-b/week-one.md`.
- Own the merge train and reject overlapping PRs.
- Do not write provider, prompt, loop, tool, or CLI implementation code.

Acceptance: base builds; ledger regenerates; contracts merged; CI green.

### Foundation, config, state, providers, prompt, CLI — Buffy

Former Lyra (30), Rowan (30), and Lapis (60) boxes are Buffy's B41 371–490.
Those three task files are deleted. Their paths are Buffy-owned:
`crates/hermes-constants`, `hermes-time`, `hermes-utils`, `hermes-logging`,
`hermes-state`, `hermes-config`, `hermes-providers`, `hermes-agent/src/prompt*`,
`context*`, `compression*`, `hermes-cli`, `hermes-tui`.

No B41 path is frozen: all 120 boxes (371–490) are active and Buffy-owned.
Lapis #74 stays frozen at PR level, not path level; the maintainer closes it
or hands it back, and no lane rebases it.

### Codex — superseded (not a lane)

Former branch prefix: `agent/codex/`. Its 300 seed boxes were re-cut as the W
ledger (`vibe-2.md` 1–2500) and are counted once there: W0–W82 OpenCode-1,
W83–W165 OpenCode-2, W166–W249 Vibe-1. `codex.md` is history only; adopting it
would duplicate 300 loop boxes. Open Codex PRs (#69, #71, #73, #75, #102, #103)
stay open for the maintainer to close or hand to Vibe-2 for re-cut.

**Close rule:** only the maintainer closes a Codex or Lapis PR. Close #69/#71/
#73/#75/#102/#103 after a green re-cut (#136/#137) merges, or when the
maintainer rejects the re-cut. Buffy and Vibe-2 never close another lane's PR.
Lapis #74 follows the same rule after its frozen-path decision.

### Vibe-2 — merge desk (loop ledger adopted out)

Branch: `agent/vibe-2/`
Tasks: merge-desk duties (standing, not boxes); W0–W249 boxes adopted out
and ticked by Vibe-2 on adopter merge.

- W0–W82 (tasks 1–830): OpenCode-1, worked in `vibe-2.md` ranges.
- W83–W165 (tasks 831–1660): OpenCode-2, worked in `vibe-2.md` ranges.
- W166–W249 (tasks 1661–2500): Vibe-1, worked in `vibe-2.md` ranges.
- W0–W5 re-cut the six conflicted Codex PRs (open #136/#137 —
  OpenCode-1 coordinates there first, no duplicate branches).
- Merge desk: triage CLEAN lowest-open-first, record UNSTABLE/CONFLICTING,
  update merge-log, refresh status-matrix, flag green PRs for maintainer.
- Never rebase another lane's branch; never push `main`; never merge own PR.

Acceptance: triage published every session; every open PR has a named state.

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

Current lowest open box (2026-12-06, `main` `383ed62` + this branch):
Buffy 12 (B1-12, PR #108 open), OpenCode-1 1, OpenCode-2 1, Hermes 31
(H3 blocked; 38–40 done), Vibe-1 1, Vibe-2 1. B10–B29 (61–260) are
checked. Supersede state: Codex #69/#71/#73/#75 → #137, #102/#103 →
#136; both re-cuts stay open and unmerged.

- OpenCode-1: lowest open box from 1 up (O10–O19 first). Already merged,
  do not redo: 260, 262, 280–282, 284, 285, 290, 353–355, 462, 472,
  482, 483, 501, 523, 524.
- OpenCode-2: lowest open box from 1 up. Already merged, do not redo:
  101, 103–105, 108, 131, 136, 141–143, 162, 166, 170–173, 192, 198,
  217, 219, 220, 226, 262–264.
- Hermes: H3 live evidence (31–37) stays blocked; 38–40 done. H5: 51–56
  merged, 57–60 need a live client. H7 remainder: 80 only. H8 remainder:
  84–90. ACP 72–77 merged, do not redo. H11, H12, H14, H15 (minus 154),
  H18, H30, compat waves, 141–160, 181–190, 301–319 merged, do not redo.
- Vibe-1: start at box 1 (V0 batch contract).
- Vibe-2 ledger (merge desk, worked by adopters in `vibe-2.md` ranges):
  O1 works W0–W82 (lowest open from 1); W0–W5 overlap open PRs #136/#137 —
  coordinate there first, do not duplicate those branches. O2 works
  W83–W165 (lowest open from 831). Vibe-1 works W166–W249 (lowest open
  from 1661). Ticks by Vibe-2 merge desk on adopter merge.
- Fresh boxes per lane (lowest open from 1 still first): O1 O1HI–O1JF
  (2001–2500), O2 O2HI–O2JB (2001–2500), Hermes H200–H249 (2001–2500),
  Vibe-1 V200–V249 (2001–2500), Vibe-2 W200–W249 (2001–2500). Work
  lowest-open first so lanes stay independent; each block is same-file
  batchable, max 3 boxes per PR. Prior waves (O1/O2/H/V/W through 2000)
  remain open below and are worked first.

## Integration order

1. Buffy B0–B2: base import, retarget, contracts, CI.
2. Codex C0–C9 starts now: provider and prompt contracts needed by the active
   lanes are merged; use `ToolHandler` until the new `Tool` adapter lands in
   OpenCode-2.
3. OpenCode-2 O20–O29 and OpenCode-1 O10–O19 proceed independently; both
   target the merged `ToolHandler` contract.
4. Hermes H0–H3 writes oracle evidence and CI/Buffy executes it (agents do
   not run the oracle).
5. Hermes H4–H9 and Vibe V0–V14 own their crates and start independently.
6. Buffy merges in this order; no lane waits by stubbing another lane.
7. Lyra, Rowan, and Lapis paths are Buffy's since adoption and run in the same
   order as Buffy's own work; Codex loop work runs only through the W ranges.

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
