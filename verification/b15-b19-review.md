# B15–B19 static review matrix (tasks 111–160)

Date: 2026-12-06. Lane: Buffy. Commit: `origin/main` `383ed62` + this
branch. No gate command was executed (RULES §0.1); rows cite files in this
branch, merged commits, or open PRs read with `gh`.

## B15 — Status-matrix upkeep (111–120)

| Task | Status | Evidence |
|---|---|---|
| 111 | done | H0–H9 rollup 80 PASS / 20 BLOCKED; Hermes 1–100 box state is 81 checked / 19 open; one blocked box is ticked as a record, not a pass |
| 112 | done | #186 (replay ring 512) recorded in the H5 57–60 row and pending queue; open, not merged |
| 113 | done | #187 recorded in the H7 80 row and pending queue; open, not merged |
| 114 | done | #188 recorded in the H6 69 row and pending queue; open, not merged |
| 115 | done | #189 recorded as open harness hardening under H0/H2; no verdict change |
| 116 | done | #190 recorded as the open H19 rollup under H9; no verdict change |
| 117 | done | open-PR paragraph refreshed 62 → 63 open |
| 118 | done | every BLOCKED row stays BLOCKED; 0 FAIL; no blocked box counted as PASS |
| 119 | done | every row cites `verification/*` on `main` or a named open PR |
| 120 | done | this file |

## B16 — Known-gaps upkeep (121–130)

| Task | Status | Evidence |
|---|---|---|
| 121 | done | gap index reconciled to H3/H5/H6/H7/H8 blocked rows in `known-gaps.md` |
| 122 | done | replay-ring deviation recorded: #186 open, not closed |
| 123 | done | `crates/hermes-cron` exists (#138) with hardening (#152); task 69 stays blocked only on an enabled firing run |
| 124 | done | `crates/hermes-acp` exists (#145); #187 evidence open; task 80 still needs a live client |
| 125 | done | H3 31–37 remain BLOCKED; #176 merged documentation, not live runs |
| 126 | done | cron-runtime gap closed with #138/#152 cited; other gaps stay open |
| 127 | done | no gap closed by fixture-only evidence; gateway/ACP/cron live gaps stay open |
| 128 | done | H1 prompt fixture still lacks `input_schema`/`tool_results`; no open H2 fixture TODO markers remain |
| 129 | done | known-gaps header stamped `main 383ed62` + this branch |
| 130 | done | this file |

## B17 — Docs-gate upkeep (131–140)

| Task | Status | Evidence |
|---|---|---|
| 131 | done | `verification/docs-gate.md` count table matches all six lane headers |
| 132 | done | Buffy 2000 is the docs-gate expectation; stale task text updated |
| 133 | done | `agents/**` link scan: 0 broken |
| 134 | done | `verification/**` link scan: 0 broken |
| 135 | done | `research/**` link scan: 0 broken |
| 136 | done | six lane headers carry 2000/2500 and contiguous ranges |
| 137 | done | TASK-INDEX 14500 = Buffy 2000 + 5 × 2500 |
| 138 | done | `verification/docs-gate.md` §Failure triage: counts, links, secrets, no-mock |
| 139 | done | PR template still lists package, task IDs, results, gaps |
| 140 | done | this file |

## B18 — TASK-INDEX upkeep (141–150)

| Task | Status | Evidence |
|---|---|---|
| 141 | done | TASK-INDEX active total 14500; stale 10370 task text updated |
| 142 | done | per-lane rows 2000/2500 match lane headers |
| 143 | done | Lyra 30 + Rowan 30 + Lapis 60 folded into Buffy B41 (120 boxes); Codex 300 superseded by the W ledger, counted once |
| 144 | done | next-open ranges published: Buffy 12 (B1-12), O1 1, O2 1, Hermes 31, Vibe-1 1, Vibe-2 1 |
| 145 | done | #69/#71/#73/#75 → #137 and #102/#103 → #136 recorded in TASK-INDEX and ASSIGNMENTS |
| 146 | done | lane ranges are disjoint by file: B 1–2000, O1/O2/H/V1/V2 each 1–2500 |
| 147 | done | dependency order cites merged `hermes-config`, `hermes-providers`, `hermes-state`, `hermes-tools`, prompt, plus merged `hermes-acp`/`hermes-cron`/`hermes-gateway` |
| 148 | done | TASK-INDEX stamped `main 383ed62` + this branch |
| 149 | done | TASK-INDEX rows match the ASSIGNMENTS ownership map |
| 150 | done | this file |

## B19 — Lane-file audits (151–160)

| Task | Status | Evidence |
|---|---|---|
| 151 | done | O1 sequential 1..2500, 2500 boxes |
| 152 | done | O2 sequential 1..2500, 2500 boxes |
| 153 | done | Hermes sequential 1..2500, 2500 boxes |
| 154 | done | Vibe-1 sequential 1..2500, 2500 boxes |
| 155 | done | Vibe-2 sequential 1..2500, 2500 boxes |
| 156 | done | Buffy sequential 1..2000, 2000 boxes |
| 157 | done | 63 open PRs, 0 branch names outside `agent/<lane>/<pkg>-<slug>` |
| 158 | done | no lane file claims another lane's production path; merge-log §Path conflicts records zero active overlap |
| 159 | done | all six lane files carry the execution-disabled note |
| 160 | done | this file |

## Totals

B15 10 done, B16 10 done, B17 10 done, B18 10 done, B19 10 done.
No row claims an executable check the authoring agent ran.
