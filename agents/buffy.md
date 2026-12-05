# Buffy — 30 tasks

Owner: Buffy. Branch prefix: `agent/buffy/`.
Read [`RULES.md`](../RULES.md), [`ASSIGNMENTS.md`](ASSIGNMENTS.md), [`SPEC.md`](../SPEC.md),
and [`research/option-b/week-one.md`](../research/option-b/week-one.md) first.

Owned paths: root manifests, `SPEC.md`, `PLAN.md`, `TODO.md`, `RULES.md`,
`FILEMAP.md`, `AGENTS.md`, `agents/**`, `verification/**`, `research/**`,
`upstream/**`, `tools/**`, `.github/**`.

No provider, prompt, loop, tool, or CLI implementation code. Buffy owns the
base, contracts, merge train, and evidence.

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

Acceptance: M0 evidence is reproducible from a clean clone; M1 lanes are unblocked.
