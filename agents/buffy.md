# Buffy — 490 tasks (370 B + 30 Lyra + 30 Rowan + 60 Lapis)

Owner: Buffy. Branch prefix: `agent/buffy/`.
Read [`RULES.md`](../RULES.md), [`ASSIGNMENTS.md`](ASSIGNMENTS.md), [`SPEC.md`](../SPEC.md),
and [`research/option-b/week-one.md`](../research/option-b/week-one.md) first.

Owned paths: root manifests, `SPEC.md`, `PLAN.md`, `TODO.md`, `RULES.md`,
`FILEMAP.md`, `AGENTS.md`, `agents/**`, `verification/**`, `research/**`,
`upstream/**`, `tools/**`, `.github/**`.

Buffy owns the base, contracts, merge train, and evidence, plus the three lanes
adopted on 2026-12-06: [`lyra.md`](lyra.md) 30 (foundation, config, state),
[`rowan.md`](rowan.md) 30 (CLI), [`lapis.md`](lapis.md) 60 (providers,
prompt/context). Those files remain the work orders; this file lists them as
adopted. Loop/turn/event/approval paths stay with the W ledger
([`vibe-2.md`](vibe-2.md)); Buffy does not take them (Codex's 300 seed boxes
are superseded there, not duplicated).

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

- [ ] 111. Refresh the H0–H9 rollup counts against the current Hermes checkbox state.
- [ ] 112. Record the #186 replay-cap reconcile in the gateway rows.
- [ ] 113. Record the #187 ACP evidence in the H7 rows.
- [ ] 114. Record the #188 cron evidence in the H6 rows.
- [ ] 115. Record the #189 harness hardening in the H0/H2 rows.
- [ ] 116. Record the #190 second rollup in the H9 rows.
- [ ] 117. Refresh the open-PR paragraph after every merge wave.
- [ ] 118. Verify no BLOCKED row is recorded as PASS.
- [ ] 119. Verify every verdict cites committed evidence or an open PR.
- [ ] 120. Add a static review matrix for tasks 111–120.

## B16 — Known-gaps upkeep (121–130)

Branch: `agent/buffy/b16-gaps`

- [ ] 121. Reconcile the gap index against the current status-matrix BLOCKED rows.
- [ ] 122. Record the gateway replay-ring deviation status (§316 follow-up).
- [ ] 123. Record the cron-runtime gap status after H16 evidence.
- [ ] 124. Record the live-ACP-client gap status after H17 evidence.
- [ ] 125. Record the live-evidence gap status (H3 31–37 still blocked).
- [ ] 126. Close gap rows cleared by merged waves with the clearing PR cited.
- [ ] 127. Verify no gap is closed by fixture-only evidence where runtime is required.
- [ ] 128. Verify the H1/H2 fixture TODO rows match current fixture state.
- [ ] 129. Date-stamp every known-gaps refresh with the main commit.
- [ ] 130. Add a static review matrix for tasks 121–130.

## B17 — Docs-gate upkeep (131–140)

Branch: `agent/buffy/b17-docsgate`

- [ ] 131. Verify xtask docs-gate count table matches all six lane headers.
- [ ] 132. Add the Buffy 370 count to the docs-gate table.
- [ ] 133. Scan `agents/**` for broken relative links (report only, CI verifies).
- [ ] 134. Scan `verification/**` for broken relative links.
- [ ] 135. Scan `research/**` for broken relative links.
- [ ] 136. Verify lane headers state the correct task count and ranges.
- [ ] 137. Verify TASK-INDEX totals equal the sum of lane-file counts.
- [ ] 138. Document the docs-gate failure triage (counts vs links).
- [ ] 139. Verify the PR template still lists package ID, task IDs, results, gaps.
- [ ] 140. Add a static review matrix for tasks 131–140.

## B18 — TASK-INDEX upkeep (141–150)

Branch: `agent/buffy/b18-taskindex`

