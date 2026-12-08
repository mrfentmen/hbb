# Merge queue and PR audit

Date: 2026-12-06. `origin/main` at `5ec601e` (B12 contract drift, #108).
Integrator: Buffy. Open PRs: 22. Merged since `383ed62`: **45 PRs** (44
merge commits + the #108 squash) — named here: #171, #180, #181, #183, #184,
#193–#200, #208, #217, #219–#222, and #108.

## Current open PR audit

| Group | PRs | Merge state | Queue decision |
|---|---|---|---|
| Superseded Codex | #69, #71, #73, #75, #102, #103 | DIRTY | Hold. Close only after the Vibe-2 re-cuts (#136/#137) land green. |
| Vibe-2 re-cuts | #136 (DIRTY), #137 (UNSTABLE) | conflicts / checks | Owner rebases on `5ec601e` and re-pushes; #137 first once green. |
| Vibe-2 edges | #141, #151, #166, #168, #169, #178, #206, #209 (DIRTY); #142, #207 (UNSTABLE) | conflicts / checks | Owner rebase required; the event/turn files moved under them in #195/#208/#217. |
| OpenCode-2 | #163 | DIRTY | Owner rebase on `5ec601e`. |
| OpenCode-1 | #226 | DIRTY | Owner rebase; #219–#222 already merged, so composition edges rebase on new `main`. |
| Cut lane | #74 (Lapis) | DIRTY | Left open; no merge while the lane is cut. |
| Buffy own | #227 (this doc wave) | CLEAN at `2dea581` (pre-guard) | Flagged; author does not merge. |

Merged this wave: **#108** (B12 `hermes-contracts` drift tests) squash-landed
at `5ec601e`; repo gates, rust macOS, and rust Ubuntu all passed on the head
that landed (`5ec601e`). Closed this wave: **#185** — an old doc snapshot whose
gates went red; superseded by #196–#200; closure comment points at `5ec601e`.

Wave-eight re-check (2026-12-06): 22 open — 18 DIRTY, 3 UNSTABLE (#137,
#142, #207), plus #227 pending. No PR is CLEAN, so no merge is due. The
desk re-checks states each wave; owners must rebase and push, not wait.

Wave-nine re-check (2026-12-06): #227 reached CLEAN at `51079ec` with repo
gates, rust Ubuntu, and rust macOS green; the author flags it and does not
merge. The other 21 open PRs remain 18 DIRTY + 3 UNSTABLE (#137, #142, #207),
so no other merge is due. The B10-close commit re-triggers #227's CI.

Wave-ten re-check (2026-12-06): #227 is CLEAN at `7c0356e2`; the other 21 are
18 DIRTY + 3 UNSTABLE. Exact failures: Clippy on #136/#168; Format on
#137/#141/#142/#151/#166/#169/#178/#206/#207/#74; conflicts only on
#69/#71/#73/#75/#102/#103/#163/#209; #226 has conflicts plus a pending macOS
job. Main `5ec601e` hit the known wire flake; the failed macOS job reran
green on the same head. No merge until an owner rebase lands.

Conflict map (`git merge-tree`, 2026-12-06): `turn.rs` blocks 10 PRs
(#102/#103/#136/#151/#166/#168/#169/#178/#206/#209); `event.rs` blocks four
(#69/#71/#73/#75); `approval.rs` #141; `registry.rs` + toolsets paths #163;
`terminal.rs` #226; `CHANGELOG.md` #74. #137/#142/#207 have no content
conflicts — Format only. #137 is the first Vibe-2 re-cut candidate.

Wave-eleven re-check (2026-12-06): #227 adds a CI-only loopback proxy guard.
Controlled local reproduction under a forced proxy: 3/3 `hermes-providers` wire
tests failed without loopback `NO_PROXY` and passed 3/3 with it. No product or
test code changed;
the author does not merge.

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
6. The owning agent merges its own PR under
   [`slow-merge-protocol.md`](slow-merge-protocol.md): one PR at a time, global
   lock, 10-minute cooldown, all checks green. No batches, no force merges.
7. Agents do not run the gate locally ([`RULES.md`](../RULES.md) §0.1); the
   merge decision uses CI state and Buffy's static review.
8. Merge continuously, per module. A green PR merges before the next one is
   opened; never batch a lane's work into an end-of-wave merge. `turn.rs`
   blocked 10 PRs at once and #249 had to rebuild four lanes by hand. Batching
   grows the conflict surface and delays the first red signal.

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

There are 81 registered worktrees (measured 2026-12-06).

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
