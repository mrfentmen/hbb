# Cache cleanup evidence

Date: 2026-12-05. Host: macOS. Evidence is filesystem metadata only; no
project code was executed by the agent.

## Main worktree

| Measure | Result |
|---|---|
| Repository size | **383 MB** |
| `target/` | **absent** |
| `__pycache__` / `.pytest_cache` | **0 directories** |
| Free disk | **551 GiB available** of 926 GiB (3% used) |

Commands used for the measurement:

```bash
du -sh .
test -d target && echo present || echo absent
find . -type d \( -name __pycache__ -o -name .pytest_cache \) -prune -print | wc -l
df -h /
```

## Worktree caches

`git worktree list` registers **14** worktrees. Two contain `target/` caches:

| Worktree | Cache | Size |
|---|---|---:|
| `/Users/test/Desktop/hbb-codex-c04` | `target/` | **3.0 GB** |
| `/Users/test/Desktop/hbb-opencode-2-o25-http` | `target/` | **1.1 GB** |

Total disposable cache: **4.1 GB**.

## Deletion decision

Deletion was **skipped**, not reported as cleaned. At measurement time an
active build was running in the Codex worktree:

- PID 11068: `cargo test --quiet -- --test-threads=1` in
  `/Users/test/Desktop/hbb-codex-c04`
- PID 11069: its `cargo test` child
- PID 5817: a separate `cargo test -p hermes-tools --test mcp_http`

Deleting `target/` during an active build can corrupt the build. No source,
branch, worktree root, `.git`, `.upstream-pin`, fixture, or evidence was
removed. The 4.1 GB remains as a cleanup candidate.

## Retry rule

When no `cargo`/`rustc` process is active:

1. Confirm `git status` is clean in each worktree.
2. Remove only that worktree's `target/` directory.
3. Re-measure with `du -sh`.
4. Record the before/after sizes here.
5. Never remove uncommitted work, an unmerged branch, or a worktree root.

Policy owner: Buffy. Cache rule: [`RULES.md`](../RULES.md) §5. Queue and
worktree policy: [`merge-queue.md`](merge-queue.md).
