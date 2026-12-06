# B11–B14 static review matrix (tasks 71–110)

Date: 2026-12-06. Lane: Buffy. No gate command was executed
(RULES §0.1); every row is sourced from files in this branch, `origin/main`
`383ed62`, or the open/merged PR state read with `gh`.
Status values: done (evidence in this branch or on `main`), pending (done,
PR open), open (owner action required).

## B11 — Auto-merge policy (71–80)

| Task | Status | Evidence |
|---|---|---|
| 71 | done | `verification/auto-merge-policy.md` §Eligibility; 8 preconditions |
| 72 | done | policy §Blocklist; own PRs, cut lanes, DIRTY, UNSTABLE, cross-lane |
| 73 | done | policy §UNSTABLE retry rule; 2 re-runs, deterministic failures go to owner |
| 74 | done | policy §Auto-merge order; Hermes evidence → docs → lane code, lowest first |
| 75 | done | policy §Kill switch; `no-automerge` label, manual halt |
| 76 | done | policy §Actor; `agents/README.md` §Merge permissions |
| 77 | done | policy §Post-merge; merge-log + changelog + ticks + matrix |
| 78 | done | policy §Rollback; revert PR, never rewrite `main` |
| 79 | done | policy §Hours; merge only with drained CI queue |
| 80 | done | this file |

## B12 — Auto-merge guardrails (81–90)

| Task | Status | Evidence |
|---|---|---|
| 81 | done | policy §Required checks; three checks listed; branch protection API 404 recorded as gap G1 |
| 82 | done | policy §CODEOWNERS; no `.github/CODEOWNERS`, manual map, gap G2 |
| 83 | done | `.github/workflows/ci.yml` `repo gates` runs `xtask docs`; policy §Gates |
| 84 | done | same job runs `scan-secrets` and `scan-no-mock`; policy §Gates |
| 85 | done | policy §Path-ownership; diff-vs-ASSIGNMENTS precondition |
| 86 | done | policy §Throttle; 1/10 min, 6/hour, one at a time |
| 87 | done | policy §Conflict window; 3 commits or `CONFLICTING` |
| 88 | done | policy §Never rebase; RULES §10 restated |
| 89 | done | policy §Dry-run checklist; 8 checks |
| 90 | done | this file |

## B13 — Merge-log automation support (91–100)

| Task | Status | Evidence |
|---|---|---|
| 91 | done | merge log §Entry template; PR, lane, tasks, commit, CI, changelog, evidence |
| 92 | done | merge log §Wave record #152–#177; 20 merged rows incl. #153/#157 |
| 93 | done | merge log §Wave-3 queue #170–#184; merged vs open, no fake rows |
| 94 | done | merge log §Hermes evidence queue #186–#192; all open, marked open |
| 95 | done | merge log §Reconciliation; 147 merged, 51 backfilled, 0 missing; 7 non-main refs explained |
| 96 | done | pre-import #11–#21 section relabelled Archived |
| 97 | done | merge log §Per-week summary; format pinned |
| 98 | done | new changelog entries link `verification/merge-log.md`; merge log rows link `../CHANGELOG.md` |
| 99 | done | 147/147 merged PRs have a merge-log row after backfill |
| 100 | done | this file |

## B14 — Changelog upkeep (101–110)

| Task | Status | Evidence |
|---|---|---|
| 101 | done | wave entry #152–#177 corrected to the actual 20 merged PRs (adds #153/#157, drops out-of-range #122/#66) |
| 102 | done | `CHANGELOG.md` §Added — 2026-12-06 O1/O2 wave-3 queue |
| 103 | done | `CHANGELOG.md` §Added — 2026-12-06 Hermes evidence queue |
| 104 | done | `CHANGELOG.md` §Added — 2026-12-06 auto-merge policy |
| 105 | done | wave-four `10070` entry present at `CHANGELOG.md` §Wave-four expansion |
| 106 | done | header pins newest-first `[Unreleased]` and Keep a Changelog type headings |
| 107 | done | new entries link the merge log; changelog header links the merge log |
| 108 | done | heading scan: no duplicate section; cumulative merge-train bullets are history, not duplicates |
| 109 | done | queue entries say open/not merged; merged rows cite merged PRs only |
| 110 | done | this file |

## Totals

- B11: 10 done.
- B12: 10 done.
- B13: 10 done.
- B14: 10 done.

The two gaps (G1 branch protection, G2 CODEOWNERS) are policy prerequisites
for automated enforcement, not missing documentation. No merge claim in this
file depends on a check the authoring agent executed.
