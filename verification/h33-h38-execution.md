# H33–H38 executed confirmation — tasks 333–382

Date: 2026-12-06. Lane: Hermes/Buffy. Machine: macOS 27.0.1, arm64.
Pin: `a6d60ed`. This file **supersedes every DEFERRED and test-gap verdict**
in `h33-failure-modes.md`, `h34-rollup.md`, `h36-gateway-edges.md`,
`h37-cron-edges.md`, and `h38-acp-edges.md` with the real runs below.
Those files remain the static source map; this one carries the execution.

## Raw results

| Command | Result |
|---|---|
| `cargo run -q -p xtask -- oracle tests` (Python 3.14.8) | 525 passed, 6 skipped, 6 warnings, 93.86s, exit 0 |
| `cargo test -q -p hermes-gateway --test server_core` | 17 passed, exit 0 |
| `cargo test -q -p hermes-cron` | 57 passed (20 + 33 + 4), exit 0 |
| `cargo test -q -p hermes-acp` | 72 passed (61 + 2 + 4 + 5), exit 0 |
| `cargo run -q -p xtask -- docs` | `docs gate: clean`, exit 0 |
| `cargo run -q -p xtask -- scan-no-mock` | `no-mock scan: clean`, exit 0 |
| `cargo run -q -p xtask -- scan-secrets` | `secret scan: clean`, exit 0 |
| `cargo run -q -p xtask -- oracle-scan` | `scan clean: no secrets in verification/fixtures`, exit 0 |
| `python3 verification/parse_all_fixtures.py` | 26 JSON checked, all parse, exit 0 |
| `python3 verification/probes/redaction-audit.py` | 28 files scanned, hard classes clean, exit 0 |
| clean clone: `cargo run -q -p xtask -- oracle tests` | typed `pin tree missing`, exit 2 |
| clean clone: `cargo test -q -p hermes-cron` | 57 passed, exit 0 |

Clean-clone oracle raw line:
`pin tree missing: /private/tmp/hbb-clean.QLAExO/.upstream-pin (No such
file or directory (os error 2))`, exit 2. The pin tree and venv are
gitignored, so this is the expected blocked result, not a pass.

## H33 — failure-mode matrices (333–340)

- **333 ACP failure modes:** confirmed against the executed ACP suite
  (72/72): timeout-deny, cancel-mid-stream, disconnect, malformed
  `-32700`/`-32600`, unknown `-32601`, missing params `-32602`. Static
  cites in `h33-failure-modes.md` §333 stand.
- **334 oracle failure modes:** clean-clone missing-pin exit 2 confirmed
  above; current-pin oracle is 525/6. The m0 red logging test remains
  outside the selected 13-file set and is not claimed as green.
- **335 cross-surface matrix:** `h33-failure-modes.md` §335; no row
  changes. Gateway/cron/ACP/oracle statuses are the same, with the
  gateway replay cap now 512 in this tree.
- **336 untestable modes:** the 8-item blocked list stands (live 429/
  timeout/cancel, latency, clean-clone bootstrap, cron dispatch, ACP live
  client, ACP unimplemented methods, log-leak runtime, direct Rust gateway
  probe). None is counted as a pass.
- **337/338 scans:** now **executed** — `scan-no-mock` and `scan-secrets`
  both exit 0 (see raw results). Not deferred.
- **339 machine/date/pin:** macOS 27.0.1 arm64, 2026-12-06, pin
  `a6d60ed`; header above.
- **340 rollup:** this section plus §335/§336.

## H34 — fourth verification rollup (341–350)

The evidence index, reconciliation, and deferred-delta tables in
`h34-rollup.md` §§341–343 and §§345/350 stand. Changes:

- **344 clean-clone oracle:** now **executed**, not cited. Result is
  BLOCKED with the typed missing-pin error and exit 2 (raw line above).
  It does not reproduce green until the pin tree and 3.14.x venv are
  bootstrapped; recorded as blocked, not passed.
- **345 fixture inventory:** current walk is **26 JSON / 111 cases**
  (`h35-oracle-compat.md` §352), not the old 20/85 snapshot.
- **346/347 scans:** now **executed** — both exit 0; fixture parse is
  26/26; redaction audit is 28 files with only three synthetic soft path
  hits.
- **348 changelog:** an actual `[Unreleased]` entry was added, not a
  proposal.
