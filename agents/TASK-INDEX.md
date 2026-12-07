# Task index — 3570 active tasks

Six active lanes. One owner per lane, one branch per package.

> **Execution disabled:** agents do not run project code (§0.1). Read/edit files
> and use git on your own branch only. CI or Buffy runs every executable check.

| Lane | Task file | Tasks | Owned paths |
|---|---|---:|---|
| Buffy | [`buffy.md`](buffy.md) | 70 | base, contracts, CI, merge train, evidence |
| Vibe-2 | [`vibe-2.md`](vibe-2.md) | 650 | loop, turn, events, approval, dispatch |
| OpenCode-1 | [`opencode-1.md`](opencode-1.md) | 750 | terminal, read, write, edit, search, todo, guards |
| OpenCode-2 | [`opencode-2.md`](opencode-2.md) | 700 | registry, schemas, toolsets, MCP, later tools |
| Hermes | [`hermes.md`](hermes.md) | 700 | oracle, verification, gateway, cron, ACP |
| Vibe-1 | [`vibe.md`](vibe.md) | 700 | batch, platforms |

Active total: **3570 concrete tasks**. OpenCode-2, Hermes, and Vibe-1 carry
700 each (waves through O2BH, H69, V69). OpenCode-1 carries 750 (through
O1BM). Vibe-2 carries 650 (through W64). Buffy carries 70 (B10 10/10 done).

Inactive/cut, preserved for history and excluded from the active 100% target:
Lyra 30, Rowan 30, Lapis 60, Codex 300 — **420 tasks**. Those lane files are
marked `INACTIVE`; their paths are frozen until Buffy explicitly reassigns them.

## Status sources

Three different rulers. Do not mix them.

| Ruler | File | What it counts |
|---|---|---|
| Lane boxes | `agents/<lane>.md` | authored work orders: tests, docs, edges, fixtures |
| Milestones | `TODO.md` | product milestones (M1–M7) |
| Port ledger | `CONVERSION-LEDGER.md` | upstream modules actually ported; the only percentage that counts |

A box is ticked only when its named deliverable is on `main`; a merged wave
does not auto-tick boxes it did not individually satisfy. Lane boxes and
`TODO.md` may lag the ledger, never lead it. Never quote a task percentage as
project completion: only `CONVERSION-LEDGER.md` strict completion is parity.

All new tasks (Buffy 31–50; expanded lanes 101–200) are additive and
independent: tests, docs, or bounded edge work for a crate already on `main`. No new task waits on another lane's branch.
If two tasks touch the same file, the lane owner batches them; that is a file
conflict, not a dependency.

## Dependency order

The M1 contracts needed by the active lanes are merged. The five expanded
lanes are independent: each task targets crates already on `main`
(`hermes-config`, `hermes-providers`, `hermes-agent` prompt, `hermes-state`,
`hermes-tools` `ToolHandler`) or its own new crate. No expanded-lane task
waits on another active lane's unmerged branch.

1. Buffy B0–B2: base, contracts, CI.
2. Vibe-2 W0–W29: event, turn, loop, approval, dispatch (Codex domain, re-cut; W0–W5 supersede the conflicted Codex PRs).
3. OpenCode-2 O20–O29: tool contract, registry, MCP; O2A–O2O hardening.
4. OpenCode-1 O10–O19: local tools; O1A–O1O hardening.
5. Hermes H0–H9: oracle, verification, gateway, cron, ACP; H10–H14 hardening.
6. Vibe-1 V0–V9: batch and platforms; V10–V34 hardening.

Cut lanes are out of the active order. Lyra, Rowan, Lapis, and Codex paths are frozen;
if an active task needs a change there, stop and let Buffy reassign the path.

## Rules

- **Execution disabled:** no agent runs `cargo`, tests, scripts, binaries,
  package managers, or project code. CI or Buffy runs the executable gate.
- A task is done when its code, tests, and evidence are written and statically
  reviewed. “Passes” in an old task means “implemented; check deferred to CI”.
- Every active task maps to one active owner. Do not edit another lane's paths. Inactive tasks have no owner; do not edit inactive paths.
- `TODO.md` is the milestone view; these files are the granular work orders.
- No fake task completion. A blocked task stays open with the blocker named.
- A package branch covers five tasks; one branch per agent per package.

## Loan — OpenCode-1 boxes 251–750 (2026-12-07)

Vibe-1 holds boxes 251–750 of [`opencode-1.md`](opencode-1.md) for this run,
loaned 2026-12-07. Boxes 1–250 stay OpenCode-1's and are never edited or
ticked by Vibe-1. Loan terms: max 3 boxes per PR, one module per PR, owned
paths `crates/hermes-tools/**` (terminal, read, write, edit, search, todo,
guards) for the loan window. Ticks require merged evidence on `main`.
