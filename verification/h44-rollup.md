# H44 sixth verification rollup — H40–H43 index, reconciliation, matrices (tasks 441–450)

Date: 2026-12-06. Lane: Hermes/Buffy. Branch:
`agent/buffy/h43-h48-433-482`, base `origin/main` @ `70da2f2` (PR #237).
Machine: macOS 27.0.1, arm64.

This is a rollup over executed evidence, not a new static read. H40, H41,
and H42 were executed and committed on `main`; H43 task 433 was implemented
and tested in this branch. Claims below cite the committed evidence files
and the current tree, never a branch-only guess.

## 441 — H40–H43 evidence rollup

| Package | Evidence | Verdict | Basis |
|---|---|---|---|
| H40 oracle wave three (401–410) | `verification/h40-oracle-wave3.md` | PASS | pin `a6d60ed`; two full oracle runs 525 passed / 6 skipped, exit 0; per-module 13/13; capture determinism after cwd fix; clean clone with copied pin 525/6 |
| H41 gateway verification two (411–420) | `verification/h41-gw-verify2.md` + executed correction in `h39-h43-execution.md` | PASS | list redaction, history order, reconnect replay, typed malformed frames; `server_core` 19/19; 412/415 test gaps closed |
| H42 cron verification two (421–430) | `verification/h42-cron-verify2.md` + executed correction in `h39-h43-execution.md` | PASS | history restart, retry bounds, spring-forward, fall-back, fixture replay; `cargo test -p hermes-cron` 57/57 |
| H43 ACP verification two (431–440) | `verification/h43-acp-verify2.md` | PASS | isolation/ordering pass; task 433 redaction implemented; `cargo test -p hermes-acp` 73/73; scans and fixture parse clean |

No H40–H43 package is recorded as merged from a branch that is still open;
all four files are on `main` at this base, and the task-433 change is the
only code delta in this lane.

## 442 — reconciliation with H35–H39

What H40–H43 changes in the earlier rollups:

- **H35 oracle compat (351–360): no new input.** The pin is still
  `a6d60ed`; H40 re-ran the same 13-file M1 set and produced the same
  525/6. H35 stays MET by the H35 executed evidence, and a future re-pin
  still requires a fresh H35 diff.
- **H36 gateway edges (361–370): superseded by executed H41.** The replay
  cap is **512** in this tree (`crates/hermes-gateway/src/server/mod.rs:53`),
  so H36's 1024-vs-512 finding and PR #186's fix are closed on `main`.
  History ordering and the stream/error/session fixture loads named as
  H41-412/415 gaps are now covered by
  `history_export_preserves_order_and_session_fixture_shapes`
  (`tests/server_core.rs:149`) and `fixture_error_and_reconnect_shapes`
  (`:338`); the suite is 19/19. Typed `4000`/`4001` tests are present per
  the H39 executed correction. H36's running-interrupt and live-attach
  limits remain open (H46).
- **H37 cron edges (371–380): superseded by executed H42.** DST,
  restart, retry bounds, and committed-fixture replay pass 57/57. Leap-day
  TBD, live fire, and wall-clock drift remain open (H47).
- **H38 ACP edges (381–390): H43 closes 433 and confirms 431–435.**
  Permission prompts now redact command arguments and secret-shaped values.
  The permissive `protocolVersion` finding (381) still stands: initialize
  echoes any version, and no typed reject exists.
- **H39 fifth rollup (391–400): figures refreshed, not contradicted.**
  Fixture inventory is still 26 JSON / 111 cases; the clean-clone oracle
  still requires copying the 329M pin; the headline real-client/real-job
  acceptance remains NOT MET. H40–H43 add no new fixtures.
- **Checkbox state:** H43 flips 433–440 (8 tasks); H44 flips 441–450
  (10 tasks). Tasks 401–432 were already checked at the base.

## 443 — deferred executable checks and owners

| Check | Status | Owner | Unblock condition |
|---|---|---|---|
| Gateway queued-submit retention, slow-consumer backpressure, idle expiry | BLOCKED | Hermes gateway follow-up (async turn binding) | async `TurnHandler` + retained queue + flow control + TTL sweep |
| Cron sub-minute rejection | BLOCKED | Hermes cron parse/scheduler lane | pin an explicit minimum and add a committed test |
| Cron live fire / leap-day cases | BLOCKED | Hermes cron scheduler package | scheduler runtime merged + one recorded fire; upstream Feb-29 values |
| ACP dedicated batch prompts | BLOCKED | Hermes ACP runtime slice | batch dispatch with per-prompt ids (today arrays are `-32600`) |
| ACP bounded output buffering | GAP | Hermes ACP hardening wave | per-turn byte cap or flush-as-you-yield with typed overflow |
| Oracle re-run on a new pin | NOT APPLICABLE now | Hermes H35 slice | upstream re-pin producing a fixture delta |
| Clean clone without a copied pin | BLOCKED | CI/Buffy | pin bootstrap step; bare clone still exits 2 typed |
| Real ACP client / real gateway attach | BLOCKED | Hermes H7 / gateway runtime | a live client process against the built server |
| Scan reruns on merge | DEFERRED to CI | CI/Buffy | merge commit; commands are listed in §§446–447 |

## 444 — clean-clone oracle

PASS with a named prerequisite. H40 cloned at `1f69000` (status clean),
copied `.upstream-pin/a6d60ed` (329M) into the clone, and ran `oracle
tests`: **525 passed, 6 skipped, exit 0**. A bare clone without the pin
still exits 2 with the typed missing-pin preflight error. This session did
not repeat the 329M copy; the executed result is cited from
`h40-oracle-wave3.md` §409 and `h39-h43-execution.md` task 394.

## 445 — fixture inventory for wave-three surfaces

`python3 verification/parse_all_fixtures.py` on this tree: **26 JSON files,
all parse OK, exit 0**. Inventory by directory:

| Directory | JSON files | Notes |
|---|---:|---|
| `verification/fixtures/acp/` | 5 | 2 contract fixtures + 3 H27 edge/matrix fixtures |
| `verification/fixtures/cron/` | 7 | case-bearing schedule fixtures |
| `verification/fixtures/gateway/` | 9 | handshake/session/prompt/stream/approval/clarify/error/unknown/reconnect |
| `verification/fixtures/` root | 3 | prompt/provider/tool captures |
| `verification/fixtures/ledger/` | 1 | ledger summary hash |
| `verification/fixtures/oracle/` | 1 | preflight fixture |
| **Total** | **26** | **111 cases** per H40 §406 |

No fixture bytes changed in H43/H44; task 433 adds code and a test that
computes the redacted expectation without editing the upstream golden.

## 446 — no-mock audit for verification-owned paths

```bash
cargo run -q -p xtask -- scan-no-mock
# no-mock scan: clean
# NO_MOCK_EXIT=0
```

The scanner covers `crates/**/*.rs` for `todo!`, `unimplemented!`, and
explicit not-implemented panics. This lane adds no mock, stub, or
fake-success path; the new ACP test exercises the real state machine.

## 447 — secret scan for wave-three fixtures

```bash
cargo run -q -p xtask -- scan-secrets
# secret scan: clean
# SECRETS_EXIT=0
```

H40 additionally ran `oracle-scan` and the 28-file redaction audit clean.
The task-433 test plants a synthetic `sk-live-SECRETVALUE…` / `token=…`
value and asserts it never reaches the wire; the secret scanner remains
clean because the bytes are a test fixture, not a credential.

## 448 — changelog entry for wave three

Added to `CHANGELOG.md` under `[Unreleased]`:

```markdown
### Added — 2026-12-06 (H43/H44 closeout, tasks 433–450)

- ACP `session/request_permission` now redacts command arguments and
  secret-shaped values before serialization; the command name and argument
  count stay for approval. 73/73 ACP tests pass.
- Added `verification/h44-rollup.md`: H40–H43 evidence index,
  reconciliation with H35–H39, deferred-check owners, clean-clone
  citation, 26-fixture inventory, and 401–450 acceptance matrices.
- Re-ran no-mock (`clean`), secret (`clean`), and fixture parse (26/26).
```

## 449 — static review matrix for tasks 401–450

After this block, all fifty tasks in the range are checked:

| Block | Tasks | Checked | Unchecked | Status |
|---|---|---:|---:|---|
| H40 | 401–410 | 10 | 0 | complete |
| H41 | 411–420 | 10 | 0 | complete |
| H42 | 421–430 | 10 | 0 | complete |
| H43 | 431–440 | 10 | 0 | complete (433 implemented) |
| H44 | 441–450 | 10 | 0 | complete (this file) |
| **Range** | **401–450** | **50** | **0** | **complete** |

The matrix is a checkbox result, not a substitute for the package verdicts
below: blocked runtime checks are recorded as limits, never as passes.

## 450 — package acceptance for wave three

| Package | Acceptance criterion | Verdict | Basis |
|---|---|---|---|
| H40 oracle wave three | oracle reproducible on current pin; deterministic captures; no secret fixture | MET | two 525/6 runs; capture equality; scans clean; clean clone with pin copy |
| H41 gateway two | list redacts; history ordered; replay safe; malformed typed; fixtures replay | MET | 19/19; 412/415 gaps closed; cap 512 |
| H42 cron two | restart, retry bounds, DST, fixture replay | MET with limits | 57/57; leap-day/live-fire remain open |
| H43 ACP two | isolation, ordering, redacted permission, typed unknown method, replay | MET | 73/73; task 433 implemented; scans clean |
| H44 rollup | evidence index, reconciliation, deferred owners, matrices | MET | this file |

Headline acceptance — every shipped surface has a real-client or real-job
test — remains **NOT MET**: no live ACP client, no live gateway attach, and
no cron firing run exist. Those are runtime-package work, not verification
that can be invented here.

## Limits and residual risks

1. Oracle evidence is pinned to `a6d60ed`; a re-pin invalidates §§441/444
   until H35 re-runs.
2. Clean-clone reproducibility depends on manually copying the 329M pin;
   a bare clone fails typed (§444).
3. Gateway queued retention, backpressure, and idle expiry are absent
   (§443); H46 records findings, not passes.
4. Cron sub-minute rejection and leap-day behavior are unpinned (§443).
5. ACP batch prompts are rejected as non-object JSON-RPC, and output
   buffering is unbounded (§443); H48 records findings.
6. ACP permission redaction counts whitespace tokens, so quoted commands
   inflate the argument count; secret masking is common-shape, not entropy.
7. Real-client and real-job halves remain blocked; no H40–H44 claim replaces
   them.

## Provenance

- Executed on this tree: `cargo fmt --all`, `cargo test -p hermes-acp`
  (73/73), `scan-no-mock`, `scan-secrets`, `parse_all_fixtures.py` (26/26).
- Read: `verification/h40-oracle-wave3.md`, `h41-gw-verify2.md`,
  `h42-cron-verify2.md`, `h43-acp-verify2.md`, `h39-rollup.md`,
  `h39-h43-execution.md`, `crates/hermes-gateway/src/server/mod.rs`,
  `crates/hermes-gateway/tests/server_core.rs`, `agents/hermes.md`.
- H43 task 433 code: `crates/hermes-acp/src/server/permission.rs`
  (`redact_permission_params`), `crates/hermes-acp/src/server/mod.rs`
  (`permission_request`), `crates/hermes-acp/tests/server_core.rs`.
- No fixtures changed; no secrets encountered; no branch-only evidence
  counted as merged.
