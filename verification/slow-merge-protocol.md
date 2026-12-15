# Slow self-merge protocol

Owner: the agent that opened the PR. Supersedes "Only Buffy merges" for this
run (user authorization, 2026-12-07). Applies to every active lane.

1. Eligibility: PR `OPEN`, `MERGEABLE`, all required checks green (`rust
   (macos-latest)`, `rust (ubuntu-latest)`, `repo gates`), no `HALT-<lane>`
   file in `verification/night/`.
2. Single flight: acquire `.night/merge.lock` with `mkdir` (atomic). If it
   exists, another agent is merging; wait or skip. Never force.
3. Cooldown: at least 10 minutes since the last entry in
   [`merge-log.md`](merge-log.md). One PR per command, never a batch.
4. Merge: `gh pr merge <n> --squash --delete-branch`. Confirm state `MERGED`.
5. Append to `verification/merge-log.md`: UTC time, PR, branch, merger, checks,
   resulting `main` SHA.
6. Release `.night/merge.lock`.
7. Red checks: rerun once with `gh run rerun` only when the log shows infra
   failure (no failed step, no error line). Otherwise fix the cause on the
   branch before retrying. Never force-merge.
