# Handoff — M1 in progress, merge train current

Date: 2026-12-06. `main` at `e46df33`. Branch for this refresh:
`agent/buffy/m9-merge-queue` (PR #185, own PR — maintainer merges).

Repo gates are Rust (`cargo run -p xtask -- docs|scan-secrets|scan-no-mock`).
No Python or shell file is tracked; the oracle runs the pinned upstream Python
tree through `xtask`; see `tools/README.md`. Agents do not run any of it
(RULES §0.1); CI is the executable gate.

## State

- 44 PRs merged in the 2026-12-06 train: 38 in the first wave, then
  #194/#196–#200. Rows and commits: `verification/merge-log.md`.
- Parity base merged in PR #22 (`09c3003`); oracle pin
  `a6d60eda2aa6d0bf59189a79647ca8e35600a141` (Hermes Agent v0.23.6) in
  `upstream/PINNED`.
- Ledger: **68 / 18,093 rows done** (0.38% strict; 1.07% of 6,383 production
  modules). `port_status.json` holds 137 partial rows vs 105 in the ledger —
  gap G3, fix is `xtask inventory` + `xtask ledger` by CI/the integrator.
- Lane boxes at this commit: Buffy 292/2000, Hermes 123/2500, OpenCode-1
  29/2500, OpenCode-2 47/2500, Vibe-1 0/2500, Vibe-2 0/2500 — **491 / 14500
  = 3.39%**. Milestone view stays separate: `TODO.md` 15/80.
- Worktrees: all 53 `hbb-*` worktrees live under `.worktrees/` (moved with
  `git worktree move`; registry intact). `RULES.md` §10 documents the new path.
- Gateway MCP: attached natively in this harness; tools answer against this
  repo (git status, file reads, rust-analyzer symbols).

## Lane blockers

1. **B1-12 contract compile tests (#108, own PR, CLEAN).** Waiting on the
   maintainer merge; no placeholder types were added (RULES "No mock code").
2. **Live evidence (H3 31–37, H6 69, H7 80, H8 84–90).** Blocked by §0.1:
   needs a runner session (CI or integrator) plus credentials for a live turn.
   #186 (replay cap) and #187 (H17 evidence) merged; a real client attach is
   still missing.
3. **Vibe-2 branches.** #136/#137/#141/#142/#151/#166/#168/#169/#178/#206/#207/
   #209 need owner rebases or fixes; the integrator never rebases another lane.
4. **Codex/Lapis PRs** (#69/#71/#73/#75/#102/#103, #74) stay open, cut-lane or
   superseded; only the maintainer closes them.

## Recorded gaps

G1 no branch protection, G2 no CODEOWNERS (both still open; see
`verification/auto-merge-policy.md`). G3 ledger drift (open). G4 evidence index,
G5 week-one vocabulary, G6 archive pointers — fixed 2026-12-06. G7 ownership
rows, G8 merge-desk exception — fixed. G9 Vibe-2 W boxes unticked on merge
(open). G10 HANDOFF stale, G11 PLAN missing merge workflow, G12 FILEMAP rows —
fixed in this refresh.

## Next unit

1. Maintainer merges #108 and #185 (both Buffy-owned).
2. G3 regeneration: `cargo run -q -p xtask -- inventory .upstream-pin/a6d60ed
   --out tools/inventory.json` then `cargo run -q -p xtask -- ledger`.
3. Vibe-2 owner pass: rebase the DIRTY branches, tick W17/W32/W33 boxes on
   merge (G9).
4. Live-evidence unblock: one one-shot turn, one approval-denied turn, one
   disposable-DB session, recorded per `verification/live-rerun-checklist.md`.
