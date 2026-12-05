# H9 status matrix — pass/blocked/fail per surface (task 92)

Date: 2026-12-05. Commit: origin/main `b6125d5` (Merge PR #98). Lane:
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

Open PRs referenced: #66 (Rowan R1 offline commands), #74 (Lapis LA1
config-backed provider selection), #99 (Hermes H7 ACP fixture tests, tasks
78/79 fixture half). PR-file verdicts describe branch content only — those
paths are not committed to main ("on open PR #N").

## Sources

- `verification/h0-h1.md` (H0/H1), `verification/h2.md` (H2),
  `verification/live-rerun-checklist.md` (H3, merged via task-40 commit),
  `verification/acp-contract.md` (H7, merged via task-71 commit),
  `verification/h8-gateway-log-audit.md`, `verification/h8-cron-log-audit.md`,
  `verification/h8-acp-log-audit.md` (H8, merged via PR #84/#95 train),
  `verification/h9-audit.md` (H9, merged via PR #95),
  `verification/release-checklist.md`, `verification/compatibility-notes.md`,
  `verification/run_gates.sh` (H9, merged via PR #82).
- Checkbox state: `git show b6125d5:agents/hermes.md` — 100 checkboxes, 39
  checked (1–30, 40, 71, 81, 82, 83, 91, 94, 96, 99).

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

| Task | Surface | Verdict | Evidence |
|---|---|---|---|
| 41–50 | Handshake/session/prompt/approval/error contract, fixtures, protocol doc | BLOCKED | No gateway-contract evidence file on main; `crates/hermes-gateway` carries parity-ported modules but no H4 contract evidence; agent execution disabled |

## H5 — Gateway server (tasks 51–60)

| Task | Surface | Verdict | Evidence |
|---|---|---|---|
| 51–60 | Listener, sessions, streaming, reconnect tests | BLOCKED | h8-gateway-log-audit.md: crate has parity modules but "no H4/H5 server with request logging yet"; production Rust deferred by M1 lane rules |

## H6 — Cron (tasks 61–70)

| Task | Surface | Verdict | Evidence |
|---|---|---|---|
| 61–70 | Cron schema, scheduler, tests, evidence | BLOCKED | h9-audit.md: `crates/hermes-cron` NOT PRESENT on main; h8-cron-log-audit.md freezes upstream reference only |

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
| 78 | IDE-style client fixture test | BLOCKED (partial on open PR #99) | PR #99: fixture + test script written, execution deferred (§0.1); Rust-side half needs `crates/hermes-acp` |
| 79 | Permission-denied test | BLOCKED (partial on open PR #99) | same |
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
| 87 | Cron scheduling jitter | BLOCKED | no `hermes-cron` crate |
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
| 95 | Changelog entry per shipped surface | BLOCKED | no shipped surface yet (no cron/ACP crate, no H5 server); entries follow real merges |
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
| H4 gateway contract | 0 | 10 (41–50) | 0 |
| H5 gateway server | 0 | 10 (51–60) | 0 |
| H6 cron | 0 | 10 (61–70) | 0 |
| H7 ACP | 1 (71) | 9 (72–80) | 0 |
| H8 security/perf | 3 (81–83) | 7 (84–90) | 0 |
| H9 release evidence | 6 (91–94, 96, 99) | 4 (95, 97, 98, 100) | 0 |
| Total | 42 | 58 | 0 |

Totals count tasks 1–100 by the verdicts above; 92/93 count as PASS once
this PR merges (H9 row shows them as PASS with this commit as the evidence).
Every BLOCKED row names its blocker; no FAIL is invented
and no blocked task is recorded as passed.
