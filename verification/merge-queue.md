# Merge queue and PR audit

Date: 2026-12-06. `origin/main` at `3b044eb`. Integrator: Buffy.
38 lane PRs merged in the 2026-12-06 train (`merge-log.md`); 29 PRs remain
open. This table is the pre-merge audit kept for history; the live queue is
the merge-log train section.

## Current open PR audit

| PR | Owner | Branch | Files | Mergeable | Checks | Queue decision |
|---:|---|---|---|---|---|---|
| #70 | Buffy | `agent/buffy/870-task-expansion` | docs, agents, xtask count gate | CLEAN | 3/3 success | Merge first; current policy/docs PR. |
| #66 | Rowan | `agent/rowan/r1-offline` | `crates/hermes-cli/**` | CLEAN | 3/3 success | Merge second; disjoint path. |
| #64 | Codex | `agent/codex/c0-delta-metadata` | `crates/hermes-agent/src/event.rs` | CLEAN | 3/3 success | Merge third; first event change. |
| #69 | Codex | `agent/codex/c0-tool-call-events` | `crates/hermes-agent/src/event.rs` | CLEAN | 3/3 success | Merge fourth after #64; rebase and rerun CI. |

All four target `main`, are non-draft, and have successful macOS, Ubuntu, and
repo-gate jobs at this audit. #64 and #69 are **independent**, not stacked:
neither head is an ancestor of the other. They edit the same file, so they are
sequential, not parallel. #69 must rebase after #64 lands.

**Superseded PRs: none.** #64 is not a duplicate of #69; it adds delta
coalescing metadata, while #69 adds redacted tool-call events. Do not close
either one. #66 is the only open Rowan CLI branch; #70 is the policy/docs PR.

## One-PR-at-a-time policy

1. Only the queue head may be merged. Do not batch-merge.
2. The head must be `MERGEABLE`/`CLEAN`, non-draft, and all required checks
   green on its current head.
3. Merge with a merge commit, then update this file and `merge-log.md`.
4. Rebase the next PR on the new `main`; push and wait for a fresh CI run.
5. Never merge a stack out of order. Never merge a branch whose lower PR is
   still open.
6. Only Buffy merges. An author never merges their own PR.
7. Agents do not run the gate locally ([`RULES.md`](../RULES.md) §0.1); the
   merge decision uses CI and Buffy's static review.

Queue order from this audit: **#70 → #66 → #64 → #69**. If #66 lands before
#70, #70 only needs a docs-count recheck; if #64 lands before #69, #69 must
rebase because both touch `event.rs`.

## Branch cleanup after merge

Only after the PR is merged and the merge commit is on `main`:

- Delete the remote branch with `git push origin --delete <branch>`.
- Delete the local branch with `git branch -d <branch>`; use `-D` only when
  the commits are confirmed in the merge commit.
- Run `git fetch --prune` to remove stale remote-tracking refs.
- Never delete an unmerged, open, or checked-out branch.
- Never force-push or rewrite `main`.
- A branch with a closed-but-unmerged PR is kept until its work is explicitly
  abandoned or re-cut.

## Worktree cleanup, caches only

There are 14 registered worktrees. Worktree cleanup removes disposable build
caches, never source or unmerged work.

- Remove only `target/`, `__pycache__/`, and `.pytest_cache/` inside a
  worktree. Never remove the worktree root, `.git`, `.upstream-pin`, docs,
  fixtures, or evidence.
- Check `git status` first; never remove a worktree with uncommitted changes.
- Do not remove a worktree whose branch is unmerged or has an open PR.
- Remove a clean, merged worktree with `git worktree remove <path>` (no
  `--force`), then `git worktree prune`.
- If a cargo/rustc process is active in a worktree, defer cache deletion.
  Deleting `target/` during a build corrupts that build.
- Agent sessions do not run `cargo clean`; they may delete only the cache
  directories, and only when no build is active.

Current cache state and exact sizes are in
[`cache-cleanup.md`](cache-cleanup.md).
