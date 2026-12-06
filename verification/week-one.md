# H3 week-one rollup — live evidence tasks 31–38

Date: 2026-12-06. Machine: `tests-MBP.lan` (macOS 27.0.1, arm64). Lane:
Hermes. Branch: `agent/hermes/live-evidence` (from `origin/main` at
`07c0288` — PR #167 merge). Free disk at session start: 548Gi on `/`.

Headline: **all of 31–38 are BLOCKED for execution this session by RULES.md
§0.1 "No project execution" (RULES.md:38-67)**, which forbids agent sessions
from running `cargo`, tests, scripts, scanners, or any binary from this
workspace and states it "overrides every task instruction" (RULES.md:41-42,
54). The start prompt's commands are therefore recorded as the deferred
runs, and each task carries a static verification of the real merged path it
exercises, per §0.1's own protocol (RULES.md:57-59) and the validated
static-audit pattern (skill `hbb-verification`,
references/static-audit-patterns.md). No pass is claimed for any unexecuted
command. Precedent: every prior live-evidence row in
verification/status-matrix.md (lines 78-157) is recorded BLOCKED the same
way, and h14-rollup.md:32 scores H3 31–38 BLOCKED on the identical rule.

## Per-task verdict

| Task | Verdict | Blocker | Evidence |
|---|---|---|---|
| 31 live one-shot turn | BLOCKED | §0.1 execution ban; command + path statically verified in live-one-shot.md (test name on main is `live_nous_turn_prints_event_names_and_final_text`, turn_handler.rs:507 — the prompt's `live_nous_one_shot` filter would match nothing) | verification/live-one-shot.md |
| 32 redact before storing | BLOCKED | §0.1 (no `xtask`); redaction rules + storage gate verified at oracle.rs:455-541; key-never-logged property verified at turn_handler.rs:159-168, contract.rs:20-46 | verification/live-one-shot.md (task 32 section) |
| 33 approval-denied turn | BLOCKED | No tool executor bound: `run_turn` fails tool calls with `InvalidState("tool execution not bound")` before any approval decision (turn_handler.rs:274-288, 326-333); `ApprovalState`/`ApprovalRequest` exist (approval.rs:57-175) with no caller in the turn loop | verification/live-approval-turns.md |
| 34 approval-allowed terminal turn | BLOCKED | Same named blocker, same cite; `TurnOutcome::ApprovalDenied` (turn.rs:148-149) unreachable on main | verification/live-approval-turns.md |
| 35 session create/list/resume, disposable DB | BLOCKED | §0.1; runnable `#[ignore]` probe committed this session (`crates/hermes-state/tests/live_session_disposable_db.rs`, real SQLite on tempfile, no doubles); exact deferred command in the evidence file; CLI has no session command (dispatch.rs:10-26) | verification/live-sessions.md |
| 36 transcript shape + usage counts | BLOCKED (static schema note only) | Schema shape recorded with cites (sessions/messages/session_model_usage, common_constants.rs:45-157); live usage numbers deferred with the task-31 run; event→DB binding not wired on main (cited) | verification/live-sessions.md (task 36 section) |
| 37 error mapping | BLOCKED (static variant map only) | Full variant map verified from source + merged pinning tests (live-errors.md table); dynamic localhost-double runs for 429/timeout/cancel deferred per §0.1 | verification/live-errors.md |
| 38 this rollup | DONE (as documentation) | The rollup itself is published; its live-evidence rows inherit the tasks' blockers | verification/week-one.md |

## Gates

All executable gates are deferred per §0.1; the commands CI/Buffy run:

```
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test -p hermes-agent -p hermes-state
cargo run -q -p xtask -- scan-no-mock
cargo run -q -p xtask -- scan-secrets
```

Static mimic of the two scanners (pattern 2 of
references/static-audit-patterns.md), applied by hand this session to the
files this branch adds/changes:

- no-mock (patterns `todo!\(|unimplemented!\(` and
  `panic!("(not implemented|unimplemented|todo)"`, xtask main.rs:181-208):
  the only added Rust file is
  `crates/hermes-state/tests/live_session_disposable_db.rs` — grep shows
  zero matches; verdict CLEAN.
- secrets (tracked-`.env` check + pattern
  `-----BEGIN (RSA |EC |OPENSSH |DSA )?PRIVATE KEY-----|AKIA[0-9A-Z]{16}|ghp_[A-Za-z0-9]{36}|gho_[A-Za-z0-9]{36}|xox[baprs]-[A-Za-z0-9-]{10,}|sk-[A-Za-z0-9]{20,}`
  with exclusions, xtask main.rs:126-179): the added/changed files
  (verification/live-*.md, week-one.md,
  crates/hermes-state/tests/live_session_disposable_db.rs) contain no
  tracked `.env` and no pattern hit; no token material ever entered this
  session's files — the start prompt's credential step was never executed
  and no auth.json content was read. Verdict CLEAN (static; the real gates
  still run in CI).

## No-mock statement

Production code touched by this branch: none. The only crate file added is
a test (`crates/hermes-state/tests/live_session_disposable_db.rs`), which
uses the real `SessionDB` over real SQLite at a tempdir path — a test
double would violate the task and RULES (no-mock allows temp directories in
tests, RULES.md:78-86). Evidence files claim only what was read: every
number and behavior above cites a file:line at `07c0288`.

## What unblocks the lane

1. §0.1 lifted for a runner session (CI or Buffy as integrator) — then run,
   in order: the task-31 command (live-one-shot.md), the task-32 redact +
   line counts, the task-35 probe command, the task-37 double runs, and
   record wall time / event sequence / usage / SHA into the four live-*.md
   files.
2. Tool-executor + approval wiring in the turn loop (named follow-up,
   turn_handler.rs:20-23) — unblocks 33/34; runs per
   live-rerun-checklist.md:29-32.
