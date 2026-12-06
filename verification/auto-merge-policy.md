# Auto-merge policy and guardrails (B11–B12, tasks 71–90)

Date: 2026-12-06. Owner: Buffy (integrator). Status: **manual policy**.
No auto-merge workflow or bot is installed; this document is the rule set
Buffy follows, and CI remains the executable gate (RULES §0.1, §10).
Sources: `.github/workflows/ci.yml`, `crates/xtask`, `RULES.md` §10,
`agents/ASSIGNMENTS.md`, the current open/merged PR state (62 open,
147 merged), and `verification/merge-log.md`.

## Eligibility (task 71)

A PR enters the merge queue only when every condition holds:

1. `mergeStateStatus` is `CLEAN` against current `origin/main`.
2. All three required checks are `SUCCESS`: `rust (ubuntu-latest)`,
   `rust (macos-latest)`, and `repo gates`.
3. Buffy has posted a triage note naming the lane, task IDs, and evidence.
4. The changed paths are owned by the PR's lane in `agents/ASSIGNMENTS.md`.
5. The PR is not authored by Buffy (own-PR rule, task 72).
6. No requested-changes review or unresolved thread remains.
7. The branch is cut from current `main` or is at most the conflict window
   behind it (task 87).
8. The PR body marks executable checks "not run (agent execution disabled)"
   and does not claim a gate the author did not run.

Green CI is necessary, not sufficient: a path or evidence violation blocks
the merge even when all checks pass.

## Blocklist (task 72)

Never auto-merge:

