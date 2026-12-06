# Cache cleanup evidence

Date: 2026-12-06. Host: macOS. Evidence is filesystem metadata only; no
project code was executed by the agent.

## Main worktree

| Measure | Result |
|---|---|
| `target/` | **579 MB** |
| Registered worktrees | **81** |

## Worktree caches

`git worktree list` registers **81** worktrees.

- **7** have uncommitted changes. No cleanup and no removal.
- **39** are clean and their HEAD is already an ancestor of `origin/main`.
- **3** contain `target/` caches. None is a clean merged worktree.

| Worktree | Branch | `target/` | Dirty |
|---|---|---:|---|
| `/Users/test/Desktop/hermes but better` | `agent/buffy/b10-matrix-wave7` | **579 MB** | no |
| `/Users/test/Desktop/hermes but better/.worktrees/hbb-codex-c119` | `agent/codex/c1-turn-snapshot` | **3.2 GB** | no |
| `/Users/test/Desktop/hermes but better/.worktrees/hbb-vibe` | `agent/vibe/v3-platform` | **3.0 GB** | **yes** |

Total disposable cache measured: **6.8 GB** (579 MB main + 6.2 GB in
worktrees). No other registered worktree contains `target/`.

## Deletion decision

Deletion was **skipped**, not reported as cleaned:

- `hbb-vibe` is dirty, so its cache is not a cleanup candidate.
- `hbb-codex-c119` is clean but its branch is not merged into `origin/main`.
- The main worktree is the active integration tree.

No source, branch, worktree root, `.git`, `.upstream-pin`, fixture, or evidence
was removed. The measured caches remain cleanup candidates only.

## Retry rule

When no `cargo`/`rustc` process is active:

1. Confirm `git status` is clean in the worktree.
2. Confirm the branch is merged or explicitly abandoned.
3. Remove only that worktree's `target/` directory.
4. Re-measure with `du -sh`.
5. Record the before/after sizes here.
6. Never remove uncommitted work, an unmerged branch, or a worktree root.

Policy owner: Buffy. Cache rule: [`RULES.md`](../RULES.md) §5. Queue and
worktree policy: [`merge-queue.md`](merge-queue.md).
