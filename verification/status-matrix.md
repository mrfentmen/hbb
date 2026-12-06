# H9 status matrix — pass/blocked/fail per surface (task 92)

Date: 2026-12-06. Commit: origin/main `5ec601e` (B12 drift tests, #108). Lane:
Hermes (verification only). No gate command was executed by the authoring
agent (RULES §0.1); verdicts are sourced from committed evidence on main,
the `agents/hermes.md` checkbox state on the same commit, and open pull
requests. FAIL: none known — no committed evidence shows a task failed; a
blocked task stays BLOCKED until its blocker clears.

Verdict vocabulary:

- PASS — evidence committed on main, or on an open PR with every deferred
  command honestly marked not-run.
- BLOCKED — named blocker: no runtime crate, agent execution disabled, or
  no provisioned credentials.
- FAIL — none known.

Open PRs referenced (2026-12-06 tenth wave, 22 open, `origin/main`
`5ec601e`; merges since `383ed62`: #171, #180, #181, #183, #184, #193–
#200, #208, #217, #219–#222, #108): #227 (Buffy B10 docs + CI loopback
guard) was CLEAN at `2dea581` with repo gates and both rust jobs green before
the guard commit; it is flagged for the maintainer. The other 21 are 18 DIRTY and 3 UNSTABLE (#137, #142, #207):
#69/#71/#73/#75/#102/#103 (superseded Codex), #137 (re-cut), #141/#142/
#151/#166/#168/#169/#178 (Vibe-2 edges), #206/#207/#209 (Vibe-2 wave two),
#136 (re-cut), #163 (O2), #226 (O1), #74 (Lapis, cut lane). Exact blockers:
Clippy on #136/#168; Format on #137/#141/#142/#151/#166/#169/#178/#206/
#207/#74; conflicts only on #69/#71/#73/#75/#102/#103/#163/#209; #226 adds
a pending macOS job. Main `5ec601e` had the known wire flake: run 47688519436
failed macOS `Tests` at `wire.rs:67`, then the failed job reran green on the
same head. Diagnosis and controlled reproduction in `verification/wire-flake.md`: under a
forced proxy, three wire tests failed 3/3 without loopback `NO_PROXY` and
passed 3/3 with it; no product code changed. No
integrator merge is due until a head is CLEAN. #108 (B12 drift) merged at `5ec601e` with repo gates, rust macOS,
and rust Ubuntu all green; Buffy #185 (roster snapshot) was closed as
superseded after its old head went red. H3 tasks 31–37 stay BLOCKED (§0.1);
no open PR carries new live-run evidence. Full per-PR triage:
`verification/merge-log.md` (Vibe-2 merge desk, 2026-12-06, waves one
to ten).

## Status update — 2026-12-06

This table is the 2026-12-05 snapshot. Since it was written, the following
merged on `main` and supersede the "absent/blocked" basis of those rows:

- `#138` cron scheduling core, `#152` cron hardening (H6, H11)
- `#145` ACP server core, `#162` ACP hardening (H7 72–79, H12)
- `#160` gateway server core: listener, sessions, streaming, replay, auth
  (H5 51–59 partial)
- `#164` real provider turn-handler seam (gateway/ACP turn binding)

Rows below that say "crate absent" or "no server" describe the snapshot, not
today's tree. Their **live/perf halves stay BLOCKED**: no real ACP client
session (80), no gateway latency/reconnect measurement (84–86, 89–90), no
cron firing record (69), no live provider turn (31–38). `known-gaps.md`
carries the current gap text; `execution-provenance-audit.md` records which
executed-gate claims name no executor.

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
- Checkbox state: `agents/hermes.md` on `5ec601e` — 700 boxes, 124 checked
  (measured 2026-12-06; H9 covers tasks 1–100, whose verdicts are below).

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
| 38 | week-one.md pass/blocked/fail published | BLOCKED | same — publishes only after 31–37 |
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
| 51–60 | Listener, sessions, streaming, reconnect tests | BLOCKED | h8-gateway-log-audit.md: crate has parity modules but "no H5 server with request logging yet"; production Rust deferred by M1 lane rules |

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
| 72 | Initialize + capability negotiation | BLOCKED | acp-contract.md — `crates/hermes-acp` absent on main; production Rust not in M1 lane rules |
| 73 | Session new/load | BLOCKED | same |
| 74 | Prompt submit + streamed updates | BLOCKED | same |
| 75 | Tool-call notifications | BLOCKED | same |
| 76 | Permission request + denial defaults | BLOCKED | same |
| 77 | Cancel + session close | BLOCKED | same |
| 78 | IDE-style client fixture test | PASS (static, fixture half) | acp-fixture-tests.md — fixtures/acp/ide-client-session.json golden exchange; execution deferred (§0.1) |
| 79 | Permission-denied test | PASS (static, fixture half) | same — fixtures/acp/permission-denied.json round trip |
| 80 | ACP evidence with a real session | BLOCKED | acp-contract.md — needs the H7 runtime plus a live ACP client |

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
| 97 | Clean-clone oracle reproduction verified | BLOCKED | agent execution disabled (RULES §0.1); h9-audit.md records gates not run |
| 98 | Fixture scans on clean checkout | BLOCKED | same |
| 99 | No-mock + secret audit of owned paths | PASS (static) | verification/h9-audit.md — CLEAN for owned paths; full-repo sweep named as limit |
| 100 | Re-run fmt/clippy/tests, record output | BLOCKED | agent execution disabled |

## Cross-surface rollup

| Package | PASS | BLOCKED | FAIL |
|---|---|---|---|
| H0 oracle harness | 10 | 0 | 0 |
| H1 fixtures/redaction | 10 | 0 | 0 |
| H2 rust-vs-oracle | 10 | 0 | 0 |
| H3 live evidence | 2 (39, 40) | 8 (31–38) | 0 |
| H4 gateway contract | 10 (41–50) | 0 | 0 |
| H5 gateway server | 0 | 10 (51–60) | 0 |
| H6 cron | 9 (61–68, 70) | 1 (69) | 0 |
| H7 ACP | 3 (71, 78, 79) | 7 (72–77, 80) | 0 |
| H8 security/perf | 3 (81–83) | 7 (84–90) | 0 |
| H9 release evidence | 7 (91–96, 99) | 3 (97, 98, 100) | 0 |
| Total | 64 | 36 | 0 |

Totals count tasks 1–100 by the verdicts above (64 PASS / 36 BLOCKED / 0
FAIL). Task 39 is PASS-as-rule but its checkbox remains open. The lane file
now carries 124 checked of 700 boxes across H0–H69, so this 100-task rollup
does not describe the whole lane. Every BLOCKED row names its blocker; no
FAIL is invented and no blocked task is recorded as passed.
