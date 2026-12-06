# Task index — 14500 active tasks

Six active lanes. One owner per lane, one branch per package.

> **Refreshed (2026-12-06, `main` `383ed62` + this branch):** active total
> 14500; next open boxes below; nothing archived.

> **Counts (2026-12-06):** Buffy 2000 (B0–B56), OpenCode-1 2500,
> OpenCode-2 2500, Hermes 2500, Vibe-1 2500, Vibe-2 2500 shared ledger.
> The closed Lyra, Rowan, and Lapis work is Buffy's own B41 (371–490), not a
> separate lane, and those files are deleted. Codex's 300 seed boxes are
> superseded by the W ledger and counted once, not twice.

> **Execution disabled:** agents do not run project code (§0.1). Read/edit files
> and use git on your own branch only. CI or Buffy runs every executable check.

| Lane | Task file | Tasks | Owned paths |
|---|---|---:|---|
| Buffy | [`buffy.md`](buffy.md) | 2000 | base, contracts, CI, merge train, evidence, foundation/config/state, providers/prompt, CLI |
| Vibe-2 | [`vibe-2.md`](vibe-2.md) | 2500 (shared ledger) | loop ledger: W0–W82 O1, W83–W165 O2, W166–W249 V1; merge desk ticks |
| OpenCode-1 | [`opencode-1.md`](opencode-1.md) | 2500 | terminal, read, write, edit, search, todo, guards |
| OpenCode-2 | [`opencode-2.md`](opencode-2.md) | 2500 | registry, schemas, toolsets, MCP, later tools |
| Hermes | [`hermes.md`](hermes.md) | 2500 | oracle, verification, gateway, cron, ACP |
| Vibe-1 | [`vibe.md`](vibe.md) | 2500 | batch, platforms |

Active total: **14500 concrete tasks** (Buffy 2000 + 5 × 2500). Every working
lane carries 2500: O1 O1HI–O1JF (2001–2500), O2 O2HI–O2JB (2001–2500), Hermes
H200–H249, Vibe-1 V200–V249, Vibe-2 W200–W249 — all same-file,
lowest-open-first, max 3 boxes per PR (waves through O1JF, O2JB, H249, V249,
W249). Buffy carries 2000: B0–B40 (370) plus B41 absorbed closed-lane blocks
(371–490) plus B42–B56 crate waves (491–2000).

Nothing is archived. The former Lyra, Rowan, and Lapis work is folded into
`buffy.md` as B41; their files are deleted and their paths are Buffy-owned.
Codex's 300 boxes are **superseded**, not parked: they were re-cut as the W
ledger, so they are counted once inside the 2500 W boxes, with a single owner
per range.

All new tasks (Buffy 31–2000; expanded lanes 101–2500) are additive and
independent: tests, docs, or bounded edge work for a crate already on `main` (verification-only for Hermes: fixtures, probes, matrices, audits, notes — no production Rust). No new task waits on another lane's branch.
If two tasks touch the same file, the lane owner batches them; that is a file
conflict, not a dependency.

## Next open ranges — 2026-12-06

Lowest open box per lane (B10–B29 are checked; B1-12 remains blocked):

| Lane | Next open | Block/state |
|---|---:|---|
| Buffy | 12 | B1-12 contract drift tests (PR #108 open) |
| OpenCode-1 | 1 | O10 |
| OpenCode-2 | 1 | O20 |
| Hermes | 31 | H3 live evidence (blocked; 38–40 done) |
| Vibe-1 | 1 | V0 |
| Vibe-2 | 1 | W0 / merge desk |

Supersede state: Codex #69/#71/#73/#75 are superseded by Vibe-2 #137;
#102/#103 by #136. Both re-cuts remain open and UNSTABLE, so the Codex
PRs stay open until a green re-cut lands. Only the maintainer closes a Codex
or Lapis PR; lanes never close another lane's PR.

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
5. Hermes H0–H9: oracle, verification, gateway, cron, ACP; H10–H249 hardening (verification-only).
6. Vibe-1 V0–V9: batch and platforms; V10–V249 hardening.

The adopted lanes run in Buffy's order. Lyra, Rowan, and Lapis paths are
Buffy-owned, so a task there is a normal Buffy task. Codex loop work runs only
through the W ranges, never from `codex.md`.

## Rules

- **Execution disabled:** no agent runs `cargo`, tests, scripts, binaries,
  package managers, or project code. CI or Buffy runs the executable gate.
- A task is done when its code, tests, and evidence are written and statically
  reviewed. “Passes” in an old task means “implemented; check deferred to CI”.
- Every active task maps to one active owner. Do not edit another lane's paths. `codex.md` has no owner: its boxes are superseded by the W ledger.
- Codex #69/#71/#73/#75 are superseded by #137; #102/#103 by #136. Neither re-cut has merged as of 2026-12-06.
- `TODO.md` is the milestone view; these files are the granular work orders.
- No fake task completion. A blocked task stays open with the blocker named.
- A package branch covers five tasks; one branch per agent per package.
