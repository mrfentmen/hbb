# Known gaps — Hermes lane (task 93)

Date: 2026-12-05. Lane: Hermes (verification only). Commit context:
`main` at `b6125d5` plus this PR. Rule: a gap is recorded as a gap; no
partial work is presented as done, and no blocked task is counted as passed
(RULES §0.1, h9-audit.md).

## Gap index

| # | Gap | Tasks affected | Blocker | Unblocked by |
|---|---|---|---|---|
| 1 | `crates/hermes-cron` does not exist on `main` | 61–70, 87 | No cron crate | Hermes lane cron-crate work (this lane's own merge) |
| 2 | `crates/hermes-acp` does not exist on `main` | 72–77, 79, 80 | No ACP crate | Hermes lane ACP-crate work (this lane's own merge) |
| 3 | Cron implementation work | 61–70 | No cron crate (gap 1) | Hermes lane, cron crate merge |
| 4 | ACP implementation work | 72–77, 79, 80 | No ACP crate (gap 2) | Hermes lane, ACP crate merge |
| 5 | Gateway server implementation (H4/H5 server) | 41–50, 51–60 | No H5 server in `crates/hermes-gateway`; H4 contract evidence also absent | Hermes lane, server + contract work (this lane's own merge) |
| 6 | Live evidence runs (one-shot, permission flows, sessions, latency, fixtures, real ACP session) | 31–38, 79, 80, 88, 89 | No one-shot/permission server flow in `crates/hermes-gateway`; no session write path; no latency targets to measure | Hermes server work + Hermes H7/H8 latency targets; see `verification/live-rerun-checklist.md` for the post-implementation flow |
| 7 | No performance measurements | 86–90, 86 | No server runtime to measure; agent execution disabled (RULES §0.1) | Hermes lane + Hermes perf targets |
| 8 | `verification/live-evidence` / `verification/latency` absent | 31–38 | No runtime to produce them | Hermes H3 lane work |
| 9 | Tasks #97/#98/#100 blocked | 97, 98, 100 | Agent execution disabled (RULES §0.1) | Hermes lane / Hermes release-verification crate |
| 10 | H1/H2 fixture TODOs (no `input_schema`/`tool_results` in H1; H2 json/latency fixture TODOs) | H1 fixture, H2 fixture gaps | Same | Hermes lane |

## Gaps in detail

1. **No cron crate.** `crates/hermes-cron` does not exist on `main`
   (h9-audit.md: "not present"). Tasks 61–70 and jitter task 87 are blocked
   until this lane merges its own cron-crate work; no workaround.
2. **No ACP crate.** `crates/hermes-acp` does not exist on `main`
   (h9-audit.md). Tasks 72–77, 79, 80 blocked; unblocked by the Hermes
   ACP-crate merge.
3. **No cron implementation.** Tasks 61–70 blocked on gap 1; no partial
   cron work is presented as done.
4. **No ACP implementation.** Tasks 72–77, 79, 80 blocked on gap 2; no
   partial ACP work is presented as done.
5. **No gateway server.** `crates/hermes-gateway` on `main` carries
   permission-verification support only (h8-gateway-log-audit.md: "no H5
   server with request logging yet"); tasks 41–50 and 51–60 blocked until
   this lane merges its own server and contract work.
6. **No live evidence.** Tasks 31–38, 79, 80, 88, 89 blocked on
   implementation + runtime + latency targets; `live-evidence.md` and
   `latency.md` are documented as absent. The Hermes lane records the
   unblocked flow in `verification/live-rerun-checklist.md` (rule sourced
   from the PR #88 checklist); nothing counted as evidence from a session
   that has not run.
7. **No performance measurements.** Tasks 86–90 blocked on the runtime
   gap; no numbers invented (h9-audit.md, release-checklist.md).
8. **No H1/H2 fixture TODOs.** H1 fixture lacks `input_schema` and
   `tool_results`; H2 json/latency fixture TODOs are open; Hermes lane to
   resolve with its next fixture work.
9. **Tasks #97/#98/#100.** Clean-clone reproduction, fixture scan, and
   fmt/clippy/test re-run blocked on agent execution (RULES §0.1); no gate
   is recorded as run.
10. **H4 contract evidence.** Tasks 41–50 blocked on the server/server-work
    gap; no partial H4 work is presented as done.
