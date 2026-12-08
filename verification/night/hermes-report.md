# Hermes night report — 2026-12-08 ~01:01 UTC

## Work orders
- `agents/hermes-1000.md` (H1001–H2000) does not exist on `main`. BLOCKED, no
  such file. Worked `agents/hermes.md` instead, lowest open ID first.
- Lowest open boxes H31–H37 are live-run evidence (run live turn, record
  output). BLOCKED by RULES §0.1 (agent execution disabled), recorded as
  blocked, never faked. Lowest actionable: H104/H106/H107, H116/H120,
  H121/H122/H123.

## Tasks completed (static work done, CI owns checks)
- H104/H106/H107 gateway hardening — PR #274, branch
  `agent/hermes/gw-104-107`. Per-frame token revalidation, threaded isolation
  test, error-text audit, expiry tests. Lane-owner static review: clean scope,
  no mock/stub markers.
- H116/H120 cron hardening — PR #272, branch `agent/hermes/cron-116-120`.
  Inactivity-timeout predicates + tests; H120 evidence rollup. CI fmt failed
  (use-list rewrap); fixed exactly per CI diff, pushed `466a391`.
- H121/H122/H123 ACP hardening — PR #273, branch `agent/hermes/acp-121-123`.
  New `tests/h12_hardening.rs` (behavior already frozen on main). Static
  review clean. Ubuntu rust failed in 19s (same fmt signature); exact diff
  locked until the run finishes, fix on next tick.
- Night cron `hermes-night` (`5b8007ce1efb`, every 15m) — PR #271, branch
  `agent/hermes/night-ops`. This report rides that PR.

## PRs
- Opened: #271 (cron record + this report), #272, #273, #274.
- Merged: none yet. No PR is all-green (macos pending on #271/#274; #272
  re-running after fmt fix; #273 ubuntu red). No HALT-hermes file. Cooldown
  clear since 00:51Z. Merges happen one-at-a-time per slow-merge-protocol on
  later ticks.
- Boxes stay unticked until merges land (lane rule); tick commit follows.

## Blockers
1. `agents/hermes-1000.md` missing — no H1001–H2000 work possible.
2. H31–H37, H80, H86–H88, H90, H137, H154, H161–H180 and similar live/probe
   boxes need execution (live runs, latency measurement) — blocked, deferred
   to CI/Buffy or a session with credentials.
3. #273 ubuntu failure cause unknown until run completes (presumed fmt).

## Remaining
- 287 open boxes in `agents/hermes.md`; 8 in flight (#272–#274).
- Next lowest actionable after current PRs: H110, H120-cron done in #272,
  then H124–H130 ACP audit/evidence (all static).
