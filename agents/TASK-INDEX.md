# Task index — 12870 active tasks

Six active lanes. One owner per lane, one branch per package.

> **Execution disabled:** agents do not run project code (§0.1). Read/edit files
> and use git on your own branch only. CI or Buffy runs every executable check.

| Lane | Task file | Tasks | Owned paths |
|---|---|---:|---|
| Buffy | [`buffy.md`](buffy.md) | 370 | base, contracts, CI, merge train, evidence, auto-merge |
| Vibe-2 | [`vibe-2.md`](vibe-2.md) | 2500 (shared ledger) | loop ledger: W0–W82 O1, W83–W165 O2, W166–W249 V1; merge desk ticks |
| OpenCode-1 | [`opencode-1.md`](opencode-1.md) | 2500 | terminal, read, write, edit, search, todo, guards |
| OpenCode-2 | [`opencode-2.md`](opencode-2.md) | 2500 | registry, schemas, toolsets, MCP, later tools |
| Hermes | [`hermes.md`](hermes.md) | 2500 | oracle, verification, gateway, cron, ACP |
| Vibe-1 | [`vibe.md`](vibe.md) | 2500 | batch, platforms |

Active total: **12870 concrete tasks** (Buffy 370 + 5 × 2500). Every working lane carries 2500: O1 O1HI–O1JF (2001–2500), O2 O2HI–O2JB (2001–2500), Hermes H200–H249, Vibe-1 V200–V249, Vibe-2 W200–W249 — all same-file, lowest-open-first, max 3 boxes per PR
(waves through O1JF, O2JB, H249, V249, W249). Buffy carries 370 (B0–B40); Vibe-2 ledger adopted out (merge desk).

Inactive/cut, preserved for history and excluded from the active 100% target:
Lyra 30, Rowan 30, Lapis 60, Codex 300 — **420 tasks**. Those lane files are
marked `INACTIVE`; their paths are frozen until Buffy explicitly reassigns them.

All new tasks (Buffy 31–370; expanded lanes 101–2500) are additive and
independent: tests, docs, or bounded edge work for a crate already on `main` (verification-only for Hermes: fixtures, probes, matrices, audits, notes — no production Rust). No new task waits on another lane's branch.
If two tasks touch the same file, the lane owner batches them; that is a file
conflict, not a dependency.

## Dependency order

The M1 contracts needed by the active lanes are merged. The five expanded
lanes are independent: each task targets crates already on `main`
(`hermes-config`, `hermes-providers`, `hermes-agent` prompt, `hermes-state`,
`hermes-tools` `ToolHandler`) or its own new crate. No expanded-lane task
waits on another active lane's unmerged branch.

1. Buffy B0–B2: base, contracts, CI.
2. Vibe-2 ledger W0–W249 adopted out (merge desk): W0–W82 OpenCode-1, W83–W165 OpenCode-2, W166–W249 Vibe-1; W0–W5 supersede the conflicted Codex PRs.
3. OpenCode-2 O20–O29: tool contract, registry, MCP; O2A–O2HH hardening.
4. OpenCode-1 O10–O19: local tools; O1A–O1HH hardening.
5. Hermes H0–H9: oracle, verification, gateway, cron, ACP; H10–H199 hardening (verification-only).
6. Vibe-1 V0–V9: batch and platforms; V10–V199 hardening.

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
