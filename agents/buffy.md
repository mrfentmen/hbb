# Buffy — 70 tasks

Owner: Buffy. Branch prefix: `agent/buffy/`.
Read [`RULES.md`](../RULES.md), [`ASSIGNMENTS.md`](ASSIGNMENTS.md), [`SPEC.md`](../SPEC.md),
and [`research/option-b/week-one.md`](../research/option-b/week-one.md) first.

Owned paths: root manifests, `SPEC.md`, `PLAN.md`, `TODO.md`, `RULES.md`,
`FILEMAP.md`, `AGENTS.md`, `agents/**`, `verification/**`, `research/**`,
`upstream/**`, `tools/**`, `.github/**`.

No provider, prompt, loop, tool, or CLI implementation code. Buffy owns the
base, contracts, merge train, and evidence.

> **Execution disabled:** Do not run `cargo`, tests, scripts, binaries, package
> managers, or project code (RULES §0.1). Write code/docs and open a PR; CI runs
> verification. Any task step that says “run” is deferred.

## B0 — Base and retarget (1–6)

Branch: `agent/buffy/b0-base-retarget`

- [x] 1. Import the parity base at a pinned commit; keep MIT, NOTICE, and provenance.
- [x] 2. Write `upstream/PINNED` with the base commit and upstream `a6d60ed`.
- [x] 3. Regenerate `tools/inventory.json` against the pinned upstream tree.
- [x] 4. Diff the module list and line counts against the old `5d59366` pin.
- [x] 5. Demote drifted rows to `partial` with a retarget note; regenerate the ledger.
- [x] 6. Re-run the upstream oracle for kept-done rows and record pass/fail.

Acceptance: base builds; ledger regenerates; every reopened row has a reason.

## B1 — Contracts (7–12)

Branch: `agent/buffy/b1-contracts`

- [x] 7. Freeze the config/profile contract: `HermesHome`, `Profile`, `Config`.
- [x] 8. Freeze the state/session contract: open modes, list/get/create/append.
- [x] 9. Freeze the provider contract: request, stream event, typed error.
- [x] 10. Freeze the prompt contract: `PromptInput`, slots, file discovery.
- [x] 11. Freeze tool, approval, and event contracts.
- [x] 12. Add compile-time contract tests that fail if a signature drifts. Unblocked: all eight interfaces now exist as real types; `crates/hermes-contracts/tests/contract_drift.rs` pins them (PR `agent/buffy/b1-contract-tests`).

Acceptance: all eight interfaces compile; no lane invents a parallel type.

## B2 — CI and guardrails (13–18)

Branch: `agent/buffy/b2-ci`

- [x] 13. Add `rust-toolchain.toml` pinned to the base's supported compiler.
- [x] 14. Add macOS and Linux CI for fmt, clippy `-D warnings`, and tests. All four gates pass; clippy is clean.
- [x] 15. Add a secret scan that fails on keys, tokens, and `.env` content.
- [x] 16. Add a no-mock scan for `todo!()`, `unimplemented!()`, and fake success.
- [x] 17. Add a docs gate for broken relative links and task counts.
- [x] 18. Add a PR template requiring package ID, task IDs, commands, results, gaps.

Acceptance: a clean PR runs every gate; a failing gate blocks merge.

## B3 — Merge train (19–24)

Branch: `agent/buffy/b3-merge-train` (coordination only)

- [x] 19. Publish the merge order: contracts, config/state, provider, prompt, loop, tools, CLI.
- [x] 20. Audit every branch name against `agent/<name>/<package>-<slug>`.
- [x] 21. Reject PRs that touch another lane's paths. Audited #11–#21; #21 rejected, O1 `lib.rs` edits blocked pending O2 coordination.
- [x] 22. Reject PRs with unverified acceptance claims or missing evidence. All pre-import PRs blocked pending rebase and workspace evidence.
- [x] 23. Record each merge and gate result in `verification/merge-log.md`.
- [x] 24. Keep `TODO.md` at one owner per open task and update counts after merge.

Acceptance: no two open PRs own the same path; main stays green.

## B4 — M0/M1 integration and release (25–30)

Branch: `agent/buffy/b4-m0-m1`

- [x] 25. Run the M0 checklist: base, retarget, contracts, CI, ledger. All M0 exit criteria pass; B1-12 compile tests are tracked separately as post-M0 hardening.
- [x] 26. Publish the starting parity percentage with pin, date, and scope.
- [x] 27. Write the M0 checkpoint in `HANDOFF.md`.
- [x] 28. Open the M1 kickoff issue with lane dependencies and blocked items. Issue #23; `agents/M1-KICKOFF.md` links it.
- [x] 29. Decide the retarget cadence: fixed pin per milestone or every release. Fixed pin per milestone; `a6d60ed` is the M1 pin.
- [x] 30. Publish `verification/m0.md` with exact commands and raw results.

