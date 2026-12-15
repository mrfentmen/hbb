# H49 seventh verification rollup — H45–H48 index, reconciliation, matrices (tasks 491–500)

Date: 2026-12-06. Lane: Hermes/Buffy. Branch:
`agent/buffy/h49-h53-483-532`, cut from `main` after #238. Machine:
macOS 27.0.1, arm64. Pin: `a6d60ed` (unchanged).

This is a rollup over executed and committed evidence. The new wave is
documentation-only; no crate code or fixture bytes are changed by this
branch. Claims below cite the current tree and the executed H49/H50 runs.

## 491 — H45–H48 evidence index

| Package | Evidence | Verdict | Basis |
|---|---|---|---|
| H45 compatibility wave two (451–460) | `verification/h45-compat2.md` | PASS with live-skew limit | adapter/version table, serde `extra` round-trip, 512 replay cap, 19/19 gateway + 73/73 ACP; no live version pair |
| H46 gateway verification three (461–470) | `verification/h46-gw-verify3.md` | PARTIAL | 464 passes at line-cap scope; 461–463 remain BLOCKED (no retained queue, no backpressure, no expiry); fixture/scans/publish close |
| H47 cron verification three (471–480) | `verification/h47-cron-verify3.md` | PARTIAL | 471/473/474 pass; 472 remains BLOCKED (no pinned sub-minute rule); DST, caps, scans, replay close |
| H48 ACP verification three (481–490) | `verification/h48-acp-verify3.md` | PARTIAL | 483–485 pass; 481 BLOCKED (no batch support), 482 GAP (unbounded output); 486–490 executed |
| H49 this rollup (491–500) | this file | PASS | executed oracle, scans, clean-clone citation, matrices |

No H45–H48 package is recorded as fully green: the blocked rows are
named findings, not passes. H44's prior rollup remains the H40–H44 index.

## 492 — reconciliation with H40–H44

- **H40 oracle wave three (401–410): same pin, same 525/6.** H50 re-ran
  the committed 13-file `M1_TESTS` set: **525 passed, 6 skipped, exit 0**
  in 94.40s. H50 also captured the six skip reasons (`-rs`) for the first
  time. H50 §503 corrects H40's broad "byte-identical" wording: the
  redacted fixtures are stable across repeated runs, but the regenerated
  `prompt.json` differs from the committed fixture in the conversation
  date and host Python probe. That is a finding, not a re-capture.
- **H41 gateway two (411–420): still 19/19.** H51 adds the live-concurrency,
  server-request-emission, and history-pagination checks that H41 did not
  cover. H41's history ordering and fixture replay claims stand.
- **H42 cron two (421–430): still 57/57.** H52 adds the one-shot
  "marked missed" and catch-up ordering checks; both are absent from the
  current crate. H42's restart/retry/DST/replay claims stand.
- **H43 ACP two (431–440): still 73/73.** H53 adds ordered progress and
  cancellation-outcome checks. Progress ordering passes; cancellation is
  a single-threaded outcome, with a true multi-threaded race not
  constructible in the current `Rc<Cell<bool>>` transport model.
- **H44 rollup (441–450): figures unchanged.** Fixture inventory remains
  26 JSON / 111 cases; the clean-clone prerequisite (copy the 329M pin)
  is unchanged; the headline "real client or real job" acceptance remains
  NOT MET.

No earlier PASS is downgraded by this wave. Two earlier over-broad claims
are narrowed: H40's capture determinism and H44's unqualified gateway
"concurrency" wording.

## 493 — deferred executable checks and owners

