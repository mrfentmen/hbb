# Docs-gate audit and triage (B17, tasks 131–140)

Date: 2026-12-06. Lane: Buffy. Commit: `origin/main` `383ed62` + this
branch. No gate command was executed (RULES §0.1); results below are a
static replay of the `xtask docs` rules plus the CI result at `597c1d4`
(run `47672112719`, `repo gates` SUCCESS).

## Count table (tasks 131, 132, 137)

`crates/xtask/src/main.rs` `task_counts` and the lane headers agree:

| File | Expected | Actual |
|---|---:|---:|
| `agents/buffy.md` | 2000 | 2000 |
| `agents/vibe-2.md` | 2500 | 2500 |
| `agents/opencode-1.md` | 2500 | 2500 |
| `agents/opencode-2.md` | 2500 | 2500 |
| `agents/hermes.md` | 2500 | 2500 |
| `agents/vibe.md` | 2500 | 2500 |
| `TODO.md` | 80 | 80 |

Sum: 2000 + 5 × 2500 = **14500**, matching `agents/TASK-INDEX.md`.
The old Buffy 370 expectation is gone; the table carries Buffy 2000.

## Lane headers (task 136)

- `agents/buffy.md` — `# Buffy — 2000 tasks`
- `agents/opencode-1.md` — `# OpenCode-1 — 2500 tasks`
- `agents/opencode-2.md` — `# OpenCode-2 — 2500 tasks`
- `agents/hermes.md` — `# Hermes — 2500 tasks (verification only: no production Rust)`
- `agents/vibe.md` — `# Vibe — 2500 tasks`
- `agents/vibe-2.md` — `# Vibe-2 — merge desk (2500-box shared loop ledger, adopted out)`

Block ranges are contiguous: Buffy B0–B56 / 1–2000; O1 O10–O1JF /
1–2500; O2 O20–O2JB / 1–2500; Hermes H0–H249 / 1–2500; Vibe-1
V0–V249 / 1–2500; Vibe-2 W0–W249 / 1–2500.

## Broken-link scan (tasks 133–135)

Static scan of 71 markdown files under `agents/`, `verification/`, and
`research/`, using the same rule as `xtask docs` (skip `http(s)://`,
`mailto:`, `#...`, absolute paths, and strip `#anchor`):

- `agents/**` — 0 broken relative links.
- `verification/**` — 0 broken relative links.
- `research/**` — 0 broken relative links.

CI independently ran `cargo run -q -p xtask -- docs` on `597c1d4` and
passed. This scan is report-only; CI remains the executable check.

## PR template (task 139)

`.github/pull_request_template.md` still contains:

- Package and task IDs: Package, Branch, Task IDs.
- Verification results: fmt, clippy, tests, CI run link, and the
  "not run locally (agent execution disabled)" line.
- Gaps and blockers.
- Owned-path/no-mock/secret/CI/CHANGELOG checklist.

## Failure triage (task 138)

When `repo gates` fails, read the failing step before touching files:

1. **Docs gate count failure** — the message is
   `<file>: N tasks, expected M`. Fix the lane file or the `xtask`
   expectation; never delete task lines to hit a number. Current
   invariants: Buffy 2000, five lanes 2500, TODO 80.
2. **Broken link** — the message is `<file>: broken link <target>`.
   Fix the target path or remove the stale link; keep anchors only when
   the target file exists.
3. **Secret scan** — a tracked `.env` or a key pattern. Remove the value,
   rotate if real, and never paste the value into the log.
4. **No-mock scan** — a `todo!()`, `unimplemented!()`, or fake-success
   marker in production. Replace with a real path or a documented
   blocker; test doubles stay under `tests/` or `#[cfg(test)]`.
5. **TASK-INDEX/docs mismatch** — counts disagree; reconcile the lane
   headers, `xtask` table, and TASK-INDEX total in one change.

After a fix, push and let CI re-run; do not claim the gate passed locally
(RULES §0.1).
