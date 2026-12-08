# Hermes night report — 2026-12-08 ~02:40 UTC

## Work orders
- `agents/hermes-1000.md` (H1001–H2000) does not exist on `main`. BLOCKED, no
  such file. Worked `agents/hermes.md` instead, lowest open ID first.
- Lowest open boxes H31–H37 are live-run evidence. BLOCKED by RULES §0.1
  (agent execution disabled), recorded as blocked, never faked.

## Merged to main (by merge desk while AFK)
- #271 night-ops (cron record + prior report) → `cbd5baf`.
- #272 H116/H120 cron hardening (incl. lane-owner fmt fix `466a391`).
- #274 H104/H106/H107 gateway hardening → `208974d`.
- #258 port lane → `e595116` (not mine; noted for cooldown only).

## Tasks completed
- H104/H106/H107: done, merged. H116/H120: done, merged. Tick PR #275 open
  (`agent/hermes/tick-h10-h11`); this report rides it.
- H121/H122/H123 ACP: PR #273, lane-owner fmt fix pushed (`0cd44fd`,
  two over-wrapped `handle_line` calls joined per CI diff). Awaiting green.
- Night cron `hermes-night` (`5b8007ce1efb`, every 15m) installed. One tick
  failed on model credit limit (provider-side, not repo-side); job persists,
  retries next tick. No duplicate created.

## PRs
- Opened total: #271, #272, #273, #274, #275. Merged: #271, #272, #274.
- Open: #273 (fix pushed, CI re-running), #275 (tick + report, docs-only).
- Never merged red/conflicted; cooldown respected per desk log.

## Blockers
1. `agents/hermes-1000.md` missing — no H1001–H2000 work possible.
2. H31–H37, H80, H86–H88, H90 and similar live/probe boxes need execution —
   blocked, deferred to CI/Buffy or a credentialed session.
3. Model credit limit hit on one cron tick — if it persists, pin another
   provider or top up; lane work continues on direct sessions meanwhile.

## Remaining
- 282 open boxes in `agents/hermes.md` (287 minus 5 ticked in #275, once
  merged); 3 in flight (H121–123 in #273).
- Next lowest actionable after #273/#275: H110 (gateway evidence rollup),
  H124–H130 ACP audit/evidence — all static.