## B5 — Execution policy (31–35)

- [x] 31. Add RULES §0.1: agents must not execute project code.
- [x] 32. Update every start prompt with re-read and no-execution instructions.
- [x] 33. Update `AGENTS.md` with the same entry contract.
- [x] 34. Add the execution-disabled note to every lane task file.
- [x] 35. Add a “not run (agent execution disabled)” PR-body field.

## B6 — Ledger and module audit (36–40)

- [x] 36. Document the `utils` alias-to-package mapping.
- [x] 37. Keep `utils.files` and `utils.git` evidence linked from the ledger.
- [x] 38. Queue `utils.path_safety`, `env`, `text`, `spill_safety`, and `url_safety`.
- [x] 39. Keep README ledger counts in sync with regenerated output.
- [x] 40. Add changelog entries for each promoted module.

## B7 — Merge queue (41–45)

- [x] 41. Write the one-PR-at-a-time merge queue policy.
- [x] 42. Audit open PRs against the current `main`.
- [x] 43. Close superseded PRs with a link to the replacement; none were superseded.
- [x] 44. Define branch cleanup after a merge.
- [x] 45. Define worktree cleanup: remove caches, never unmerged work.

## B8 — Release and verification (46–50)

- [x] 46. Update `TODO.md` task counts to 870.
- [x] 47. Update `TASK-INDEX.md` and lane headers to the new totals.
- [x] 48. Publish cache-cleanup evidence with exact sizes.
- [x] 49. Record the no-execution limitation in verification docs.
- [x] 50. Publish M1 status with pin, date, and ledger percentage.

Acceptance: M0 evidence is reproducible from a clean clone; M1 lanes are
unblocked. B5–B8 are docs/policy tasks; executable checks are CI-only.

## B9 — Merge-train hardening (51–60)

- [x] 51. Merge every green+CLEAN active-lane PR within one session.
- [x] 52. Record each merge in `verification/merge-log.md` the same session.
- [x] 53. Keep `CHANGELOG.md` merge-train entries in merge order.
- [x] 54. Never merge a conflicting, failing, or held lane; record the reason.
- [x] 55. Never merge your own PR; flag it for the maintainer.
- [x] 56. Reconcile lane checkboxes against merged PRs after every wave.
- [x] 57. Publish the completion percentage with checkbox counts and date.
- [x] 58. Assign the next 50-task block to any lane that drops below 25 open tasks. Evaluated 2026-12-05: none below 25, no trigger.
- [x] 59. Keep lane task blocks independent: no cross-lane dependencies.
- [x] 60. Add a static review matrix for all 60 Buffy tasks. See `verification/b9-review.md`.

Acceptance: the merge queue is empty or every open PR has a named reason;
counts reconcile across TASK-INDEX, lane files, and the changelog.

## B10 — Lane support (61–70)

- [x] 61. Assign the next block within one session of a lane dropping below 25 open tasks. Evaluated 2026-12-06: min open lane is Buffy 0 (B10 complete), then Hermes 576; no trigger.
- [x] 62. Keep the docs-gate counts in sync with every expansion. 3570 stated in TASK-INDEX, ASSIGNMENTS, README, CHANGELOG.
- [x] 63. Refresh stale verification docs when the evidence they cite lands. Status-matrix, compatibility notes, h9 audit, week-one, HANDOFF refreshed 2026-12-06.
- [x] 64. Publish the per-wave merge record before starting new lane work. Merge-log waves one–nine.
- [x] 65. Keep the changelog merge-train section in merge order. #132…$#108 in landing order.
- [x] 66. Flag fully-green own PRs for the maintainer within one session. #185 flagged, then closed superseded after going red.
- [x] 67. Record recurring CI flakes with exact failing test and commit. `chat_request_and_response_cross_the_wire` failed at `crates/hermes-providers/tests/wire.rs:67` on five heads 2026-12-06; test file unchanged on every merged head — see `verification/b10-review.md`.
- [x] 68. Never touch another lane's paths; route findings via PR comments. Buffy commits touch base/docs/verification/hermes-contracts only.
- [x] 69. Verify new task blocks target contracts already on `main`. Stated per wave in CHANGELOG and TASK-INDEX dependency order.
- [x] 70. Add a static review matrix for all 70 Buffy tasks. `verification/b10-review.md` (61–70) + `verification/b9-review.md` (1–60).
