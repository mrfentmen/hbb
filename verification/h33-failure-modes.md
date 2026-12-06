# H33 failure-mode records — tasks 331–340

> **Executed confirmation (2026-12-06):**
> `verification/h33-h38-execution.md` supersedes every DEFERRED and
> test-gap verdict below with real run output.

Date: 2026-12-06. Lane: Hermes. Branch: `agent/hermes/h33-failure-modes`
(worktree `/Users/test/hbb-h33`, from `origin/main` @ `383ed62`).
Machine: macOS 27.0.1, arm64. Upstream pin: `a6d60ed`
(`verification/fixtures/PROVENANCE.md`).

Method: static reads only, no runs. This file does NOT duplicate the
H16 cron matrix or the H17 ACP matrix — it cites them and records only
deltas. Every row is either cited below or marked BLOCKED. Nothing invented.

Source states at write time (branches unmerged to main, cited not assumed):
- H16: open branch `origin/agent/hermes/h16-cron-evidence` (§169 failure
  matrix, §166 17-item BLOCKED list, §170 rollup). Not on main.
- H17: open branch `origin/agent/hermes/h17-acp-evidence` (§179 failure
  matrix, §176 7-item BLOCKED list, §180 rollup). Not on main.

## 331 — gateway failure modes

Probed where probed (H15, `verification/h15-gateway-probes.md`); the rest
is contract + merged Rust server source (`crates/hermes-gateway/src/server/`,
merged via PR #160).

| Failure mode | Trigger | Observed-or-specified behavior | Evidence cite |
|---|---|---|---|
| malformed / -32700 | line is not valid JSON | `-32700 "parse error"`, id 0 | probe 155 PASS (`h15-gateway-probes.md:26`); server `mod.rs:337-344`; upstream `rpc_dispatch` analog |
| unknown method / -32601 | any method outside dispatch | `-32601 "unknown method: {m} — not available on this Hermes backend"` | probe 155 PASS (`h15-gateway-probes.md:26`); `gateway-contract.md:58-62` (`rpc_dispatch.py:23`, `registry.py:71-74`); fixture `fixtures/gateway/error.json` (id 44 frame) |
| bad auth / -32001 | wrong or missing bearer token | fail-closed: wrong token rejected, then `gateway.ready` hello only after valid token | probe 151 PASS (`h15-gateway-probes.md:23`); server `mod.rs:227-257` (`AuthConfig`, fail-closed on `None`/empty); `tcp.rs:50-65` (`-32001 "unauthorized"`, `id:null`) |
| oversized rejection | wire line > `MAX_LINE` (16 MiB) | rejected before buffering/parse → `-32600` id 0 "frame exceeds maximum size; rejected before buffering" | server `mod.rs:46` (`MAX_LINE`), `mod.rs:332-338`; H5 max-frame task 84 precedent (`h14-rollup.md:62`, `status-matrix.md:136-142`); ACP-side analog asserted at `server_core.rs:253` |
| disconnect reap | TCP close with open sessions | pending approvals/clarify denied fail-closed; `close_on_disconnect` sessions reaped, no leaked state | server `tcp.rs:90-93` (`drop_client`); `mod.rs:18,25` (timeout/EOF/disconnect rule) |
| replay truncation | `session.events.since` watermark below `evicted_through` | `truncated:true`; epoch mismatch ⇒ client resets watermark + refetches full state | probe 156 PASS (`h15-gateway-probes.md:27`); `gateway-contract.md` §45 (`event_replay.py:26-53,189-206`); server `mod.rs:762-794`; ring bound 1024-vs-512 deviation in `compatibility-notes-wave2.md` §316 |

## 332 — cron failure modes (deltas over H16 §169)

Full six-mode matrix (ladder, storage-busy, quota hold, overlap skip,
wedged-claim, disabled job) lives in H16 §169 on branch
`origin/agent/hermes/h16-cron-evidence` — not repeated here. Deltas:

| Failure mode | Trigger | Observed-or-specified behavior | Evidence cite |
|---|---|---|---|
| unreachable ladder | pre-first-model-call transient, recurring-only | re-run +5m/+15m/+30m, parked `unreachable_retry={…}`; Rust: constants only, planner BLOCKED | H16 §169 (cites `cron-contract.md:279-291`, `retry-ladder.json` ×3 cases, `tests/cron/test_unreachable_retry.py:31-175`); BLOCKED H16 §166.4 |
| storage-busy | locked-store turn failure pre-tool | +1m/+5m rungs; Rust BLOCKED | H16 §169 (`cron-contract.md:292-296`); BLOCKED H16 §166.5 |
| quota hold | provider `retry after Ns` | parked to `quota_hold_until`, single off-lattice recovery fire; Rust BLOCKED | H16 §169 (`cron-contract.md:297-303`); BLOCKED H16 §166.6 |
| overlap skip | same-tick re-fire / CAS loss | "already running — skipping"; Rust math only, policy BLOCKED | H16 §169 (`cron-contract.md:190-200`, `overlap.json`, `ticker.rs:44-54`); BLOCKED H16 §166.7 |
| wedged claim | in-flight older than `max(2×cadence,30m)` | force-released + logged, re-dispatch next tick, no repeat spend; latch BLOCKED | H16 §169 (`cron-contract.md:212-220`, `ticker.rs:59-65`); BLOCKED H16 §166.7 |
| disabled job | `enabled:false` | never reaches next-fire math; survives round-trip | H16 §169 (`h11-cron-hardening.md:159-168`, `record.rs:54-55`, `tests.rs:519-548`) — only cron mode fully PASS in Rust |
| leap-day TBD | Feb-29 schedule math | **no upstream oracle**: all 4 `leap-day.json` cases TBD, not invented; Rust asserts TBD only | `cron-contract.md:312-320`; `fixtures/cron/leap-day.json`; Rust `tests/fixtures.rs:783`; BLOCKED H16 §166.15 |

## 333 — ACP failure modes (deltas over H17 §179)

Six-mode behavior matrix (timeout-deny, cancel-mid-stream,
disconnect-open-session, malformed, oversized, unknown-method) lives in
H17 §179 on branch `origin/agent/hermes/h17-acp-evidence` — not repeated
here. Deltas and re-pins against the frozen catalog:

| Failure mode | Trigger | Observed-or-specified behavior | Evidence cite |
|---|---|---|---|
| timeout-deny | `PermissionReply::Timeout` (60 s `PERMISSION_TIMEOUT_SECS`, no answer) | `Decision::Timeout`, `is_allow()` false, tool bubble `status:"failed"` — fail-closed, distinct verdict | H17 §179; `server/permission.rs:25,30-32,72-73,101`; test `server/mod.rs:1110`; catalog `acp-error-catalog.md:31-32` |
| cancel-mid-stream | `ctx.cancelled()` between yields | streamed events stand, turn ends `stop_reason:"cancelled"`, nothing after poll | H17 §179; `server/mod.rs:387-389,402,432-441`; tests `server/mod.rs:893,1138`, `server_core.rs:375,400` |
| disconnect-open-session | EOF on connection reader | loop exits, `Server` + registry drop with connection; racing prompt still answers; clean join | H17 §179; `server_core.rs:436,460-462,494-497`; `acp-hardening-transcript-audit.md:21` |
| malformed / -32600 | invalid JSON, bad envelope, response-like, missing method+id, pre-init `session/*` | `-32700` id 0 for bad JSON; `-32600` otherwise ("not initialized" pre-init) | H17 §179; `server/mod.rs:166-245`; tests `server/mod.rs:635,671`; catalog `acp-error-catalog.md:12-13` |
| unknown / -32601 | method outside dispatch (incl. `ping`/`health`/`healthcheck`) | `-32601` with method echo; never success | H17 §179; `server/mod.rs:246-256`; test `server/mod.rs:661,666`; `acp-contract.md:55-57` |
| missing-id / -32602 | params fail typed deserialization (`initialize`, `authenticate`, `session/new` missing `cwd`, `session/load` missing `sessionId`, `session/prompt`, `session/request_permission`) | `-32602 INVALID_PARAMS` at the param gate (delta: not rowed in H17 §179, covered by catalog) | `acp-error-catalog.md:15` (+ emitter `handle_*` param gates); cross-ref tests `task125_*` (catalog Provenance) |

## 334 — oracle failure precedent

| Failure mode | Trigger | Observed-or-specified behavior | Evidence cite |
|---|---|---|---|
| upstream red test | `tests/test_hermes_logging.py::TestSetupLogging::test_routed_records_follow_their_own_profiles_redaction_policy[routed-env-opt-out]` | **119 passed, 1 failed, 10 skipped** (both 3.15.2 and 3.14.8) — opted-out profile's `logs/agent.log` still holds raw `sk-proj-…`; stays open, not counted as Rust-port pass | `verification/m0.md:50-63` |
| missing-pin exit 2 | bare clean clone, no `.upstream-pin` (gitignored) | typed preflight `pin tree missing: …/.upstream-pin (No such file or directory (os error 2))`, `EXIT=2` | `verification/h14-rollup.md:76-88` (cites `h9-gates-rerun.md:29-33`) |
| version gate | interpreter ≠ pin's documented 3.14.9 | closest local 3.14.8 still fails the red test ⇒ failure not version-specific, stays open | `verification/m0.md:58-60` |
| post-bootstrap green | read-only pin bootstrap | `525 passed, 6 skipped`, `EXIT=0` — matches `h0-h1.md:12` | `verification/h14-rollup.md:76-88` (cites `h9-gates-rerun.md:48-57`) |

## 335 — snapshot matrix (mode × surface, one page)

`PASS` = observed (test/probe/run) or frozen-specified with exact cite.
`BLOCKED` = no evidence path on main. `—` = not applicable by design.

| Mode | Gateway | Cron | ACP | Oracle |
|---|---|---|---|---|
| malformed input | PASS (331) | — | PASS (333) | — |
| unknown method | PASS (331) | — | PASS (333) | — |
| bad auth | PASS (331, -32001) | — (no surface; H16 §164) | PASS (fail-closed no-method match, catalog `:22`) | — |
| oversized | PASS-source (331, MAX_LINE) | — | PASS (333) | — |
| disconnect | PASS-source (331, reap) | — | PASS (333) | — |
| replay / resume gap | PASS (331, truncation) | — | BLOCKED (resume/fork unimpl, H17 §176.2) | — |
| retry ladder / quota | advisory ErrorSurface only | PASS-upstream / BLOCKED-Rust (332) | — | — |
| overlap / wedged claim | — | PASS-math / BLOCKED-policy (332) | — | — |
| disabled / terminal | retiring 5035 (contract §45) | PASS (332) | — | — |
| leap-day | — | TBD/BLOCKED (332) | — | — |
| timeout-deny / cancel | approval path unprobed (H15 gap 1) | — | PASS (333) | — |
| missing params (-32602/4000) | 4000 contract-only | — | PASS (333 delta) | — |
| upstream red precedent | — | — | — | PASS-recorded (334) |
| missing-pin exit 2 | — | — | — | PASS-recorded (334) |

## 336 — untestable-modes BLOCKED list (needs runs)

1. Live 429/timeout/cancel against a real provider — no credentialed turn
   run; streaming deltas + live error shapes blocked since H0
   (`h0-h1.md:37-38`; H3 tasks 13-18).
2. Latency targets (gateway approval round-trip task 154 excluded by brief;
   H8 perf tasks 84-86/89/90 await merged-server probes —
   `h14-rollup.md:62,70`).
3. Clean-clone run from this branch (`oracle all` needs pin bootstrap;
   precedent `h14-rollup.md:76-88`).
4. Cron firing runtime: no scheduler/dispatch/IO in `hermes-cron`
   (`lib.rs:5-15`); 161 + 163 BLOCKED (H16 §161/§163); full 17-item list
   H16 §166.
5. ACP live-client session evidence (task 80): doubles stand in; unblock =
   live ACP client + turn-handler binding (H17 §176.1; `h14-rollup.md:74`).
6. ACP unimplemented methods (resume/fork/list/set_model/set_mode/
   set_config_option) + wire permission-timeout + SDK TBDs (H17 §176.2-6).
7. Rust-crate dynamic log-leak run (no logging surface yet; H17 §176.7).
8. Probes assert the CONTRACT fixture server; direct probe pass against
   the merged Rust gateway binary is the remaining delta (H15 gap 3,
   `h15-gateway-probes.md:65-67`).

## 337/338 — deferred xtask scans (NOT run)

Recorded DEFERRED per work order; nothing executed in this package
(docs-only change + JSON reads). Branch-point clean cites on the same
tree content (`origin/main` @ `f5c2503`):

```bash
cargo run -q -p xtask -- scan-no-mock  # DEFERRED — "no-mock scan: clean" exit 0 (h14-rollup.md:211-216; also h15-gateway-probes.md:47-53)
cargo run -q -p xtask -- scan-secrets  # DEFERRED — "secret scan: clean" exit 0 (h14-rollup.md:211-216)
```

This file adds zero Rust and zero fixtures (one new `.md`), so there is
no new scan surface; rerun belongs to CI/Buffy at merge time. Same
DEFERRED shape as H16 §167 and H17 §177/178.

## 339 — machine / date / pin header

Covered at the top of this file (task 339): macOS 27.0.1 arm64,
2026-12-06, pin `a6d60ed`, base `383ed62`, no commands run.

## 340 — rollup + gaps

| Task | Verdict |
|---|---|
| 331 gateway table | PASS — 6 modes, each with probe/source/fixture cite |
| 332 cron table | PASS-STATIC — 6 modes cited to H16 §169 + leap-day TBD delta; Rust-side BLOCKEDs carried, not hidden |
| 333 ACP table | PASS — 5 modes cited to H17 §179 + missing-id/-32602 delta from frozen catalog |
| 334 oracle precedent | PASS — red test + exit-2 pin + version gate + green post-bootstrap, all cited |
| 335 snapshot matrix | PUBLISHED (above) |
| 336 BLOCKED list | PUBLISHED — 8 items, each with owner/unblock |
| 337/338 scans | DEFERRED — branch-point clean cited, not re-run |
| 339 header | RECORDED (top) |
| 340 rollup | PUBLISHED (this section) |

Gaps carried forward: H16/H17 branches unmerged (deltas cite branch
state — re-verify cites if those branches move before merge); live
provider runs (429/timeout/cancel/latency); cron firing runtime;
ACP live-client + unimplemented methods; direct Rust-gateway probe pass;
leap-day TBD upstream. Nothing above invents a value.