| Check | Status | Owner | Unblock condition |
|---|---|---|---|
| Live ACP client reconnect / capability renegotiation | BLOCKED | Hermes H7 runtime | a real client process reconnects to the built server |
| Live gateway attach, capability replay, latency | BLOCKED | Hermes gateway runtime | a second process attaches and reconnects |
| Gateway retained queue / backpressure / idle expiry | BLOCKED | Hermes gateway async binding | async `TurnHandler`, retained queue, flow control, TTL sweep |
| Gateway server-initiated request emission/logging | BLOCKED | Hermes gateway binding | emit `Outbound::ServerRequest` and log it at the transport seam |
| Gateway history pagination | BLOCKED | Hermes gateway runtime | cursor/limit contract plus a bounded page test |
| Cron sub-minute rejection | BLOCKED | Hermes cron parse/scheduler | pinned minimum and a committed rejection test |
| Cron missed marker / catch-up ordering | BLOCKED | Hermes cron scheduler package | persisted missed state and an ordered multi-fire planner |
| Cron disabled-job due scan | BLOCKED | Hermes cron scheduler package | the due scan that filters `enabled: false` before next-fire |
| ACP batch prompts / bounded output | BLOCKED | Hermes ACP runtime | batch dispatch with per-prompt ids; byte/count cap or flush |
| Clean clone without a copied pin | BLOCKED | CI/Buffy | pin bootstrap; a bare clone still exits 2 typed |
| Oracle re-run on a new pin | NOT APPLICABLE | Hermes H50 slice | an upstream re-pin producing a fixture delta |

## 494 — clean-clone oracle

PASS with the named prerequisite. H40 executed the clean-clone run at
`1f69000` (status clean), copied `.upstream-pin/a6d60ed` (329M), and ran
`oracle tests`: **525 passed, 6 skipped, exit 0**. This wave repeated it
at `d43fea5`: `git clone --quiet . /tmp/hbb-h49-clean`, copied the same
pin, and ran `oracle tests`: **525 passed, 6 skipped, exit 0** in 95.57s.
A bare clone without the pin still exits 2 with the typed missing-pin
preflight; that remains BLOCKED in §493.

## 495 — fixture inventory for the wave-four surfaces

`python3 verification/parse_all_fixtures.py` on this tree:

```
fixture parse gate: 26 JSON files checked
fixture parse gate: all parse OK
```

| Directory | JSON files | Notes |
|---|---:|---|
| `verification/fixtures/acp/` | 5 | 2 contract fixtures + 3 H27 edge/matrix fixtures |
| `verification/fixtures/cron/` | 7 | case-bearing schedule fixtures |
| `verification/fixtures/gateway/` | 9 | handshake/session/prompt/stream/approval/clarify/error/unknown/reconnect |
| `verification/fixtures/` root | 3 | redacted prompt/provider/tool captures |
| `verification/fixtures/ledger/` | 1 | ledger summary hash |
| `verification/fixtures/oracle/` | 1 | preflight fixture |
| **Total** | **26** | **111 cases** per H40 §406 |

No fixture bytes were committed by this wave. The temporary planted
secret used by H50 §504 was removed before the tree was staged.

## 496 — no-mock audit for verification-owned paths

```bash
cargo run -q -p xtask -- scan-no-mock
# no-mock scan: clean
# exit 0
```

The scanner covers `crates/**/*.rs` for `todo!`, `unimplemented!`, and
explicit not-implemented panics. This branch adds Markdown evidence only;
it adds no mock, stub, or fake-success path.

## 497 — secret scan for wave-four fixtures

```bash
cargo run -q -p xtask -- scan-secrets
# secret scan: clean
# exit 0
cargo run -q -p xtask -- oracle-scan
# scan clean: no secrets in verification/fixtures
# exit 0
```

H50 §504 additionally planted a synthetic `sk-…` key in
`verification/fixtures/h50-planted-secret.json`; `oracle-scan` exited 1
with `LEAK matching: sk-* key`, and the file was removed. The negative
scan is proven, not assumed.

## 498 — changelog entry

`CHANGELOG.md` records the wave under `[Unreleased]`:

