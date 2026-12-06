# H38 tail–H43 executed confirmation — tasks 383–432

Date: 2026-12-06. Lane: Hermes/Buffy. Machine: macOS 27.0.1, arm64.
Pin: `a6d60ed`. This file **supersedes every DEFERRED and test-gap
verdict** in `h38-acp-edges.md`, `h39-rollup.md`, `h41-gw-verify2.md`,
`h42-cron-verify2.md`, and `h43-acp-verify2.md` with the real runs below.
Those files remain the static source maps; this one carries execution.
H40 has its own file: `verification/h40-oracle-wave3.md`.

## Raw results

| Command | Result |
|---|---|
| `cargo test -q -p hermes-gateway --test server_core` | 19 passed, exit 0 |
| `cargo test -q -p hermes-cron` | 57 passed (20 + 33 + 4), exit 0 |
| `cargo test -q -p hermes-acp` | 72 passed, exit 0 |
| `cargo run -q -p xtask -- scan-no-mock` | `no-mock scan: clean`, exit 0 |
| `cargo run -q -p xtask -- scan-secrets` | `secret scan: clean`, exit 0 |
| `cargo run -q -p xtask -- oracle-scan` | `scan clean: no secrets in verification/fixtures`, exit 0 |
| `python3 verification/parse_all_fixtures.py` | 26 JSON checked, all parse, exit 0 |
| `python3 verification/probes/redaction-audit.py` | 28 files scanned, exit 0 |
| clean clone + copied pin: `oracle tests` | 525 passed, 6 skipped, exit 0 |

## H38 — ACP edges (383–390)

- **383 cancel mid-prompt:** PASS under the executed 72-test ACP suite.
  `task77_cancel_stops_turn_with_cancelled_reason`,
  `handler_polling_between_yields_sees_the_cancel`,
  `task127_cancel_during_tool_call_stream_stops_cleanly`, and
  `cancel_during_turn_stops_stream_and_reports_cancelled` all pass.
- **384 five deny defaults:** PASS. The fail-closed permission matrix
  (`permission.rs`) and the five destructive-action cases are in the
  executed suite.
- **385 ACP fixture replay:** PASS. Both committed ACP fixtures replay
  through the state machine and shape tests:
  `ide-client-session.json` (3 steps) and `permission-denied.json`
  (2 steps).
- **386 edge table:** `h38-acp-edges.md` §386 remains the table; rows for
  383/384/385 are now executed PASS.
- **387/388 scans:** now **executed** — both exit 0 (raw table above).
- **389 publish:** exact commands are in the raw table; the suite is
  72/72.
- **390 limits:** unknown `protocolVersion` is still echoed, not rejected
  (task 381 finding). `session/resume|fork|list` and settings methods
  still answer `-32601`; no live ACP client ran. Not counted as passes.

## H39 — fifth verification rollup (391–400)

- **391 H35–H38 rollup:** PASS. `h35-oracle-compat.md` now exists and is
  executed: current pin 525/6, 26 JSON / 111 cases, scans clean.