- [ ] 141. Update TASK-INDEX active total to 10370 (Buffy 370 + 5 × 2000).
- [ ] 142. Verify per-lane rows match lane-file headers.
- [ ] 143. Verify the archived-lane counts (Lyra 30, Rowan 30, Lapis 60, Codex 300).
- [ ] 144. Refresh the next-open-ranges section after every merge wave.
- [ ] 145. Record superseded PRs (#69–#75, #102–#103 → #136/#137) in the index notes.
- [ ] 146. Verify no task range overlaps another lane's files.
- [ ] 147. Verify the dependency-order section matches merged contracts.
- [ ] 148. Date-stamp the TASK-INDEX refresh with the main commit.
- [ ] 149. Cross-check TASK-INDEX against ASSIGNMENTS ownership map.
- [ ] 150. Add a static review matrix for tasks 141–150.

## B19 — Lane-file audits (151–160)

Branch: `agent/buffy/b19-laneaudit`

- [ ] 151. Verify O1 numbering is sequential 1..2000 with no gaps.
- [ ] 152. Verify O2 numbering is sequential 1..2000 with no gaps.
- [ ] 153. Verify Hermes numbering is sequential 1..2000 with no gaps.
- [ ] 154. Verify Vibe-1 numbering is sequential 1..2000 with no gaps.
- [ ] 155. Verify Vibe-2 numbering is sequential 1..2000 with no gaps.
- [ ] 156. Verify Buffy numbering is sequential 1..370 with no gaps.
- [ ] 157. Audit open-PR branches against `agent/<name>/<pkg>-<slug>`.
- [ ] 158. Flag any lane file touching another lane's owned paths.
- [ ] 159. Verify each lane file carries the execution-disabled note.
- [ ] 160. Add a static review matrix for tasks 151–160.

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

- [ ] 211. Verify ASSIGNMENTS ownership map matches TASK-INDEX rows.
- [ ] 212. Verify the adopted lanes (`lyra.md`, `rowan.md`, `lapis.md`) are active and no path is frozen.
- [ ] 213. Verify Vibe-2 owns loop/turn/event/approval/dispatch paths.
- [ ] 214. Record the maintainer-close rule for Codex/Lapis PRs.
- [ ] 215. Refresh next-open-ranges after every merge wave.
- [ ] 216. Verify branch-format docs match the audited convention.
- [ ] 217. Verify no active task maps to two owners.
- [ ] 218. Verify new Buffy blocks list only Buffy-owned paths.
- [ ] 219. Date-stamp the ASSIGNMENTS refresh with the main commit.
- [ ] 220. Add a static review matrix for tasks 211–220.

## B26 — Start-prompt upkeep (221–230)

Branch: `agent/buffy/b26-prompts`

- [ ] 221. Verify every start prompt requires `ponytail` + `caveman` + gateway MCP.
- [ ] 222. Verify every start prompt carries the no-execution rule.
- [ ] 223. Add the Vibe-2 start prompt if a second Vibe lane stands up.
- [ ] 224. Point the Codex prompt at the W ledger; mark `codex.md` superseded.
- [ ] 225. Verify prompt branch prefixes match `agent/<lane>/...`.
- [ ] 226. Verify prompts forbid pushing `main`.
- [ ] 227. Sync prompt task-file pointers with renamed lane files.
- [ ] 228. Verify Hermes prompt keeps the verification-only constraint.
- [ ] 229. Verify Vibe prompt keeps the no-invented-work constraint.
- [ ] 230. Add a static review matrix for tasks 221–230.

## B27 — Rules upkeep (231–240)

Branch: `agent/buffy/b27-rules`

- [ ] 231. Verify RULES §0.1 no-execution text is unambiguous.
- [ ] 232. Verify the lane-path ownership table matches ASSIGNMENTS.
- [ ] 233. Verify the branch-naming rule matches audited practice.
- [ ] 234. Verify the merge-queue policy reflects auto-merge reality.
- [ ] 235. Add the auto-merge eligibility rule to RULES.
- [ ] 236. Add the own-PR-merge prohibition to RULES.
- [ ] 237. Verify RULES cache-cleanup rule (no target/, no caches in repo).
- [ ] 238. Verify RULES RAM/disk guardrails for local runs.
- [ ] 239. Date-stamp each RULES change with reason and PR.
- [ ] 240. Add a static review matrix for tasks 231–240.

## B28 — Research upkeep (241–250)

Branch: `agent/buffy/b28-research`

- [ ] 241. Verify `research/option-b/week-one.md` interfaces match frozen contracts.
- [ ] 242. File new lanes' questions as research notes, not code.
- [ ] 243. Update the harness gap-analysis survey with Hermes deltas.
- [ ] 244. Record the plugin-compatibility decision pointer (gap thru M4).
- [ ] 245. Verify research docs link to evidence, not to unmerged branches.
- [ ] 246. Archive superseded research with pointer to replacement.
- [ ] 247. Verify retarget notes cite pin `a6d60ed` consistently.
- [ ] 248. Record contract-deviation follow-ups from compat notes wave two.
- [ ] 249. Date-stamp research refreshes with the main commit.
- [ ] 250. Add a static review matrix for tasks 241–250.

## B29 — Upstream-pin upkeep (251–260)

Branch: `agent/buffy/b29-pin`

- [ ] 251. Verify `upstream/PINNED` matches the M1 pin `a6d60ed`.
- [ ] 252. Verify MIT/NOTICE provenance for the pinned tree.
- [ ] 253. Record the retarget-cadence decision (fixed pin per milestone).
- [ ] 254. Verify the ledger regeneration steps still match `tools/` scripts.
- [ ] 255. Verify inventory counts against the pinned tree (report only).
- [ ] 256. Document the next-pin procedure for post-M1.
- [ ] 257. Verify no lane imports from outside the pinned tree.
- [ ] 258. Verify `.upstream-pin` stays out of the built workspace.
- [ ] 259. Date-stamp pin refreshes with commit and CI run.
- [ ] 260. Add a static review matrix for tasks 251–260.

## B30 — Tools upkeep (261–270)

Branch: `agent/buffy/b30-tools`

- [ ] 261. Verify `tools/inventory.json` regenerates from the pinned tree.
- [ ] 262. Verify `tools/port_status.json` matches the ledger.
- [ ] 263. Verify the conversion ledger counts match README claims.
- [ ] 264. Verify `tools/check_docs.py` coverage (counts + links).
- [ ] 265. Verify `tools/scan_secrets.sh` patterns cover `.env` and keys.
- [ ] 266. Verify `tools/scan_no_mock.sh` patterns cover `todo!`/`unimplemented!`.
- [ ] 267. Document the Rust-replacement status per Python/shell tool.
- [ ] 268. Verify no tool writes outside its documented output path.
- [ ] 269. Verify tool READMEs match actual tool behavior.
- [ ] 270. Add a static review matrix for tasks 261–270.

## B31 — Verification upkeep (271–280)

Branch: `agent/buffy/b31-verification`

- [ ] 271. Verify `verification/README.md` indexes every evidence file.
- [ ] 272. Verify fixture PROVENANCE lists sources for all fixtures.
- [ ] 273. Verify the oracle README matches the xtask oracle commands.
- [ ] 274. Verify `verification/week-one.md` verdicts match the status matrix.
- [ ] 275. Verify redaction audits cover new fixtures each wave.
- [ ] 276. Verify no-mock audits cover new lane code each wave.
- [ ] 277. Verify live-rerun checklist stays honest (not-run marked not-run).
- [ ] 278. Archive superseded verification docs with pointers.
- [ ] 279. Date-stamp verification refreshes with the main commit.
- [ ] 280. Add a static review matrix for tasks 271–280.

## B32 — H-series rollup support (281–290)

Branch: `agent/buffy/b32-hrollup`

- [ ] 281. Verify H-wave boxes tick only on merged Hermes PRs.
- [ ] 282. Cross-check Hermes checkbox state against `verification/` evidence.
- [ ] 283. Record H33 failure-mode matrix merge when #191 lands.
- [ ] 284. Record H13 cross-surface merge when #192 lands.
- [ ] 285. Verify Hermes tasks stay verification-only (no production Rust).
- [ ] 286. Flag any Hermes PR touching production paths for the maintainer.
- [ ] 287. Verify Hermes rollup PRs cite deferred deltas honestly.
- [ ] 288. Keep the H-wave merge order (probes → matrices → rollups).
- [ ] 289. Date-stamp H-rollup ticks with merge commit.
- [ ] 290. Add a static review matrix for tasks 281–290.

## B33 — O-series rollup support (291–300)

Branch: `agent/buffy/b33-orollup`

- [ ] 291. Verify O1 boxes tick only on merged OpenCode-1 PRs.
- [ ] 292. Verify O2 boxes tick only on merged OpenCode-2 PRs.
- [ ] 293. Record O26 skill-schema pins when #193 lands (61–63).
- [ ] 294. Record O24 MCP-contract pins when #194 lands (41–43).
- [ ] 295. Verify O1/O2 PRs stay within registry/local-tool owned paths.
- [ ] 296. Flag any O1/O2 PR touching `agents/` or `verification/` for the maintainer.
- [ ] 297. Verify O-wave boxes target contracts already on `main`.
- [ ] 298. Keep the O-wave merge order (pins → edges → matrices).
- [ ] 299. Date-stamp O-rollup ticks with merge commit.
- [ ] 300. Add a static review matrix for tasks 291–300.

## B34 — V/W-series rollup support (301–310)

Branch: `agent/buffy/b34-vwrollup`

- [ ] 301. Verify Vibe-1 boxes tick only on merged Vibe PRs.
- [ ] 302. Verify Vibe-2 boxes tick only on merged Vibe-2 PRs.
- [ ] 303. Record W17 provider-failure edges when #195 lands (171–180).
- [ ] 304. Verify Vibe-2 re-cuts supersede (not duplicate) Codex boxes.
- [ ] 305. Verify V/W PRs stay within loop/turn/event/approval/dispatch paths.
- [ ] 306. Flag any V/W PR touching provider/prompt paths for the maintainer.
- [ ] 307. Verify V/W boxes target contracts already on `main`.
- [ ] 308. Keep the V/W merge order (events → turns → approval → dispatch).
- [ ] 309. Date-stamp V/W-rollup ticks with merge commit.
- [ ] 310. Add a static review matrix for tasks 301–310.

## B35 — Cut-lane archive upkeep (311–320)

Branch: `agent/buffy/b35-archive`

- [ ] 311. Verify `codex.md` stays superseded and Lyra/Rowan/Lapis stay active under Buffy.
- [ ] 312. Verify archived counts are zero and the superseded Codex 300 is not counted twice.
- [ ] 313. Record maintainer closes of Codex PRs when superseded.
- [ ] 314. Record the Lapis #74 frozen-path decision each triage.
- [ ] 315. Verify no two lanes own the same path after adoption.
- [ ] 316. Verify `crates/hermes-config` PRs are Buffy-owned (adopted Lyra path).
- [ ] 317. Verify `crates/hermes-cli` PRs are Buffy-owned (adopted Rowan path).
- [ ] 318. Verify no active PR touches prompt/context files (Lapis-frozen).
- [ ] 319. Document the reactivation procedure if a cut lane returns.
- [ ] 320. Add a static review matrix for tasks 311–320.

## B36 — Percentage reporting (321–330)

Branch: `agent/buffy/b36-percent`

- [ ] 321. Publish checkbox counts per lane with date and main commit.
- [ ] 322. Publish the active-backlog percent (done ÷ 10370).
- [ ] 323. Explain denominator moves when expansions land.
- [ ] 324. Keep the milestone-view percent separate from the active percent.
- [ ] 325. Verify percent claims cite exact counts, not estimates.
- [ ] 326. Record the percent after every merge wave.
- [ ] 327. Verify per-lane open counts (25-task trigger check).
- [ ] 328. Publish the CLEAN-queue merge upside (boxes unlocked per PR).
- [ ] 329. Date-stamp every percent report.
- [ ] 330. Add a static review matrix for tasks 321–330.

## B37 — Blocker adjudication (331–340)

Branch: `agent/buffy/b37-blockers`

- [ ] 331. Rule on O1 subsystem-build blockers (recording/index/cache/journal).
- [ ] 332. Rule on contract-feature blockers (move op, search filters, fallbacks).
- [ ] 333. Route oracle-needs questions to Hermes with upstream cites.
- [ ] 334. Confirm untestable-portably verdicts (disk-full, races, fault injection).
- [ ] 335. Rule on O1G-164 arbitration for both lanes.
- [ ] 336. Record each ruling in the merge-log with date and PR.
- [ ] 337. Verify blocked tasks stay open with the blocker named.
- [ ] 338. Verify no blocked task is ticked by fixture-only evidence.
- [ ] 339. Re-check blockers after each relevant merge.
- [ ] 340. Add a static review matrix for tasks 331–340.

## B38 — No-execution enforcement (341–350)

Branch: `agent/buffy/b38-noexec`

- [ ] 341. Verify every lane file carries the execution-disabled note.
- [ ] 342. Verify every start prompt carries the no-run rule.
- [ ] 343. Flag any PR body claiming executed gates by the authoring agent.
- [ ] 344. Verify redaction discipline (no values in logs or fixtures).
- [ ] 345. Verify no lane runs the oracle or fixture servers.
- [ ] 346. Verify no lane commits `target/` or cache output.
- [ ] 347. Verify RAM/disk guardrails are documented for local runs.
- [ ] 348. Record no-execution violations with PR number and remedy.
- [ ] 349. Date-stamp enforcement sweeps.
- [ ] 350. Add a static review matrix for tasks 341–350.

## B39 — Review matrices (351–360)

Branch: `agent/buffy/b39-matrices`

- [ ] 351. Extend `verification/b9-review.md` to cover tasks 71–170.
- [ ] 352. Extend `verification/b9-review.md` to cover tasks 171–270.
- [ ] 353. Extend `verification/b9-review.md` to cover tasks 271–370.
- [ ] 354. Verify matrix verdicts cite main commits or open PRs.
- [ ] 355. Verify no matrix row claims unmerged work as done.
- [ ] 356. Keep matrix task ranges in sync with lane-file blocks.
- [ ] 357. Date-stamp each matrix extension with the main commit.
- [ ] 358. Cross-link matrix rows to merge-log entries.
- [ ] 359. Verify matrix totals reconcile (done/pending/open).
- [ ] 360. Add a static review matrix for tasks 351–360.

## B40 — Release support (361–370)

Branch: `agent/buffy/b40-release`

- [ ] 361. Verify `HANDOFF.md` checkpoint matches current main.
- [ ] 362. Verify `PLAN.md` reflects the auto-merge workflow.
- [ ] 363. Verify `FILEMAP.md` covers new crates and paths.
- [ ] 364. Verify `README.md` ledger counts match regenerated output.
- [ ] 365. Verify `AGENTS.md` entry contract matches RULES.
- [ ] 366. Verify `.github/` workflows cover fmt/clippy/tests/docs/scans.
- [ ] 367. Record the M1 exit-criteria status with evidence pointers.
- [ ] 368. Draft the M2 kickoff pointer when M1 closes.
- [ ] 369. Date-stamp release-support refreshes with the main commit.
- [ ] 370. Add a static review matrix for tasks 361–370.
