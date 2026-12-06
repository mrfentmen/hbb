# Buffy — 2000 tasks

Owner: Buffy. Branch prefix: `agent/buffy/`.
Read [`RULES.md`](../RULES.md), [`ASSIGNMENTS.md`](ASSIGNMENTS.md), [`SPEC.md`](../SPEC.md),
and [`research/option-b/week-one.md`](../research/option-b/week-one.md) first.

Owned paths: root manifests, `SPEC.md`, `PLAN.md`, `TODO.md`, `RULES.md`,
`FILEMAP.md`, `AGENTS.md`, `agents/**`, `verification/**`, `research/**`,
`upstream/**`, `tools/**`, `.github/**`.

Buffy owns the base, contracts, merge train, evidence, and the former Lyra,
Rowan, and Lapis work (foundation, config, state, providers, prompt/context,
CLI). Those 120 boxes are folded in below as B41 (371–490); the three old lane
files are deleted, not kept as separate lanes. Loop/turn/event/approval paths
stay with the W ledger ([`vibe-2.md`](vibe-2.md)); Buffy does not take them
(Codex's 300 seed boxes are superseded there, not duplicated).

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
- [ ] 12. Add compile-time contract tests that fail if a signature drifts. Blocked: config/session/event/approval types do not exist yet; no placeholder types.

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

- [ ] 61. Assign the next block within one session of a lane dropping below 25 open tasks.
- [ ] 62. Keep the docs-gate counts in sync with every expansion.
- [ ] 63. Refresh stale verification docs when the evidence they cite lands.
- [ ] 64. Publish the per-wave merge record before starting new lane work.
- [ ] 65. Keep the changelog merge-train section in merge order.
- [ ] 66. Flag fully-green own PRs for the maintainer within one session.
- [ ] 67. Record recurring CI flakes with exact failing test and commit.
- [ ] 68. Never touch another lane's paths; route findings via PR comments.
- [ ] 69. Verify new task blocks target contracts already on `main`.
- [ ] 70. Add a static review matrix for all 70 Buffy tasks.

## B11 — Auto-merge policy (71–80)

Branch: `agent/buffy/b11-automerge-policy`

- [ ] 71. Publish the auto-merge eligibility rule: green + CLEAN + Buffy-triage note only.
- [ ] 72. Define the auto-merge blocklist: own-PR rule, cut-lane paths, CONFLICTING branches.
- [ ] 73. Define the UNSTABLE retry rule: how many CI re-runs before owner ping.
- [ ] 74. Document the auto-merge order: CLEAN queue first, Hermes evidence before lane code.
- [ ] 75. Add the auto-merge kill-switch procedure (label or config flag).
- [ ] 76. Record the auto-merge actor and permissions in `agents/README.md`.
- [ ] 77. Define post-merge verification: merge-log entry required per auto-merge.
- [ ] 78. Define auto-merge rollback: revert procedure for a red main.
- [ ] 79. Publish auto-merge hours: only merge when CI queue is drained.
- [ ] 80. Add a static review matrix for tasks 71–80.

## B12 — Auto-merge guardrails (81–90)

Branch: `agent/buffy/b12-automerge-guards`

- [ ] 81. Pin the protected-branch ruleset review (required checks list).
- [ ] 82. Audit CODEOWNERS coverage for Buffy-owned coordination paths.
- [ ] 83. Verify the docs gate runs inside auto-merge (counts + links).
- [ ] 84. Verify secret/no-mock scans run inside auto-merge.
- [ ] 85. Add the path-ownership check to the auto-merge precondition list.
- [ ] 86. Define the max-PR-per-hour auto-merge throttle.
- [ ] 87. Define the auto-merge conflict window: rebase required after N main commits.
- [ ] 88. Document what auto-merge must never do: rebase another lane's branch.
- [ ] 89. Add the auto-merge dry-run checklist for the maintainer.
- [ ] 90. Add a static review matrix for tasks 81–90.

## B13 — Merge-log automation support (91–100)

Branch: `agent/buffy/b13-mergelog-auto`

- [ ] 91. Define the merge-log entry template for auto-merges (PR, commit, lane).
- [ ] 92. Backfill merge-log entries for the #152–#177 wave in merge order.
- [ ] 93. Backfill merge-log entries for the O1/O2 wave-3 queue (#170–#184).
- [ ] 94. Backfill merge-log entries for the Hermes evidence queue (#186–#192).
- [ ] 95. Reconcile merge-log merge commits against `git log origin/main`.
- [ ] 96. Archive the stale #11–#21 stack section with a pointer to history.
- [ ] 97. Add the per-week merge summary format to the merge-log.
- [ ] 98. Cross-link merge-log entries to CHANGELOG entries by PR number.
- [ ] 99. Verify every merged PR has a merge-log row (CI-checkable list).
- [ ] 100. Add a static review matrix for tasks 91–100.

## B14 — Changelog upkeep (101–110)

Branch: `agent/buffy/b14-changelog`

- [ ] 101. Verify CHANGELOG wave entries are in merge order through #177.
- [ ] 102. Add the O1/O2 wave-3 changelog entry (pins + decision tables).
- [ ] 103. Add the Hermes evidence-queue changelog entry (#186–#192).
- [ ] 104. Add the auto-merge policy changelog entry.
- [ ] 105. Add the wave-four 10070 changelog entry (already on main, verify).
- [ ] 106. Verify Keep-a-Changelog section order (Added/Changed/Fixed).
- [ ] 107. Link each changelog entry to its merge-log row.
- [ ] 108. Prune duplicate changelog rows from overlapping waves.
- [ ] 109. Verify no changelog entry claims unmerged work as merged.
- [ ] 110. Add a static review matrix for tasks 101–110.

## B15 — Status-matrix upkeep (111–120)

Branch: `agent/buffy/b15-matrix`

- [x] 111. Refresh the H0–H9 rollup counts against the current Hermes checkbox state.
- [x] 112. Record the #186 replay-cap reconcile in the gateway rows.
- [x] 113. Record the #187 ACP evidence in the H7 rows.
- [x] 114. Record the #188 cron evidence in the H6 rows.
- [x] 115. Record the #189 harness hardening in the H0/H2 rows.
- [x] 116. Record the #190 second rollup in the H9 rows.
- [x] 117. Refresh the open-PR paragraph after every merge wave.
- [x] 118. Verify no BLOCKED row is recorded as PASS.
- [x] 119. Verify every verdict cites committed evidence or an open PR.
- [x] 120. Add a static review matrix for tasks 111–120.

## B16 — Known-gaps upkeep (121–130)

Branch: `agent/buffy/b16-gaps`

- [x] 121. Reconcile the gap index against the current status-matrix BLOCKED rows.
- [x] 122. Record the gateway replay-ring deviation status (§316 follow-up).
- [x] 123. Record the cron-runtime gap status after H16 evidence.
- [x] 124. Record the live-ACP-client gap status after H17 evidence.
- [x] 125. Record the live-evidence gap status (H3 31–37 still blocked).
- [x] 126. Close gap rows cleared by merged waves with the clearing PR cited.
- [x] 127. Verify no gap is closed by fixture-only evidence where runtime is required.
- [x] 128. Verify the H1/H2 fixture TODO rows match current fixture state.
- [x] 129. Date-stamp every known-gaps refresh with the main commit.
- [x] 130. Add a static review matrix for tasks 121–130.

## B17 — Docs-gate upkeep (131–140)

Branch: `agent/buffy/b17-docsgate`

- [x] 131. Verify xtask docs-gate count table matches all six lane headers.
- [x] 132. Verify the Buffy 2000 count to the docs-gate table.
- [x] 133. Scan `agents/**` for broken relative links (report only, CI verifies).
- [x] 134. Scan `verification/**` for broken relative links.
- [x] 135. Scan `research/**` for broken relative links.
- [x] 136. Verify lane headers state the correct task count and ranges.
- [x] 137. Verify TASK-INDEX totals equal the sum of lane-file counts.
- [x] 138. Document the docs-gate failure triage (counts vs links).
- [x] 139. Verify the PR template still lists package ID, task IDs, results, gaps.
- [x] 140. Add a static review matrix for tasks 131–140.

## B18 — TASK-INDEX upkeep (141–150)

Branch: `agent/buffy/b18-taskindex`

- [x] 141. Update TASK-INDEX active total to 14500 (Buffy 2000 + 5 × 2500).
- [x] 142. Verify per-lane rows match lane-file headers.
- [x] 143. Verify the archived-lane counts (Lyra 30, Rowan 30, Lapis 60, Codex 300).
- [x] 144. Refresh the next-open-ranges section after every merge wave.
- [x] 145. Record superseded PRs (#69–#75, #102–#103 → #136/#137) in the index notes.
- [x] 146. Verify no task range overlaps another lane's files.
- [x] 147. Verify the dependency-order section matches merged contracts.
- [x] 148. Date-stamp the TASK-INDEX refresh with the main commit.
- [x] 149. Cross-check TASK-INDEX against ASSIGNMENTS ownership map.
- [x] 150. Add a static review matrix for tasks 141–150.

## B19 — Lane-file audits (151–160)

Branch: `agent/buffy/b19-laneaudit`

- [x] 151. Verify O1 numbering is sequential 1..2500 with no gaps.
- [x] 152. Verify O2 numbering is sequential 1..2500 with no gaps.
- [x] 153. Verify Hermes numbering is sequential 1..2500 with no gaps.
- [x] 154. Verify Vibe-1 numbering is sequential 1..2500 with no gaps.
- [x] 155. Verify Vibe-2 numbering is sequential 1..2500 with no gaps.
- [x] 156. Verify Buffy numbering is sequential 1..2000 with no gaps.
- [x] 157. Audit open-PR branches against `agent/<name>/<pkg>-<slug>`.
- [x] 158. Flag any lane file touching another lane's owned paths.
- [x] 159. Verify each lane file carries the execution-disabled note.
- [x] 160. Add a static review matrix for tasks 151–160.

## B20 — PR triage waves (161–170)

Branch: `agent/buffy/b20-triage`

- [ ] 161. Triage the O1 CLEAN queue in lowest-open-first order.
- [ ] 162. Triage the O2 CLEAN queue in lowest-open-first order.
- [ ] 163. Triage the Hermes CLEAN queue in lowest-open-first order.
- [ ] 164. Triage the Vibe-2 CLEAN queue in lowest-open-first order.
- [ ] 165. Record the UNSTABLE queue with failing job per PR (both OS).
- [ ] 166. Record the CONFLICTING queue with rebase-vs-supersede per PR.
- [ ] 167. Verify CLEAN PRs touch only their lane's owned paths.
- [ ] 168. Verify no triaged PR duplicates an already-merged box.
- [ ] 169. Publish the triage list before each auto-merge window.
- [ ] 170. Add a static review matrix for tasks 161–170.

## B21 — Conflict tracking (171–180)

Branch: `agent/buffy/b21-conflicts`

- [ ] 171. Track the Codex #69/#71/#73/#75 supersede state vs Vibe-2 #137.
- [ ] 172. Track the Codex #102/#103 supersede state vs Vibe-2 #136.
- [ ] 173. Track O2 #163 `registry.rs`/`toolsets.rs` conflict until owner rebases.
- [ ] 174. Track Lapis #74 frozen-path status (left open, never merged).
- [ ] 175. Verify Vibe-2 re-cuts do not duplicate Codex boxes already merged.
- [ ] 176. Record the close/supersede rule for the maintainer per conflict.
- [ ] 177. Verify no auto-merge touches a CONFLICTING branch.
- [ ] 178. Re-check conflict status after every main advance.
- [ ] 179. Document the rebase-request comment template for lane owners.
- [ ] 180. Add a static review matrix for tasks 171–180.

## B22 — CI-flake tracking (181–190)

Branch: `agent/buffy/b22-flakes`

- [ ] 181. Record the rust-both-OS failure pattern with dates and PRs.
- [ ] 182. Distinguish systemic workspace breakage from lane-local failures.
- [ ] 183. Record IN_PROGRESS PRs (#191/#192) until their gates resolve.
- [ ] 184. Track re-run outcomes per UNSTABLE PR (pass/fail after retry).
- [ ] 185. Escalate flakes recurring across 3+ PRs to the workspace owner.
- [ ] 186. Verify flake records cite exact job, OS, and main commit.
- [ ] 187. Prune flake rows cleared by green re-runs.
- [ ] 188. Correlate flakes with main commits to find the breaking merge.
- [ ] 189. Publish the weekly flake summary in the merge-log.
- [ ] 190. Add a static review matrix for tasks 181–190.

## B23 — Evidence reconciliation (191–200)

Branch: `agent/buffy/b23-evidence`

- [ ] 191. Reconcile lane checkbox ticks against merged-PR file lists.
- [ ] 192. Verify no box is ticked by an unmerged PR.
- [ ] 193. Verify no merged box stays unticked past one session.
- [ ] 194. Reconcile `agents/hermes.md` ticks against `verification/` evidence.
- [ ] 195. Reconcile O1/O2 ticks against `crates/hermes-tools` tests on main.
- [ ] 196. Reconcile Vibe-2 ticks against loop/turn/event files on main.
- [ ] 197. Flag evidence claims without a committed file path.
- [ ] 198. Verify redaction claims cite the scanner run, not prose.
- [ ] 199. Verify live-evidence claims cite exact commands and outputs.
- [ ] 200. Add a static review matrix for tasks 191–200.

## B24 — TODO upkeep (201–210)

Branch: `agent/buffy/b24-todo`

- [ ] 201. Verify TODO milestone checkboxes match merged-PR reality.
- [ ] 202. Keep one owner per open TODO task; fix double-owned rows.
- [ ] 203. Update TODO counts after every merge wave.
- [ ] 204. Verify CUT sections stay checked-out of the active 100% math.
- [ ] 205. Refresh the TODO header backlog number with the merge-log.
- [ ] 206. Cross-link TODO milestone tasks to lane-file boxes.
- [ ] 207. Verify no TODO task claims a blocked lane as done.
- [ ] 208. Date-stamp the TODO refresh with the main commit.
- [ ] 209. Verify TODO links to SPEC, contracts, and week-one doc resolve.
- [ ] 210. Add a static review matrix for tasks 201–210.

## B25 — Assignment upkeep (211–220)

Branch: `agent/buffy/b25-assignments`

- [x] 211. Verify ASSIGNMENTS ownership map matches TASK-INDEX rows.
- [x] 212. Verify B41 blocks 371–490 are owned by Buffy and no path is frozen.
- [x] 213. Verify Vibe-2 owns no production path; loop/turn/event/approval/dispatch are adopted out.
- [x] 214. Record the maintainer-close rule for Codex/Lapis PRs.
- [x] 215. Refresh next-open-ranges after every merge wave.
- [x] 216. Verify branch-format docs match the audited convention.
- [x] 217. Verify no active task maps to two owners.
- [x] 218. Verify new Buffy blocks list only Buffy-owned paths.
- [x] 219. Date-stamp the ASSIGNMENTS refresh with the main commit.
- [x] 220. Add a static review matrix for tasks 211–220.

## B26 — Start-prompt upkeep (221–230)

Branch: `agent/buffy/b26-prompts`

- [x] 221. Verify every start prompt requires `ponytail` + `caveman` + gateway MCP.
- [x] 222. Verify every start prompt carries the no-execution rule.
- [x] 223. Add the Vibe-2 start prompt if a second Vibe lane stands up.
- [x] 224. Point the Codex prompt at the W ledger; mark `codex.md` superseded.
- [x] 225. Verify prompt branch prefixes match `agent/<lane>/...`.
- [x] 226. Verify prompts forbid pushing `main`.
- [x] 227. Sync prompt task-file pointers with renamed lane files.
- [x] 228. Verify Hermes prompt keeps the verification-only constraint.
- [x] 229. Verify Vibe prompt keeps the no-invented-work constraint.
- [x] 230. Add a static review matrix for tasks 221–230.

## B27 — Rules upkeep (231–240)

Branch: `agent/buffy/b27-rules`

- [x] 231. Verify RULES §0.1 no-execution text is unambiguous.
- [x] 232. Verify the lane-path ownership table matches ASSIGNMENTS.
- [x] 233. Verify the branch-naming rule matches audited practice.
- [x] 234. Verify the merge-queue policy reflects auto-merge reality.
- [x] 235. Add the auto-merge eligibility rule to RULES.
- [x] 236. Add the own-PR-merge prohibition to RULES.
- [x] 237. Verify RULES cache-cleanup rule (no target/, no caches in repo).
- [x] 238. Verify RULES RAM/disk guardrails for local runs.
- [x] 239. Date-stamp each RULES change with reason and PR.
- [x] 240. Add a static review matrix for tasks 231–240.

## B28 — Research upkeep (241–250)

Branch: `agent/buffy/b28-research`

- [x] 241. Verify `research/option-b/week-one.md` interfaces match frozen contracts.
- [x] 242. File new lanes' questions as research notes, not code.
- [x] 243. Update the harness gap-analysis survey with Hermes deltas.
- [x] 244. Record the plugin-compatibility decision pointer (gap thru M4).
- [x] 245. Verify research docs link to evidence, not to unmerged branches.
- [x] 246. Archive superseded research with pointer to replacement.
- [x] 247. Verify retarget notes cite pin `a6d60ed` consistently.
- [x] 248. Record contract-deviation follow-ups from compat notes wave two.
- [x] 249. Date-stamp research refreshes with the main commit.
- [x] 250. Add a static review matrix for tasks 241–250.

## B29 — Upstream-pin upkeep (251–260)

Branch: `agent/buffy/b29-pin`

- [x] 251. Verify `upstream/PINNED` matches the M1 pin `a6d60ed`.
- [x] 252. Verify MIT/NOTICE provenance for the pinned tree.
- [x] 253. Record the retarget-cadence decision (fixed pin per milestone).
- [x] 254. Verify the ledger regeneration steps still match `tools/` scripts.
- [x] 255. Verify inventory counts against the pinned tree (report only).
- [x] 256. Document the next-pin procedure for post-M1.
- [x] 257. Verify no lane imports from outside the pinned tree.
- [x] 258. Verify `.upstream-pin` stays out of the built workspace.
- [x] 259. Date-stamp pin refreshes with commit and CI run.
- [x] 260. Add a static review matrix for tasks 251–260.

## B30 — Tools upkeep (261–270)

Branch: `agent/buffy/b30-tools`

- [ ] 261. Verify `tools/inventory.json` regenerates from the pinned tree.
- [ ] 262. Verify `tools/port_status.json` matches the ledger. Drift: 137 partial in `port_status.json` vs 105 in the ledger; regenerate with `xtask inventory` + `xtask ledger` (deferred, §0.1). See `verification/b30-review.md` G3.
- [x] 263. Verify the conversion ledger counts match README claims.
- [x] 264. Verify `tools/check_docs.py` coverage (counts + links).
- [x] 265. Verify `tools/scan_secrets.sh` patterns cover `.env` and keys.
- [x] 266. Verify `tools/scan_no_mock.sh` patterns cover `todo!`/`unimplemented!`.
- [x] 267. Document the Rust-replacement status per Python/shell tool.
- [x] 268. Verify no tool writes outside its documented output path.
- [x] 269. Verify tool READMEs match actual tool behavior.
- [x] 270. Add a static review matrix for tasks 261–270. `verification/b30-review.md`.

## B31 — Verification upkeep (271–280)

Branch: `agent/buffy/b31-verification`

- [ ] 271. Verify `verification/README.md` indexes every evidence file. Drift: 12 of 49 files indexed. See `verification/b31-review.md` G4.
- [x] 272. Verify fixture PROVENANCE lists sources for all fixtures.
- [x] 273. Verify the oracle README matches the xtask oracle commands.
- [ ] 274. Verify `verification/week-one.md` verdicts match the status matrix. Mismatch: 36/37 read PARTIAL PASS (static) in week-one and BLOCKED in the matrix. See `verification/b31-review.md` G5.
- [ ] 275. Verify redaction audits cover new fixtures each wave.
- [ ] 276. Verify no-mock audits cover new lane code each wave.
- [x] 277. Verify live-rerun checklist stays honest (not-run marked not-run).
- [ ] 278. Archive superseded verification docs with pointers.
- [x] 279. Date-stamp verification refreshes with the main commit.
- [x] 280. Add a static review matrix for tasks 271–280. `verification/b31-review.md`.

## B32 — H-series rollup support (281–290)

Branch: `agent/buffy/b32-hrollup`

- [x] 281. Verify H-wave boxes tick only on merged Hermes PRs.
- [x] 282. Cross-check Hermes checkbox state against `verification/` evidence.
- [x] 283. Record H33 failure-mode matrix merge when #191 lands.
- [x] 284. Record H13 cross-surface merge when #192 lands.
- [x] 285. Verify Hermes tasks stay verification-only (no production Rust).
- [x] 286. Flag any Hermes PR touching production paths for the maintainer.
- [x] 287. Verify Hermes rollup PRs cite deferred deltas honestly.
- [x] 288. Keep the H-wave merge order (probes → matrices → rollups).
- [x] 289. Date-stamp H-rollup ticks with merge commit.
- [x] 290. Add a static review matrix for tasks 281–290. `verification/b32-b35-review.md`.

## B33 — O-series rollup support (291–300)

Branch: `agent/buffy/b33-orollup`

- [x] 291. Verify O1 boxes tick only on merged OpenCode-1 PRs.
- [x] 292. Verify O2 boxes tick only on merged OpenCode-2 PRs.
- [x] 293. Record O26 skill-schema pins when #193 lands (61–63).
- [ ] 294. Record O24 MCP-contract pins when #194 lands (41–43).
- [ ] 295. Verify O1/O2 PRs stay within registry/local-tool owned paths. Violation: `tool.rs`, `validate.rs`, `browser_dialog_tool.rs` are unowned in ASSIGNMENTS. See `verification/b32-b35-review.md` G7.
- [x] 296. Flag any O1/O2 PR touching `agents/` or `verification/` for the maintainer.
- [x] 297. Verify O-wave boxes target contracts already on `main`.
- [x] 298. Keep the O-wave merge order (pins → edges → matrices).
- [x] 299. Date-stamp O-rollup ticks with merge commit.
- [x] 300. Add a static review matrix for tasks 291–300. `verification/b32-b35-review.md`.

## B34 — V/W-series rollup support (301–310)

Branch: `agent/buffy/b34-vwrollup`

- [x] 301. Verify Vibe-1 boxes tick only on merged Vibe PRs.
- [ ] 302. Verify Vibe-2 boxes tick only on merged Vibe-2 PRs.
- [ ] 303. Record W17 provider-failure edges when #195 lands (171–180).
- [ ] 304. Verify Vibe-2 re-cuts supersede (not duplicate) Codex boxes.
- [ ] 305. Verify V/W PRs stay within loop/turn/event/approval/dispatch paths. Violation: #217 wrote `verification/**`. See `verification/b32-b35-review.md` G8.
- [ ] 306. Flag any V/W PR touching provider/prompt paths for the maintainer.
- [ ] 307. Verify V/W boxes target contracts already on `main`.
- [ ] 308. Keep the V/W merge order (events → turns → approval → dispatch).
- [ ] 309. Date-stamp V/W-rollup ticks with merge commit.
- [ ] 310. Add a static review matrix for tasks 301–310.

## B35 — Cut-lane archive upkeep (311–320)

Branch: `agent/buffy/b35-archive`

- [x] 311. Verify `codex.md` stays superseded and Lyra/Rowan/Lapis stay active under Buffy.
- [x] 312. Verify archived counts are zero and the superseded Codex 300 is not counted twice.
- [ ] 313. Record maintainer closes of Codex PRs when superseded.
- [ ] 314. Record the Lapis #74 frozen-path decision each triage.
- [ ] 315. Verify no two lanes own the same path after adoption. Partial: unique rows, but three `hermes-tools` files unowned and a non-Buffy `verification/**` write. See G7/G8.
- [ ] 316. Verify `crates/hermes-config` PRs are Buffy-owned (adopted Lyra path).
- [ ] 317. Verify `crates/hermes-cli` PRs are Buffy-owned (adopted Rowan path).
- [ ] 318. Verify no active PR touches prompt/context files (Lapis-frozen).
- [ ] 319. Document the reactivation procedure if a cut lane returns.
- [x] 320. Add a static review matrix for tasks 311–320. `verification/b32-b35-review.md`.

## B36 — Percentage reporting (321–330)

Branch: `agent/buffy/b36-percent`

- [x] 321. Publish checkbox counts per lane with date and main commit.
- [x] 322. Publish the active-backlog percent (done ÷ 14500).
- [x] 323. Explain denominator moves when expansions land.
- [x] 324. Keep the milestone-view percent separate from the active percent.
- [x] 325. Verify percent claims cite exact counts, not estimates.
- [x] 326. Record the percent after every merge wave.
- [x] 327. Verify per-lane open counts (25-task trigger check).
- [x] 328. Publish the CLEAN-queue merge upside (boxes unlocked per PR).
- [x] 329. Date-stamp every percent report.
- [x] 330. Add a static review matrix for tasks 321–330. `verification/b36-b40-review.md`.

## B37 — Blocker adjudication (331–340)

Branch: `agent/buffy/b37-blockers`

- [x] 331. Rule on O1 subsystem-build blockers (recording/index/cache/journal).
- [x] 332. Rule on contract-feature blockers (move op, search filters, fallbacks).
- [x] 333. Route oracle-needs questions to Hermes with upstream cites.
- [x] 334. Confirm untestable-portably verdicts (disk-full, races, fault injection).
- [x] 335. Rule on O1G-164 arbitration for both lanes.
- [x] 336. Record each ruling in the merge-log with date and PR.
- [x] 337. Verify blocked tasks stay open with the blocker named.
- [x] 338. Verify no blocked task is ticked by fixture-only evidence.
- [x] 339. Re-check blockers after each relevant merge.
- [x] 340. Add a static review matrix for tasks 331–340. `verification/b36-b40-review.md`.

## B38 — No-execution enforcement (341–350)

Branch: `agent/buffy/b38-noexec`

- [x] 341. Verify every lane file carries the execution-disabled note.
- [x] 342. Verify every start prompt carries the no-run rule.
- [ ] 343. Flag any PR body claiming executed gates by the authoring agent. Not audited across all 44 bodies; reasoning recorded in `b36-b40-review.md`.
- [x] 344. Verify redaction discipline (no values in logs or fixtures).
- [x] 345. Verify no lane runs the oracle or fixture servers.
- [x] 346. Verify no lane commits `target/` or cache output.
- [x] 347. Verify RAM/disk guardrails are documented for local runs.
- [x] 348. Record no-execution violations with PR number and remedy.
- [x] 349. Date-stamp enforcement sweeps.
- [x] 350. Add a static review matrix for tasks 341–350. `verification/b36-b40-review.md`.

## B39 — Review matrices (351–360)

Branch: `agent/buffy/b39-matrices`

- [x] 351. Extend `verification/b9-review.md` to cover tasks 71–170.
- [x] 352. Extend `verification/b9-review.md` to cover tasks 171–270.
- [x] 353. Extend `verification/b9-review.md` to cover tasks 271–370.
- [x] 354. Verify matrix verdicts cite main commits or open PRs.
- [x] 355. Verify no matrix row claims unmerged work as done.
- [x] 356. Keep matrix task ranges in sync with lane-file blocks.
- [x] 357. Date-stamp each matrix extension with the main commit.
- [x] 358. Cross-link matrix rows to merge-log entries.
- [x] 359. Verify matrix totals reconcile (done/pending/open).
- [x] 360. Add a static review matrix for tasks 351–360. `verification/b36-b40-review.md`.

## B40 — Release support (361–370)

Branch: `agent/buffy/b40-release`

- [ ] 361. Verify `HANDOFF.md` checkpoint matches current main. STALE: says `48dddac` and 650 boxes; current is `e46df33` with 14500. Gap G10.
- [ ] 362. Verify `PLAN.md` reflects the auto-merge workflow. MISSING: no auto-merge/merge-queue text. Gap G11.
- [ ] 363. Verify `FILEMAP.md` covers new crates and paths. PARTIAL: crates named, no rows for `tool.rs`/`validate.rs`/`browser_dialog_tool.rs`. Gap G12.
- [x] 364. Verify `README.md` ledger counts match regenerated output.
- [x] 365. Verify `AGENTS.md` entry contract matches RULES.
- [x] 366. Verify `.github/` workflows cover fmt/clippy/tests/docs/scans.
- [x] 367. Record the M1 exit-criteria status with evidence pointers.
- [ ] 368. Draft the M2 kickoff pointer when M1 closes. M1 not closed (B12 tests, #108).
- [x] 369. Date-stamp release-support refreshes with the main commit.
- [x] 370. Add a static review matrix for tasks 361–370. `verification/b36-b40-review.md`.

## B41 — Absorbed closed-lane blocks (371–490)

### Foundation, config, state (formerly Lyra)

- [ ] 371. Re-certify `hermes-constants` against upstream `a6d60ed`.
- [ ] 372. Re-certify `hermes-time`; cover timezone and epoch edge cases.
- [ ] 373. Re-certify `hermes-utils`; keep atomic write and YAML behavior.
- [ ] 374. Re-certify `hermes-logging`; keep rotation and redaction behavior.
- [ ] 375. Run the four crates' oracle tests and record exact pass/fail.
- [ ] 376. Document every reopened or intentionally diverged row.
- [ ] 377. Create `hermes-config` with `HermesHome`, `Profile`, and `Config`.
- [ ] 378. Resolve `HERMES_HOME`, default root, named profiles, and sticky `active_profile`.
- [ ] 379. Parse `config.yaml`; tolerate unknown keys and preserve them on write.
- [ ] 380. Apply defaults for the keys the runtime needs; do not invent schema.
- [ ] 381. Load `.env` and auth presence with correct precedence.
- [ ] 382. Implement masked display and secret redaction for every config path.
- [ ] 383. Add timestamped backup before any config write.
- [ ] 384. Add atomic replace with fsync and mode preservation.
- [ ] 385. Require confirmation for destructive config changes.
- [ ] 386. Test malformed YAML, read-only files, interrupted writes, and rollback.
- [ ] 387. Read the local schema version and required table list.
- [ ] 388. Open the live DB read-only; refuse writable mode on a newer schema.
- [ ] 389. Validate required columns for sessions and messages.
- [ ] 390. Implement `sessions list` with id, title, model, updated time, count.
- [ ] 391. Implement `sessions show <id>` with message decoding.
- [ ] 392. Add corruption, missing-table, and newer-schema tests.
- [ ] 393. Create a session on a disposable DB using the compatible schema.
- [ ] 394. Append user, assistant, and tool messages with correct roles.
- [ ] 395. Preserve tool calls, tool results, reasoning, and display metadata.
- [ ] 396. Resume by id and reconstruct the model conversation.
- [ ] 397. Record usage and token counts.
- [ ] 398. Implement FTS read/search for M1 session lookup.
- [ ] 399. Add a fixture DB and compatibility test; no live DB writes.
- [ ] 400. Record config/state integration evidence and exact commands.

### CLI (formerly Rowan)

- [ ] 401. Add `[[bin]] name = "hbb"` to `hermes-cli`; keep `hermes` as a later alias.
- [ ] 402. Implement `main` with typed error-to-exit-code mapping.
- [ ] 403. Build the clap root and global flags: `--profile`, `--help`, `--version`.
- [ ] 404. Implement `hbb --version` without opening config or state.
- [ ] 405. Implement `hbb doctor` as read-only checks.
- [ ] 406. Implement `hbb config path` from the real resolver.
- [ ] 407. Implement `hbb config show --masked`.
- [ ] 408. Implement `hbb config show --json` with the same mask.
- [ ] 409. Implement `hbb sessions list` from the real state store.
- [ ] 410. Implement `hbb sessions show <id>` with stable columns.
- [ ] 411. Implement help and no-argument behavior without hanging.
- [ ] 412. Implement non-TTY behavior: error or one-shot, never a stuck REPL.
- [ ] 413. Implement `hbb -z "<prompt>"` final-text-only output.
- [ ] 414. Implement `-z` error paths with non-zero exit codes.
- [ ] 415. Implement the line-oriented `chat` loop over the real runtime.
- [ ] 416. Implement Ctrl-C interrupt and second Ctrl-C exit.
- [ ] 417. Add history, bracketed paste, and Ctrl-D exit.
- [ ] 418. Add the approval prompt on stderr with deny default.
- [ ] 419. Add an output facade for human, plain, and JSON modes.
- [ ] 420. Keep assistant text on stdout; prompt/status/tool/errors on stderr.
- [ ] 421. Render markdown, code, and diffs as ANSI on a TTY, plain otherwise.
- [ ] 422. Honor `NO_COLOR` and `TERM=dumb`.
- [ ] 423. Implement exit codes 0, 1, 2, 3, 75, and 130.
- [ ] 424. Make every error message actionable and free of secrets.
- [ ] 425. Add CLI tests for version, doctor, config, and sessions.
- [ ] 426. Add a PTY test proving no alternate-screen or raw-mode escape.
- [ ] 427. Add a PTY test for Ctrl-C during a turn.
- [ ] 428. Add a PTY test for approval deny and allow.
- [ ] 429. Update README commands to match the real binary.
- [ ] 430. Publish week-one CLI evidence with exact commands and output.

### Providers, prompt, context (formerly Lapis)

- [ ] 431. Define `Provider` with resolve, request, stream, and cancel.
- [ ] 432. Define `ChatRequest` with model, messages, tools, temperature, max tokens.
- [ ] 433. Define `ChatEvent` for text delta, reasoning, tool call, usage, finish, error.
- [ ] 434. Define typed provider errors: auth, rate limit, payment, context, model, transport.
- [ ] 435. Build the provider registry and alias normalization.
- [ ] 436. Add contract tests for trait shape and error mapping.
- [ ] 437. Read the locally configured provider and choose it as the first transport.
- [ ] 438. Resolve base URL, API key, headers, and auth scheme from config.
- [ ] 439. Resolve model, temperature, max tokens, and reasoning effort.
- [x] 440. Build the request body in the provider's wire format.
- [x] 441. Convert Hermes messages to the provider message format.
- [x] 442. Convert tool schemas and tool results to the provider format.
- [x] 443. Parse SSE frames and ignore comments/heartbeats.
- [x] 444. Emit text deltas in order.
- [x] 445. Emit reasoning deltas when the provider supports them.
- [x] 446. Parse tool-call deltas and assemble complete calls.
- [x] 447. Parse finish reason and usage.
- [x] 448. Cancel the HTTP stream on interrupt.
- [x] 449. Map HTTP and provider error bodies to typed errors.
- [x] 450. Add bounded retry for transient failures only.
- [x] 451. Add connect and read timeouts.
- [x] 452. Honor proxy settings from config/env.
- [x] 453. Validate TLS; support a configured custom CA.
- [x] 454. Add a redaction test for keys, tokens, and full URLs.
- [x] 455. Read the provider model catalog; no stale hard-coded list.
- [x] 456. Add a documented fallback when the catalog is unavailable.
- [x] 457. Build a local HTTP test server for wire tests.
- [x] 458. Save redacted request/response fixtures.
- [ ] 459. Run one live provider turn and record the exact command.
- [x] 460. Publish provider evidence and known gaps.
- [x] 461. Define `PromptInput` and the ordered prompt slot list.
- [x] 462. Implement the base system prompt in upstream order.
- [x] 463. Load `SOUL.md` with the documented precedence.
- [x] 464. Load `MEMORY.md` and `USER.md` with size caps.
- [x] 465. Load `AGENTS.md` and `.hermes.md` with the correct scope.
- [x] 466. Implement nested project discovery and stop rules.
- [x] 467. Cap every file read; report truncation.
- [x] 468. Skip binary files and invalid UTF-8 safely.
- [x] 469. Filter secret-looking lines from prompt logs.
- [x] 470. Handle missing files without failing the turn.
- [x] 471. Preserve file order and stable slot boundaries.
- [x] 472. Add tests for missing, oversized, binary, and secret files.
- [x] 473. Inject real tool schemas from the registry.
- [x] 474. Inject toolset descriptions from the real distribution.
- [x] 475. Add skills/memory injection only when the oracle includes it.
- [x] 476. Assemble conversation history with correct roles.
- [x] 477. Preserve tool-call/tool-result pairing.
- [x] 478. Build a deterministic system-prompt snapshot for tests.
- [x] 479. Implement a real token counter for the selected model.
- [x] 480. Enforce the context budget before the provider call.
- [x] 481. Implement deterministic truncation from the oldest eligible messages.
- [x] 482. Report what was truncated and why.
- [x] 483. Research the upstream compression contract; do not fake it.
- [x] 484. Add a compression feature flag that is off until the real port lands.
- [x] 485. Add prompt unit tests for every slot.
- [x] 486. Add oversized-file and nested-AGENTS tests.
- [x] 487. Add redaction tests for prompt and debug output.
- [x] 488. Compare the Rust prompt to the Python oracle for the same fixture.
- [x] 489. Research prompt caching behavior; record, do not implement blind.
- [x] 490. Publish prompt/context evidence and known gaps.

## B42 — Foundation and utils (491–600)

- [ ] 491. Implement `HERMES_HOME` path resolution.
- [ ] 492. Test `HERMES_HOME` path resolution: edge cases, error text, and a failing-path guard.
- [ ] 493. Record evidence for `HERMES_HOME` path resolution under `verification/`.
- [ ] 494. Audit `HERMES_HOME` path resolution against pinned upstream `a6d60ed`.
- [ ] 495. Document `HERMES_HOME` path resolution: limits, failure mode, and rollback.
- [ ] 496. Implement platform constants for macOS and Linux.
- [ ] 497. Test platform constants for macOS and Linux: edge cases, error text, and a failing-path guard.
- [ ] 498. Record evidence for platform constants for macOS and Linux under `verification/`.
- [ ] 499. Audit platform constants for macOS and Linux against pinned upstream `a6d60ed`.
- [ ] 500. Document platform constants for macOS and Linux: limits, failure mode, and rollback.
- [ ] 501. Implement timezone and DST conversion.
- [ ] 502. Test timezone and DST conversion: edge cases, error text, and a failing-path guard.
- [ ] 503. Record evidence for timezone and DST conversion under `verification/`.
- [ ] 504. Audit timezone and DST conversion against pinned upstream `a6d60ed`.
- [ ] 505. Document timezone and DST conversion: limits, failure mode, and rollback.
- [ ] 506. Implement epoch and monotonic clock helpers.
- [ ] 507. Test epoch and monotonic clock helpers: edge cases, error text, and a failing-path guard.
- [ ] 508. Record evidence for epoch and monotonic clock helpers under `verification/`.
- [ ] 509. Audit epoch and monotonic clock helpers against pinned upstream `a6d60ed`.
- [ ] 510. Document epoch and monotonic clock helpers: limits, failure mode, and rollback.
- [ ] 511. Implement atomic file replace with fsync.
- [ ] 512. Test atomic file replace with fsync: edge cases, error text, and a failing-path guard.
- [ ] 513. Record evidence for atomic file replace with fsync under `verification/`.
- [ ] 514. Audit atomic file replace with fsync against pinned upstream `a6d60ed`.
- [ ] 515. Document atomic file replace with fsync: limits, failure mode, and rollback.
- [ ] 516. Implement YAML parse and emit round-trip.
- [ ] 517. Test YAML parse and emit round-trip: edge cases, error text, and a failing-path guard.
- [ ] 518. Record evidence for YAML parse and emit round-trip under `verification/`.
- [ ] 519. Audit YAML parse and emit round-trip against pinned upstream `a6d60ed`.
- [ ] 520. Document YAML parse and emit round-trip: limits, failure mode, and rollback.
- [ ] 521. Implement JSON parse and emit errors.
- [ ] 522. Test JSON parse and emit errors: edge cases, error text, and a failing-path guard.
- [ ] 523. Record evidence for JSON parse and emit errors under `verification/`.
- [ ] 524. Audit JSON parse and emit errors against pinned upstream `a6d60ed`.
- [ ] 525. Document JSON parse and emit errors: limits, failure mode, and rollback.
- [ ] 526. Implement env var truthiness parsing.
- [ ] 527. Test env var truthiness parsing: edge cases, error text, and a failing-path guard.
- [ ] 528. Record evidence for env var truthiness parsing under `verification/`.
- [ ] 529. Audit env var truthiness parsing against pinned upstream `a6d60ed`.
- [ ] 530. Document env var truthiness parsing: limits, failure mode, and rollback.
- [ ] 531. Implement URL and proxy parsing.
- [ ] 532. Test URL and proxy parsing: edge cases, error text, and a failing-path guard.
- [ ] 533. Record evidence for URL and proxy parsing under `verification/`.
- [ ] 534. Audit URL and proxy parsing against pinned upstream `a6d60ed`.
- [ ] 535. Document URL and proxy parsing: limits, failure mode, and rollback.
- [ ] 536. Implement path safety checks for workspace paths.
- [ ] 537. Test path safety checks for workspace paths: edge cases, error text, and a failing-path guard.
- [ ] 538. Record evidence for path safety checks for workspace paths under `verification/`.
- [ ] 539. Audit path safety checks for workspace paths against pinned upstream `a6d60ed`.
- [ ] 540. Document path safety checks for workspace paths: limits, failure mode, and rollback.
- [ ] 541. Implement symlink and device-file rejection.
- [ ] 542. Test symlink and device-file rejection: edge cases, error text, and a failing-path guard.
- [ ] 543. Record evidence for symlink and device-file rejection under `verification/`.
- [ ] 544. Audit symlink and device-file rejection against pinned upstream `a6d60ed`.
- [ ] 545. Document symlink and device-file rejection: limits, failure mode, and rollback.
- [ ] 546. Implement logging rotation and retention.
- [ ] 547. Test logging rotation and retention: edge cases, error text, and a failing-path guard.
- [ ] 548. Record evidence for logging rotation and retention under `verification/`.
- [ ] 549. Audit logging rotation and retention against pinned upstream `a6d60ed`.
- [ ] 550. Document logging rotation and retention: limits, failure mode, and rollback.
- [ ] 551. Implement log redaction of secrets.
- [ ] 552. Test log redaction of secrets: edge cases, error text, and a failing-path guard.
- [ ] 553. Record evidence for log redaction of secrets under `verification/`.
- [ ] 554. Audit log redaction of secrets against pinned upstream `a6d60ed`.
- [ ] 555. Document log redaction of secrets: limits, failure mode, and rollback.
- [ ] 556. Implement text truncation helpers.
- [ ] 557. Test text truncation helpers: edge cases, error text, and a failing-path guard.
- [ ] 558. Record evidence for text truncation helpers under `verification/`.
- [ ] 559. Audit text truncation helpers against pinned upstream `a6d60ed`.
- [ ] 560. Document text truncation helpers: limits, failure mode, and rollback.
- [ ] 561. Implement case-fold and normalization helpers.
- [ ] 562. Test case-fold and normalization helpers: edge cases, error text, and a failing-path guard.
- [ ] 563. Record evidence for case-fold and normalization helpers under `verification/`.
- [ ] 564. Audit case-fold and normalization helpers against pinned upstream `a6d60ed`.
- [ ] 565. Document case-fold and normalization helpers: limits, failure mode, and rollback.
- [ ] 566. Implement home-directory expansion.
- [ ] 567. Test home-directory expansion: edge cases, error text, and a failing-path guard.
- [ ] 568. Record evidence for home-directory expansion under `verification/`.
- [ ] 569. Audit home-directory expansion against pinned upstream `a6d60ed`.
- [ ] 570. Document home-directory expansion: limits, failure mode, and rollback.
- [ ] 571. Implement temporary-file naming and cleanup.
- [ ] 572. Test temporary-file naming and cleanup: edge cases, error text, and a failing-path guard.
- [ ] 573. Record evidence for temporary-file naming and cleanup under `verification/`.
- [ ] 574. Audit temporary-file naming and cleanup against pinned upstream `a6d60ed`.
- [ ] 575. Document temporary-file naming and cleanup: limits, failure mode, and rollback.
- [ ] 576. Implement file cache same-tick rewrite.
- [ ] 577. Test file cache same-tick rewrite: edge cases, error text, and a failing-path guard.
- [ ] 578. Record evidence for file cache same-tick rewrite under `verification/`.
- [ ] 579. Audit file cache same-tick rewrite against pinned upstream `a6d60ed`.
- [ ] 580. Document file cache same-tick rewrite: limits, failure mode, and rollback.
- [ ] 581. Implement readonly tree removal.
- [ ] 582. Test readonly tree removal: edge cases, error text, and a failing-path guard.
- [ ] 583. Record evidence for readonly tree removal under `verification/`.
- [ ] 584. Audit readonly tree removal against pinned upstream `a6d60ed`.
- [ ] 585. Document readonly tree removal: limits, failure mode, and rollback.
- [ ] 586. Implement git helper invocation safety.
- [ ] 587. Test git helper invocation safety: edge cases, error text, and a failing-path guard.
- [ ] 588. Record evidence for git helper invocation safety under `verification/`.
- [ ] 589. Audit git helper invocation safety against pinned upstream `a6d60ed`.
- [ ] 590. Document git helper invocation safety: limits, failure mode, and rollback.
- [ ] 591. Implement unlink-older-than cleanup.
- [ ] 592. Test unlink-older-than cleanup: edge cases, error text, and a failing-path guard.
- [ ] 593. Record evidence for unlink-older-than cleanup under `verification/`.
- [ ] 594. Audit unlink-older-than cleanup against pinned upstream `a6d60ed`.
- [ ] 595. Document unlink-older-than cleanup: limits, failure mode, and rollback.
- [ ] 596. Implement crate re-certification against the pin.
- [ ] 597. Test crate re-certification against the pin: edge cases, error text, and a failing-path guard.
- [ ] 598. Record evidence for crate re-certification against the pin under `verification/`.
- [ ] 599. Audit crate re-certification against the pin against pinned upstream `a6d60ed`.
- [ ] 600. Document crate re-certification against the pin: limits, failure mode, and rollback.

## B43 — Config (601–710)

- [ ] 601. Implement `HERMES_HOME` override precedence.
- [ ] 602. Test `HERMES_HOME` override precedence: edge cases, error text, and a failing-path guard.
- [ ] 603. Record evidence for `HERMES_HOME` override precedence under `verification/`.
- [ ] 604. Audit `HERMES_HOME` override precedence against pinned upstream `a6d60ed`.
- [ ] 605. Document `HERMES_HOME` override precedence: limits, failure mode, and rollback.
- [ ] 606. Implement named profile resolution.
- [ ] 607. Test named profile resolution: edge cases, error text, and a failing-path guard.
- [ ] 608. Record evidence for named profile resolution under `verification/`.
- [ ] 609. Audit named profile resolution against pinned upstream `a6d60ed`.
- [ ] 610. Document named profile resolution: limits, failure mode, and rollback.
- [ ] 611. Implement sticky `active_profile` write.
- [ ] 612. Test sticky `active_profile` write: edge cases, error text, and a failing-path guard.
- [ ] 613. Record evidence for sticky `active_profile` write under `verification/`.
- [ ] 614. Audit sticky `active_profile` write against pinned upstream `a6d60ed`.
- [ ] 615. Document sticky `active_profile` write: limits, failure mode, and rollback.
- [ ] 616. Implement `config.yaml` unknown-key tolerance.
- [ ] 617. Test `config.yaml` unknown-key tolerance: edge cases, error text, and a failing-path guard.
- [ ] 618. Record evidence for `config.yaml` unknown-key tolerance under `verification/`.
- [ ] 619. Audit `config.yaml` unknown-key tolerance against pinned upstream `a6d60ed`.
- [ ] 620. Document `config.yaml` unknown-key tolerance: limits, failure mode, and rollback.
- [ ] 621. Implement `config.yaml` comment preservation.
- [ ] 622. Test `config.yaml` comment preservation: edge cases, error text, and a failing-path guard.
- [ ] 623. Record evidence for `config.yaml` comment preservation under `verification/`.
- [ ] 624. Audit `config.yaml` comment preservation against pinned upstream `a6d60ed`.
- [ ] 625. Document `config.yaml` comment preservation: limits, failure mode, and rollback.
- [ ] 626. Implement `.env` loading without logging values.
- [ ] 627. Test `.env` loading without logging values: edge cases, error text, and a failing-path guard.
- [ ] 628. Record evidence for `.env` loading without logging values under `verification/`.
- [ ] 629. Audit `.env` loading without logging values against pinned upstream `a6d60ed`.
- [ ] 630. Document `.env` loading without logging values: limits, failure mode, and rollback.
- [ ] 631. Implement auth presence detection.
- [ ] 632. Test auth presence detection: edge cases, error text, and a failing-path guard.
- [ ] 633. Record evidence for auth presence detection under `verification/`.
- [ ] 634. Audit auth presence detection against pinned upstream `a6d60ed`.
- [ ] 635. Document auth presence detection: limits, failure mode, and rollback.
- [ ] 636. Implement masked `config show` output.
- [ ] 637. Test masked `config show` output: edge cases, error text, and a failing-path guard.
- [ ] 638. Record evidence for masked `config show` output under `verification/`.
- [ ] 639. Audit masked `config show` output against pinned upstream `a6d60ed`.
- [ ] 640. Document masked `config show` output: limits, failure mode, and rollback.
- [ ] 641. Implement `--json` config output.
- [ ] 642. Test `--json` config output: edge cases, error text, and a failing-path guard.
- [ ] 643. Record evidence for `--json` config output under `verification/`.
- [ ] 644. Audit `--json` config output against pinned upstream `a6d60ed`.
- [ ] 645. Document `--json` config output: limits, failure mode, and rollback.
- [ ] 646. Implement config write guard with backup.
- [ ] 647. Test config write guard with backup: edge cases, error text, and a failing-path guard.
- [ ] 648. Record evidence for config write guard with backup under `verification/`.
- [ ] 649. Audit config write guard with backup against pinned upstream `a6d60ed`.
- [ ] 650. Document config write guard with backup: limits, failure mode, and rollback.
- [ ] 651. Implement atomic config replace.
- [ ] 652. Test atomic config replace: edge cases, error text, and a failing-path guard.
- [ ] 653. Record evidence for atomic config replace under `verification/`.
- [ ] 654. Audit atomic config replace against pinned upstream `a6d60ed`.
- [ ] 655. Document atomic config replace: limits, failure mode, and rollback.
- [ ] 656. Implement malformed YAML rejection.
- [ ] 657. Test malformed YAML rejection: edge cases, error text, and a failing-path guard.
- [ ] 658. Record evidence for malformed YAML rejection under `verification/`.
- [ ] 659. Audit malformed YAML rejection against pinned upstream `a6d60ed`.
- [ ] 660. Document malformed YAML rejection: limits, failure mode, and rollback.
- [ ] 661. Implement duplicate key handling.
- [ ] 662. Test duplicate key handling: edge cases, error text, and a failing-path guard.
- [ ] 663. Record evidence for duplicate key handling under `verification/`.
- [ ] 664. Audit duplicate key handling against pinned upstream `a6d60ed`.
- [ ] 665. Document duplicate key handling: limits, failure mode, and rollback.
- [ ] 666. Implement per-profile default merge.
- [ ] 667. Test per-profile default merge: edge cases, error text, and a failing-path guard.
- [ ] 668. Record evidence for per-profile default merge under `verification/`.
- [ ] 669. Audit per-profile default merge against pinned upstream `a6d60ed`.
- [ ] 670. Document per-profile default merge: limits, failure mode, and rollback.
- [ ] 671. Implement environment variable interpolation.
- [ ] 672. Test environment variable interpolation: edge cases, error text, and a failing-path guard.
- [ ] 673. Record evidence for environment variable interpolation under `verification/`.
- [ ] 674. Audit environment variable interpolation against pinned upstream `a6d60ed`.
- [ ] 675. Document environment variable interpolation: limits, failure mode, and rollback.
- [ ] 676. Implement tilde and relative path expansion.
- [ ] 677. Test tilde and relative path expansion: edge cases, error text, and a failing-path guard.
- [ ] 678. Record evidence for tilde and relative path expansion under `verification/`.
- [ ] 679. Audit tilde and relative path expansion against pinned upstream `a6d60ed`.
- [ ] 680. Document tilde and relative path expansion: limits, failure mode, and rollback.
- [ ] 681. Implement default profile fallback.
- [ ] 682. Test default profile fallback: edge cases, error text, and a failing-path guard.
- [ ] 683. Record evidence for default profile fallback under `verification/`.
- [ ] 684. Audit default profile fallback against pinned upstream `a6d60ed`.
- [ ] 685. Document default profile fallback: limits, failure mode, and rollback.
- [ ] 686. Implement profile listing order.
- [ ] 687. Test profile listing order: edge cases, error text, and a failing-path guard.
- [ ] 688. Record evidence for profile listing order under `verification/`.
- [ ] 689. Audit profile listing order against pinned upstream `a6d60ed`.
- [ ] 690. Document profile listing order: limits, failure mode, and rollback.
- [ ] 691. Implement config path command.
- [ ] 692. Test config path command: edge cases, error text, and a failing-path guard.
- [ ] 693. Record evidence for config path command under `verification/`.
- [ ] 694. Audit config path command against pinned upstream `a6d60ed`.
- [ ] 695. Document config path command: limits, failure mode, and rollback.
- [ ] 696. Implement secret redaction in config dumps.
- [ ] 697. Test secret redaction in config dumps: edge cases, error text, and a failing-path guard.
- [ ] 698. Record evidence for secret redaction in config dumps under `verification/`.
- [ ] 699. Audit secret redaction in config dumps against pinned upstream `a6d60ed`.
- [ ] 700. Document secret redaction in config dumps: limits, failure mode, and rollback.
- [ ] 701. Implement missing-profile error text.
- [ ] 702. Test missing-profile error text: edge cases, error text, and a failing-path guard.
- [ ] 703. Record evidence for missing-profile error text under `verification/`.
- [ ] 704. Audit missing-profile error text against pinned upstream `a6d60ed`.
- [ ] 705. Document missing-profile error text: limits, failure mode, and rollback.
- [ ] 706. Implement concurrent config write refusal.
- [ ] 707. Test concurrent config write refusal: edge cases, error text, and a failing-path guard.
- [ ] 708. Record evidence for concurrent config write refusal under `verification/`.
- [ ] 709. Audit concurrent config write refusal against pinned upstream `a6d60ed`.
- [ ] 710. Document concurrent config write refusal: limits, failure mode, and rollback.

## B44 — State (711–820)

- [ ] 711. Implement schema version detection.
- [ ] 712. Test schema version detection: edge cases, error text, and a failing-path guard.
- [ ] 713. Record evidence for schema version detection under `verification/`.
- [ ] 714. Audit schema version detection against pinned upstream `a6d60ed`.
- [ ] 715. Document schema version detection: limits, failure mode, and rollback.
- [ ] 716. Implement read-only open of a live database.
- [ ] 717. Test read-only open of a live database: edge cases, error text, and a failing-path guard.
- [ ] 718. Record evidence for read-only open of a live database under `verification/`.
- [ ] 719. Audit read-only open of a live database against pinned upstream `a6d60ed`.
- [ ] 720. Document read-only open of a live database: limits, failure mode, and rollback.
- [ ] 721. Implement refusal on a newer schema.
- [ ] 722. Test refusal on a newer schema: edge cases, error text, and a failing-path guard.
- [ ] 723. Record evidence for refusal on a newer schema under `verification/`.
- [ ] 724. Audit refusal on a newer schema against pinned upstream `a6d60ed`.
- [ ] 725. Document refusal on a newer schema: limits, failure mode, and rollback.
- [ ] 726. Implement session list fields.
- [ ] 727. Test session list fields: edge cases, error text, and a failing-path guard.
- [ ] 728. Record evidence for session list fields under `verification/`.
- [ ] 729. Audit session list fields against pinned upstream `a6d60ed`.
- [ ] 730. Document session list fields: limits, failure mode, and rollback.
- [ ] 731. Implement session show message decoding.
- [ ] 732. Test session show message decoding: edge cases, error text, and a failing-path guard.
- [ ] 733. Record evidence for session show message decoding under `verification/`.
- [ ] 734. Audit session show message decoding against pinned upstream `a6d60ed`.
- [ ] 735. Document session show message decoding: limits, failure mode, and rollback.
- [ ] 736. Implement session creation on a disposable DB.
- [ ] 737. Test session creation on a disposable DB: edge cases, error text, and a failing-path guard.
- [ ] 738. Record evidence for session creation on a disposable DB under `verification/`.
- [ ] 739. Audit session creation on a disposable DB against pinned upstream `a6d60ed`.
- [ ] 740. Document session creation on a disposable DB: limits, failure mode, and rollback.
- [ ] 741. Implement message append roles and metadata.
- [ ] 742. Test message append roles and metadata: edge cases, error text, and a failing-path guard.
- [ ] 743. Record evidence for message append roles and metadata under `verification/`.
- [ ] 744. Audit message append roles and metadata against pinned upstream `a6d60ed`.
- [ ] 745. Document message append roles and metadata: limits, failure mode, and rollback.
- [ ] 746. Implement resume by id with usage counts.
- [ ] 747. Test resume by id with usage counts: edge cases, error text, and a failing-path guard.
- [ ] 748. Record evidence for resume by id with usage counts under `verification/`.
- [ ] 749. Audit resume by id with usage counts against pinned upstream `a6d60ed`.
- [ ] 750. Document resume by id with usage counts: limits, failure mode, and rollback.
- [ ] 751. Implement tool-result storage rows.
- [ ] 752. Test tool-result storage rows: edge cases, error text, and a failing-path guard.
- [ ] 753. Record evidence for tool-result storage rows under `verification/`.
- [ ] 754. Audit tool-result storage rows against pinned upstream `a6d60ed`.
- [ ] 755. Document tool-result storage rows: limits, failure mode, and rollback.
- [ ] 756. Implement FTS index build and query.
- [ ] 757. Test FTS index build and query: edge cases, error text, and a failing-path guard.
- [ ] 758. Record evidence for FTS index build and query under `verification/`.
- [ ] 759. Audit FTS index build and query against pinned upstream `a6d60ed`.
- [ ] 760. Document FTS index build and query: limits, failure mode, and rollback.
- [ ] 761. Implement FTS lock behavior.
- [ ] 762. Test FTS lock behavior: edge cases, error text, and a failing-path guard.
- [ ] 763. Record evidence for FTS lock behavior under `verification/`.
- [ ] 764. Audit FTS lock behavior against pinned upstream `a6d60ed`.
- [ ] 765. Document FTS lock behavior: limits, failure mode, and rollback.
- [ ] 766. Implement corruption detection and error text.
- [ ] 767. Test corruption detection and error text: edge cases, error text, and a failing-path guard.
- [ ] 768. Record evidence for corruption detection and error text under `verification/`.
- [ ] 769. Audit corruption detection and error text against pinned upstream `a6d60ed`.
- [ ] 770. Document corruption detection and error text: limits, failure mode, and rollback.
- [ ] 771. Implement bulk delete confirmation.
- [ ] 772. Test bulk delete confirmation: edge cases, error text, and a failing-path guard.
- [ ] 773. Record evidence for bulk delete confirmation under `verification/`.
- [ ] 774. Audit bulk delete confirmation against pinned upstream `a6d60ed`.
- [ ] 775. Document bulk delete confirmation: limits, failure mode, and rollback.
- [ ] 776. Implement session delete transaction.
- [ ] 777. Test session delete transaction: edge cases, error text, and a failing-path guard.
- [ ] 778. Record evidence for session delete transaction under `verification/`.
- [ ] 779. Audit session delete transaction against pinned upstream `a6d60ed`.
- [ ] 780. Document session delete transaction: limits, failure mode, and rollback.
- [ ] 781. Implement portability export shape.
- [ ] 782. Test portability export shape: edge cases, error text, and a failing-path guard.
- [ ] 783. Record evidence for portability export shape under `verification/`.
- [ ] 784. Audit portability export shape against pinned upstream `a6d60ed`.
- [ ] 785. Document portability export shape: limits, failure mode, and rollback.
- [ ] 786. Implement search result caps and ordering.
- [ ] 787. Test search result caps and ordering: edge cases, error text, and a failing-path guard.
- [ ] 788. Record evidence for search result caps and ordering under `verification/`.
- [ ] 789. Audit search result caps and ordering against pinned upstream `a6d60ed`.
- [ ] 790. Document search result caps and ordering: limits, failure mode, and rollback.
- [ ] 791. Implement timestamp normalization.
- [ ] 792. Test timestamp normalization: edge cases, error text, and a failing-path guard.
- [ ] 793. Record evidence for timestamp normalization under `verification/`.
- [ ] 794. Audit timestamp normalization against pinned upstream `a6d60ed`.
- [ ] 795. Document timestamp normalization: limits, failure mode, and rollback.
- [ ] 796. Implement usage and token tallies.
- [ ] 797. Test usage and token tallies: edge cases, error text, and a failing-path guard.
- [ ] 798. Record evidence for usage and token tallies under `verification/`.
- [ ] 799. Audit usage and token tallies against pinned upstream `a6d60ed`.
- [ ] 800. Document usage and token tallies: limits, failure mode, and rollback.
- [ ] 801. Implement trajectory rows.
- [ ] 802. Test trajectory rows: edge cases, error text, and a failing-path guard.
- [ ] 803. Record evidence for trajectory rows under `verification/`.
- [ ] 804. Audit trajectory rows against pinned upstream `a6d60ed`.
- [ ] 805. Document trajectory rows: limits, failure mode, and rollback.
- [ ] 806. Implement state migration backup.
- [ ] 807. Test state migration backup: edge cases, error text, and a failing-path guard.
- [ ] 808. Record evidence for state migration backup under `verification/`.
- [ ] 809. Audit state migration backup against pinned upstream `a6d60ed`.
- [ ] 810. Document state migration backup: limits, failure mode, and rollback.
- [ ] 811. Implement WAL and journal settings.
- [ ] 812. Test WAL and journal settings: edge cases, error text, and a failing-path guard.
- [ ] 813. Record evidence for WAL and journal settings under `verification/`.
- [ ] 814. Audit WAL and journal settings against pinned upstream `a6d60ed`.
- [ ] 815. Document WAL and journal settings: limits, failure mode, and rollback.
- [ ] 816. Implement search filters and depth.
- [ ] 817. Test search filters and depth: edge cases, error text, and a failing-path guard.
- [ ] 818. Record evidence for search filters and depth under `verification/`.
- [ ] 819. Audit search filters and depth against pinned upstream `a6d60ed`.
- [ ] 820. Document search filters and depth: limits, failure mode, and rollback.

## B45 — Providers (821–930)

- [ ] 821. Implement `Provider` trait contract.
- [ ] 822. Test `Provider` trait contract: edge cases, error text, and a failing-path guard.
- [ ] 823. Record evidence for `Provider` trait contract under `verification/`.
- [ ] 824. Audit `Provider` trait contract against pinned upstream `a6d60ed`.
- [ ] 825. Document `Provider` trait contract: limits, failure mode, and rollback.
- [ ] 826. Implement `ChatRequest` field set.
- [ ] 827. Test `ChatRequest` field set: edge cases, error text, and a failing-path guard.
- [ ] 828. Record evidence for `ChatRequest` field set under `verification/`.
- [ ] 829. Audit `ChatRequest` field set against pinned upstream `a6d60ed`.
- [ ] 830. Document `ChatRequest` field set: limits, failure mode, and rollback.
- [ ] 831. Implement `ChatEvent` variants.
- [ ] 832. Test `ChatEvent` variants: edge cases, error text, and a failing-path guard.
- [ ] 833. Record evidence for `ChatEvent` variants under `verification/`.
- [ ] 834. Audit `ChatEvent` variants against pinned upstream `a6d60ed`.
- [ ] 835. Document `ChatEvent` variants: limits, failure mode, and rollback.
- [ ] 836. Implement typed provider errors.
- [ ] 837. Test typed provider errors: edge cases, error text, and a failing-path guard.
- [ ] 838. Record evidence for typed provider errors under `verification/`.
- [ ] 839. Audit typed provider errors against pinned upstream `a6d60ed`.
- [ ] 840. Document typed provider errors: limits, failure mode, and rollback.
- [ ] 841. Implement transport selection per provider.
- [ ] 842. Test transport selection per provider: edge cases, error text, and a failing-path guard.
- [ ] 843. Record evidence for transport selection per provider under `verification/`.
- [ ] 844. Audit transport selection per provider against pinned upstream `a6d60ed`.
- [ ] 845. Document transport selection per provider: limits, failure mode, and rollback.
- [ ] 846. Implement base URL and key resolution.
- [ ] 847. Test base URL and key resolution: edge cases, error text, and a failing-path guard.
- [ ] 848. Record evidence for base URL and key resolution under `verification/`.
- [ ] 849. Audit base URL and key resolution against pinned upstream `a6d60ed`.
- [ ] 850. Document base URL and key resolution: limits, failure mode, and rollback.
- [ ] 851. Implement proxy and TLS settings.
- [ ] 852. Test proxy and TLS settings: edge cases, error text, and a failing-path guard.
- [ ] 853. Record evidence for proxy and TLS settings under `verification/`.
- [ ] 854. Audit proxy and TLS settings against pinned upstream `a6d60ed`.
- [ ] 855. Document proxy and TLS settings: limits, failure mode, and rollback.
- [ ] 856. Implement streaming text delta parsing.
- [ ] 857. Test streaming text delta parsing: edge cases, error text, and a failing-path guard.
- [ ] 858. Record evidence for streaming text delta parsing under `verification/`.
- [ ] 859. Audit streaming text delta parsing against pinned upstream `a6d60ed`.
- [ ] 860. Document streaming text delta parsing: limits, failure mode, and rollback.
- [ ] 861. Implement finish reason parsing.
- [ ] 862. Test finish reason parsing: edge cases, error text, and a failing-path guard.
- [ ] 863. Record evidence for finish reason parsing under `verification/`.
- [ ] 864. Audit finish reason parsing against pinned upstream `a6d60ed`.
- [ ] 865. Document finish reason parsing: limits, failure mode, and rollback.
- [ ] 866. Implement usage parsing.
- [ ] 867. Test usage parsing: edge cases, error text, and a failing-path guard.
- [ ] 868. Record evidence for usage parsing under `verification/`.
- [ ] 869. Audit usage parsing against pinned upstream `a6d60ed`.
- [ ] 870. Document usage parsing: limits, failure mode, and rollback.
- [ ] 871. Implement auth error mapping.
- [ ] 872. Test auth error mapping: edge cases, error text, and a failing-path guard.
- [ ] 873. Record evidence for auth error mapping under `verification/`.
- [ ] 874. Audit auth error mapping against pinned upstream `a6d60ed`.
- [ ] 875. Document auth error mapping: limits, failure mode, and rollback.
- [ ] 876. Implement rate-limit and retry policy.
- [ ] 877. Test rate-limit and retry policy: edge cases, error text, and a failing-path guard.
- [ ] 878. Record evidence for rate-limit and retry policy under `verification/`.
- [ ] 879. Audit rate-limit and retry policy against pinned upstream `a6d60ed`.
- [ ] 880. Document rate-limit and retry policy: limits, failure mode, and rollback.
- [ ] 881. Implement payment and context errors.
- [ ] 882. Test payment and context errors: edge cases, error text, and a failing-path guard.
- [ ] 883. Record evidence for payment and context errors under `verification/`.
- [ ] 884. Audit payment and context errors against pinned upstream `a6d60ed`.
- [ ] 885. Document payment and context errors: limits, failure mode, and rollback.
- [ ] 886. Implement timeout and cancellation.
- [ ] 887. Test timeout and cancellation: edge cases, error text, and a failing-path guard.
- [ ] 888. Record evidence for timeout and cancellation under `verification/`.
- [ ] 889. Audit timeout and cancellation against pinned upstream `a6d60ed`.
- [ ] 890. Document timeout and cancellation: limits, failure mode, and rollback.
- [ ] 891. Implement model catalog loading.
- [ ] 892. Test model catalog loading: edge cases, error text, and a failing-path guard.
- [ ] 893. Record evidence for model catalog loading under `verification/`.
- [ ] 894. Audit model catalog loading against pinned upstream `a6d60ed`.
- [ ] 895. Document model catalog loading: limits, failure mode, and rollback.
- [ ] 896. Implement header construction.
- [ ] 897. Test header construction: edge cases, error text, and a failing-path guard.
- [ ] 898. Record evidence for header construction under `verification/`.
- [ ] 899. Audit header construction against pinned upstream `a6d60ed`.
- [ ] 900. Document header construction: limits, failure mode, and rollback.
- [ ] 901. Implement request body redaction in logs.
- [ ] 902. Test request body redaction in logs: edge cases, error text, and a failing-path guard.
- [ ] 903. Record evidence for request body redaction in logs under `verification/`.
- [ ] 904. Audit request body redaction in logs against pinned upstream `a6d60ed`.
- [ ] 905. Document request body redaction in logs: limits, failure mode, and rollback.
- [ ] 906. Implement singleflight token refresh.
- [ ] 907. Test singleflight token refresh: edge cases, error text, and a failing-path guard.
- [ ] 908. Record evidence for singleflight token refresh under `verification/`.
- [ ] 909. Audit singleflight token refresh against pinned upstream `a6d60ed`.
- [ ] 910. Document singleflight token refresh: limits, failure mode, and rollback.
- [ ] 911. Implement SSL guard behavior.
- [ ] 912. Test SSL guard behavior: edge cases, error text, and a failing-path guard.
- [ ] 913. Record evidence for SSL guard behavior under `verification/`.
- [ ] 914. Audit SSL guard behavior against pinned upstream `a6d60ed`.
- [ ] 915. Document SSL guard behavior: limits, failure mode, and rollback.
- [ ] 916. Implement auxiliary client wiring.
- [ ] 917. Test auxiliary client wiring: edge cases, error text, and a failing-path guard.
- [ ] 918. Record evidence for auxiliary client wiring under `verification/`.
- [ ] 919. Audit auxiliary client wiring against pinned upstream `a6d60ed`.
- [ ] 920. Document auxiliary client wiring: limits, failure mode, and rollback.
- [ ] 921. Implement provider registry lookup.
- [ ] 922. Test provider registry lookup: edge cases, error text, and a failing-path guard.
- [ ] 923. Record evidence for provider registry lookup under `verification/`.
- [ ] 924. Audit provider registry lookup against pinned upstream `a6d60ed`.
- [ ] 925. Document provider registry lookup: limits, failure mode, and rollback.
- [ ] 926. Implement streaming event ordering.
- [ ] 927. Test streaming event ordering: edge cases, error text, and a failing-path guard.
- [ ] 928. Record evidence for streaming event ordering under `verification/`.
- [ ] 929. Audit streaming event ordering against pinned upstream `a6d60ed`.
- [ ] 930. Document streaming event ordering: limits, failure mode, and rollback.

## B46 — Prompt and context (931–1040)

- [ ] 931. Implement system prompt slot order.
- [ ] 932. Test system prompt slot order: edge cases, error text, and a failing-path guard.
- [ ] 933. Record evidence for system prompt slot order under `verification/`.
- [ ] 934. Audit system prompt slot order against pinned upstream `a6d60ed`.
- [ ] 935. Document system prompt slot order: limits, failure mode, and rollback.
- [ ] 936. Implement `SOUL.md` discovery.
- [ ] 937. Test `SOUL.md` discovery: edge cases, error text, and a failing-path guard.
- [ ] 938. Record evidence for `SOUL.md` discovery under `verification/`.
- [ ] 939. Audit `SOUL.md` discovery against pinned upstream `a6d60ed`.
- [ ] 940. Document `SOUL.md` discovery: limits, failure mode, and rollback.
- [ ] 941. Implement `MEMORY.md` discovery.
- [ ] 942. Test `MEMORY.md` discovery: edge cases, error text, and a failing-path guard.
- [ ] 943. Record evidence for `MEMORY.md` discovery under `verification/`.
- [ ] 944. Audit `MEMORY.md` discovery against pinned upstream `a6d60ed`.
- [ ] 945. Document `MEMORY.md` discovery: limits, failure mode, and rollback.
- [ ] 946. Implement `USER.md` discovery.
- [ ] 947. Test `USER.md` discovery: edge cases, error text, and a failing-path guard.
- [ ] 948. Record evidence for `USER.md` discovery under `verification/`.
- [ ] 949. Audit `USER.md` discovery against pinned upstream `a6d60ed`.
- [ ] 950. Document `USER.md` discovery: limits, failure mode, and rollback.
- [ ] 951. Implement `AGENTS.md` scope and precedence.
- [ ] 952. Test `AGENTS.md` scope and precedence: edge cases, error text, and a failing-path guard.
- [ ] 953. Record evidence for `AGENTS.md` scope and precedence under `verification/`.
- [ ] 954. Audit `AGENTS.md` scope and precedence against pinned upstream `a6d60ed`.
- [ ] 955. Document `AGENTS.md` scope and precedence: limits, failure mode, and rollback.
- [ ] 956. Implement `.hermes.md` override.
- [ ] 957. Test `.hermes.md` override: edge cases, error text, and a failing-path guard.
- [ ] 958. Record evidence for `.hermes.md` override under `verification/`.
- [ ] 959. Audit `.hermes.md` override against pinned upstream `a6d60ed`.
- [ ] 960. Document `.hermes.md` override: limits, failure mode, and rollback.
- [ ] 961. Implement tool schema injection.
- [ ] 962. Test tool schema injection: edge cases, error text, and a failing-path guard.
- [ ] 963. Record evidence for tool schema injection under `verification/`.
- [ ] 964. Audit tool schema injection against pinned upstream `a6d60ed`.
- [ ] 965. Document tool schema injection: limits, failure mode, and rollback.
- [ ] 966. Implement toolset descriptions.
- [ ] 967. Test toolset descriptions: edge cases, error text, and a failing-path guard.
- [ ] 968. Record evidence for toolset descriptions under `verification/`.
- [ ] 969. Audit toolset descriptions against pinned upstream `a6d60ed`.
- [ ] 970. Document toolset descriptions: limits, failure mode, and rollback.
- [ ] 971. Implement conversation history pairing.
- [ ] 972. Test conversation history pairing: edge cases, error text, and a failing-path guard.
- [ ] 973. Record evidence for conversation history pairing under `verification/`.
- [ ] 974. Audit conversation history pairing against pinned upstream `a6d60ed`.
- [ ] 975. Document conversation history pairing: limits, failure mode, and rollback.
- [ ] 976. Implement tool-call/result pairing repair.
- [ ] 977. Test tool-call/result pairing repair: edge cases, error text, and a failing-path guard.
- [ ] 978. Record evidence for tool-call/result pairing repair under `verification/`.
- [ ] 979. Audit tool-call/result pairing repair against pinned upstream `a6d60ed`.
- [ ] 980. Document tool-call/result pairing repair: limits, failure mode, and rollback.
- [ ] 981. Implement deterministic truncation budget.
- [ ] 982. Test deterministic truncation budget: edge cases, error text, and a failing-path guard.
- [ ] 983. Record evidence for deterministic truncation budget under `verification/`.
- [ ] 984. Audit deterministic truncation budget against pinned upstream `a6d60ed`.
- [ ] 985. Document deterministic truncation budget: limits, failure mode, and rollback.
- [ ] 986. Implement compression fallback.
- [ ] 987. Test compression fallback: edge cases, error text, and a failing-path guard.
- [ ] 988. Record evidence for compression fallback under `verification/`.
- [ ] 989. Audit compression fallback against pinned upstream `a6d60ed`.
- [ ] 990. Document compression fallback: limits, failure mode, and rollback.
- [ ] 991. Implement token counting.
- [ ] 992. Test token counting: edge cases, error text, and a failing-path guard.
- [ ] 993. Record evidence for token counting under `verification/`.
- [ ] 994. Audit token counting against pinned upstream `a6d60ed`.
- [ ] 995. Document token counting: limits, failure mode, and rollback.
- [ ] 996. Implement prompt snapshot fixture.
- [ ] 997. Test prompt snapshot fixture: edge cases, error text, and a failing-path guard.
- [ ] 998. Record evidence for prompt snapshot fixture under `verification/`.
- [ ] 999. Audit prompt snapshot fixture against pinned upstream `a6d60ed`.
- [ ] 1000. Document prompt snapshot fixture: limits, failure mode, and rollback.
- [ ] 1001. Implement secret redaction in prompts.
- [ ] 1002. Test secret redaction in prompts: edge cases, error text, and a failing-path guard.
- [ ] 1003. Record evidence for secret redaction in prompts under `verification/`.
- [ ] 1004. Audit secret redaction in prompts against pinned upstream `a6d60ed`.
- [ ] 1005. Document secret redaction in prompts: limits, failure mode, and rollback.
- [ ] 1006. Implement markdown table rendering.
- [ ] 1007. Test markdown table rendering: edge cases, error text, and a failing-path guard.
- [ ] 1008. Record evidence for markdown table rendering under `verification/`.
- [ ] 1009. Audit markdown table rendering against pinned upstream `a6d60ed`.
- [ ] 1010. Document markdown table rendering: limits, failure mode, and rollback.
- [ ] 1011. Implement context assembly ordering.
- [ ] 1012. Test context assembly ordering: edge cases, error text, and a failing-path guard.
- [ ] 1013. Record evidence for context assembly ordering under `verification/`.
- [ ] 1014. Audit context assembly ordering against pinned upstream `a6d60ed`.
- [ ] 1015. Document context assembly ordering: limits, failure mode, and rollback.
- [ ] 1016. Implement memory injection caps.
- [ ] 1017. Test memory injection caps: edge cases, error text, and a failing-path guard.
- [ ] 1018. Record evidence for memory injection caps under `verification/`.
- [ ] 1019. Audit memory injection caps against pinned upstream `a6d60ed`.
- [ ] 1020. Document memory injection caps: limits, failure mode, and rollback.
- [ ] 1021. Implement clarify prompt wording.
- [ ] 1022. Test clarify prompt wording: edge cases, error text, and a failing-path guard.
- [ ] 1023. Record evidence for clarify prompt wording under `verification/`.
- [ ] 1024. Audit clarify prompt wording against pinned upstream `a6d60ed`.
- [ ] 1025. Document clarify prompt wording: limits, failure mode, and rollback.
- [ ] 1026. Implement skill routing input.
- [ ] 1027. Test skill routing input: edge cases, error text, and a failing-path guard.
- [ ] 1028. Record evidence for skill routing input under `verification/`.
- [ ] 1029. Audit skill routing input against pinned upstream `a6d60ed`.
- [ ] 1030. Document skill routing input: limits, failure mode, and rollback.
- [ ] 1031. Implement reasoning block scrubbing.
- [ ] 1032. Test reasoning block scrubbing: edge cases, error text, and a failing-path guard.
- [ ] 1033. Record evidence for reasoning block scrubbing under `verification/`.
- [ ] 1034. Audit reasoning block scrubbing against pinned upstream `a6d60ed`.
- [ ] 1035. Document reasoning block scrubbing: limits, failure mode, and rollback.
- [ ] 1036. Implement prompt diff against the oracle.
- [ ] 1037. Test prompt diff against the oracle: edge cases, error text, and a failing-path guard.
- [ ] 1038. Record evidence for prompt diff against the oracle under `verification/`.
- [ ] 1039. Audit prompt diff against the oracle against pinned upstream `a6d60ed`.
- [ ] 1040. Document prompt diff against the oracle: limits, failure mode, and rollback.

## B47 — CLI (1041–1150)

- [ ] 1041. Implement `[[bin]] hbb` target.
- [ ] 1042. Test `[[bin]] hbb` target: edge cases, error text, and a failing-path guard.
- [ ] 1043. Record evidence for `[[bin]] hbb` target under `verification/`.
- [ ] 1044. Audit `[[bin]] hbb` target against pinned upstream `a6d60ed`.
- [ ] 1045. Document `[[bin]] hbb` target: limits, failure mode, and rollback.
- [ ] 1046. Implement typed exit-code mapping.
- [ ] 1047. Test typed exit-code mapping: edge cases, error text, and a failing-path guard.
- [ ] 1048. Record evidence for typed exit-code mapping under `verification/`.
- [ ] 1049. Audit typed exit-code mapping against pinned upstream `a6d60ed`.
- [ ] 1050. Document typed exit-code mapping: limits, failure mode, and rollback.
- [ ] 1051. Implement clap root and global flags.
- [ ] 1052. Test clap root and global flags: edge cases, error text, and a failing-path guard.
- [ ] 1053. Record evidence for clap root and global flags under `verification/`.
- [ ] 1054. Audit clap root and global flags against pinned upstream `a6d60ed`.
- [ ] 1055. Document clap root and global flags: limits, failure mode, and rollback.
- [ ] 1056. Implement `--version` without side effects.
- [ ] 1057. Test `--version` without side effects: edge cases, error text, and a failing-path guard.
- [ ] 1058. Record evidence for `--version` without side effects under `verification/`.
- [ ] 1059. Audit `--version` without side effects against pinned upstream `a6d60ed`.
- [ ] 1060. Document `--version` without side effects: limits, failure mode, and rollback.
- [ ] 1061. Implement `doctor` read-only checks.
- [ ] 1062. Test `doctor` read-only checks: edge cases, error text, and a failing-path guard.
- [ ] 1063. Record evidence for `doctor` read-only checks under `verification/`.
- [ ] 1064. Audit `doctor` read-only checks against pinned upstream `a6d60ed`.
- [ ] 1065. Document `doctor` read-only checks: limits, failure mode, and rollback.
- [ ] 1066. Implement `config path` command.
- [ ] 1067. Test `config path` command: edge cases, error text, and a failing-path guard.
- [ ] 1068. Record evidence for `config path` command under `verification/`.
- [ ] 1069. Audit `config path` command against pinned upstream `a6d60ed`.
- [ ] 1070. Document `config path` command: limits, failure mode, and rollback.
- [ ] 1071. Implement `config show --masked`.
- [ ] 1072. Test `config show --masked`: edge cases, error text, and a failing-path guard.
- [ ] 1073. Record evidence for `config show --masked` under `verification/`.
- [ ] 1074. Audit `config show --masked` against pinned upstream `a6d60ed`.
- [ ] 1075. Document `config show --masked`: limits, failure mode, and rollback.
- [ ] 1076. Implement `sessions list`.
- [ ] 1077. Test `sessions list`: edge cases, error text, and a failing-path guard.
- [ ] 1078. Record evidence for `sessions list` under `verification/`.
- [ ] 1079. Audit `sessions list` against pinned upstream `a6d60ed`.
- [ ] 1080. Document `sessions list`: limits, failure mode, and rollback.
- [ ] 1081. Implement `sessions show`.
- [ ] 1082. Test `sessions show`: edge cases, error text, and a failing-path guard.
- [ ] 1083. Record evidence for `sessions show` under `verification/`.
- [ ] 1084. Audit `sessions show` against pinned upstream `a6d60ed`.
- [ ] 1085. Document `sessions show`: limits, failure mode, and rollback.
- [ ] 1086. Implement `-z` final-text-only output.
- [ ] 1087. Test `-z` final-text-only output: edge cases, error text, and a failing-path guard.
- [ ] 1088. Record evidence for `-z` final-text-only output under `verification/`.
- [ ] 1089. Audit `-z` final-text-only output against pinned upstream `a6d60ed`.
- [ ] 1090. Document `-z` final-text-only output: limits, failure mode, and rollback.
- [ ] 1091. Implement stream-json terminal record.
- [ ] 1092. Test stream-json terminal record: edge cases, error text, and a failing-path guard.
- [ ] 1093. Record evidence for stream-json terminal record under `verification/`.
- [ ] 1094. Audit stream-json terminal record against pinned upstream `a6d60ed`.
- [ ] 1095. Document stream-json terminal record: limits, failure mode, and rollback.
- [ ] 1096. Implement line-oriented chat loop.
- [ ] 1097. Test line-oriented chat loop: edge cases, error text, and a failing-path guard.
- [ ] 1098. Record evidence for line-oriented chat loop under `verification/`.
- [ ] 1099. Audit line-oriented chat loop against pinned upstream `a6d60ed`.
- [ ] 1100. Document line-oriented chat loop: limits, failure mode, and rollback.
- [ ] 1101. Implement interrupt handling.
- [ ] 1102. Test interrupt handling: edge cases, error text, and a failing-path guard.
- [ ] 1103. Record evidence for interrupt handling under `verification/`.
- [ ] 1104. Audit interrupt handling against pinned upstream `a6d60ed`.
- [ ] 1105. Document interrupt handling: limits, failure mode, and rollback.
- [ ] 1106. Implement stdout/stderr separation.
- [ ] 1107. Test stdout/stderr separation: edge cases, error text, and a failing-path guard.
- [ ] 1108. Record evidence for stdout/stderr separation under `verification/`.
- [ ] 1109. Audit stdout/stderr separation against pinned upstream `a6d60ed`.
- [ ] 1110. Document stdout/stderr separation: limits, failure mode, and rollback.
- [ ] 1111. Implement no ANSI when not a TTY.
- [ ] 1112. Test no ANSI when not a TTY: edge cases, error text, and a failing-path guard.
- [ ] 1113. Record evidence for no ANSI when not a TTY under `verification/`.
- [ ] 1114. Audit no ANSI when not a TTY against pinned upstream `a6d60ed`.
- [ ] 1115. Document no ANSI when not a TTY: limits, failure mode, and rollback.
- [ ] 1116. Implement `NO_COLOR` and `TERM=dumb`.
- [ ] 1117. Test `NO_COLOR` and `TERM=dumb`: edge cases, error text, and a failing-path guard.
- [ ] 1118. Record evidence for `NO_COLOR` and `TERM=dumb` under `verification/`.
- [ ] 1119. Audit `NO_COLOR` and `TERM=dumb` against pinned upstream `a6d60ed`.
- [ ] 1120. Document `NO_COLOR` and `TERM=dumb`: limits, failure mode, and rollback.
- [ ] 1121. Implement approval prompt deny default.
- [ ] 1122. Test approval prompt deny default: edge cases, error text, and a failing-path guard.
- [ ] 1123. Record evidence for approval prompt deny default under `verification/`.
- [ ] 1124. Audit approval prompt deny default against pinned upstream `a6d60ed`.
- [ ] 1125. Document approval prompt deny default: limits, failure mode, and rollback.
- [ ] 1126. Implement EOF and empty-input handling.
- [ ] 1127. Test EOF and empty-input handling: edge cases, error text, and a failing-path guard.
- [ ] 1128. Record evidence for EOF and empty-input handling under `verification/`.
- [ ] 1129. Audit EOF and empty-input handling against pinned upstream `a6d60ed`.
- [ ] 1130. Document EOF and empty-input handling: limits, failure mode, and rollback.
- [ ] 1131. Implement stable exit codes.
- [ ] 1132. Test stable exit codes: edge cases, error text, and a failing-path guard.
- [ ] 1133. Record evidence for stable exit codes under `verification/`.
- [ ] 1134. Audit stable exit codes against pinned upstream `a6d60ed`.
- [ ] 1135. Document stable exit codes: limits, failure mode, and rollback.
- [ ] 1136. Implement help text parity.
- [ ] 1137. Test help text parity: edge cases, error text, and a failing-path guard.
- [ ] 1138. Record evidence for help text parity under `verification/`.
- [ ] 1139. Audit help text parity against pinned upstream `a6d60ed`.
- [ ] 1140. Document help text parity: limits, failure mode, and rollback.
- [ ] 1141. Implement error message shape.
- [ ] 1142. Test error message shape: edge cases, error text, and a failing-path guard.
- [ ] 1143. Record evidence for error message shape under `verification/`.
- [ ] 1144. Audit error message shape against pinned upstream `a6d60ed`.
- [ ] 1145. Document error message shape: limits, failure mode, and rollback.
- [ ] 1146. Implement PTY behavior notes.
- [ ] 1147. Test PTY behavior notes: edge cases, error text, and a failing-path guard.
- [ ] 1148. Record evidence for PTY behavior notes under `verification/`.
- [ ] 1149. Audit PTY behavior notes against pinned upstream `a6d60ed`.
- [ ] 1150. Document PTY behavior notes: limits, failure mode, and rollback.

## B48 — Contracts (1151–1250)

- [ ] 1151. Draft the eight week-one interfaces.
- [ ] 1152. Audit the eight week-one interfaces for staleness and contradictions.
- [ ] 1153. Cross-check the eight week-one interfaces against merged commits.
- [ ] 1154. Record the eight week-one interfaces in the rollup with a commit pointer.
- [ ] 1155. Review the eight week-one interfaces statically; no execution.
- [ ] 1156. Draft the `ToolHandler` adapter contract.
- [ ] 1157. Audit the `ToolHandler` adapter contract for staleness and contradictions.
- [ ] 1158. Cross-check the `ToolHandler` adapter contract against merged commits.
- [ ] 1159. Record the `ToolHandler` adapter contract in the rollup with a commit pointer.
- [ ] 1160. Review the `ToolHandler` adapter contract statically; no execution.
- [ ] 1161. Draft the `hermes-gateway-v1` shape.
- [ ] 1162. Audit the `hermes-gateway-v1` shape for staleness and contradictions.
- [ ] 1163. Cross-check the `hermes-gateway-v1` shape against merged commits.
- [ ] 1164. Record the `hermes-gateway-v1` shape in the rollup with a commit pointer.
- [ ] 1165. Review the `hermes-gateway-v1` shape statically; no execution.
- [ ] 1166. Draft the cron contract fixture set.
- [ ] 1167. Audit the cron contract fixture set for staleness and contradictions.
- [ ] 1168. Cross-check the cron contract fixture set against merged commits.
- [ ] 1169. Record the cron contract fixture set in the rollup with a commit pointer.
- [ ] 1170. Review the cron contract fixture set statically; no execution.
- [ ] 1171. Draft the ACP fixture set.
- [ ] 1172. Audit the ACP fixture set for staleness and contradictions.
- [ ] 1173. Cross-check the ACP fixture set against merged commits.
- [ ] 1174. Record the ACP fixture set in the rollup with a commit pointer.
- [ ] 1175. Review the ACP fixture set statically; no execution.
- [ ] 1176. Draft the event stream contract.
- [ ] 1177. Audit the event stream contract for staleness and contradictions.
- [ ] 1178. Cross-check the event stream contract against merged commits.
- [ ] 1179. Record the event stream contract in the rollup with a commit pointer.
- [ ] 1180. Review the event stream contract statically; no execution.
- [ ] 1181. Draft the approval contract.
- [ ] 1182. Audit the approval contract for staleness and contradictions.
- [ ] 1183. Cross-check the approval contract against merged commits.
- [ ] 1184. Record the approval contract in the rollup with a commit pointer.
- [ ] 1185. Review the approval contract statically; no execution.
- [ ] 1186. Draft the dispatch contract.
- [ ] 1187. Audit the dispatch contract for staleness and contradictions.
- [ ] 1188. Cross-check the dispatch contract against merged commits.
- [ ] 1189. Record the dispatch contract in the rollup with a commit pointer.
- [ ] 1190. Review the dispatch contract statically; no execution.
- [ ] 1191. Draft the state schema contract.
- [ ] 1192. Audit the state schema contract for staleness and contradictions.
- [ ] 1193. Cross-check the state schema contract against merged commits.
- [ ] 1194. Record the state schema contract in the rollup with a commit pointer.
- [ ] 1195. Review the state schema contract statically; no execution.
- [ ] 1196. Draft the config schema contract.
- [ ] 1197. Audit the config schema contract for staleness and contradictions.
- [ ] 1198. Cross-check the config schema contract against merged commits.
- [ ] 1199. Record the config schema contract in the rollup with a commit pointer.
- [ ] 1200. Review the config schema contract statically; no execution.
- [ ] 1201. Draft the provider wire contract.
- [ ] 1202. Audit the provider wire contract for staleness and contradictions.
- [ ] 1203. Cross-check the provider wire contract against merged commits.
- [ ] 1204. Record the provider wire contract in the rollup with a commit pointer.
- [ ] 1205. Review the provider wire contract statically; no execution.
- [ ] 1206. Draft the tool schema contract.
- [ ] 1207. Audit the tool schema contract for staleness and contradictions.
- [ ] 1208. Cross-check the tool schema contract against merged commits.
- [ ] 1209. Record the tool schema contract in the rollup with a commit pointer.
- [ ] 1210. Review the tool schema contract statically; no execution.
- [ ] 1211. Draft the CLI surface contract.
- [ ] 1212. Audit the CLI surface contract for staleness and contradictions.
- [ ] 1213. Cross-check the CLI surface contract against merged commits.
- [ ] 1214. Record the CLI surface contract in the rollup with a commit pointer.
- [ ] 1215. Review the CLI surface contract statically; no execution.
- [ ] 1216. Draft the exit-code contract.
- [ ] 1217. Audit the exit-code contract for staleness and contradictions.
- [ ] 1218. Cross-check the exit-code contract against merged commits.
- [ ] 1219. Record the exit-code contract in the rollup with a commit pointer.
- [ ] 1220. Review the exit-code contract statically; no execution.
- [ ] 1221. Draft the filesystem layout contract.
- [ ] 1222. Audit the filesystem layout contract for staleness and contradictions.
- [ ] 1223. Cross-check the filesystem layout contract against merged commits.
- [ ] 1224. Record the filesystem layout contract in the rollup with a commit pointer.
- [ ] 1225. Review the filesystem layout contract statically; no execution.
- [ ] 1226. Draft the plugin compatibility decision.
- [ ] 1227. Audit the plugin compatibility decision for staleness and contradictions.
- [ ] 1228. Cross-check the plugin compatibility decision against merged commits.
- [ ] 1229. Record the plugin compatibility decision in the rollup with a commit pointer.
- [ ] 1230. Review the plugin compatibility decision statically; no execution.
- [ ] 1231. Draft contract drift tests.
- [ ] 1232. Audit contract drift tests for staleness and contradictions.
- [ ] 1233. Cross-check contract drift tests against merged commits.
- [ ] 1234. Record contract drift tests in the rollup with a commit pointer.
- [ ] 1235. Review contract drift tests statically; no execution.
- [ ] 1236. Draft the contract version pin.
- [ ] 1237. Audit the contract version pin for staleness and contradictions.
- [ ] 1238. Cross-check the contract version pin against merged commits.
- [ ] 1239. Record the contract version pin in the rollup with a commit pointer.
- [ ] 1240. Review the contract version pin statically; no execution.
- [ ] 1241. Draft the breaking-change policy.
- [ ] 1242. Audit the breaking-change policy for staleness and contradictions.
- [ ] 1243. Cross-check the breaking-change policy against merged commits.
- [ ] 1244. Record the breaking-change policy in the rollup with a commit pointer.
- [ ] 1245. Review the breaking-change policy statically; no execution.
- [ ] 1246. Draft the interface freeze record.
- [ ] 1247. Audit the interface freeze record for staleness and contradictions.
- [ ] 1248. Cross-check the interface freeze record against merged commits.
- [ ] 1249. Record the interface freeze record in the rollup with a commit pointer.
- [ ] 1250. Review the interface freeze record statically; no execution.

## B49 — Verification and evidence (1251–1350)

- [ ] 1251. Draft the oracle pass/blocked/fail table.
- [ ] 1252. Audit the oracle pass/blocked/fail table for staleness and contradictions.
- [ ] 1253. Cross-check the oracle pass/blocked/fail table against merged commits.
- [ ] 1254. Record the oracle pass/blocked/fail table in the rollup with a commit pointer.
- [ ] 1255. Review the oracle pass/blocked/fail table statically; no execution.
- [ ] 1256. Draft fixture provenance notes.
- [ ] 1257. Audit fixture provenance notes for staleness and contradictions.
- [ ] 1258. Cross-check fixture provenance notes against merged commits.
- [ ] 1259. Record fixture provenance notes in the rollup with a commit pointer.
- [ ] 1260. Review fixture provenance notes statically; no execution.
- [ ] 1261. Draft secret scan results.
- [ ] 1262. Audit secret scan results for staleness and contradictions.
- [ ] 1263. Cross-check secret scan results against merged commits.
- [ ] 1264. Record secret scan results in the rollup with a commit pointer.
- [ ] 1265. Review secret scan results statically; no execution.
- [ ] 1266. Draft no-mock scan results.
- [ ] 1267. Audit no-mock scan results for staleness and contradictions.
- [ ] 1268. Cross-check no-mock scan results against merged commits.
- [ ] 1269. Record no-mock scan results in the rollup with a commit pointer.
- [ ] 1270. Review no-mock scan results statically; no execution.
- [ ] 1271. Draft the status matrix refresh.
- [ ] 1272. Audit the status matrix refresh for staleness and contradictions.
- [ ] 1273. Cross-check the status matrix refresh against merged commits.
- [ ] 1274. Record the status matrix refresh in the rollup with a commit pointer.
- [ ] 1275. Review the status matrix refresh statically; no execution.
- [ ] 1276. Draft the known-gaps refresh.
- [ ] 1277. Audit the known-gaps refresh for staleness and contradictions.
- [ ] 1278. Cross-check the known-gaps refresh against merged commits.
- [ ] 1279. Record the known-gaps refresh in the rollup with a commit pointer.
- [ ] 1280. Review the known-gaps refresh statically; no execution.
- [ ] 1281. Draft compatibility notes.
- [ ] 1282. Audit compatibility notes for staleness and contradictions.
- [ ] 1283. Cross-check compatibility notes against merged commits.
- [ ] 1284. Record compatibility notes in the rollup with a commit pointer.
- [ ] 1285. Review compatibility notes statically; no execution.
- [ ] 1286. Draft redaction audit waves.
- [ ] 1287. Audit redaction audit waves for staleness and contradictions.
- [ ] 1288. Cross-check redaction audit waves against merged commits.
- [ ] 1289. Record redaction audit waves in the rollup with a commit pointer.
- [ ] 1290. Review redaction audit waves statically; no execution.
- [ ] 1291. Draft evidence file naming.
- [ ] 1292. Audit evidence file naming for staleness and contradictions.
- [ ] 1293. Cross-check evidence file naming against merged commits.
- [ ] 1294. Record evidence file naming in the rollup with a commit pointer.
- [ ] 1295. Review evidence file naming statically; no execution.
- [ ] 1296. Draft evidence commit pointers.
- [ ] 1297. Audit evidence commit pointers for staleness and contradictions.
- [ ] 1298. Cross-check evidence commit pointers against merged commits.
- [ ] 1299. Record evidence commit pointers in the rollup with a commit pointer.
- [ ] 1300. Review evidence commit pointers statically; no execution.
- [ ] 1301. Draft the live-evidence checklist.
- [ ] 1302. Audit the live-evidence checklist for staleness and contradictions.
- [ ] 1303. Cross-check the live-evidence checklist against merged commits.
- [ ] 1304. Record the live-evidence checklist in the rollup with a commit pointer.
- [ ] 1305. Review the live-evidence checklist statically; no execution.
- [ ] 1306. Draft latency evidence.
- [ ] 1307. Audit latency evidence for staleness and contradictions.
- [ ] 1308. Cross-check latency evidence against merged commits.
- [ ] 1309. Record latency evidence in the rollup with a commit pointer.
- [ ] 1310. Review latency evidence statically; no execution.
- [ ] 1311. Draft gate re-run records.
- [ ] 1312. Audit gate re-run records for staleness and contradictions.
- [ ] 1313. Cross-check gate re-run records against merged commits.
- [ ] 1314. Record gate re-run records in the rollup with a commit pointer.
- [ ] 1315. Review gate re-run records statically; no execution.
- [ ] 1316. Draft static review matrices.
- [ ] 1317. Audit static review matrices for staleness and contradictions.
- [ ] 1318. Cross-check static review matrices against merged commits.
- [ ] 1319. Record static review matrices in the rollup with a commit pointer.
- [ ] 1320. Review static review matrices statically; no execution.
- [ ] 1321. Draft rollup files.
- [ ] 1322. Audit rollup files for staleness and contradictions.
- [ ] 1323. Cross-check rollup files against merged commits.
- [ ] 1324. Record rollup files in the rollup with a commit pointer.
- [ ] 1325. Review rollup files statically; no execution.
- [ ] 1326. Draft the blocked-task register.
- [ ] 1327. Audit the blocked-task register for staleness and contradictions.
- [ ] 1328. Cross-check the blocked-task register against merged commits.
- [ ] 1329. Record the blocked-task register in the rollup with a commit pointer.
- [ ] 1330. Review the blocked-task register statically; no execution.
- [ ] 1331. Draft the percentage calculation.
- [ ] 1332. Audit the percentage calculation for staleness and contradictions.
- [ ] 1333. Cross-check the percentage calculation against merged commits.
- [ ] 1334. Record the percentage calculation in the rollup with a commit pointer.
- [ ] 1335. Review the percentage calculation statically; no execution.
- [ ] 1336. Draft the parity ledger audit.
- [ ] 1337. Audit the parity ledger audit for staleness and contradictions.
- [ ] 1338. Cross-check the parity ledger audit against merged commits.
- [ ] 1339. Record the parity ledger audit in the rollup with a commit pointer.
- [ ] 1340. Review the parity ledger audit statically; no execution.
- [ ] 1341. Draft fixture scan output.
- [ ] 1342. Audit fixture scan output for staleness and contradictions.
- [ ] 1343. Cross-check fixture scan output against merged commits.
- [ ] 1344. Record fixture scan output in the rollup with a commit pointer.
- [ ] 1345. Review fixture scan output statically; no execution.
- [ ] 1346. Draft the evidence staleness sweep.
- [ ] 1347. Audit the evidence staleness sweep for staleness and contradictions.
- [ ] 1348. Cross-check the evidence staleness sweep against merged commits.
- [ ] 1349. Record the evidence staleness sweep in the rollup with a commit pointer.
- [ ] 1350. Review the evidence staleness sweep statically; no execution.

## B50 — Oracle tooling and pin (1351–1450)

- [ ] 1351. Draft the oracle runner command surface.
- [ ] 1352. Audit the oracle runner command surface for staleness and contradictions.
- [ ] 1353. Cross-check the oracle runner command surface against merged commits.
- [ ] 1354. Record the oracle runner command surface in the rollup with a commit pointer.
- [ ] 1355. Review the oracle runner command surface statically; no execution.
- [ ] 1356. Draft fixture capture scripts.
- [ ] 1357. Audit fixture capture scripts for staleness and contradictions.
- [ ] 1358. Cross-check fixture capture scripts against merged commits.
- [ ] 1359. Record fixture capture scripts in the rollup with a commit pointer.
- [ ] 1360. Review fixture capture scripts statically; no execution.
- [ ] 1361. Draft prompt capture output.
- [ ] 1362. Audit prompt capture output for staleness and contradictions.
- [ ] 1363. Cross-check prompt capture output against merged commits.
- [ ] 1364. Record prompt capture output in the rollup with a commit pointer.
- [ ] 1365. Review prompt capture output statically; no execution.
- [ ] 1366. Draft provider capture output.
- [ ] 1367. Audit provider capture output for staleness and contradictions.
- [ ] 1368. Cross-check provider capture output against merged commits.
- [ ] 1369. Record provider capture output in the rollup with a commit pointer.
- [ ] 1370. Review provider capture output statically; no execution.
- [ ] 1371. Draft tool capture output.
- [ ] 1372. Audit tool capture output for staleness and contradictions.
- [ ] 1373. Cross-check tool capture output against merged commits.
- [ ] 1374. Record tool capture output in the rollup with a commit pointer.
- [ ] 1375. Review tool capture output statically; no execution.
- [ ] 1376. Draft the redaction filter.
- [ ] 1377. Audit the redaction filter for staleness and contradictions.
- [ ] 1378. Cross-check the redaction filter against merged commits.
- [ ] 1379. Record the redaction filter in the rollup with a commit pointer.
- [ ] 1380. Review the redaction filter statically; no execution.
- [ ] 1381. Draft the pinned tree preflight.
- [ ] 1382. Audit the pinned tree preflight for staleness and contradictions.
- [ ] 1383. Cross-check the pinned tree preflight against merged commits.
- [ ] 1384. Record the pinned tree preflight in the rollup with a commit pointer.
- [ ] 1385. Review the pinned tree preflight statically; no execution.
- [ ] 1386. Draft venv setup notes.
- [ ] 1387. Audit venv setup notes for staleness and contradictions.
- [ ] 1388. Cross-check venv setup notes against merged commits.
- [ ] 1389. Record venv setup notes in the rollup with a commit pointer.
- [ ] 1390. Review venv setup notes statically; no execution.
- [ ] 1391. Draft inventory regeneration.
- [ ] 1392. Audit inventory regeneration for staleness and contradictions.
- [ ] 1393. Cross-check inventory regeneration against merged commits.
- [ ] 1394. Record inventory regeneration in the rollup with a commit pointer.
- [ ] 1395. Review inventory regeneration statically; no execution.
- [ ] 1396. Draft conversion ledger generation.
- [ ] 1397. Audit conversion ledger generation for staleness and contradictions.
- [ ] 1398. Cross-check conversion ledger generation against merged commits.
- [ ] 1399. Record conversion ledger generation in the rollup with a commit pointer.
- [ ] 1400. Review conversion ledger generation statically; no execution.
- [ ] 1401. Draft port status generation.
- [ ] 1402. Audit port status generation for staleness and contradictions.
- [ ] 1403. Cross-check port status generation against merged commits.
- [ ] 1404. Record port status generation in the rollup with a commit pointer.
- [ ] 1405. Review port status generation statically; no execution.
- [ ] 1406. Draft the docs refresh script.
- [ ] 1407. Audit the docs refresh script for staleness and contradictions.
- [ ] 1408. Cross-check the docs refresh script against merged commits.
- [ ] 1409. Record the docs refresh script in the rollup with a commit pointer.
- [ ] 1410. Review the docs refresh script statically; no execution.
- [ ] 1411. Draft the docs check script.
- [ ] 1412. Audit the docs check script for staleness and contradictions.
- [ ] 1413. Cross-check the docs check script against merged commits.
- [ ] 1414. Record the docs check script in the rollup with a commit pointer.
- [ ] 1415. Review the docs check script statically; no execution.
- [ ] 1416. Draft the secret scanner.
- [ ] 1417. Audit the secret scanner for staleness and contradictions.
- [ ] 1418. Cross-check the secret scanner against merged commits.
- [ ] 1419. Record the secret scanner in the rollup with a commit pointer.
- [ ] 1420. Review the secret scanner statically; no execution.
- [ ] 1421. Draft the no-mock scanner.
- [ ] 1422. Audit the no-mock scanner for staleness and contradictions.
- [ ] 1423. Cross-check the no-mock scanner against merged commits.
- [ ] 1424. Record the no-mock scanner in the rollup with a commit pointer.
- [ ] 1425. Review the no-mock scanner statically; no execution.
- [ ] 1426. Draft the fixture scan script.
- [ ] 1427. Audit the fixture scan script for staleness and contradictions.
- [ ] 1428. Cross-check the fixture scan script against merged commits.
- [ ] 1429. Record the fixture scan script in the rollup with a commit pointer.
- [ ] 1430. Review the fixture scan script statically; no execution.
- [ ] 1431. Draft the upstream pin record.
- [ ] 1432. Audit the upstream pin record for staleness and contradictions.
- [ ] 1433. Cross-check the upstream pin record against merged commits.
- [ ] 1434. Record the upstream pin record in the rollup with a commit pointer.
- [ ] 1435. Review the upstream pin record statically; no execution.
- [ ] 1436. Draft captured log hygiene.
- [ ] 1437. Audit captured log hygiene for staleness and contradictions.
- [ ] 1438. Cross-check captured log hygiene against merged commits.
- [ ] 1439. Record captured log hygiene in the rollup with a commit pointer.
- [ ] 1440. Review captured log hygiene statically; no execution.
- [ ] 1441. Draft script argv validation.
- [ ] 1442. Audit script argv validation for staleness and contradictions.
- [ ] 1443. Cross-check script argv validation against merged commits.
- [ ] 1444. Record script argv validation in the rollup with a commit pointer.
- [ ] 1445. Review script argv validation statically; no execution.
- [ ] 1446. Draft script exit codes.
- [ ] 1447. Audit script exit codes for staleness and contradictions.
- [ ] 1448. Cross-check script exit codes against merged commits.
- [ ] 1449. Record script exit codes in the rollup with a commit pointer.
- [ ] 1450. Review script exit codes statically; no execution.

## B51 — CI and merge train (1451–1550)

- [ ] 1451. Draft the fmt/clippy/test matrix.
- [ ] 1452. Audit the fmt/clippy/test matrix for staleness and contradictions.
- [ ] 1453. Cross-check the fmt/clippy/test matrix against merged commits.
- [ ] 1454. Record the fmt/clippy/test matrix in the rollup with a commit pointer.
- [ ] 1455. Review the fmt/clippy/test matrix statically; no execution.
- [ ] 1456. Draft macOS and Ubuntu runners.
- [ ] 1457. Audit macOS and Ubuntu runners for staleness and contradictions.
- [ ] 1458. Cross-check macOS and Ubuntu runners against merged commits.
- [ ] 1459. Record macOS and Ubuntu runners in the rollup with a commit pointer.
- [ ] 1460. Review macOS and Ubuntu runners statically; no execution.
- [ ] 1461. Draft the docs consistency job.
- [ ] 1462. Audit the docs consistency job for staleness and contradictions.
- [ ] 1463. Cross-check the docs consistency job against merged commits.
- [ ] 1464. Record the docs consistency job in the rollup with a commit pointer.
- [ ] 1465. Review the docs consistency job statically; no execution.
- [ ] 1466. Draft the secret scan job.
- [ ] 1467. Audit the secret scan job for staleness and contradictions.
- [ ] 1468. Cross-check the secret scan job against merged commits.
- [ ] 1469. Record the secret scan job in the rollup with a commit pointer.
- [ ] 1470. Review the secret scan job statically; no execution.
- [ ] 1471. Draft the no-mock scan job.
- [ ] 1472. Audit the no-mock scan job for staleness and contradictions.
- [ ] 1473. Cross-check the no-mock scan job against merged commits.
- [ ] 1474. Record the no-mock scan job in the rollup with a commit pointer.
- [ ] 1475. Review the no-mock scan job statically; no execution.
- [ ] 1476. Draft the ledger drift check.
- [ ] 1477. Audit the ledger drift check for staleness and contradictions.
- [ ] 1478. Cross-check the ledger drift check against merged commits.
- [ ] 1479. Record the ledger drift check in the rollup with a commit pointer.
- [ ] 1480. Review the ledger drift check statically; no execution.
- [ ] 1481. Draft the task-count drift check.
- [ ] 1482. Audit the task-count drift check for staleness and contradictions.
- [ ] 1483. Cross-check the task-count drift check against merged commits.
- [ ] 1484. Record the task-count drift check in the rollup with a commit pointer.
- [ ] 1485. Review the task-count drift check statically; no execution.
- [ ] 1486. Draft PR template checks.
- [ ] 1487. Audit PR template checks for staleness and contradictions.
- [ ] 1488. Cross-check PR template checks against merged commits.
- [ ] 1489. Record PR template checks in the rollup with a commit pointer.
- [ ] 1490. Review PR template checks statically; no execution.
- [ ] 1491. Draft branch protection notes.
- [ ] 1492. Audit branch protection notes for staleness and contradictions.
- [ ] 1493. Cross-check branch protection notes against merged commits.
- [ ] 1494. Record branch protection notes in the rollup with a commit pointer.
- [ ] 1495. Review branch protection notes statically; no execution.
- [ ] 1496. Draft merge queue order.
- [ ] 1497. Audit merge queue order for staleness and contradictions.
- [ ] 1498. Cross-check merge queue order against merged commits.
- [ ] 1499. Record merge queue order in the rollup with a commit pointer.
- [ ] 1500. Review merge queue order statically; no execution.
- [ ] 1501. Draft the UNSTABLE triage record.
- [ ] 1502. Audit the UNSTABLE triage record for staleness and contradictions.
- [ ] 1503. Cross-check the UNSTABLE triage record against merged commits.
- [ ] 1504. Record the UNSTABLE triage record in the rollup with a commit pointer.
- [ ] 1505. Review the UNSTABLE triage record statically; no execution.
- [ ] 1506. Draft the CONFLICTING triage record.
- [ ] 1507. Audit the CONFLICTING triage record for staleness and contradictions.
- [ ] 1508. Cross-check the CONFLICTING triage record against merged commits.
- [ ] 1509. Record the CONFLICTING triage record in the rollup with a commit pointer.
- [ ] 1510. Review the CONFLICTING triage record statically; no execution.
- [ ] 1511. Draft the green-PR flag list.
- [ ] 1512. Audit the green-PR flag list for staleness and contradictions.
- [ ] 1513. Cross-check the green-PR flag list against merged commits.
- [ ] 1514. Record the green-PR flag list in the rollup with a commit pointer.
- [ ] 1515. Review the green-PR flag list statically; no execution.
- [ ] 1516. Draft the merge-log update.
- [ ] 1517. Audit the merge-log update for staleness and contradictions.
- [ ] 1518. Cross-check the merge-log update against merged commits.
- [ ] 1519. Record the merge-log update in the rollup with a commit pointer.
- [ ] 1520. Review the merge-log update statically; no execution.
- [ ] 1521. Draft the own-PR merge refusal.
- [ ] 1522. Audit the own-PR merge refusal for staleness and contradictions.
- [ ] 1523. Cross-check the own-PR merge refusal against merged commits.
- [ ] 1524. Record the own-PR merge refusal in the rollup with a commit pointer.
- [ ] 1525. Review the own-PR merge refusal statically; no execution.
- [ ] 1526. Draft the rebase policy.
- [ ] 1527. Audit the rebase policy for staleness and contradictions.
- [ ] 1528. Cross-check the rebase policy against merged commits.
- [ ] 1529. Record the rebase policy in the rollup with a commit pointer.
- [ ] 1530. Review the rebase policy statically; no execution.
- [ ] 1531. Draft CI cache cleanup.
- [ ] 1532. Audit CI cache cleanup for staleness and contradictions.
- [ ] 1533. Cross-check CI cache cleanup against merged commits.
- [ ] 1534. Record CI cache cleanup in the rollup with a commit pointer.
- [ ] 1535. Review CI cache cleanup statically; no execution.
- [ ] 1536. Draft artifact retention.
- [ ] 1537. Audit artifact retention for staleness and contradictions.
- [ ] 1538. Cross-check artifact retention against merged commits.
- [ ] 1539. Record artifact retention in the rollup with a commit pointer.
- [ ] 1540. Review artifact retention statically; no execution.
- [ ] 1541. Draft workflow permissions.
- [ ] 1542. Audit workflow permissions for staleness and contradictions.
- [ ] 1543. Cross-check workflow permissions against merged commits.
- [ ] 1544. Record workflow permissions in the rollup with a commit pointer.
- [ ] 1545. Review workflow permissions statically; no execution.
- [ ] 1546. Draft the required-check list.
- [ ] 1547. Audit the required-check list for staleness and contradictions.
- [ ] 1548. Cross-check the required-check list against merged commits.
- [ ] 1549. Record the required-check list in the rollup with a commit pointer.
- [ ] 1550. Review the required-check list statically; no execution.

## B52 — Docs and rollups (1551–1650)

- [ ] 1551. Draft `SPEC.md` scope sync.
- [ ] 1552. Audit `SPEC.md` scope sync for staleness and contradictions.
- [ ] 1553. Cross-check `SPEC.md` scope sync against merged commits.
- [ ] 1554. Record `SPEC.md` scope sync in the rollup with a commit pointer.
- [ ] 1555. Review `SPEC.md` scope sync statically; no execution.
- [ ] 1556. Draft `PLAN.md` milestone sync.
- [ ] 1557. Audit `PLAN.md` milestone sync for staleness and contradictions.
- [ ] 1558. Cross-check `PLAN.md` milestone sync against merged commits.
- [ ] 1559. Record `PLAN.md` milestone sync in the rollup with a commit pointer.
- [ ] 1560. Review `PLAN.md` milestone sync statically; no execution.
- [ ] 1561. Draft `TODO.md` box ticks.
- [ ] 1562. Audit `TODO.md` box ticks for staleness and contradictions.
- [ ] 1563. Cross-check `TODO.md` box ticks against merged commits.
- [ ] 1564. Record `TODO.md` box ticks in the rollup with a commit pointer.
- [ ] 1565. Review `TODO.md` box ticks statically; no execution.
- [ ] 1566. Draft `CHANGELOG.md` entries.
- [ ] 1567. Audit `CHANGELOG.md` entries for staleness and contradictions.
- [ ] 1568. Cross-check `CHANGELOG.md` entries against merged commits.
- [ ] 1569. Record `CHANGELOG.md` entries in the rollup with a commit pointer.
- [ ] 1570. Review `CHANGELOG.md` entries statically; no execution.
- [ ] 1571. Draft `FILEMAP.md` owner rows.
- [ ] 1572. Audit `FILEMAP.md` owner rows for staleness and contradictions.
- [ ] 1573. Cross-check `FILEMAP.md` owner rows against merged commits.
- [ ] 1574. Record `FILEMAP.md` owner rows in the rollup with a commit pointer.
- [ ] 1575. Review `FILEMAP.md` owner rows statically; no execution.
- [ ] 1576. Draft `README.md` status.
- [ ] 1577. Audit `README.md` status for staleness and contradictions.
- [ ] 1578. Cross-check `README.md` status against merged commits.
- [ ] 1579. Record `README.md` status in the rollup with a commit pointer.
- [ ] 1580. Review `README.md` status statically; no execution.
- [ ] 1581. Draft the `AGENTS.md` entry contract.
- [ ] 1582. Audit the `AGENTS.md` entry contract for staleness and contradictions.
- [ ] 1583. Cross-check the `AGENTS.md` entry contract against merged commits.
- [ ] 1584. Record the `AGENTS.md` entry contract in the rollup with a commit pointer.
- [ ] 1585. Review the `AGENTS.md` entry contract statically; no execution.
- [ ] 1586. Draft the `HANDOFF.md` refresh.
- [ ] 1587. Audit the `HANDOFF.md` refresh for staleness and contradictions.
- [ ] 1588. Cross-check the `HANDOFF.md` refresh against merged commits.
- [ ] 1589. Record the `HANDOFF.md` refresh in the rollup with a commit pointer.
- [ ] 1590. Review the `HANDOFF.md` refresh statically; no execution.
- [ ] 1591. Draft the `CONVERSION-LEDGER.md` rollup.
- [ ] 1592. Audit the `CONVERSION-LEDGER.md` rollup for staleness and contradictions.
- [ ] 1593. Cross-check the `CONVERSION-LEDGER.md` rollup against merged commits.
- [ ] 1594. Record the `CONVERSION-LEDGER.md` rollup in the rollup with a commit pointer.
- [ ] 1595. Review the `CONVERSION-LEDGER.md` rollup statically; no execution.
- [ ] 1596. Draft lane README rows.
- [ ] 1597. Audit lane README rows for staleness and contradictions.
- [ ] 1598. Cross-check lane README rows against merged commits.
- [ ] 1599. Record lane README rows in the rollup with a commit pointer.
- [ ] 1600. Review lane README rows statically; no execution.
- [ ] 1601. Draft start prompts.
- [ ] 1602. Audit start prompts for staleness and contradictions.
- [ ] 1603. Cross-check start prompts against merged commits.
- [ ] 1604. Record start prompts in the rollup with a commit pointer.
- [ ] 1605. Review start prompts statically; no execution.
- [ ] 1606. Draft task-index counts.
- [ ] 1607. Audit task-index counts for staleness and contradictions.
- [ ] 1608. Cross-check task-index counts against merged commits.
- [ ] 1609. Record task-index counts in the rollup with a commit pointer.
- [ ] 1610. Review task-index counts statically; no execution.
- [ ] 1611. Draft the assignments map.
- [ ] 1612. Audit the assignments map for staleness and contradictions.
- [ ] 1613. Cross-check the assignments map against merged commits.
- [ ] 1614. Record the assignments map in the rollup with a commit pointer.
- [ ] 1615. Review the assignments map statically; no execution.
- [ ] 1616. Draft glossary terms.
- [ ] 1617. Audit glossary terms for staleness and contradictions.
- [ ] 1618. Cross-check glossary terms against merged commits.
- [ ] 1619. Record glossary terms in the rollup with a commit pointer.
- [ ] 1620. Review glossary terms statically; no execution.
- [ ] 1621. Draft the architecture note.
- [ ] 1622. Audit the architecture note for staleness and contradictions.
- [ ] 1623. Cross-check the architecture note against merged commits.
- [ ] 1624. Record the architecture note in the rollup with a commit pointer.
- [ ] 1625. Review the architecture note statically; no execution.
- [ ] 1626. Draft the divergence record.
- [ ] 1627. Audit the divergence record for staleness and contradictions.
- [ ] 1628. Cross-check the divergence record against merged commits.
- [ ] 1629. Record the divergence record in the rollup with a commit pointer.
- [ ] 1630. Review the divergence record statically; no execution.
- [ ] 1631. Draft research note structure.
- [ ] 1632. Audit research note structure for staleness and contradictions.
- [ ] 1633. Cross-check research note structure against merged commits.
- [ ] 1634. Record research note structure in the rollup with a commit pointer.
- [ ] 1635. Review research note structure statically; no execution.
- [ ] 1636. Draft the evidence index.
- [ ] 1637. Audit the evidence index for staleness and contradictions.
- [ ] 1638. Cross-check the evidence index against merged commits.
- [ ] 1639. Record the evidence index in the rollup with a commit pointer.
- [ ] 1640. Review the evidence index statically; no execution.
- [ ] 1641. Draft the doc link check.
- [ ] 1642. Audit the doc link check for staleness and contradictions.
- [ ] 1643. Cross-check the doc link check against merged commits.
- [ ] 1644. Record the doc link check in the rollup with a commit pointer.
- [ ] 1645. Review the doc link check statically; no execution.
- [ ] 1646. Draft doc date stamps.
- [ ] 1647. Audit doc date stamps for staleness and contradictions.
- [ ] 1648. Cross-check doc date stamps against merged commits.
- [ ] 1649. Record doc date stamps in the rollup with a commit pointer.
- [ ] 1650. Review doc date stamps statically; no execution.

## B53 — Desktop and TUI (1651–1750)

- [ ] 1651. Implement desktop runtime state.
- [ ] 1652. Test desktop runtime state: edge cases, error text, and a failing-path guard.
- [ ] 1653. Record evidence for desktop runtime state under `verification/`.
- [ ] 1654. Audit desktop runtime state against pinned upstream `a6d60ed`.
- [ ] 1655. Document desktop runtime state: limits, failure mode, and rollback.
- [ ] 1656. Implement the desktop entry point.
- [ ] 1657. Test the desktop entry point: edge cases, error text, and a failing-path guard.
- [ ] 1658. Record evidence for the desktop entry point under `verification/`.
- [ ] 1659. Audit the desktop entry point against pinned upstream `a6d60ed`.
- [ ] 1660. Document the desktop entry point: limits, failure mode, and rollback.
- [ ] 1661. Implement TUI alternate-screen restore.
- [ ] 1662. Test TUI alternate-screen restore: edge cases, error text, and a failing-path guard.
- [ ] 1663. Record evidence for TUI alternate-screen restore under `verification/`.
- [ ] 1664. Audit TUI alternate-screen restore against pinned upstream `a6d60ed`.
- [ ] 1665. Document TUI alternate-screen restore: limits, failure mode, and rollback.
- [ ] 1666. Implement TUI raw-mode restore.
- [ ] 1667. Test TUI raw-mode restore: edge cases, error text, and a failing-path guard.
- [ ] 1668. Record evidence for TUI raw-mode restore under `verification/`.
- [ ] 1669. Audit TUI raw-mode restore against pinned upstream `a6d60ed`.
- [ ] 1670. Document TUI raw-mode restore: limits, failure mode, and rollback.
- [ ] 1671. Implement TUI mouse disable.
- [ ] 1672. Test TUI mouse disable: edge cases, error text, and a failing-path guard.
- [ ] 1673. Record evidence for TUI mouse disable under `verification/`.
- [ ] 1674. Audit TUI mouse disable against pinned upstream `a6d60ed`.
- [ ] 1675. Document TUI mouse disable: limits, failure mode, and rollback.
- [ ] 1676. Implement TUI signal handling.
- [ ] 1677. Test TUI signal handling: edge cases, error text, and a failing-path guard.
- [ ] 1678. Record evidence for TUI signal handling under `verification/`.
- [ ] 1679. Audit TUI signal handling against pinned upstream `a6d60ed`.
- [ ] 1680. Document TUI signal handling: limits, failure mode, and rollback.
- [ ] 1681. Implement TUI panic restore.
- [ ] 1682. Test TUI panic restore: edge cases, error text, and a failing-path guard.
- [ ] 1683. Record evidence for TUI panic restore under `verification/`.
- [ ] 1684. Audit TUI panic restore against pinned upstream `a6d60ed`.
- [ ] 1685. Document TUI panic restore: limits, failure mode, and rollback.
- [ ] 1686. Implement the shared runtime with CLI.
- [ ] 1687. Test the shared runtime with CLI: edge cases, error text, and a failing-path guard.
- [ ] 1688. Record evidence for the shared runtime with CLI under `verification/`.
- [ ] 1689. Audit the shared runtime with CLI against pinned upstream `a6d60ed`.
- [ ] 1690. Document the shared runtime with CLI: limits, failure mode, and rollback.
- [ ] 1691. Implement the TUI session picker.
- [ ] 1692. Test the TUI session picker: edge cases, error text, and a failing-path guard.
- [ ] 1693. Record evidence for the TUI session picker under `verification/`.
- [ ] 1694. Audit the TUI session picker against pinned upstream `a6d60ed`.
- [ ] 1695. Document the TUI session picker: limits, failure mode, and rollback.
- [ ] 1696. Implement the TUI approval prompt.
- [ ] 1697. Test the TUI approval prompt: edge cases, error text, and a failing-path guard.
- [ ] 1698. Record evidence for the TUI approval prompt under `verification/`.
- [ ] 1699. Audit the TUI approval prompt against pinned upstream `a6d60ed`.
- [ ] 1700. Document the TUI approval prompt: limits, failure mode, and rollback.
- [ ] 1701. Implement TUI transcript rendering.
- [ ] 1702. Test TUI transcript rendering: edge cases, error text, and a failing-path guard.
- [ ] 1703. Record evidence for TUI transcript rendering under `verification/`.
- [ ] 1704. Audit TUI transcript rendering against pinned upstream `a6d60ed`.
- [ ] 1705. Document TUI transcript rendering: limits, failure mode, and rollback.
- [ ] 1706. Implement the TUI status line.
- [ ] 1707. Test the TUI status line: edge cases, error text, and a failing-path guard.
- [ ] 1708. Record evidence for the TUI status line under `verification/`.
- [ ] 1709. Audit the TUI status line against pinned upstream `a6d60ed`.
- [ ] 1710. Document the TUI status line: limits, failure mode, and rollback.
- [ ] 1711. Implement TUI resize handling.
- [ ] 1712. Test TUI resize handling: edge cases, error text, and a failing-path guard.
- [ ] 1713. Record evidence for TUI resize handling under `verification/`.
- [ ] 1714. Audit TUI resize handling against pinned upstream `a6d60ed`.
- [ ] 1715. Document TUI resize handling: limits, failure mode, and rollback.
- [ ] 1716. Implement the TUI no-TTY refusal.
- [ ] 1717. Test the TUI no-TTY refusal: edge cases, error text, and a failing-path guard.
- [ ] 1718. Record evidence for the TUI no-TTY refusal under `verification/`.
- [ ] 1719. Audit the TUI no-TTY refusal against pinned upstream `a6d60ed`.
- [ ] 1720. Document the TUI no-TTY refusal: limits, failure mode, and rollback.
- [ ] 1721. Implement desktop packaging notes.
- [ ] 1722. Test desktop packaging notes: edge cases, error text, and a failing-path guard.
- [ ] 1723. Record evidence for desktop packaging notes under `verification/`.
- [ ] 1724. Audit desktop packaging notes against pinned upstream `a6d60ed`.
- [ ] 1725. Document desktop packaging notes: limits, failure mode, and rollback.
- [ ] 1726. Implement the desktop config path.
- [ ] 1727. Test the desktop config path: edge cases, error text, and a failing-path guard.
- [ ] 1728. Record evidence for the desktop config path under `verification/`.
- [ ] 1729. Audit the desktop config path against pinned upstream `a6d60ed`.
- [ ] 1730. Document the desktop config path: limits, failure mode, and rollback.
- [ ] 1731. Implement the desktop update check.
- [ ] 1732. Test the desktop update check: edge cases, error text, and a failing-path guard.
- [ ] 1733. Record evidence for the desktop update check under `verification/`.
- [ ] 1734. Audit the desktop update check against pinned upstream `a6d60ed`.
- [ ] 1735. Document the desktop update check: limits, failure mode, and rollback.
- [ ] 1736. Implement desktop crash log redaction.
- [ ] 1737. Test desktop crash log redaction: edge cases, error text, and a failing-path guard.
- [ ] 1738. Record evidence for desktop crash log redaction under `verification/`.
- [ ] 1739. Audit desktop crash log redaction against pinned upstream `a6d60ed`.
- [ ] 1740. Document desktop crash log redaction: limits, failure mode, and rollback.
- [ ] 1741. Implement desktop autostart.
- [ ] 1742. Test desktop autostart: edge cases, error text, and a failing-path guard.
- [ ] 1743. Record evidence for desktop autostart under `verification/`.
- [ ] 1744. Audit desktop autostart against pinned upstream `a6d60ed`.
- [ ] 1745. Document desktop autostart: limits, failure mode, and rollback.
- [ ] 1746. Implement the desktop parity note.
- [ ] 1747. Test the desktop parity note: edge cases, error text, and a failing-path guard.
- [ ] 1748. Record evidence for the desktop parity note under `verification/`.
- [ ] 1749. Audit the desktop parity note against pinned upstream `a6d60ed`.
- [ ] 1750. Document the desktop parity note: limits, failure mode, and rollback.

## B54 — Security (1751–1850)

- [ ] 1751. Implement secret redaction in `Debug`.
- [ ] 1752. Test secret redaction in `Debug`: edge cases, error text, and a failing-path guard.
- [ ] 1753. Record evidence for secret redaction in `Debug` under `verification/`.
- [ ] 1754. Audit secret redaction in `Debug` against pinned upstream `a6d60ed`.
- [ ] 1755. Document secret redaction in `Debug`: limits, failure mode, and rollback.
- [ ] 1756. Implement secret redaction in errors.
- [ ] 1757. Test secret redaction in errors: edge cases, error text, and a failing-path guard.
- [ ] 1758. Record evidence for secret redaction in errors under `verification/`.
- [ ] 1759. Audit secret redaction in errors against pinned upstream `a6d60ed`.
- [ ] 1760. Document secret redaction in errors: limits, failure mode, and rollback.
- [ ] 1761. Implement secret redaction in logs.
- [ ] 1762. Test secret redaction in logs: edge cases, error text, and a failing-path guard.
- [ ] 1763. Record evidence for secret redaction in logs under `verification/`.
- [ ] 1764. Audit secret redaction in logs against pinned upstream `a6d60ed`.
- [ ] 1765. Document secret redaction in logs: limits, failure mode, and rollback.
- [ ] 1766. Implement the fixture secret scan.
- [ ] 1767. Test the fixture secret scan: edge cases, error text, and a failing-path guard.
- [ ] 1768. Record evidence for the fixture secret scan under `verification/`.
- [ ] 1769. Audit the fixture secret scan against pinned upstream `a6d60ed`.
- [ ] 1770. Document the fixture secret scan: limits, failure mode, and rollback.
- [ ] 1771. Implement control-character sanitization.
- [ ] 1772. Test control-character sanitization: edge cases, error text, and a failing-path guard.
- [ ] 1773. Record evidence for control-character sanitization under `verification/`.
- [ ] 1774. Audit control-character sanitization against pinned upstream `a6d60ed`.
- [ ] 1775. Document control-character sanitization: limits, failure mode, and rollback.
- [ ] 1776. Implement terminal argv-only execution.
- [ ] 1777. Test terminal argv-only execution: edge cases, error text, and a failing-path guard.
- [ ] 1778. Record evidence for terminal argv-only execution under `verification/`.
- [ ] 1779. Audit terminal argv-only execution against pinned upstream `a6d60ed`.
- [ ] 1780. Document terminal argv-only execution: limits, failure mode, and rollback.
- [ ] 1781. Implement the environment allowlist.
- [ ] 1782. Test the environment allowlist: edge cases, error text, and a failing-path guard.
- [ ] 1783. Record evidence for the environment allowlist under `verification/`.
- [ ] 1784. Audit the environment allowlist against pinned upstream `a6d60ed`.
- [ ] 1785. Document the environment allowlist: limits, failure mode, and rollback.
- [ ] 1786. Implement output caps.
- [ ] 1787. Test output caps: edge cases, error text, and a failing-path guard.
- [ ] 1788. Record evidence for output caps under `verification/`.
- [ ] 1789. Audit output caps against pinned upstream `a6d60ed`.
- [ ] 1790. Document output caps: limits, failure mode, and rollback.
- [ ] 1791. Implement path traversal rejection.
- [ ] 1792. Test path traversal rejection: edge cases, error text, and a failing-path guard.
- [ ] 1793. Record evidence for path traversal rejection under `verification/`.
- [ ] 1794. Audit path traversal rejection against pinned upstream `a6d60ed`.
- [ ] 1795. Document path traversal rejection: limits, failure mode, and rollback.
- [ ] 1796. Implement symlink escape rejection.
- [ ] 1797. Test symlink escape rejection: edge cases, error text, and a failing-path guard.
- [ ] 1798. Record evidence for symlink escape rejection under `verification/`.
- [ ] 1799. Audit symlink escape rejection against pinned upstream `a6d60ed`.
- [ ] 1800. Document symlink escape rejection: limits, failure mode, and rollback.
- [ ] 1801. Implement device-file rejection.
- [ ] 1802. Test device-file rejection: edge cases, error text, and a failing-path guard.
- [ ] 1803. Record evidence for device-file rejection under `verification/`.
- [ ] 1804. Audit device-file rejection against pinned upstream `a6d60ed`.
- [ ] 1805. Document device-file rejection: limits, failure mode, and rollback.
- [ ] 1806. Implement secret-file rejection.
- [ ] 1807. Test secret-file rejection: edge cases, error text, and a failing-path guard.
- [ ] 1808. Record evidence for secret-file rejection under `verification/`.
- [ ] 1809. Audit secret-file rejection against pinned upstream `a6d60ed`.
- [ ] 1810. Document secret-file rejection: limits, failure mode, and rollback.
- [ ] 1811. Implement the approval fail-closed default.
- [ ] 1812. Test the approval fail-closed default: edge cases, error text, and a failing-path guard.
- [ ] 1813. Record evidence for the approval fail-closed default under `verification/`.
- [ ] 1814. Audit the approval fail-closed default against pinned upstream `a6d60ed`.
- [ ] 1815. Document the approval fail-closed default: limits, failure mode, and rollback.
- [ ] 1816. Implement TLS validation.
- [ ] 1817. Test TLS validation: edge cases, error text, and a failing-path guard.
- [ ] 1818. Record evidence for TLS validation under `verification/`.
- [ ] 1819. Audit TLS validation against pinned upstream `a6d60ed`.
- [ ] 1820. Document TLS validation: limits, failure mode, and rollback.
- [ ] 1821. Implement proxy config handling.
- [ ] 1822. Test proxy config handling: edge cases, error text, and a failing-path guard.
- [ ] 1823. Record evidence for proxy config handling under `verification/`.
- [ ] 1824. Audit proxy config handling against pinned upstream `a6d60ed`.
- [ ] 1825. Document proxy config handling: limits, failure mode, and rollback.
- [ ] 1826. Implement telemetry opt-in.
- [ ] 1827. Test telemetry opt-in: edge cases, error text, and a failing-path guard.
- [ ] 1828. Record evidence for telemetry opt-in under `verification/`.
- [ ] 1829. Audit telemetry opt-in against pinned upstream `a6d60ed`.
- [ ] 1830. Document telemetry opt-in: limits, failure mode, and rollback.
- [ ] 1831. Implement credential store access.
- [ ] 1832. Test credential store access: edge cases, error text, and a failing-path guard.
- [ ] 1833. Record evidence for credential store access under `verification/`.
- [ ] 1834. Audit credential store access against pinned upstream `a6d60ed`.
- [ ] 1835. Document credential store access: limits, failure mode, and rollback.
- [ ] 1836. Implement auth file permissions.
- [ ] 1837. Test auth file permissions: edge cases, error text, and a failing-path guard.
- [ ] 1838. Record evidence for auth file permissions under `verification/`.
- [ ] 1839. Audit auth file permissions against pinned upstream `a6d60ed`.
- [ ] 1840. Document auth file permissions: limits, failure mode, and rollback.
- [ ] 1841. Implement token refresh singleflight.
- [ ] 1842. Test token refresh singleflight: edge cases, error text, and a failing-path guard.
- [ ] 1843. Record evidence for token refresh singleflight under `verification/`.
- [ ] 1844. Audit token refresh singleflight against pinned upstream `a6d60ed`.
- [ ] 1845. Document token refresh singleflight: limits, failure mode, and rollback.
- [ ] 1846. Implement the security review checklist.
- [ ] 1847. Test the security review checklist: edge cases, error text, and a failing-path guard.
- [ ] 1848. Record evidence for the security review checklist under `verification/`.
- [ ] 1849. Audit the security review checklist against pinned upstream `a6d60ed`.
- [ ] 1850. Document the security review checklist: limits, failure mode, and rollback.

## B55 — Compatibility (1851–1950)

- [ ] 1851. Draft the `~/.hermes` layout parity.
- [ ] 1852. Audit the `~/.hermes` layout parity for staleness and contradictions.
- [ ] 1853. Cross-check the `~/.hermes` layout parity against merged commits.
- [ ] 1854. Record the `~/.hermes` layout parity in the rollup with a commit pointer.
- [ ] 1855. Review the `~/.hermes` layout parity statically; no execution.
- [ ] 1856. Draft `config.yaml` round-trip parity.
- [ ] 1857. Audit `config.yaml` round-trip parity for staleness and contradictions.
- [ ] 1858. Cross-check `config.yaml` round-trip parity against merged commits.
- [ ] 1859. Record `config.yaml` round-trip parity in the rollup with a commit pointer.
- [ ] 1860. Review `config.yaml` round-trip parity statically; no execution.
- [ ] 1861. Draft `.env` parity.
- [ ] 1862. Audit `.env` parity for staleness and contradictions.
- [ ] 1863. Cross-check `.env` parity against merged commits.
- [ ] 1864. Record `.env` parity in the rollup with a commit pointer.
- [ ] 1865. Review `.env` parity statically; no execution.
- [ ] 1866. Draft `auth.json` parity.
- [ ] 1867. Audit `auth.json` parity for staleness and contradictions.
- [ ] 1868. Cross-check `auth.json` parity against merged commits.
- [ ] 1869. Record `auth.json` parity in the rollup with a commit pointer.
- [ ] 1870. Review `auth.json` parity statically; no execution.
- [ ] 1871. Draft `state.db` schema parity.
- [ ] 1872. Audit `state.db` schema parity for staleness and contradictions.
- [ ] 1873. Cross-check `state.db` schema parity against merged commits.
- [ ] 1874. Record `state.db` schema parity in the rollup with a commit pointer.
- [ ] 1875. Review `state.db` schema parity statically; no execution.
- [ ] 1876. Draft session file parity.
- [ ] 1877. Audit session file parity for staleness and contradictions.
- [ ] 1878. Cross-check session file parity against merged commits.
- [ ] 1879. Record session file parity in the rollup with a commit pointer.
- [ ] 1880. Review session file parity statically; no execution.
- [ ] 1881. Draft skills directory parity.
- [ ] 1882. Audit skills directory parity for staleness and contradictions.
- [ ] 1883. Cross-check skills directory parity against merged commits.
- [ ] 1884. Record skills directory parity in the rollup with a commit pointer.
- [ ] 1885. Review skills directory parity statically; no execution.
- [ ] 1886. Draft plugins directory parity.
- [ ] 1887. Audit plugins directory parity for staleness and contradictions.
- [ ] 1888. Cross-check plugins directory parity against merged commits.
- [ ] 1889. Record plugins directory parity in the rollup with a commit pointer.
- [ ] 1890. Review plugins directory parity statically; no execution.
- [ ] 1891. Draft environment precedence parity.
- [ ] 1892. Audit environment precedence parity for staleness and contradictions.
- [ ] 1893. Cross-check environment precedence parity against merged commits.
- [ ] 1894. Record environment precedence parity in the rollup with a commit pointer.
- [ ] 1895. Review environment precedence parity statically; no execution.
- [ ] 1896. Draft timezone behavior parity.
- [ ] 1897. Audit timezone behavior parity for staleness and contradictions.
- [ ] 1898. Cross-check timezone behavior parity against merged commits.
- [ ] 1899. Record timezone behavior parity in the rollup with a commit pointer.
- [ ] 1900. Review timezone behavior parity statically; no execution.
- [ ] 1901. Draft fail-open/fail-closed records.
- [ ] 1902. Audit fail-open/fail-closed records for staleness and contradictions.
- [ ] 1903. Cross-check fail-open/fail-closed records against merged commits.
- [ ] 1904. Record fail-open/fail-closed records in the rollup with a commit pointer.
- [ ] 1905. Review fail-open/fail-closed records statically; no execution.
- [ ] 1906. Draft newer-schema refusal.
- [ ] 1907. Audit newer-schema refusal for staleness and contradictions.
- [ ] 1908. Cross-check newer-schema refusal against merged commits.
- [ ] 1909. Record newer-schema refusal in the rollup with a commit pointer.
- [ ] 1910. Review newer-schema refusal statically; no execution.
- [ ] 1911. Draft the destructive migration guard.
- [ ] 1912. Audit the destructive migration guard for staleness and contradictions.
- [ ] 1913. Cross-check the destructive migration guard against merged commits.
- [ ] 1914. Record the destructive migration guard in the rollup with a commit pointer.
- [ ] 1915. Review the destructive migration guard statically; no execution.
- [ ] 1916. Draft backup naming.
- [ ] 1917. Audit backup naming for staleness and contradictions.
- [ ] 1918. Cross-check backup naming against merged commits.
- [ ] 1919. Record backup naming in the rollup with a commit pointer.
- [ ] 1920. Review backup naming statically; no execution.
- [ ] 1921. Draft import from Python state.
- [ ] 1922. Audit import from Python state for staleness and contradictions.
- [ ] 1923. Cross-check import from Python state against merged commits.
- [ ] 1924. Record import from Python state in the rollup with a commit pointer.
- [ ] 1925. Review import from Python state statically; no execution.
- [ ] 1926. Draft export to Python state.
- [ ] 1927. Audit export to Python state for staleness and contradictions.
- [ ] 1928. Cross-check export to Python state against merged commits.
- [ ] 1929. Record export to Python state in the rollup with a commit pointer.
- [ ] 1930. Review export to Python state statically; no execution.
- [ ] 1931. Draft file mode and umask.
- [ ] 1932. Audit file mode and umask for staleness and contradictions.
- [ ] 1933. Cross-check file mode and umask against merged commits.
- [ ] 1934. Record file mode and umask in the rollup with a commit pointer.
- [ ] 1935. Review file mode and umask statically; no execution.
- [ ] 1936. Draft line-ending normalization.
- [ ] 1937. Audit line-ending normalization for staleness and contradictions.
- [ ] 1938. Cross-check line-ending normalization against merged commits.
- [ ] 1939. Record line-ending normalization in the rollup with a commit pointer.
- [ ] 1940. Review line-ending normalization statically; no execution.
- [ ] 1941. Draft unicode and homoglyph handling.
- [ ] 1942. Audit unicode and homoglyph handling for staleness and contradictions.
- [ ] 1943. Cross-check unicode and homoglyph handling against merged commits.
- [ ] 1944. Record unicode and homoglyph handling in the rollup with a commit pointer.
- [ ] 1945. Review unicode and homoglyph handling statically; no execution.
- [ ] 1946. Draft read-only-edit semantics.
- [ ] 1947. Audit read-only-edit semantics for staleness and contradictions.
- [ ] 1948. Cross-check read-only-edit semantics against merged commits.
- [ ] 1949. Record read-only-edit semantics in the rollup with a commit pointer.
- [ ] 1950. Review read-only-edit semantics statically; no execution.

## B56 — Release (1951–2000)

- [ ] 1951. Draft the tag and changelog match.
- [ ] 1952. Audit the tag and changelog match for staleness and contradictions.
- [ ] 1953. Cross-check the tag and changelog match against merged commits.
- [ ] 1954. Record the tag and changelog match in the rollup with a commit pointer.
- [ ] 1955. Review the tag and changelog match statically; no execution.
- [ ] 1956. Draft the release gate record.
- [ ] 1957. Audit the release gate record for staleness and contradictions.
- [ ] 1958. Cross-check the release gate record against merged commits.
- [ ] 1959. Record the release gate record in the rollup with a commit pointer.
- [ ] 1960. Review the release gate record statically; no execution.
- [ ] 1961. Draft binary size measurement.
- [ ] 1962. Audit binary size measurement for staleness and contradictions.
- [ ] 1963. Cross-check binary size measurement against merged commits.
- [ ] 1964. Record binary size measurement in the rollup with a commit pointer.
- [ ] 1965. Review binary size measurement statically; no execution.
- [ ] 1966. Draft startup time measurement.
- [ ] 1967. Audit startup time measurement for staleness and contradictions.
- [ ] 1968. Cross-check startup time measurement against merged commits.
- [ ] 1969. Record startup time measurement in the rollup with a commit pointer.
- [ ] 1970. Review startup time measurement statically; no execution.
- [ ] 1971. Draft RSS measurement.
- [ ] 1972. Audit RSS measurement for staleness and contradictions.
- [ ] 1973. Cross-check RSS measurement against merged commits.
- [ ] 1974. Record RSS measurement in the rollup with a commit pointer.
- [ ] 1975. Review RSS measurement statically; no execution.
- [ ] 1976. Draft the parity percentage statement.
- [ ] 1977. Audit the parity percentage statement for staleness and contradictions.
- [ ] 1978. Cross-check the parity percentage statement against merged commits.
- [ ] 1979. Record the parity percentage statement in the rollup with a commit pointer.
- [ ] 1980. Review the parity percentage statement statically; no execution.
- [ ] 1981. Draft the known-gaps statement.
- [ ] 1982. Audit the known-gaps statement for staleness and contradictions.
- [ ] 1983. Cross-check the known-gaps statement against merged commits.
- [ ] 1984. Record the known-gaps statement in the rollup with a commit pointer.
- [ ] 1985. Review the known-gaps statement statically; no execution.
- [ ] 1986. Draft the pin and date stamp.
- [ ] 1987. Audit the pin and date stamp for staleness and contradictions.
- [ ] 1988. Cross-check the pin and date stamp against merged commits.
- [ ] 1989. Record the pin and date stamp in the rollup with a commit pointer.
- [ ] 1990. Review the pin and date stamp statically; no execution.
- [ ] 1991. Draft the packaging layout.
- [ ] 1992. Audit the packaging layout for staleness and contradictions.
- [ ] 1993. Cross-check the packaging layout against merged commits.
- [ ] 1994. Record the packaging layout in the rollup with a commit pointer.
- [ ] 1995. Review the packaging layout statically; no execution.
- [ ] 1996. Draft archive contents.
- [ ] 1997. Audit archive contents for staleness and contradictions.
- [ ] 1998. Cross-check archive contents against merged commits.
- [ ] 1999. Record archive contents in the rollup with a commit pointer.
- [ ] 2000. Review archive contents statically; no execution.