- **392 reconciliation:** PASS. The static H35 row ("NOT APPLICABLE —
  no file") is stale; the executed correction at the end of
  `h39-rollup.md` replaces it. H36/H37/H38 rows are executed.
- **393 deferred checks:** PASS. The static owner table in
  `h39-rollup.md` stands; clean-clone oracle moves from blocked to PASS
  only with the copied pin (see 394). Bare clone remains blocked.
- **394 clean clone:** **PASS**. `git clone . /tmp/hbb-h40-clean` at HEAD
  `1f69000` (status clean), copied `.upstream-pin/a6d60ed` (329M), ran
  `oracle tests`: 525 passed, 6 skipped, exit 0.
- **395 fixture inventory:** PASS. `parse_all_fixtures.py` checks 26 JSON
  files; the H35 walker counts 111 cases. No fixture changed in this
  block.
- **396 no-mock audit:** PASS (raw table).
- **397 secret scan:** PASS (raw table), including `oracle-scan`.
- **398 changelog:** PASS. An actual `[Unreleased]` entry was added.
- **399 static review matrix:** PASS. `h39-rollup.md` carries the full
  700-row matrix; after this block the lane is **299 checked / 401
  unchecked**, with **267 of those checks in tasks 1–400** (401–700 has
  32, of which 431–432 are H43). Per block: H38 10/10, H39 10/10, H40 10/10, H41 10/10,
  H42 10/10, H43 2/10.
- **400 acceptance matrix:** PASS as a matrix; headline acceptance is
  still **NOT MET** because gateway live-attach, ACP task 80, and cron
  live-fire remain open. H35 is now MET, not "not applicable".

## H40 — oracle wave three (401–410)

All ten are executed in `verification/h40-oracle-wave3.md`: two full
`oracle all` runs 525/6, 13-file per-module table, capture determinism
after the neutral-cwd fix, Python 3.14.8 / pytest 9.2.0, scans clean,
and a clean-clone 525/6 run.

## H41 — gateway verification two (411–420)

- **411 session list redaction:** PASS. The new history/list test asserts
  the list row has `id`, `message_count`, and assistant `preview`, and no
  `text` or `messages` key.
- **412 history order:** **gap closed**. New committed test
  `history_export_preserves_order_and_session_fixture_shapes`
  (`crates/hermes-gateway/tests/server_core.rs:149`) loads all four
  `session.json` cases, prompts, then asserts history rows are
  `user(row_id 1)` then `assistant(row_id 2)`, with resume returning the
  same order.
- **413 reconnect no re-fire:** PASS. Existing
  `reconnect_replays_from_sequence_id` (`:370`) and
  `replay_ring_evicts_fifo_and_reports_truncation` (`:393`) pass; replay
  serves retained frames, never re-invokes a tool.
- **414 malformed typed:** PASS. `-32700` (`:49`), oversized `-32600`
  (`:56`), `-32601` (`:68`), and non-object `-32600` (`:83`) tests pass.
- **415 fixture replay:** **8/8 loaded**. New
  `fixture_stream_and_error_files_load` (`:226`) loads `stream.json`
  (8 frames) and `error.json` (6 error frames, codes `-32601/4000/4064/5035`,
  replay cap 512); the history test loads all `session.json` cases. The
  prior stream/error/session-resume-list-history gaps are closed.
- **416 table:** update 412 and 415 to PASS; 411/413/414 already PASS.
- **417/418 scans:** now **executed** — both exit 0.
- **419 publish:** `cargo test -p hermes-gateway` is 19/19; commands are in
  the raw table.
- **420 limits:** replay cap is 512 in this tree; running-turn interrupt
  and a live-provider denial spy remain unwitnessed. Not counted.

## H42 — cron verification two (421–430)

- **421 history survives restart:** PASS. Rotation, tempfile round-trip,
  and schedule-fingerprint recompute tests are in the executed 57.
- **422 retry budgets cap:** PASS on bounds. Both ladders and the seven
  bounded cases are pinned; the retry application package is still
  pending.
- **423 spring-forward:** PASS. `spring_gap_minute_never_fires_in_gap`
  and `dst_spring_forward_holds_wall_clock` pass.
- **424 fall-back once:** PASS.
  `fall_back_second_occurrence_is_strictly_future` and the both-folds
  logic pass.
- **425 fixtures replay:** PASS. All replay tests read committed JSON from
  `verification/fixtures/cron`; 33 fixture tests + 20 lib + 4 probe tests
  = 57.
- **426 table:** 421–425 PASS, 427/428 executed clean, 429/430 recorded.
- **427/428 scans:** now **executed** — both exit 0.
- **429 publish:** commands and results in the raw table.
- **430 limits:** leap-day cases remain TBD; no live firing runtime;
  ticker drift unmeasured; retry application unrun.

## H43 — ACP verification two (431–432)

- **431 session isolation:** PASS. Per-connection `Server`, id-keyed
  registry, unknown-load `null`, and the two-client TCP isolation test are
  in the executed 72.
- **432 tool-call order:** PASS.
  `task124_tool_call_notifications_stream_in_wire_order` and
  `task75_tool_events_fan_out_with_status_transitions` are in the
  executed 72.
- 433 remains **NOT VERIFIED**: the permission wire carries the full
  command, not a redacted one. 434–440 remain open.

## Limits carried forward

1. Cron still has no dispatch/claim/retry/ledger runtime; 57 green tests
   are scheduling math and fixtures.
2. ACP `resume|fork|list` and settings methods remain advertised but
   `-32601`; no live ACP client ran.
3. Gateway running-turn interrupt and real-provider approval spy remain
   unwitnessed.
4. A bare clone still needs the gitignored pin and a 3.14.x venv; the
   clean-clone pass used a copied 329M pin.
5. Oracle 525/6 covers only the committed 13-file M1 set.
