# H9 status matrix — pass/blocked/fail per surface (task 92)

Date: 2026-12-06. Commit: origin/main `383ed62` (Merge PR #177). Lane:
Hermes (verification only), refreshed by Buffy (B63). No gate command was
executed by the authoring agent (RULES §0.1); verdicts are sourced from
committed evidence on main, the `agents/hermes.md` checkbox state on the
same commit, and open pull requests. FAIL: none known — no committed
evidence shows a task failed; a blocked task stays BLOCKED until its
blocker clears.

Wave update (#152–#177, 20 merges): H11 cron hardening 111–120 PASS
(#152); H5 gateway server core 51–56 PASS (#160, partial — 57–60 still
open); H12 ACP hardening 121–130 PASS (#162); H14 rollup 141–150 PASS
(#167); H15 probes 151–153/155–160 PASS, 154 BLOCKED (#177); H18 ledger
181–190 PASS (#158); H3 task 38 PASS as documentation, 31–37 BLOCKED
(#176); H30 redaction 301–310 PASS (#173); compat notes 311–319 PASS
(#175); H9 tasks 92–93 re-ticked post-#121 (#122).

**Merge train 2026-12-06 (38 PRs):** every pending-evidence PR in the table
below merged — #186 (replay cap 512), #187 (H17 ACP), #188 (H16 cron), #189
(H32 harness), #190 (H19 rollup), #191 (H33 failure modes), #192 (H13
cross-surface) — plus the H20–H23/H36–H39/H41–H48 probe, edge, and rollup
waves and the O1/O2/Vibe-2 pins. Verdicts do not move on merge alone:
H5 57–60 stay BLOCKED (real-client attach), H3 31–37 stay BLOCKED (§0.1),
H6 69 and H8 84–90 stay BLOCKED until a live runtime run is recorded. Rows
below keep their pre-merge citations; `merge-log.md` carries the commits.

Verdict vocabulary:

- PASS — evidence committed on main, or on an open PR with every deferred
  command honestly marked not-run.
- BLOCKED — named blocker: no runtime crate, agent execution disabled, or
  no provisioned credentials.
- FAIL — none known.

Open PRs referenced (2026-12-06 sixth wave, 64 open, `origin/main`
`383ed62`; Vibe-2 merge-desk refresh): Hermes verification queue green +
CLEAN: #179 (live-model env), #182 (evidence tick wave), #186 (gateway
replay cap), #187 (H17 ACP evidence), #188 (H16 cron evidence), #189
(H32 harness), #190 (H19 rollup), #191 (H33 failure modes), #192 (H13
cross-surface), #201 (H23 fixture lifecycle), #202 (H22 ACP probes),
#203 (H20 gateway probes), #204 (H21 cron probes), #205 (H34 rollup),
#213 (H39 fifth rollup), #214 (H43 ACP verification two), #215 (H42
cron verification two), #216 (H41 gateway verification two), #218 (H45
compatibility wave two), #210 (H37 cron edges), #211 (H36 gateway
edges), #212 (H38 ACP edges). No Hermes PR is UNSTABLE. Codex conflicts
#69, #71, #73, #75, #102, #103 stay superseded by Vibe-2 re-cuts
#136/#137 (both UNSTABLE, rust FAILURE both OS — maintainer closes the
superseded six only after the re-cuts land green). Buffy #185 (roster,
own PR) green + CLEAN on `a46a22da` (rust jobs reported, all success);
#108 (B12 drift) green + CLEAN; O1/O2 queue (all green + CLEAN):
#219 (O2AP 514–516, 516 blocked no table), #220 (O1W terminal
recording), #221 (O1AC search filters), #222 (O1S todo export), #194
(O24 MCP pins 41–43), #174 (O2B parity pins), #183 (O21 pins, fixed on
`98e9d76b`), #198 (O25 transport) — the wave-five UNSTABLE/awaiting set
fully recovered; cut lanes: #74 Lapis (DIRTY + red, left open), #66
Rowan merged closeout. H3 tasks 31–37 stay BLOCKED (§0.1); no open PR
carries new live-run evidence. Full per-PR triage:
`verification/merge-log.md` (Vibe-2 merge desk, 2026-12-06, waves one
to six).

## Sources

