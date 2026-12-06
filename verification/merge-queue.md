# Merge queue and PR audit

Date: 2026-12-06. `origin/main` at `5ec601e` (B12 contract drift, #108).
Integrator: Buffy. Open PRs: 21. Merged since `383ed62`: 20 PRs — #171,
#180, #181, #183, #184, #193, #194, #195, #196, #197, #198, #199, #200,
#208, #217, #219–#222, and #108.

## Current open PR audit

| Group | PRs | Merge state | Queue decision |
|---|---|---|---|
| Superseded Codex | #69, #71, #73, #75, #102, #103 | UNKNOWN | Hold. Close only after the Vibe-2 re-cuts (#136/#137) land green. |
| Vibe-2 re-cuts | #136, #137 | UNKNOWN | Owner rebases on `5ec601e` and re-pushes; first in queue once green. |
| Vibe-2 edges | #141, #142, #151, #166, #168, #169, #178, #206, #207, #209 | UNKNOWN | Owner rebase required; the event/turn files moved under them in #195/#208/#217. |
| OpenCode-2 | #163 | UNKNOWN | Owner rebase on `5ec601e`. |
| OpenCode-1 | #226 | UNKNOWN | Owner rebase; #219–#222 already merged, so composition edges rebase on new `main`. |
| Cut lane | #74 (Lapis) | UNKNOWN | Left open; no merge while the lane is cut. |

Merged this wave: **#108** (B12 `hermes-contracts` drift tests) squash-landed
at `5ec601e`; repo gates, rust macOS, and rust Ubuntu all passed on the head
that landed (`5ec601e`). Closed this wave: **#185** — an old doc snapshot whose
gates went red; superseded by #196–#200; closure comment points at `5ec601e`.

All 21 remaining PRs report `mergeStateStatus: UNKNOWN` at the GitHub edge
(mergeability/checks not reported). No PR is CLEAN, so no merge is due. The
desk re-checks states each wave; owners must rebase and push, not wait.

## Gate rule

1. Only a `CLEAN` PR with every required check green on its current head may
   be merged. `UNKNOWN` is not green; `DIRTY` is not queueable.
2. Merge is squash-merge; the merge commit lands on `main` and the author
   branch is deleted in the same step.
3. Record the merge in [`merge-log.md`](merge-log.md) in the same session,
   lowest-open first, with the landed SHA.
4. Update the next PR's branch from `main` before its checks are trusted.
5. Never merge a conflicting, failing, held, or cut-lane PR; record the
   reason instead of leaving it silent.
6. Only Buffy merges. An author never merges their own PR; it is flagged.
7. Agents do not run the gate locally ([`RULES.md`](../RULES.md) §0.1); the
   merge decision uses CI state and Buffy's static review.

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
