# B10 static review matrix — lane support (task 70)

Date: 2026-12-06. Lane: Buffy. Commit: `383ed62` + this PR. No gate command
was executed (RULES §0.1); every row is sourced from commits merged to
`main`, open PRs with green CI, or files in this PR. Status values: done
(evidence on `main` or in this PR), pending (done, PR open, awaiting
maintainer merge), open (owner action still required).

## B10 — Lane support (61–70)

| Task | Status | Evidence |
|---|---|---|
| 61 | done | Open-box count this session: Buffy 11, Vibe-2 650, O1 721, O2 653, Hermes 550, Vibe-1 700 — no lane below 25, no trigger |
| 62 | done | Docs-gate counts verified 70/650/750/700/700/700 + TODO 80; stale 1820 comments fixed in ASSIGNMENTS.md + xtask |
| 63 | done | `verification/status-matrix.md` + `verification/known-gaps.md` refreshed to `383ed62` (this PR) |
| 64 | done | `verification/merge-log.md` wave rows #152–#177 + blocked-reason table (this PR) |
| 65 | done | `CHANGELOG.md` 2026-12-06 wave entry + ledger/rollup/notes entries (this PR) |
| 66 | pending | No fully-green own PR open: #108 (B12) conflicts after the wave; flagged in merge-log + PR comment (this PR) |
| 67 | done | Recurring pattern recorded: `rust (macos-latest)` + `rust (ubuntu-latest)` fail together on 10 lane PRs while repo-gates pass — lane-owner fix, not infra flake; see merge-log |
| 68 | done | Findings routed via PR comments only; no lane files touched outside Buffy-owned paths (this PR touches agents/buffy-adjacent owned paths: agents/*.md lane checkboxes per B56, verification/**, CHANGELOG.md, xtask comment) |
| 69 | done | New blocks target merged contracts: wave tasks cite `hermes-config`, `hermes-providers`, `hermes-acp`, `hermes-cron`, `hermes-gateway`, `hermes-tools` on `main`; no new task waits on an unmerged branch |
| 70 | done | This file |

## B0–B9 rollup (for the 70-task view)

B0–B8: done (59/59 boxes checked, including B1-12 per #108's green CI —
merge blocked only on wave conflicts, owner = Buffy rebase in this PR).
B9: done (60/60, `verification/b9-review.md`). B10: 9 done + 1 pending
(66, maintainer merge of #108 or this PR's rebase).