- `verification/h0-h1.md` (H0/H1), `verification/h2.md` (H2),
  `verification/live-rerun-checklist.md` (H3, merged via task-40 commit),
  `verification/acp-contract.md` (H7, merged via task-71 commit),
  `verification/acp-fixture-tests.md` + `verification/fixtures/acp/` (H7
  tasks 78–79, merged via PR #99),
  `verification/cron-contract.md` + `verification/fixtures/cron/` (H6,
  merged via PR #105),
  `verification/gateway-contract.md` + `verification/fixtures/gateway/`
  (H4, merged via PR #107),
  `verification/h8-gateway-log-audit.md`, `verification/h8-cron-log-audit.md`,
  `verification/h8-acp-log-audit.md` (H8, merged via PR #84/#95 train),
  `verification/h9-audit.md` (H9, merged via PR #95),
  `verification/changelog-drafts.md` (H9 task 95, merged via PR #116),
  `verification/release-checklist.md`, `verification/compatibility-notes.md`,
  `verification/run_gates.sh` (H9, merged via PR #82).
- Checkbox state: `git show 476bb35:agents/hermes.md` — 100 checkboxes, 63
  checked (1–30, 40–50, 61–68, 70, 71, 78, 79, 81–83, 91–96, 99).

## H0 — Oracle harness (tasks 1–10)

| Task | Surface | Verdict | Evidence |
|---|---|---|---|
| 1 | One documented oracle command | PASS | h0-h1.md; oracle/README.md |
| 2 | Python version + pin recorded | PASS | h0-h1.md (venv python 3.14.8, pin a6d60ed) |
| 3 | Preflight for pin tree + venv | PASS | h2.md (xtask oracle preflight, pin + python>=3.14, exit 2) |
| 4 | Typed error on missing pin tree | PASS | h0-h1.md runner exit 0 with preflight in place |
| 5 | M1 config tests run + recorded | PASS | h0-h1.md — 525 passed, 6 skipped, 0 failed |
| 6 | M1 session/state tests | PASS | h0-h1.md (same run, 13 files) |
| 7 | M1 provider/prompt tests | PASS | h0-h1.md (same run) |
| 8 | M1 tool tests | PASS | h0-h1.md (same run) |
| 9 | Per-file counts published | PASS | verification/oracle/m1-results.md (13 files green) |
| 10 | Rerun reproduces identical logs | PASS | h2.md (`HBB_FROZEN_CLOCK` pins timestamps for byte-identical reruns) |

## H1 — Fixtures and redaction (tasks 11–20)

| Task | Surface | Verdict | Evidence |
|---|---|---|---|
| 11 | Prompt fixture from fresh temp home | PASS | h0-h1.md — results/prompt.json, 9249 chars |
| 12 | Provider request fixture, no HTTP | PASS | h0-h1.md — results/provider.json |
| 13 | Tool fixture (terminal/read/todo) | PASS | h0-h1.md — results/tool.json, 4 calls |
| 14 | Redact keys/tokens/cookies/query creds | PASS | h0-h1.md — redact run: prompt 2, tool 3, provider 0 lines |
| 15 | Redact temp/home paths, user names | PASS | h0-h1.md + h2.md (redaction normalizes temp-home paths) |
| 16 | Fail redaction on invalid JSON | PASS | h2.md — `xtask redact` invalid JSON exits 2 |
| 17 | Negative scan trips on planted key | PASS | h0-h1.md — planted-secret negative test fails as designed |
| 18 | Scan every fixture pre-commit | PASS | h0-h1.md — oracle-scan clean, exit 0 |
| 19 | Fixture provenance stored | PASS | verification/fixtures/PROVENANCE.md |
| 20 | Byte-identical regeneration | PASS | h0-h1.md + h2.md (capture join fix; frozen-clock rerun) |

## H2 — Rust versus oracle (tasks 21–30)

| Task | Surface | Verdict | Evidence |
|---|---|---|---|
| 21 | Prompt slot order + joined prompt | PASS | h2.md — order contract MATCH; tier axis differs by design |
| 22 | Truncation metadata + budgets | PASS | h2.md — DIVERGE (surfacing only), diff reported |
| 23 | Provider request body + headers | PASS | h2.md — headers MATCH; body diff reported (timeout placement) |
| 24 | Streamed events | PASS | h2.md — fixture-empty; Rust shape has no contradicting oracle keys |
| 25 | Typed error classes 401/429/402/5xx | PASS | h2.md — granularity diff reported |
| 26 | Terminal argv/cwd/output/truncation | PASS | h2.md — structural diff reported; shell-string vs argv |
| 27 | Read ranges/binary detection/caps | PASS | h2.md — structural diff reported |
| 28 | Todo write/read-back + ordering | PASS | h2.md — MATCH |
| 29 | CLI stdout/stderr/exit codes | PASS | h2.md — MATCH (static); runtime comparison deferred (§0.1) |
| 30 | First-differing-field report | PASS | h2.md — every row carries the field; neither side patched |

## H3 — Live evidence (tasks 31–40)

| Task | Surface | Verdict | Evidence |
|---|---|---|---|
| 31 | Live one-shot turn recorded | BLOCKED | live-rerun-checklist.md — no one-shot CLI path |
| 32 | Live output redacted before storing | BLOCKED | same — depends on task 31 |
| 33 | Approval-denied live turn | BLOCKED | same — no approval surface |
| 34 | Approval-allowed terminal turn | BLOCKED | same |
| 35 | Session create/list/resume on disposable DB | BLOCKED | same — no session write path |
| 36 | Transcript shape + usage counts | BLOCKED | same |
| 37 | Error mapping (auth/rate-limit/timeout/cancel) | BLOCKED | same + no provisioned credentials |
| 38 | week-one.md pass/blocked/fail published | PASS (as documentation) | `verification/week-one.md` published with named blockers (#176) |
| 39 | Missing credentials marked blocked, never passed | PASS (as rule) | checklist states the rule; enforcement pending 31–38 |
| 40 | Rerun checklist published | PASS | live-rerun-checklist.md (main) |

## H4 — Gateway contract (tasks 41–50)

Contract frozen and merged via PR #107. Runtime server work stays in H5.

| Task | Surface | Verdict | Evidence |
|---|---|---|---|
| 41 | Handshake + capabilities contract | PASS (static) | gateway-contract.md — OpenRPC 1.3.2, 265 methods, 922 schemas, pin-cited; fixtures/gateway/handshake.json |
| 42 | Session create/resume/list/history contract | PASS (static) | same — fixtures/gateway/session.json |
| 43 | Prompt submit/stream/interrupt contract | PASS (static) | same — fixtures/gateway/prompt.json, stream.json |
| 44 | Approval/clarify/server-request replies + redaction | PASS (static) | same — fixtures/gateway/approval.json, clarify.json |
| 45 | Error codes + reconnect contract | PASS (static) | same — fixtures/gateway/error.json, unknown_method.json (-32601) |
| 46 | Capability advertisement | PASS (static) | same — handshake family |
| 47 | Event replay epoch/buffers | PASS (static) | same — event_replay cites |
| 48 | Turn-segment stamps | PASS (static) | same — stream_segments cites |
| 49 | Publish path (local viewer events) | PASS (static) | same — local_viewer_events cites |
| 50 | Session authority + persistence cites | PASS (static) | same — session_authority/runtime cites |

## H5 — Gateway server (tasks 51–60)

| Task | Surface | Verdict | Evidence |
|---|---|---|---|
| 51–56 | Listener, sessions, streaming, approval round trips | PASS (static) — server core merged (#160): TCP accept + Bearer handshake, capability report, session registry, stream fan-out, interrupt, approval/clarify round trips |
| 57–60 | Reconnect replay, real-client attach, malformed/oversized frames, slow consumer | BLOCKED | #160 partial: replay + frame-cap + probe matrix landed via fixture-server probes (#177); real-client attach (58) and binary-level frame tests await a live client |

## H6 — Cron (tasks 61–70)

Contract frozen and merged via PR #105. Task 69 needs a live runtime.

| Task | Surface | Verdict | Evidence |
|---|---|---|---|
| 61 | Cron job schema + schedule syntax | PASS (static) | cron-contract.md — schema frozen, upstream-cited |
| 62 | Timezone-aware next-fire | PASS (static) | same — fixtures/cron/next-fire.json, leap-day.json |
| 63 | Scheduler loop, no drift | PASS (static) | same — contract only; runtime deferred |
| 64 | Overlap policy | PASS (static) | same — fixtures/cron/overlap.json |
| 65 | Run history persistence | PASS (static) | same — fixtures/cron/run-history.json |
| 66 | Failure retry, bounded budget | PASS (static) | same — fixtures/cron/retry-ladder.json |
| 67 | DST/leap-day/timezone tests | PASS (static) | same — fixtures/cron/leap-day.json |
| 68 | Overlap + missed-run recovery | PASS (static) | same — fixtures/cron/missed-run.json, catch-up.json |
| 69 | Real local job on a short schedule | BLOCKED | needs a live cron runtime; agent execution disabled (§0.1) |
| 70 | Cron evidence with exact commands | PASS (static) | cron-contract.md + fixtures/cron/PROVENANCE.md — commands recorded, runs deferred |

## H7 — ACP (tasks 71–80)

| Task | Surface | Verdict | Evidence |
|---|---|---|---|
| 71 | ACP method surface frozen | PASS | acp-contract.md (main) — full method table, pin-cited |
| 72 | Initialize + capability negotiation | PASS (static) | `crates/hermes-acp` merged (#145); renegotiation pinned (#162, task 121) |
| 73 | Session new/load | PASS (static) | server core merged (#145); missing-id behavior pinned (#162, task 122) |
| 74 | Prompt submit + streamed updates | PASS (static) | streaming merged (#145); close-then-prompt refusal pinned (#162, task 123) |
| 75 | Tool-call notifications | PASS (static) | ordering pinned in wire order (#162, task 124) |
| 76 | Permission request + denial defaults | PASS (static) | timeout-deny pinned (#162, task 125) |
| 77 | Cancel + session close | PASS (static) | cancel/disconnect pinned (#162, tasks 127–128) |
| 78 | IDE-style client fixture test | PASS (static, fixture half) | acp-fixture-tests.md — fixtures/acp/ide-client-session.json golden exchange; execution deferred (§0.1) |
| 79 | Permission-denied test | PASS (static, fixture half) | same — fixtures/acp/permission-denied.json round trip |
| 80 | ACP evidence with a real session | BLOCKED | runtime exists (#145) but no live ACP client session run; needs an enabled runner |

## H8 — Security and performance (tasks 81–90)

| Task | Surface | Verdict | Evidence |
|---|---|---|---|
| 81 | Gateway log secret-leakage audit | PASS (static) | h8-gateway-log-audit.md — CLEAN; H5-server follow-up named |
| 82 | Cron log + run-history leakage audit | PASS (static) | h8-cron-log-audit.md — CLEAN; one accepted upstream finding |
| 83 | ACP log prompt/credential audit | PASS (static) | h8-acp-log-audit.md — CLEAN for credentials; one accepted finding |
| 84 | Max-frame/max-payload tests per server | BLOCKED | no H5 server to test; execution disabled |
| 85 | Auth failure + replay tests | BLOCKED | same |
| 86 | Gateway startup/first-event latency | BLOCKED | no runtime to measure |
| 87 | Cron scheduling jitter | BLOCKED | no `hermes-cron` runtime crate |
| 88 | ACP session-open latency | BLOCKED | no `hermes-acp` crate |
| 89 | Resource cleanup tests | BLOCKED | no server runtimes |
| 90 | Performance numbers with machine + date | BLOCKED | depends on 86–89 |

## H9 — Release evidence (tasks 91–100)

| Task | Surface | Verdict | Evidence |
|---|---|---|---|
| 91 | One command runs every Hermes gate | PASS | verification/run_gates.sh (main, via PR #82) — written, not executed (§0.1) |
| 92 | Pass/blocked/fail matrix per surface | PASS (this file) | verification/status-matrix.md |
| 93 | Known gaps recorded | PASS | verification/known-gaps.md (this commit) |
| 94 | Compatibility notes for clients/adapters | PASS | verification/compatibility-notes.md (main, via PR #82) |
| 95 | Changelog entry per shipped surface | PASS (static, drafts) | verification/changelog-drafts.md (main, via PR #116) — drafts per shipped Hermes surface; final entries follow releases |
| 96 | Release checklist gateway/cron/ACP | PASS | verification/release-checklist.md (main, via PR #82) — written, not executed |
| 97 | Clean-clone oracle reproduction verified | PASS | re-run on clean clone + workspace, recorded in `verification/h9-gates-rerun.md` (#140) |
| 98 | Fixture scans on clean checkout | PASS | re-run recorded in `verification/h9-gates-rerun.md` (#140) |
| 99 | No-mock + secret audit of owned paths | PASS (static) | verification/h9-audit.md — CLEAN for owned paths; full-repo sweep named as limit |
| 100 | Re-run fmt/clippy/tests, record output | PASS | re-run output recorded in `verification/h9-gates-rerun.md` (#140) |

## Cross-surface rollup

| Package | PASS | BLOCKED | FAIL |
|---|---|---|---|
| H0 oracle harness | 10 | 0 | 0 |
| H1 fixtures/redaction | 10 | 0 | 0 |
| H2 rust-vs-oracle | 10 | 0 | 0 |
| H3 live evidence | 3 (38–40) | 7 (31–37) | 0 |
| H4 gateway contract | 10 (41–50) | 0 | 0 |
| H5 gateway server | 6 (51–56) | 4 (57–60) | 0 |
| H6 cron | 9 (61–68, 70) | 1 (69) | 0 |
| H7 ACP | 9 (71–79) | 1 (80) | 0 |
| H8 security/perf | 3 (81–83) | 7 (84–90) | 0 |
| H9 release evidence | 10 (91–100) | 0 | 0 |
| Total | 80 | 20 | 0 |

Totals count tasks 1–100 by the verdicts above: 80 PASS / 20 BLOCKED /
0 FAIL. Every BLOCKED row names its blocker; no FAIL is invented and no
blocked task is recorded as passed.
