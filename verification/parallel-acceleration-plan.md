# Parallel acceleration plan — hbb conversion

Status: proposed 2026-12-08. Supersedes the single 15-minute work-and-merge loop
(now paused). Goal: raise `CONVERSION-LEDGER.md` strict completion from 0.38%
to 100.00% with many agents, without collisions or weakened parity.

## Where time goes now (measured)

- Work-order boxes: 1,265/3,570 = 35.4% on `origin/main`.
- Official ledger: 68/18,093 done = 0.38% (production 68/6,383 = 1.07%).
- ~160 open PRs; at most 1-2 green at any moment.
- Almost every new port PR fails `cargo fmt --all --check` in both rust jobs
  (CI pattern: 1 pass / 2 fail in ~30 s). It takes a second agent and a second
  CI run to turn it green, then a cooldown before it can merge.
- Port agents may not write `tools/port_status.json` or `agents/*.md`, so a
  merged port does not move either percentage. This is the real bottleneck.

## Roles (one owner per role, all run in parallel)

| Role | Max agents | Owns | Never touches |
|---|---:|---|---|
| Claim clerk | 1 | `verification/claims.md`, module assignment | Rust code, merge |
| Port worker | up to 12 | one module, one worktree, one branch | shared files, merges |
| CI fixer | up to 4 | red PRs only; exact rustfmt diff / real clippy fix | assertions, count pins, merges |
| Shared-file integrator | 1 | `crates/*/src/lib.rs`, `rollup_v69.rs`, manifests | other lanes' code, merges |
| Ledger closer | 1 | `tools/port_status.json`, `agents/<lane>.md` boxes, batch files | Rust code, merges |
| Merge desk | 1 | `.night/merge.lock`, `verification/merge-log.md` | code, claim registry |

## Claim protocol (prevents two agents porting the same module)

1. Clerk keeps `verification/claims.md` with rows
   `inventory key | lane | owner | worktree | branch | PR | claimed at | expires`.
2. Worker picks a key from `verification/production-batch-9.md` (smallest first),
   then asks the clerk to claim it. No claim, no work.
3. Claim expires after 45 min of no push; clerk releases it. A PR number turns
   the claim permanent until merged or closed.
4. PR title must contain the exact inventory key. This makes `gh pr list` the
   second, independent claim check.

## Worker contract (copy into each new agent prompt)

- Work only in your assigned worktree under `.worktrees/loop/`, branch from
  `origin/main`, format `agent/<lane>/<slug>`.
- Read `RULES.md` fully. §0.1: no `cargo`, `rustc`, `fmt`, `clippy`, tests,
  binaries, scripts, or project code execution. Use file edits, `git`, `gh`.
- Read the upstream module and its tests at `.upstream-pin/a6d60ed`.
- Implement real behavior; add upstream-derived Rust parity tests.
- Do not edit `Cargo.toml`, `tools/port_status.json`, `RULES.md`, `AGENTS.md`,
  `agents/*`, `verification/*`, or another lane's `lib.rs`. Put tests in a new
  file and include the source with `#[path]` if `lib.rs` is owned elsewhere.
- Push `-u`, open a PR titled with the exact inventory key, body
  "checks deferred to CI". Never merge. Report PR, head SHA, blockers.

## Fixer contract

- Work from `gh pr checks <n>`, then `gh run view <run-id> --log-failed`.
- Apply CI's exact rustfmt diff when that is the failure. Fix clippy/compile
  errors at the cause.
- Never weaken assertions, add `#[allow]` suppressions, or touch count pins
  without CI proof of drift.
- Rebase on current `origin/main`, push `--force-with-lease`, recheck CI,
  report head SHA and states. Never merge.

## Speed changes

1. **Fix rate, not port rate.** Keep a standing pool of 4 CI fixers fed by a
   single query: all open PRs with 2 failed rust jobs. Fixers take the lowest
   PR number first. This alone roughly doubles merged boxes per hour.
2. **Merge desk: one PR at a time, cooldown 10 min -> 3 min** when all checks are
   green and the PR is `MERGEABLE`. Keep 10 min after any conflict, for that
   lane. No batches, no force merges, no HALT-lane merges.
3. **Close the loop on percentages.** After each merge, the ledger closer marks
   that module `done` in `tools/port_status.json` and ticks the matching task
   box in `agents/<lane>.md`, in one PR per 20 merged modules. Without this,
   official completion stays 0.38% forever.
4. **Regenerate ledger in CI, not on a laptop.** The generated ledger needs
   cargo; keep that off agent laptops. Add a CI job or let the user approve one
   Buffy-only regeneration run. Until then, official parity stays stale and
   cannot reach 100.00%.
5. **Avoid shared-file serialization.** Workers use `#[path]` test includes
   instead of editing `lib.rs`; the integrator lands module declarations in one
   PR per crate per hour.

## Metrics reviewed every cycle

- Green open PR count (target >= 8).
- Merged PRs per hour (currently ~6 theoretical, ~2 actual).
- `tools/port_status.json` done count (current 68).
- Task boxes done (current 1,265/3,570).
- Claim registry size and expired claims.

## Decisions needed from the user

- Approve 3-minute merge cooldown (replaces 10-minute rule).
- Approve one cargo-ledger regeneration run (CI or Buffy) for official parity.
- Confirm maximum concurrent agents (user offered to open more; 12 port workers
  + 4 fixers + 5 single-owner roles = up to 15 working agents).
