# Known gaps — Hermes lane (task 93)

Date: 2026-12-05. Lane: Hermes (verification only). Commit context:
`main` at `476bb35` plus this PR. Rule: a gap is recorded as a gap; no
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
| 1 | No cron runtime crate (`crates/hermes-cron` absent) | 69, 87 | Contract frozen, no runtime to fire or measure | Hermes cron-runtime work (this lane's own merge); execution enabled for the firing run |
| 2 | `crates/hermes-acp` does not exist on `main` | 72–77, 80 | No ACP crate | Hermes lane ACP-crate work (this lane's own merge) |
| 3 | No H5 gateway server (listener, sessions, streaming, reconnect) | 51–60, 84–86, 89, 90 | No server in `crates/hermes-gateway`; contract is frozen but untested at runtime | Hermes lane server work (this lane's own merge) |
| 4 | Live evidence runs (one-shot, permission flows, sessions, latency, fixtures, real ACP session) | 31–38, 80, 88 | No one-shot/permission server flow; no session write path; no latency targets | Hermes server work + H7/H8 latency targets; see `verification/live-rerun-checklist.md` |
| 5 | No performance measurements | 86–90 | No server runtime to measure; agent execution disabled (RULES §0.1) | Hermes lane + Hermes perf targets |
| 6 | `verification/live-evidence` / `verification/latency` absent | 31–38 | No runtime to produce them | Hermes H3 lane work |
| 7 | Tasks #97/#98/#100 blocked | 97, 98, 100 | Agent execution disabled (RULES §0.1) | Hermes lane / Hermes release-verification crate |
| 8 | H1/H2 fixture TODOs (no `input_schema`/`tool_results` in H1; H2 json/latency fixture TODOs) | H1 fixture, H2 fixture gaps | Same | Hermes lane fixture work |
| 9 | ACP runtime halves of tasks 78–79 | 78, 79 (runtime half) | Fixture halves committed; `crates/hermes-acp` absent so nothing executes them | Gap 2 (ACP crate) |
| 10 | Final release entries for H9 task 95 | 95 (final form) | Drafts committed; no shipped surface released yet | First Hermes surface release |

## Gaps in detail

1. **No cron runtime.** The cron contract is frozen
   (`verification/cron-contract.md`, 9 fixtures) but no crate executes
   it: task 69 (a real local job firing on a short schedule) and jitter
   task 87 stay blocked until a runtime exists and an enabled agent runs it.
2. **No ACP crate.** `crates/hermes-acp` does not exist on `main`
   (h9-audit.md). Tasks 72–77 and 80 blocked; unblocked by the Hermes
   ACP-crate merge.
3. **No gateway server.** `crates/hermes-gateway` on `main` carries
   parity modules and a frozen contract but no H5 server; tasks 51–60 and
   the server-side H8 tasks (84–86, 89, 90) blocked until this lane merges
   its own server work.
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
   the status matrix; the executing halves wait on gap 2. The fixture
   files are the whole claim — no runtime implied.
10. **Final release entries.** Task 95 reads PASS (static, drafts);
    final per-release entries follow the first shipped Hermes surface.
