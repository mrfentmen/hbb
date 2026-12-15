# Known gaps — Hermes lane (task 93)

Date: 2026-12-06. Lane: Hermes (verification only). Commit context:
`main` at `5ec601e`. The gap index below was refreshed after #138/#145/#152/
#160/#162/#164 merged: the missing-crate gaps are closed; the live-evidence
and measurement gaps remain. Rule: a gap is recorded as a gap; no
partial work is presented as done, and no blocked task is counted as passed
(RULES §0.1, h9-audit.md).

Closed since the pre-#105 edition: H4 contract evidence
(`verification/gateway-contract.md` + 8 fixtures, PR #107), H6 contract
evidence (`verification/cron-contract.md` + 9 fixtures, PR #105), ACP
fixture halves (`verification/acp-fixture-tests.md` + 2 fixtures, PR #99),
and H9 changelog drafts (`verification/changelog-drafts.md`, PR #116).

## Gap index

| # | Gap | Tasks affected | Blocker | Unblocked by |
|---|---|---|---|---|
| 1 | Cron runtime merged (#138, #152) but no firing record | 69, 87 | Scheduling core on `main`; task 69 needs an enabled run, 87 needs measured jitter | CI/Buffy run of a real job; agent execution stays banned (§0.1) |
| 2 | ACP server merged (#145, #162); no real-session evidence | 80 | 72–77 implemented and tested; task 80 needs a live ACP client | CI/Buffy live client run |
| 3 | Gateway server core merged (#160); live/perf gates open | 51–60 (live halves), 84–86, 89, 90 | Listener, sessions, streaming, replay, auth on `main`; latency/reconnect/governor evidence missing | CI/Buffy live run against the merged server |
| 4 | Live evidence runs (one-shot, permission flows, sessions, latency, fixtures, real ACP session) | 31–38, 80, 88 | No one-shot/permission server flow; no session write path; no latency targets | Hermes server work + H7/H8 latency targets; see `verification/live-rerun-checklist.md` |
| 5 | No performance measurements | 86–90 | No server runtime to measure; agent execution disabled (RULES §0.1) | Hermes lane + Hermes perf targets |
| 6 | `verification/live-evidence` / `verification/latency` absent | 31–38 | No runtime to produce them | Hermes H3 lane work |
| 7 | Tasks #97/#98/#100 blocked | 97, 98, 100 | Agent execution disabled (RULES §0.1) | Hermes lane / Hermes release-verification crate |
| 8 | H1/H2 fixture TODOs (no `input_schema`/`tool_results` in H1; H2 json/latency fixture TODOs) | H1 fixture, H2 fixture gaps | Same | Hermes lane fixture work |
| 9 | ACP runtime halves of tasks 78–79 | 78, 79 (runtime half) | Fixture halves committed; ACP server is on main (#145/#162), but no live ACP client session exercises the runtime halves | Gap 2 (live ACP session) |
| 10 | Final release entries for H9 task 95 | 95 (final form) | Drafts committed; no shipped surface released yet | First Hermes surface release |

## Gaps in detail

1. **Cron runtime exists, firing evidence does not.** The contract is
   frozen (`verification/cron-contract.md`, 9 fixtures) and `hermes-cron`
   now carries the scheduling core (#138) plus hardening (#152). Task 69 (a
   real local job firing on a short schedule) and jitter task 87 still need
   an enabled run; §0.1 keeps agents out of it.
2. **ACP server exists, real-session evidence does not.** `hermes-acp`
   implements initialize, sessions, prompt streaming, permissions, and cancel
   (#145), with hardening and fixtures (#162). Tasks 72–77 have code and
   tests; task 80 (a live ACP client session) stays blocked.
3. **Gateway server exists, live/perf gates do not.** `hermes-gateway` now
   carries the server core incl. TCP, bearer auth, replay (#160). The
   server-side H8 tasks (84–86, 89, 90) still need live runs and latency
   targets; no reconnect or frame-limit measurement is recorded.
4. **No live evidence.** Tasks 31–38, 80, 88 blocked on implementation +
   runtime + latency targets; `live-evidence.md` and `latency.md` remain
   absent. Nothing is counted as evidence from a session that has not run.
5. **No performance measurements.** Tasks 86–90 blocked on the runtime
   gap; no numbers invented (h9-audit.md, release-checklist.md).
6. **No live-evidence/latency dirs.** Hermes H3 lane work to produce them
   once a runtime exists.
7. **Tasks #97/#98/#100.** Clean-clone reproduction, fixture scan, and
   fmt/clippy/test re-run blocked on agent execution (RULES §0.1); no gate
   is recorded as run.
8. **H1/H2 fixture TODOs.** H1 fixture lacks `input_schema` and
   `tool_results`; H2 json/latency fixture TODOs are open; Hermes lane to
   resolve with its next fixture work.
9. **ACP runtime halves.** Tasks 78–79 read PASS (static, fixture half) in
   the status matrix; the executing halves wait on gap 2. The ACP server is
   on main (#145/#162); the fixture files are the whole claim — no live
   session is implied.
10. **Final release entries.** Task 95 reads PASS (static, drafts);
    final per-release entries follow the first shipped Hermes surface.