- H49 rollup and H50–H53 verification four.
- Oracle re-run at 525/6 with six host-conditioned skips.
- Capture determinism finding: redacted fixtures stable, committed
  prompt fixture not byte-identical because of date/host probe drift.
- Gateway concurrent/queue/pagination/server-request gaps; cron missed
  marker/catch-up ordering gaps; ACP ordered progress and single-outcome
  cancellation.

## 499 — static review matrix for tasks 451–500

After this block, all fifty tasks in the range are checked:

| Block | Tasks | Checked | Unchecked | Status |
|---|---|---:|---:|---|
| H45 | 451–460 | 10 | 0 | complete (live skew limit named) |
| H46 | 461–470 | 10 | 0 | complete (461–463 findings) |
| H47 | 471–480 | 10 | 0 | complete (472 finding) |
| H48 | 481–490 | 10 | 0 | complete (481–482 findings) |
| H49 | 491–500 | 10 | 0 | complete (this file) |
| **Range** | **451–500** | **50** | **0** | **complete** |

## 500 — package acceptance for wave four

| Package | Acceptance criterion | Verdict | Basis |
|---|---|---|---|
| H45 compat two | adapter table, serde tolerance, two-version skew rule | MET with live limit | 451–460 executed; no live skew pair |
| H46 gateway three | burst/backpressure/expiry/oversize + replay/scans | MET as evidence, NOT as green runtime | 461–463 BLOCKED; 464 passes; 465–470 close |
| H47 cron three | drift/sub-minute/TZ/caps + replay/scans | MET as evidence, NOT as green runtime | 472 BLOCKED; 471/473/474 pass |
| H48 ACP three | errors/reconnect/replay + batch/memory findings | MET as evidence, NOT as green runtime | 481/482 findings; 483–485 pass |
| H49 rollup | index, reconciliation, owners, clean clone, inventory, matrices | MET | this file + 525/6 run + scans |

Headline acceptance — every shipped surface has a real-client or
real-job test — remains **NOT MET**. No live ACP client, live gateway
attach, or cron firing run exists in this wave.

## Limits and residual risks

1. Oracle evidence stays pinned to `a6d60ed`; a re-pin invalidates the
   H50 counts and the H40 clean-clone citation.
2. The committed prompt fixture is not reproducible byte-for-byte: the
   date line and host Python-toolchain probe change with the capture
   environment. H50 §503 records this instead of committing a churn diff.
3. Clean-clone reproduction still needs a manual 329M pin copy.
4. Gateway has no retained queue, backpressure, expiry, server-request
   emission, or history pagination; H51 records these as findings.
5. Cron has no persisted missed marker, ordered catch-up planner, or
   disabled-job due scan in this crate; H52 records these as findings.
6. ACP has no batch support or output bound (H48); cancellation is
   single-threaded by construction, so a true concurrent race is not
   observable in the current model.
7. No live provider turn, live ACP client, or live cron fire is claimed.

## Provenance

- Executed: `cargo run -q -p xtask -- oracle tests` (525/6, exit 0),
  `oracle capture` + `redact` twice, `oracle-scan` clean and planted-key
  negative (exit 1), `scan-no-mock` clean, `scan-secrets` clean,
  `parse_all_fixtures.py` 26/26.
- Read: `verification/h40-oracle-wave3.md`, `h41-gw-verify2.md`,
  `h42-cron-verify2.md`, `h43-acp-verify2.md`, `h44-rollup.md`,
  `h45-compat2.md`, `h46-gw-verify3.md`, `h47-cron-verify3.md`,
  `h48-acp-verify3.md`, `agents/hermes.md`, `crates/hermes-gateway/src/
  server/mod.rs`, `crates/hermes-cron/src/{record,next_fire,grace}.rs`,
  `crates/hermes-acp/src/{server/mod.rs,server/turn.rs}`.
- No crate code or fixture bytes changed. No secrets encountered; the
  planted key was synthetic and removed.