- **349 static matrix:** after this block's 50 ticks the lane is
  **249 checked / 451 unchecked** of 700. Per block: H33 10/10, H34
  10/10, H35 10/10, H36 10/10, H37 10/10, H38 2/10 in this block (381–382;
  383–390 remain open).
- **350 acceptance matrix:** unchanged; headline acceptance still NOT MET
  because gateway live-attach, ACP task 80, and cron live-fire remain open.

## H35 — oracle compatibility wave (351–360)

Full evidence: `verification/h35-oracle-compat.md`. Headline: current pin
passes 525/6; no pin delta; inventory +6 files/+20 cases; all scans clean;
clean-clone oracle remains blocked on the gitignored pin tree.

## H36 — gateway edges (361–370)

- **361 unknown protocol version:** GAP by design, not a hidden failure.
  Contract §46 has no version field; the Rust dispatch reads none. Nothing
  is rejected because nothing is negotiated. Future pins must re-check.
- **362 unknown-session resume:** **test gap CLOSED**. Added
  `typed_contract_violation_and_session_not_found_codes` in
  `crates/hermes-gateway/tests/server_core.rs`; it asserts `4001` +
  `"session not found"`. Suite is 17/17.
- **363 interrupt mid-stream:** still PARTIAL. Idle interrupt and
  disconnect reap are tested; a running-turn interrupt remains
  unwitnessed because the echo handler is synchronous. Not claimed.
- **364 approval-denied never reaches provider:** PASS for the echo
  backend structurally (no provider handle/call site). Real-binding spy
  remains the named follow-up.
- **365 five error modes:** **all five now tested** — `-32700`, `-32600`,
  `-32601`, typed `4000` (`session_id required`), typed `4001`
  (`session not found`). The new test closes the two former gaps.
- **366 edge table:** update the 362/365 rows to PASS; 363 stays PARTIAL;
  361 stays GAP-by-design; `4064`/`5035` stay contract-only.
- **367/368 scans:** now **executed**, both exit 0.
- **369 publish:** exact executed commands are in `h35-oracle-compat.md`
  §358.
- **370 limits:** replay cap is now 512 and asserted by
  `replay_ring_evicts_fifo_and_reports_truncation`, closing the old
  1024-vs-512 divergence in this tree. Remaining: running interrupt,
  live provider spy, approval round trip, future version fields.

## H37 — cron edges (371–380)

- **371–374:** confirmed by the executed 57-test cron suite: five
  malformed inputs reject as `InvalidSchedule`; DST-fold, overlap, and
  grace/missed-run fixture cases pass.
- **375 clean checkout:** **executed** in a bare clone — 20 + 33 + 4 = 57
  tests pass, exit 0. (A cron dispatch runtime still does not exist; this
  proves the math/fixture suite, not live firing.)
- **376 edge table:** unchanged; the 18 rows are backed by passing tests.
- **377/378 scans:** now **executed**, both exit 0.
- **379 publish:** commands and results in `h35-oracle-compat.md` §358.
- **380 limits:** leap-day TBD, no live fire, pure-math ticker, replace
  non-option, Rust-stricter zero-interval parse, naive-stamp UTC fallback
  — all still stand.

## H38 — ACP edges (381–382 in this block)

- **381 unknown client version:** **PERMISSIVE finding confirmed**.
  `initialize` echoes any `protocolVersion` and has no range/reject path.
  The executed suite asserts the echo, not a rejection. Task is recorded
  as a finding with hardening owner unassigned; not a pass.
- **382 close releases resources:** **PASS** under the executed 72-test
  suite: close frees the registry, double-close/unknown-id are no-ops,
  load-after-close returns `null`, prompt-after-close refuses, and
  disconnect ends cleanly.
- Scans for the wider H38 block (387/388) are not part of 333–382; the
  shared scan results above are clean.

## Limits carried forward

1. Cron has no dispatch/claim/retry/ledger runtime; 57 green tests are
   scheduling math and fixtures.
2. ACP resume/fork/list and settings methods remain advertised but
   `-32601`; no live ACP client ran.
3. Gateway running-turn interrupt and real provider denial-spy remain
   unwitnessed.
4. The oracle still needs the gitignored pin tree and a 3.14.x venv in a
   fresh clone.
5. Inventory counts use this walker's definition; do not mix them with
   H34's older 85-case aggregation.