- Buffy's own PRs (#108, #185): the maintainer merges them.
- Cut/frozen lanes: Codex (#69, #71, #73, #75, #102, #103) and Lapis #74.
- `CONFLICTING`/`DIRTY` branches, including #163.
- `UNSTABLE` branches with any failing check: #136, #137, #141, #142,
  #151, #166, #168, #169, #174, #178, #183, #194, #196, #198, #200,
  #206, #207, #217.
- A PR touching another lane's owned paths or `agents/`, `verification/`,
  `RULES.md`, or `.github/` without Buffy ownership.
- A PR that duplicates an already-merged task box or supersedes one without
  a recorded close rule.
- A PR whose evidence is fixture-only where the task requires runtime proof.

## UNSTABLE retry rule (task 73)

- Re-run failed jobs at most twice.
- Re-run only after checking that the failure is environmental: a loopback
  or runner flake, a cache/network error, or a check that passed on the same
  commit before. Record the failing job, OS, test, and run ID.
- Do not re-run a deterministic `fmt`, `clippy`, or compile failure; send it
  back to the lane owner.
- After two failed re-runs, ping the owner and leave the PR out of the queue.
- A test that fails on two separate PRs is a recurring flake and is
  escalated, not retried indefinitely.

## Auto-merge order (task 74)

1. Hermes evidence and verification PRs (no production code).
2. Docs, ledger, and gate fixes.
3. Lane code in dependency order: contracts, config/state, providers,
   prompt, loop/tools, CLI.
4. Lowest open PR first inside the same tier.
5. Never merge a PR whose lower stack entry is still open.
6. Own PRs are flagged, never merged.

Merges are one at a time; wait for the prior merge's `main` CI to start
before merging the next PR.

## Kill switch (task 75)

- Apply the `no-automerge` label to a PR, or tell the integrator
  "halt auto-merge".
- The queue stops immediately; PRs already merged are not reverted unless
  `main` is red.
- The label is removed only by the maintainer after the cause is recorded in
  the merge log.
- No config flag exists because no automation exists; the manual label is
  the switch.

## Actor and permissions (task 76)

- Actor: Buffy, acting as integrator. Only Buffy merges; lane owners never
  merge their own or another lane's PR.
- Token scope for the integrator: `pull_request: write`, `contents: write`,
  `checks: read`; no admin, no force-push, no branch-protection changes.
- The actor records the merge commit and CI run in `verification/merge-log.md`
  in the same session.
- Details are mirrored in `agents/README.md` §Merge permissions.

## Post-merge verification (task 77)

A merge is complete only when all four records exist:

1. `verification/merge-log.md` row: PR, lane, tasks, merge commit, CI run.
2. `CHANGELOG.md` entry for the user-visible change.
3. Lane-file checkboxes for the merged task IDs.
4. `verification/status-matrix.md` verdict when the PR changes a surface.

If any record is missing, the next merge is held until it is written.

## Rollback (task 78)

- Revert the merge commit on `main` through a new PR; never force-push or
  rewrite `main`.
- Record the revert in the merge log with the original PR, revert PR, and
  reason.
- Re-open the lane boxes that the merge had ticked.
- If `main` is red because of the merge, roll back before any other merge.
- A revert is not an auto-merge exemption: the re-landed PR runs the full
  eligibility check again.

## Auto-merge hours (task 79)

- Merge only when the CI queue is drained: no required check is pending on
  `main` or on the candidate PR.
- Default window: after CI has completed for the current `main` commit and
  before the next batch of lane pushes; no scheduled overnight merges.
- Stop when a runner incident, GitHub outage, or repeated flake is active.

## Required checks review (task 81)

Expected required checks, from `.github/workflows/ci.yml`:

| Check | Covers |
|---|---|
| `rust (ubuntu-latest)` | fmt, clippy `-D warnings`, workspace tests |
| `rust (macos-latest)` | fmt, clippy `-D warnings`, workspace tests |
| `repo gates` | secret scan, no-mock scan, docs gate |

Audit result: `gh api repos/mrfentmen/hbb/branches/main/protection` returns
HTTP 404 "Branch not protected". The three checks are enforced by convention
and by the merge queue, not server-side branch protection. **Gap G1**: pin
the ruleset before treating auto-merge as enforced.

## CODEOWNERS audit (task 82)

- `.github/CODEOWNERS` does not exist.
- Ownership is enforced manually from `agents/ASSIGNMENTS.md` and the
  path-ownership check in task 85.
- **Gap G2**: add CODEOWNERS for Buffy-owned coordination paths
  (`agents/**`, `verification/**`, `.github/**`, root manifests) when the
  maintainer enables enforcement.

## Gates inside auto-merge (tasks 83–84)

`repo gates` is a required check and runs three steps:

- `cargo run -q -p xtask -- scan-secrets`
- `cargo run -q -p xtask -- scan-no-mock`
- `cargo run -q -p xtask -- docs`

Therefore docs-gate counts/links and secret/no-mock scans are inside the
auto-merge precondition. A PR with a failing `repo gates` job is UNSTABLE
and blocklisted.

## Path-ownership precondition (task 85)

Before merging, compare `gh pr diff <n> --name-only` against the lane's
owned paths in `agents/ASSIGNMENTS.md`:

- Any file outside the lane's paths stops the merge.
- `lib.rs`, `agents/**`, `verification/**`, `RULES.md`, and `.github/**`
  are Buffy/OpenCode-2 boundaries and are checked explicitly.
- Findings go back to the owner as a PR comment; Buffy does not edit the
  lane's branch to fix ownership.

## Max-PR-per-hour throttle (task 86)

- One merge at a time.
- At most one merge per 10 minutes and six per hour.
- The next merge waits for the prior `main` CI run to appear and start.
- A red `main` resets the throttle until the revert lands.

## Conflict window (task 87)

- Rebase is required when `main` advances three or more commits after the
  PR's head, or immediately when GitHub reports `CONFLICTING`.
- The lane owner rebases; Buffy never rebases another lane's branch.
- A PR older than the window is removed from the queue until rebased and
  re-checked.

## Never rebase another lane (task 88)

RULES §10: never switch to, rebase, amend, reset, or force-push another
agent's branch. If its work is needed, wait for the merge and rebase on
`main`. This applies inside auto-merge too; the queue skips the PR rather
than repairing it.

## Dry-run checklist (task 89)

Before enabling or resuming the queue, Buffy checks:

- [ ] `origin/main` is green and no required check is pending.
- [ ] Every queued PR is `CLEAN` with three `SUCCESS` checks.
- [ ] The lowest PR's paths are inside its lane's ownership map.
- [ ] The PR is not own-authored and not on the blocklist.
- [ ] The merge-log template row and changelog target are ready.
- [ ] The kill-switch label is documented and the maintainer knows it.
- [ ] The conflict window and throttle are recorded for this session.
- [ ] Known gaps G1 (branch protection) and G2 (CODEOWNERS) are stated,
      not silently skipped.

## Boundaries

This policy does not authorize pushing `main` from an agent session, does
not replace CI, and does not claim automation that is not installed. The
merge log remains the source of truth for what actually merged.
