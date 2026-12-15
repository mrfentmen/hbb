# Hermes night report — 2026-12-08 ~02:55 UTC

## Work orders
- `agents/hermes-1000.md` (H1001–H2000) does not exist on `main`. BLOCKED, no
  such file. Worked `agents/hermes.md` instead, lowest open ID first.
- Lowest open boxes H31–H37 are live-run evidence. BLOCKED by RULES §0.1
  (agent execution disabled), recorded as blocked, never faked.

## Merged to main
- #271 night-ops, #272 H116/H120, #274 H104/H106/H107 (desk), #275 tick
  H104/106/107/116/120 (self-merged per slow protocol, `323f602`).
- Merge-log entry for #275 NOT appended: the live table lives on
  `agent/buffy/lead-slow-merge` (committed) + its dirty tree (desk entries).
  Touching it breaks RULES §0.1 lane rule. Desk owns the log catch-up.

## Tasks completed
- H104/H106/H107, H116/H120: done, merged, ticked.
- H110 gateway evidence: PR #278 open (`agent/hermes/h110-evidence`).
- H121/H122/H123 ACP: PR #273 open. macos failed on
  `v254_cancel_keeps_partial_results_done_items_keep_usage`
  (`hermes-batch`, untouched by this PR, ubuntu green) — rerun in flight.
- H124/H125/H126 ACP: PR #280 open (`agent/hermes/acp-124-126`).
- H127/H128/H129 ACP: PR #279 open; lane-owner fmt fix pushed (`9cee73e`,
  two collapsible lines joined). CI re-running.
- Night cron `hermes-night` (`5b8007ce1efb`, every 15m) installed. One tick
  failed on model credit limit; job persists.

## PRs
- Opened total: #271, #272, #273, #274, #275, #278, #279, #280.
- Merged: #271, #272, #274, #275. Open: #273, #278, #279, #280.
- Never merged red/conflicted; single-flight lock used for #275.

## Blockers
1. `agents/hermes-1000.md` missing — no H1001–H2000 work possible.
2. Live/probe boxes (H31–37, H80, H86–88, H90, …) need execution — blocked.
3. Merge-log table lives on another lane's branch — cannot append (lane rule).

## Remaining
- ~281 open boxes (282 minus H110 in #278, once merged); 9 in flight
  (H121–129 across #273/#279/#280).
- Next: H130 ACP rollup + tick PR for H110/H121–129 after merges; then
  H131–140 cross-surface (mostly static compare/audit work).
