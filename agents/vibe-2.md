# Vibe-2 — merge desk (2500-box shared loop ledger, adopted out)

Owner: Vibe-2 (merge desk). Branch prefix: `agent/vibe-2/`.
Read [`RULES.md`](../RULES.md), [`ASSIGNMENTS.md`](ASSIGNMENTS.md), [`SPEC.md`](../SPEC.md),
and [`research/option-b/week-one.md`](../research/option-b/week-one.md) first.

Loop boxes W0–W249 (tasks 1–2500) are adopted out and worked in place in
this file; Vibe-2 writes no new loop code. Range owners:

| W range | Tasks | Owner | Loop paths for those boxes only |
|---|---|---|---|
| W0–W82 | 1–830 | OpenCode-1 | `event*`, `turn*`, snapshot, transition |
| W83–W165 | 831–1660 | OpenCode-2 | `approval*`, `dispatch*`, budget, outcome |
| W166–W249 | 1661–2500 | Vibe-1 | `loop*`, lifecycle, rollups, audits |

Taken over from the cut Codex lane; the six conflicted Codex PRs (#69,
#71, #73, #75, #102, #103) are re-cut as W0–W5 against current `main`
(open PRs #136/#137 — OpenCode-1 coordinates there first, no duplicate
branches). One owner per box; adopters touch only their W range.

## Merge-desk duties (standing — applies every session, not task boxes)

- Triage the CLEAN queue lowest-open-first; publish the merge order.
- Record UNSTABLE (failing job + OS) and CONFLICTING (rebase vs supersede).
- Update `verification/merge-log.md` after every merge wave.
- Refresh `verification/status-matrix.md` open-PR paragraph per wave.
- Flag green own PRs for the maintainer; never merge any own PR.
- Never rebase, reset, or force-push another lane's branch; never push `main`.
- Tick adopted W boxes only when the adopter's PR merges.

> **Execution disabled:** Do not run `cargo`, tests, scripts, binaries, package
> managers, or project code (RULES §0.1). Write code and tests, then open a PR;
> CI or Buffy runs verification. Any task step that says “run” is deferred.

## Velocity protocol (standing — applies to every task, not a task box)

- Small PRs: max 3 task boxes per PR. One PR per branch; one branch per PR.
- Before push: `cargo fmt --check` clean, rebased on latest `origin/main`,
  zero conflicts.
- After push: watch CI to green in the same session. Fix red (fmt, clippy,
  test) and re-push the same day — never leave a PR red overnight.
- A red or conflicted PR older than 1 day gets re-cut fresh off `main`;
  do not stack fixes on a stale base.
- Tick a box only when its PR is merged to `main`. Work sitting in an open
  PR stays unticked.

## W0 — Re-cut turn registry (1–10)

- [ ] 1. Re-cut the turn registry against post-#121 `main` (supersedes #103).
- [ ] 2. Register turn start with id, model, and budget.
- [ ] 3. Register turn end with outcome and token counts.
- [ ] 4. Reject duplicate turn ids with a typed error.
- [ ] 5. Test registry lookup for an unknown turn id.
- [ ] 6. Snapshot the registry schema with fixtures.
- [ ] 7. Verify registry never stores credentials.
- [ ] 8. Verify no registry test uses a live provider.
- [ ] 9. Add a no-mock audit for registry code.
- [ ] 10. Add a secret scan for registry fixtures.

## W1 — Re-cut active-turn guard (11–20)

- [ ] 11. Re-cut the concurrent-turn guard against current `main` (supersedes #102).
- [ ] 12. Reject a second active turn per session with a typed error.
- [ ] 13. Test guard release on turn completion.
- [ ] 14. Test guard release on turn cancellation.
- [ ] 15. Test guard state across session resume.
- [ ] 16. Snapshot the guard state table.
- [ ] 17. Verify guard code never imports provider internals.
- [ ] 18. Verify no guard test uses a live provider.
- [ ] 19. Add a no-mock audit for guard code.
- [ ] 20. Add a secret scan for guard fixtures.

## W2 — Re-cut retry events (21–30)

- [ ] 21. Re-cut retry event metadata against current `main` (supersedes #75).
- [ ] 22. Emit retry attempt number with each retry event.
- [ ] 23. Emit backoff duration with each retry event.
- [ ] 24. Test retry exhaustion with a terminal event.
- [ ] 25. Document the retry event taxonomy.
- [ ] 26. Snapshot retry event wire shapes.
- [ ] 27. Verify retry events never leak credentials.
- [ ] 28. Verify no retry test uses a live provider.
- [ ] 29. Add a no-mock audit for retry code.
- [ ] 30. Add a secret scan for retry fixtures.

## W3 — Re-cut turn-cancelled event (31–40)

- [ ] 31. Re-cut the cancellation event against current `main` (supersedes #73).
- [ ] 32. Emit cancellation with turn id and reason.
- [ ] 33. Test cancel-before-start with no partial state.
- [ ] 34. Test double-cancel with an idempotent outcome.
- [ ] 35. Document which state survives cancellation.
- [ ] 36. Snapshot the cancellation wire shape.
- [ ] 37. Verify no event emits after cancellation.
- [ ] 38. Verify no cancellation test uses a live provider.
- [ ] 39. Add a no-mock audit for cancellation code.
- [ ] 40. Add a secret scan for cancellation fixtures.

## W4 — Re-cut tool-call events (41–50)

- [ ] 41. Re-cut redacted tool-call events against current `main` (supersedes #69).
- [ ] 42. Emit tool start with call id and redacted name.
- [ ] 43. Test argument redaction per tool schema.
- [ ] 44. Test secret arguments never reaching the event.
- [ ] 45. Document the tool-call redaction rules.
- [ ] 46. Snapshot tool-call wire shapes.
- [ ] 47. Verify redaction code never logs raw arguments.
- [ ] 48. Verify no tool-call test uses a live provider.
- [ ] 49. Add a no-mock audit for tool-call code.
- [ ] 50. Add a secret scan for tool-call fixtures.

## W5 — Re-cut tool-result events (51–60)

- [ ] 51. Re-cut tool-result metadata against current `main` (supersedes #71).
- [ ] 52. Emit tool completion with call id and truncation flag.
- [ ] 53. Emit tool error with call id and typed error.
- [ ] 54. Test output truncation markers.
- [ ] 55. Document the tool-result taxonomy.
- [ ] 56. Snapshot tool-result wire shapes.
- [ ] 57. Verify result events never leak credentials.
- [ ] 58. Verify no tool-result test uses a live provider.
- [ ] 59. Add a no-mock audit for tool-result code.
- [ ] 60. Add a secret scan for tool-result fixtures.

## W6 — Budget enforcement edges (61–70)

- [ ] 61. Cap input tokens per turn with a typed budget error.
- [ ] 62. Cap output tokens per turn with a typed budget error.
- [ ] 63. Emit a budget event at 80% of cap.
- [ ] 64. Test budget reset between turns.
- [ ] 65. Test zero-budget rejection with a typed error.
- [ ] 66. Snapshot the budget decision table.
- [ ] 67. Verify budget code never reads credentials.
- [ ] 68. Verify no budget test uses a live provider.
- [ ] 69. Add a no-mock audit for budget code.
- [ ] 70. Add a secret scan for budget fixtures.

## W7 — Approval contract edges (71–80)

- [ ] 71. Test auto-approval for read-only tools.
- [ ] 72. Test prompt-required approval for write tools.
- [ ] 73. Test denial propagation to the turn outcome.
- [ ] 74. Test approval timeout with fail-closed outcome.
- [ ] 75. Document the approval matrix per capability.
- [ ] 76. Snapshot the approval decision table.
- [ ] 77. Verify approval prompts never carry secrets.
- [ ] 78. Verify no approval test uses a live provider.
- [ ] 79. Add a no-mock audit for approval code.
- [ ] 80. Add a secret scan for approval fixtures.

## W8 — Dispatch routing edges (81–90)

- [ ] 81. Route unknown tool names to a typed not-found error.
- [ ] 82. Test alias collisions with a deterministic winner.
- [ ] 83. Test dispatch with an empty registry.
- [ ] 84. Test dispatch timeout with a typed error.
- [ ] 85. Document dispatch ordering guarantees.
- [ ] 86. Snapshot the dispatch routing table.
- [ ] 87. Verify dispatch errors never leak tool arguments.
- [ ] 88. Verify no dispatch test uses a live provider.
- [ ] 89. Add a no-mock audit for dispatch code.
- [ ] 90. Add a secret scan for dispatch fixtures.

## W9 — Stream reassembly edges (91–100)

- [ ] 91. Test split tool-call fragments reassembling in order.
- [ ] 92. Test interleaved text and tool-call deltas.
- [ ] 93. Test empty delta frames with no state change.
- [ ] 94. Test stream abort mid-tool-call with a typed outcome.
- [ ] 95. Document reassembly ordering guarantees.
- [ ] 96. Snapshot the reassembly state table.
- [ ] 97. Verify reassembly never leaks redacted content.
- [ ] 98. Verify no reassembly test uses a live provider.
- [ ] 99. Add a no-mock audit for reassembly code.
- [ ] 100. Add a secret scan for reassembly fixtures.

## W10 — Provider fallback edges (101–110)

- [ ] 101. Test primary failure with fallback routing.
- [ ] 102. Test all providers failing with a typed error.
- [ ] 103. Test fallback preserving turn identity.
- [ ] 104. Document fallback ordering rules.
- [ ] 105. Test fallback loop guard with a fixed cap.
- [ ] 106. Snapshot the fallback decision table.
- [ ] 107. Verify fallback never retries with leaked credentials.
- [ ] 108. Verify no fallback test uses a live provider.
- [ ] 109. Add a no-mock audit for fallback code.
- [ ] 110. Add a secret scan for fallback fixtures.

## W11 — Turn snapshot edges (111–120)

- [ ] 111. Test snapshot capture mid-turn with redaction applied.
- [ ] 112. Test snapshot restore resuming the same turn id.
- [ ] 113. Test snapshot of a turn with pending tool calls.
- [ ] 114. Document which turn fields snapshots exclude.
- [ ] 115. Test snapshot size cap with a typed error.
- [ ] 116. Snapshot the snapshot schema with fixtures.
- [ ] 117. Verify snapshots never contain provider credentials.
- [ ] 118. Verify no snapshot test uses a live provider.
- [ ] 119. Add a no-mock audit for snapshot code.
- [ ] 120. Add a secret scan for snapshot fixtures.

## W12 — Lifecycle outcome edges (121–130)

- [ ] 121. Test every outcome has a distinct wire name.
- [ ] 122. Test outcome transitions with an allowed-matrix check.
- [ ] 123. Test terminal outcomes emitting no further events.
- [ ] 124. Document the outcome taxonomy with examples.
- [ ] 125. Test outcome serialization round-trip per variant.
- [ ] 126. Snapshot the outcome transition table.
- [ ] 127. Verify outcome code never imports provider internals.
- [ ] 128. Verify no outcome test uses a live provider.
- [ ] 129. Add a no-mock audit for outcome code.
- [ ] 130. Add a secret scan for outcome fixtures.

## W13 — Stream event edges (131–140)

- [ ] 131. Test text-delta ordering within one turn.
- [ ] 132. Test reasoning-delta separation from text.
- [ ] 133. Test usage-event aggregation per turn.
- [ ] 134. Test error-event taxonomy mapping.
- [ ] 135. Document the stream event catalog.
- [ ] 136. Snapshot stream event wire shapes.
- [ ] 137. Verify stream events never carry credentials.
- [ ] 138. Verify no stream test uses a live provider.
- [ ] 139. Add a no-mock audit for stream code.
- [ ] 140. Add a secret scan for stream fixtures.

## W14 — Chat request builder edges (141–150)

- [ ] 141. Test request assembly with tools and budgets.
- [ ] 142. Test empty-message rejection with a typed error.
- [ ] 143. Test oversized-request rejection before dispatch.
- [ ] 144. Document request assembly rules.
- [ ] 145. Snapshot request shapes with fixtures.
- [ ] 146. Verify builder never embeds credentials.
- [ ] 147. Verify no builder test uses a live provider.
- [ ] 148. Add a no-mock audit for builder code.
- [ ] 149. Add a secret scan for builder fixtures.
- [ ] 150. Test builder redaction of secret tool arguments.

## W15 — Lifecycle test edges (151–160)

- [ ] 151. Cover every lifecycle outcome with a test.
- [ ] 152. Test outcome precedence when signals collide.
- [ ] 153. Test interrupted turns reporting cancellation.
- [ ] 154. Document outcome precedence rules.
- [ ] 155. Snapshot outcome fixtures.
- [ ] 156. Verify lifecycle code never imports tool internals.
- [ ] 157. Verify no lifecycle test uses a live provider.
- [ ] 158. Add a no-mock audit for lifecycle code.
- [ ] 159. Add a secret scan for lifecycle fixtures.
- [ ] 160. Test lifecycle determinism across reruns.

## W16 — Turn transition edges (161–170)

- [ ] 161. Test valid phase transitions only.
- [ ] 162. Reject skipped phases with a typed error.
- [ ] 163. Test transition logging with turn ids.
- [ ] 164. Document the phase machine.
- [ ] 165. Snapshot the transition table.
- [ ] 166. Verify transition code never leaks content.
- [ ] 167. Verify no transition test uses a live provider.
- [ ] 168. Add a no-mock audit for transition code.
- [ ] 169. Add a secret scan for transition fixtures.
- [ ] 170. Test transition idempotency on retry.

## W17 — Provider failure edges (171–180)

- [ ] 171. Test transport failure mapping to a typed outcome.
- [ ] 172. Test auth failure mapping without leaking secrets.
- [ ] 173. Test rate-limit mapping with retry metadata.
- [ ] 174. Document the failure taxonomy.
- [ ] 175. Snapshot failure fixtures.
- [ ] 176. Verify failure paths never log credentials.
- [ ] 177. Verify no failure test uses a live provider.
- [ ] 178. Add a no-mock audit for failure code.
- [ ] 179. Add a secret scan for failure fixtures.
- [ ] 180. Test failure redaction in stored trajectories.

## W18 — Tool failure edges (181–190)

- [ ] 181. Distinguish tool failure from approval denial.
- [ ] 182. Test tool timeout with a typed outcome.
- [ ] 183. Test tool schema violation before execution.
- [ ] 184. Document tool failure taxonomy.
- [ ] 185. Snapshot tool failure fixtures.
- [ ] 186. Verify failure events never leak arguments.
- [ ] 187. Verify no tool-failure test uses a live provider.
- [ ] 188. Add a no-mock audit for tool-failure code.
- [ ] 189. Add a secret scan for tool-failure fixtures.
- [ ] 190. Test failure propagation to turn outcome.

## W19 — Snapshot redaction edges (191–200)

- [ ] 191. Test redacted snapshots round-tripping.
- [ ] 192. Test snapshot of redacted tool results.
- [ ] 193. Test redaction surviving snapshot restore.
- [ ] 194. Document snapshot redaction rules.
- [ ] 195. Snapshot redacted fixtures.
- [ ] 196. Verify no snapshot path stores raw secrets.
- [ ] 197. Verify no redaction test uses a live provider.
- [ ] 198. Add a no-mock audit for snapshot redaction code.
- [ ] 199. Add a secret scan for snapshot fixtures.
- [ ] 200. Publish the snapshot redaction matrix.

## W20 — Event redaction audit (201–210)

- [ ] 201. Audit every event variant for secret fields.
- [ ] 202. Test redaction of new variants by default.
- [ ] 203. Document the event redaction policy.
- [ ] 204. Snapshot redacted event shapes.
- [ ] 205. Test redaction of nested credential objects.
- [ ] 206. Verify audit tooling covers all variants.
- [ ] 207. Verify no audit test uses a live provider.
- [ ] 208. Add a no-mock audit for redaction code.
- [ ] 209. Add a secret scan for redaction fixtures.
- [ ] 210. Publish the event redaction matrix.

## W21 — Turn persistence edges (211–220)

- [ ] 211. Test turn state surviving loop restart.
- [ ] 212. Test persistence of pending tool calls.
- [ ] 213. Test persistence version migration.
- [ ] 214. Document the persistence format.
- [ ] 215. Snapshot persisted fixtures.
- [ ] 216. Verify persisted state carries no credentials.
- [ ] 217. Verify no persistence test uses a live provider.
- [ ] 218. Add a no-mock audit for persistence code.
- [ ] 219. Add a secret scan for persistence fixtures.
- [ ] 220. Test corruption recovery with a typed error.

## W22 — Replay and resume edges (221–230)

- [ ] 221. Test event replay reproducing a turn.
- [ ] 222. Test resume from a persisted snapshot.
- [ ] 223. Test replay divergence detection.
- [ ] 224. Document replay guarantees.
- [ ] 225. Snapshot replay fixtures.
- [ ] 226. Verify replay never replays secrets.
- [ ] 227. Verify no replay test uses a live provider.
- [ ] 228. Add a no-mock audit for replay code.
- [ ] 229. Add a secret scan for replay fixtures.
- [ ] 230. Test replay idempotency.

## W23 — Interrupt and cancel edges (231–240)

- [ ] 231. Test user interrupt mid-stream with a typed outcome.
- [ ] 232. Test cancel before the first event with no partial state.
- [ ] 233. Test double-cancel with an idempotent outcome.
- [ ] 234. Document which state survives an interrupt.
- [ ] 235. Test interrupt during tool execution with cleanup.
- [ ] 236. Verify no event emits after cancellation.
- [ ] 237. Snapshot the cancellation state machine.
- [ ] 238. Verify cancellation never leaks redacted content.
- [ ] 239. Add a secret scan for cancellation fixtures.
- [ ] 240. Document cancellation limits.

## W24 — Multi-tool orchestration (241–250)

- [ ] 241. Test parallel tool calls in one turn.
- [ ] 242. Test partial tool failure with turn continuation.
- [ ] 243. Test tool result aggregation ordering.
- [ ] 244. Document orchestration limits.
- [ ] 245. Snapshot orchestration fixtures.
- [ ] 246. Verify orchestration never mixes turn scopes.
- [ ] 247. Verify no orchestration test uses a live provider.
- [ ] 248. Add a no-mock audit for orchestration code.
- [ ] 249. Add a secret scan for orchestration fixtures.
- [ ] 250. Test orchestration cap with a typed error.

## W25 — Schema and wire docs (251–260)

- [ ] 251. Publish the `AgentEvent` variant catalog.
- [ ] 252. Document required and optional fields per variant.
- [ ] 253. Document redaction rules per variant.
- [ ] 254. Add a schema snapshot test for every variant.
- [ ] 255. Reject an unknown event variant with a typed error.
- [ ] 256. Test event ordering guarantees per turn.
- [ ] 257. Publish the event compatibility policy.
- [ ] 258. Verify docs match the build (CI gate).
- [ ] 259. Add a secret scan for schema fixtures.
- [ ] 260. Publish the wire compatibility matrix.

## W26 — Evidence rollup I (261–270)

- [ ] 261. Add a W0–W9 evidence rollup.
- [ ] 262. Add a W10–W19 evidence rollup.
- [ ] 263. List every deferred executable check with its owner.
- [ ] 264. Verify no loop file imports provider, tool, or CLI code.
- [ ] 265. Verify no loop test uses a live provider.
- [ ] 266. Add a changelog entry for the W0–W19 edges.
- [ ] 267. Reconcile merged Codex PRs with W0–W5 re-cuts.
- [ ] 268. Add a no-mock audit for all loop code.
- [ ] 269. Add a secret scan for all loop fixtures.
- [ ] 270. Publish the rollup with dates.

## W27 — Audits (271–280)

- [ ] 271. Full no-mock audit for loop, turn, and dispatch code.
- [ ] 272. Full secret scan for loop fixtures and snapshots.
- [ ] 273. Test the scans fail on planted violations.
- [ ] 274. Document audit scope and limits.
- [ ] 275. Snapshot audit evidence.
- [ ] 276. Verify audit tooling runs in CI.
- [ ] 277. Verify no audit test uses a live provider.
- [ ] 278. Record audit machine and date.
- [ ] 279. Publish the audit report.
- [ ] 280. File follow-ups for every audit finding.

## W28 — Review matrix (281–290)

- [ ] 281. Add a static review matrix for all 300 tasks.
- [ ] 282. Reconcile the matrix with merged PRs.
- [ ] 283. List every deferred executable check with its owner.
- [ ] 284. Mark unmerged re-cuts blocked, never passed.
- [ ] 285. Record matrix date and main commit.
- [ ] 286. Verify matrix counts match the lane file.
- [ ] 287. Verify no matrix row invents evidence.
- [ ] 288. Add a secret scan for matrix fixtures.
- [ ] 289. Publish the matrix in verification/.
- [ ] 290. Add a changelog entry for the review.

## W29 — Final rollup (291–300)

- [ ] 291. Add a W20–W28 evidence rollup.
- [ ] 292. Reconcile all prior rollups.
- [ ] 293. List every deferred executable check with its owner.
- [ ] 294. Verify no loop file imports provider, tool, or CLI code.
- [ ] 295. Verify no loop test uses a live provider.
- [ ] 296. Add a package acceptance matrix for the loop.
- [ ] 297. Add a changelog entry for the W20–W29 edges.
- [ ] 298. Record final counts with date and main commit.
- [ ] 299. Hand off remaining gaps to the next block.
- [ ] 300. Publish the lane completion report.

## W30 — Loop wave two (301–310)

- [ ] 301. Test loop max-turns budget enforced with a typed stop.
- [ ] 302. Test nested tool calls to the depth cap.
- [ ] 303. Test loop cancellation between turns with a typed outcome.
- [ ] 304. Test loop provider timeout with typed recovery.
- [ ] 305. Test loop state snapshot and resume from fixtures.
- [ ] 306. Snapshot the loop wave-two table.
- [ ] 307. Verify no loop file imports provider internals.
- [ ] 308. Add a no-mock audit for loop wave-two code.
- [ ] 309. Verify no loop test uses a live provider.
- [ ] 310. Document loop wave-two limits and residual risks.

## W31 — Turn/event wave two (311–320)

- [ ] 311. Test turns with empty tool results and typed handling.
- [ ] 312. Test turns with oversized tool results truncated and marked.
- [ ] 313. Test event ordering guarantees with fixture replay.
- [ ] 314. Test event bus backpressure with bounded queues.
- [ ] 315. Test cancelled-event delivery exactly once.
- [ ] 316. Snapshot the turn/event wave-two table.
- [ ] 317. Verify no turn file imports CLI code.
- [ ] 318. Add a no-mock audit for turn/event wave-two code.
- [ ] 319. Verify no turn test uses a live provider.
- [ ] 320. Document turn/event wave-two limits and residual risks.

## W32 — Approval/dispatch wave two (321–330)

- [ ] 321. Test approval with expired requests and typed denial.
- [ ] 322. Test concurrent approval requests fenced per session.
- [ ] 323. Test dispatch with an unknown tool and typed error.
- [ ] 324. Test dispatch with a disabled tool and typed denial.
- [ ] 325. Test dispatch with schema-invalid args and typed error.
- [ ] 326. Snapshot the approval/dispatch wave-two table.
- [ ] 327. Verify no dispatch file imports provider internals.
- [ ] 328. Add a no-mock audit for approval/dispatch wave-two code.
- [ ] 329. Verify no approval test auto-allows.
- [ ] 330. Document approval/dispatch wave-two limits and residual risks.

## W33 — Budget/interrupt wave two (331–340)

- [ ] 331. Test token budget enforcement with a typed stop.
- [ ] 332. Test time budget enforcement with a typed stop.
- [ ] 333. Test interrupt during provider streaming with a typed outcome.
- [ ] 334. Test interrupt during tool execution with a typed outcome.
- [ ] 335. Test ambiguous completion marked unknown, never success.
- [ ] 336. Snapshot the budget/interrupt wave-two table.
- [ ] 337. Verify no budget file imports CLI code.
- [ ] 338. Add a no-mock audit for budget/interrupt wave-two code.
- [ ] 339. Verify no interrupt test uses a live provider.
- [ ] 340. Document budget/interrupt wave-two limits and residual risks.

## W34 — Wave-two rollup (341–350)

- [ ] 341. Add a W30–W33 evidence rollup.
- [ ] 342. Reconcile all prior rollups with W30–W33.
- [ ] 343. List every deferred executable check with its owner.
- [ ] 344. Verify no loop file imports provider, tool, or CLI code.
- [ ] 345. Verify no loop test uses a live provider.
- [ ] 346. Add a package acceptance matrix for the loop wave-two work.
- [ ] 347. Add a changelog entry for the W30–W33 edges.
- [ ] 348. Record final counts with date and main commit.
- [ ] 349. Hand off remaining gaps to the next block.
- [ ] 350. Publish the lane wave-two report.

## W35 — Loop hardening 3 (351–360)

- [ ] 351. Test loop with tool errors retrying to a capped budget.
- [ ] 352. Test loop with empty provider response ending typed.
- [ ] 353. Test loop context compaction at the token threshold.
- [ ] 354. Test loop with parallel tool calls joined in order.
- [ ] 355. Test loop-3 fixtures replay without a provider.
- [ ] 356. Snapshot the loop-3 decision table.
- [ ] 357. Verify no loop file imports provider internals.
- [ ] 358. Add a no-mock audit for loop-3 code.
- [ ] 359. Verify no loop test uses a live provider.
- [ ] 360. Document loop-3 limits and residual risks.

## W36 — Turn hardening 3 (361–370)

- [ ] 361. Test turn with tool timeout and typed recovery.
- [ ] 362. Test turn with provider retry then success.
- [ ] 363. Test turn usage accounting exact per modality.
- [ ] 364. Test turn with finish reason mapped for all stops.
- [ ] 365. Test turn-3 fixtures replay without a provider.
- [ ] 366. Snapshot the turn-3 decision table.
- [ ] 367. Verify no turn file imports CLI code.
- [ ] 368. Add a no-mock audit for turn-3 code.
- [ ] 369. Verify no turn test uses a live provider.
- [ ] 370. Document turn-3 limits and residual risks.

## W37 — Event hardening 3 (371–380)

- [ ] 371. Test event subscribers with slow consumers isolated.
- [ ] 372. Test event log compaction preserves terminal events.
- [ ] 373. Test event filtering by turn id.
- [ ] 374. Test event serialization stable across versions.
- [ ] 375. Test event-3 fixtures replay in order.
- [ ] 376. Snapshot the event-3 decision table.
- [ ] 377. Verify no event file imports provider internals.
- [ ] 378. Add a no-mock audit for event-3 code.
- [ ] 379. Verify no event test uses a live provider.
- [ ] 380. Document event-3 limits and residual risks.

## W38 — Approval hardening 3 (381–390)

- [ ] 381. Test approval queue with mixed allow and deny.
- [ ] 382. Test approval timeout defaults to deny with an event.
- [ ] 383. Test approval audit log redacts secrets.
- [ ] 384. Test approval with scoped allow for one tool only.
- [ ] 385. Test approval-3 fixtures replay without a provider.
- [ ] 386. Snapshot the approval-3 decision table.
- [ ] 387. Verify no approval file imports CLI code.
- [ ] 388. Add a no-mock audit for approval-3 code.
- [ ] 389. Verify no approval test auto-allows.
- [ ] 390. Document approval-3 limits and residual risks.

## W39 — Wave-three rollup (391–400)

- [ ] 391. Add a W35–W38 evidence rollup.
- [ ] 392. Reconcile the W30–W34 rollups with W35–W38.
- [ ] 393. List every deferred executable check with its owner.
- [ ] 394. Verify no loop file imports provider, tool, or CLI code.
- [ ] 395. Verify no loop test uses a live provider.
- [ ] 396. Add a package acceptance check for the wave-three work.
- [ ] 397. Add a changelog entry for the W35–W38 edges.
- [ ] 398. Record counts with date and main commit.
- [ ] 399. Hand off remaining gaps to the next block.
- [ ] 400. Publish the lane wave-three report.

## W40 — Dispatch hardening 3 (401–410)

- [ ] 401. Test dispatch with tool aliases resolved first.
- [ ] 402. Test dispatch arg validation before enablement checks.
- [ ] 403. Test dispatch with shadowed names fenced per session.
- [ ] 404. Test dispatch latency under a cap with 1k tools.
- [ ] 405. Test dispatch-3 fixtures replay without a provider.
- [ ] 406. Snapshot the dispatch-3 decision table.
- [ ] 407. Verify no dispatch file imports provider internals.
- [ ] 408. Add a no-mock audit for dispatch-3 code.
- [ ] 409. Verify no dispatch test uses a live provider.
- [ ] 410. Document dispatch-3 limits and residual risks.

## W41 — Budget hardening 3 (411–420)

- [ ] 411. Test combined token and turn budgets enforced together.
- [ ] 412. Test budget warnings fire once per threshold.
- [ ] 413. Test zero-budget turns rejected before dispatch.
- [ ] 414. Test budget reset semantics per turn documented.
- [ ] 415. Test budget-3 fixtures replay without a provider.
- [ ] 416. Snapshot the budget-3 decision table.
- [ ] 417. Verify no budget file imports CLI code.
- [ ] 418. Add a no-mock audit for budget-3 code.
- [ ] 419. Verify no budget test uses a live provider.
- [ ] 420. Document budget-3 limits and residual risks.

## W42 — Interrupt hardening 3 (421–430)

- [ ] 421. Test double-interrupt forces stop with an event.
- [ ] 422. Test interrupt during approval defaults to deny.
- [ ] 423. Test interrupt during dispatch cancels the call.
- [ ] 424. Test post-interrupt state resumable or terminal typed.
- [ ] 425. Test interrupt-3 fixtures replay without a provider.
- [ ] 426. Snapshot the interrupt-3 decision table.
- [ ] 427. Verify no interrupt file imports CLI code.
- [ ] 428. Add a no-mock audit for interrupt-3 code.
- [ ] 429. Verify no interrupt test uses a live provider.
- [ ] 430. Document interrupt-3 limits and residual risks.

## W43 — Recovery hardening 1 (431–440)

- [ ] 431. Test provider 429 mapped to retryable with backoff.
- [ ] 432. Test provider 5xx mapped to retryable with a cap.
- [ ] 433. Test provider 401 mapped to fatal with a typed error.
- [ ] 434. Test network failure mid-stream marked unknown.
- [ ] 435. Test recovery-1 fixtures replay without a provider.
- [ ] 436. Snapshot the recovery-1 decision table.
- [ ] 437. Verify no recovery file imports provider internals.
- [ ] 438. Add a no-mock audit for recovery-1 code.
- [ ] 439. Verify no recovery test uses a live provider.
- [ ] 440. Document recovery-1 limits and residual risks.

## W44 — Wave-four rollup (441–450)

- [ ] 441. Add a W40–W43 evidence rollup.
- [ ] 442. Reconcile the W35–W39 rollups with W40–W43.
- [ ] 443. List every deferred executable check with its owner.
- [ ] 444. Verify no loop file imports provider, tool, or CLI code.
- [ ] 445. Verify no loop test uses a live provider.
- [ ] 446. Add a package acceptance check for the wave-four work.
- [ ] 447. Add a changelog entry for the W40–W43 edges.
- [ ] 448. Record counts with date and main commit.
- [ ] 449. Hand off remaining gaps to the next block.
- [ ] 450. Publish the lane wave-four report.

## W45 — Loop hardening 4 (451–460)

- [ ] 451. Test loop with mixed success and failure tool calls.
- [ ] 452. Test loop with provider latency spikes bounded.
- [ ] 453. Test loop with context window pressure shedding oldest.
- [ ] 454. Test loop with per-tool timeouts cascading.
- [ ] 455. Test loop-4 fixtures replay without a provider.
- [ ] 456. Snapshot the loop-4 decision table.
- [ ] 457. Verify no loop file imports provider internals.
- [ ] 458. Add a no-mock audit for loop-4 code.
- [ ] 459. Verify no loop test uses a live provider.
- [ ] 460. Document loop-4 limits and residual risks.

## W46 — Turn hardening 4 (461–470)

- [ ] 461. Test turn with multi-modal tool results ordered.
- [ ] 462. Test turn with partial tool failures aggregated.
- [ ] 463. Test turn with usage over-reporting clamped.
- [ ] 464. Test turn with duplicate tool calls deduped.
- [ ] 465. Test turn-4 fixtures replay without a provider.
- [ ] 466. Snapshot the turn-4 decision table.
- [ ] 467. Verify no turn file imports CLI code.
- [ ] 468. Add a no-mock audit for turn-4 code.
- [ ] 469. Verify no turn test uses a live provider.
- [ ] 470. Document turn-4 limits and residual risks.

## W47 — Event hardening 4 (471–480)

- [ ] 471. Test event bus with subscriber panics isolated.
- [ ] 472. Test event replay from a persisted log.
- [ ] 473. Test event with redacted payloads in traces.
- [ ] 474. Test event throughput under a burst cap.
- [ ] 475. Test event-4 fixtures replay in order.
- [ ] 476. Snapshot the event-4 decision table.
- [ ] 477. Verify no event file imports provider internals.
- [ ] 478. Add a no-mock audit for event-4 code.
- [ ] 479. Verify no event test uses a live provider.
- [ ] 480. Document event-4 limits and residual risks.

## W48 — Approval hardening 4 (481–490)

- [ ] 481. Test approval with batched prompts decided together.
- [ ] 482. Test approval with risk escalation on conflict.
- [ ] 483. Test approval history queryable per session.
- [ ] 484. Test approval with policy file reload.
- [ ] 485. Test approval-4 fixtures replay without a provider.
- [ ] 486. Snapshot the approval-4 decision table.
- [ ] 487. Verify no approval file imports CLI code.
- [ ] 488. Add a no-mock audit for approval-4 code.
- [ ] 489. Verify no approval test auto-allows.
- [ ] 490. Document approval-4 limits and residual risks.

## W49 — Wave-five rollup (491–500)

- [ ] 491. Add a W45–W48 evidence rollup.
- [ ] 492. Reconcile the W40–W44 rollups with W45–W48.
- [ ] 493. List every deferred executable check with its owner.
- [ ] 494. Verify no loop file imports provider, tool, or CLI code.
- [ ] 495. Verify no loop test uses a live provider.
- [ ] 496. Add a package acceptance check for the wave-five work.
- [ ] 497. Add a changelog entry for the W45–W48 edges.
- [ ] 498. Record counts with date and main commit.
- [ ] 499. Hand off remaining gaps to the next block.
- [ ] 500. Publish the lane wave-five report.

## W50 — Dispatch hardening 4 (501–510)

- [ ] 501. Test dispatch with per-session tool overrides.
- [ ] 502. Test dispatch with wildcard tool patterns fenced.
- [ ] 503. Test dispatch failure attribution to tool or args.
- [ ] 504. Test dispatch with dry-run validation only.
- [ ] 505. Test dispatch-4 fixtures replay without a provider.
- [ ] 506. Snapshot the dispatch-4 decision table.
- [ ] 507. Verify no dispatch file imports provider internals.
- [ ] 508. Add a no-mock audit for dispatch-4 code.
- [ ] 509. Verify no dispatch test uses a live provider.
- [ ] 510. Document dispatch-4 limits and residual risks.

## W51 — Budget hardening 4 (511–520)

- [ ] 511. Test budget with per-tool cost weights.
- [ ] 512. Test budget with rollover across turns disabled.
- [ ] 513. Test budget exhaustion mid-tool-call fails closed.
- [ ] 514. Test budget-4 fixtures replay without a provider.
- [ ] 515. Snapshot the budget-4 decision table.
- [ ] 516. Verify no budget file imports CLI code.
- [ ] 517. Add a no-mock audit for budget-4 code.
- [ ] 518. Verify no budget test uses a live provider.
- [ ] 519. Document budget-4 limits and residual risks.
- [ ] 520. Add a changelog entry for the budget-4 edges.

## W52 — Interrupt hardening 4 (521–530)

- [ ] 521. Test interrupt propagation to nested tool calls.
- [ ] 522. Test interrupt with cleanup handlers running bounded.
- [ ] 523. Test interrupt storm debounced to one event.
- [ ] 524. Test interrupt-4 fixtures replay without a provider.
- [ ] 525. Snapshot the interrupt-4 decision table.
- [ ] 526. Verify no interrupt file imports CLI code.
- [ ] 527. Add a no-mock audit for interrupt-4 code.
- [ ] 528. Verify no interrupt test uses a live provider.
- [ ] 529. Document interrupt-4 limits and residual risks.
- [ ] 530. Add a changelog entry for the interrupt-4 edges.

## W53 — Tracing hardening 1 (531–540)

- [ ] 531. Test turn traces include redacted tool args.
- [ ] 532. Test trace ids propagate across nested calls.
- [ ] 533. Test trace export redacts secrets by default.
- [ ] 534. Test trace sampling with a fixed rate.
- [ ] 535. Test tracing-1 fixtures replay without a provider.
- [ ] 536. Snapshot the tracing-1 decision table.
- [ ] 537. Verify no tracing file imports provider internals.
- [ ] 538. Add a no-mock audit for tracing-1 code.
- [ ] 539. Verify no tracing test uses a live provider.
- [ ] 540. Document tracing-1 limits and residual risks.

## W54 — Wave-six rollup (541–550)

- [ ] 541. Add a W50–W53 evidence rollup.
- [ ] 542. Reconcile the W45–W49 rollups with W50–W53.
- [ ] 543. List every deferred executable check with its owner.
- [ ] 544. Verify no loop file imports provider, tool, or CLI code.
- [ ] 545. Verify no loop test uses a live provider.
- [ ] 546. Add a package acceptance check for the wave-six work.
- [ ] 547. Add a changelog entry for the W50–W53 edges.
- [ ] 548. Record counts with date and main commit.
- [ ] 549. Hand off remaining gaps to the next block.
- [ ] 550. Publish the lane wave-six report.

## W55 — Loop hardening 5 (551–560)

- [ ] 551. Test loop with skill-augmented tools fenced.
- [ ] 552. Test loop with MCP tools multiplexed by session.
- [ ] 553. Test loop-5 fixtures replay without a provider.
- [ ] 554. Snapshot the loop-5 decision table.
- [ ] 555. Verify no loop file imports provider internals.
- [ ] 556. Add a no-mock audit for loop-5 code.
- [ ] 557. Verify no loop test uses a live provider.
- [ ] 558. Document loop-5 limits and residual risks.
- [ ] 559. Verify turn budget accounting exact.
- [ ] 560. Add a changelog entry for the loop-5 edges.

## W56 — Turn hardening 5 (561–570)

- [ ] 561. Test turn with redacted reasoning preserved.
- [ ] 562. Test turn with multi-provider fallback typed.
- [ ] 563. Test turn-5 fixtures replay without a provider.
- [ ] 564. Snapshot the turn-5 decision table.
- [ ] 565. Verify no turn file imports CLI code.
- [ ] 566. Add a no-mock audit for turn-5 code.
- [ ] 567. Verify no turn test uses a live provider.
- [ ] 568. Document turn-5 limits and residual risks.
- [ ] 569. Verify stop reasons exhaustive.
- [ ] 570. Add a changelog entry for the turn-5 edges.

## W57 — Event hardening 5 (571–580)

- [ ] 571. Test event export formats stable.
- [ ] 572. Test event with redacted deltas only.
- [ ] 573. Test event-5 fixtures replay in order.
- [ ] 574. Snapshot the event-5 decision table.
- [ ] 575. Verify no event file imports provider internals.
- [ ] 576. Add a no-mock audit for event-5 code.
- [ ] 577. Verify no event test uses a live provider.
- [ ] 578. Document event-5 limits and residual risks.
- [ ] 579. Verify subscriber backpressure bounded.
- [ ] 580. Add a changelog entry for the event-5 edges.

## W58 — Approval hardening 5 (581–590)

- [ ] 581. Test approval with hardware-key sign-off stubbed.
- [ ] 582. Test approval with quorum rules enforced.
- [ ] 583. Test approval-5 fixtures replay without a provider.
- [ ] 584. Snapshot the approval-5 decision table.
- [ ] 585. Verify no approval file imports CLI code.
- [ ] 586. Add a no-mock audit for approval-5 code.
- [ ] 587. Verify no approval test auto-allows.
- [ ] 588. Document approval-5 limits and residual risks.
- [ ] 589. Verify denial events always emitted.
- [ ] 590. Add a changelog entry for the approval-5 edges.

## W59 — Wave-seven rollup (591–600)

- [ ] 591. Add a W55–W58 evidence rollup.
- [ ] 592. Reconcile the W50–W54 rollups with W55–W58.
- [ ] 593. List every deferred executable check with its owner.
- [ ] 594. Verify no loop file imports provider, tool, or CLI code.
- [ ] 595. Verify no loop test uses a live provider.
- [ ] 596. Add a package acceptance check for the wave-seven work.
- [ ] 597. Add a changelog entry for the W55–W58 edges.
- [ ] 598. Record counts with date and main commit.
- [ ] 599. Hand off remaining gaps to the next block.
- [ ] 600. Publish the lane wave-seven report.

## W60 — Dispatch hardening 5 (601–610)

- [ ] 601. Test dispatch with versioned tool schemas.
- [ ] 602. Test dispatch with deprecated tools warned.
- [ ] 603. Test dispatch-5 fixtures replay without a provider.
- [ ] 604. Snapshot the dispatch-5 decision table.
- [ ] 605. Verify no dispatch file imports provider internals.
- [ ] 606. Add a no-mock audit for dispatch-5 code.
- [ ] 607. Verify no dispatch test uses a live provider.
- [ ] 608. Document dispatch-5 limits and residual risks.
- [ ] 609. Verify arg validation precedes enablement.
- [ ] 610. Add a changelog entry for the dispatch-5 edges.

## W61 — Budget hardening 5 (611–620)

- [ ] 611. Test budget with cost dashboards redacted.
- [ ] 612. Test budget with per-session rollups.
- [ ] 613. Test budget-5 fixtures replay without a provider.
- [ ] 614. Snapshot the budget-5 decision table.
- [ ] 615. Verify no budget file imports CLI code.
- [ ] 616. Add a no-mock audit for budget-5 code.
- [ ] 617. Verify no budget test uses a live provider.
- [ ] 618. Document budget-5 limits and residual risks.
- [ ] 619. Verify warning thresholds configurable.
- [ ] 620. Add a changelog entry for the budget-5 edges.

## W62 — Interrupt hardening 5 (621–630)

- [ ] 621. Test interrupt with in-flight tool results marked.
- [ ] 622. Test interrupt with partial streams discarded typed.
- [ ] 623. Test interrupt-5 fixtures replay without a provider.
- [ ] 624. Snapshot the interrupt-5 decision table.
- [ ] 625. Verify no interrupt file imports CLI code.
- [ ] 626. Add a no-mock audit for interrupt-5 code.
- [ ] 627. Verify no interrupt test uses a live provider.
- [ ] 628. Document interrupt-5 limits and residual risks.
- [ ] 629. Verify resume-after-interrupt typed.
- [ ] 630. Add a changelog entry for the interrupt-5 edges.

## W63 — Audit sweep (631–640)

- [ ] 631. Audit all loop error types typed.
- [ ] 632. Audit all event redaction paths.
- [ ] 633. Audit all budget caps in one table.
- [ ] 634. Audit all fixtures for secret leakage.
- [ ] 635. Audit all stop reasons exhaustive.
- [ ] 636. Snapshot the audit-sweep table.
- [ ] 637. Verify no audit target uses a live provider.
- [ ] 638. Add a no-mock audit for the audit-sweep itself.
- [ ] 639. Publish the audit-sweep evidence.
- [ ] 640. Document audit-sweep limits and residual risks.

## W64 — Lane completion rollup (641–650)

- [ ] 641. Add a W60–W63 evidence rollup.
- [ ] 642. Reconcile all W rollups 1–650.
- [ ] 643. List every deferred executable check with its owner.
- [ ] 644. Verify no loop file imports provider, tool, or CLI code.
- [ ] 645. Verify no loop test uses a live provider.
- [ ] 646. Add a package acceptance matrix for the loop.
- [ ] 647. Add a changelog entry for the completion wave.
- [ ] 648. Record final counts with date and main commit.
- [ ] 649. Hand off remaining gaps to the next block.
- [ ] 650. Publish the lane completion report for the loop.

## W65 — Turn accept wave 5 (651–660)

- [ ] 651. Test accept with empty prompt rejects typed.
- [ ] 652. Test accept with oversized prompt rejects typed.
- [ ] 653. Test accept stamps turn id uniquely.
- [ ] 654. Test accept audit logged.
- [ ] 655. Snapshot accept fixtures.
- [ ] 656. Verify no accept test uses a live provider.
- [ ] 657. Verify no accept test uses a live tool.
- [ ] 658. Add a no-mock audit for accept code.
- [ ] 659. Add a secret scan for accept fixtures.
- [ ] 660. Document accept limits.

## W66 — Context assembly wave 5 (661–670)

- [ ] 661. Test context with missing files degrades typed.
- [ ] 662. Test context budget enforced before provider call.
- [ ] 663. Test context slot order pinned.
- [ ] 664. Test context redacts secrets.
- [ ] 665. Snapshot context fixtures.
- [ ] 666. Verify no context test uses a live provider.
- [ ] 667. Verify no context test uses a live tool.
- [ ] 668. Add a no-mock audit for context code.
- [ ] 669. Add a secret scan for context fixtures.
- [ ] 670. Document context limits.

## W67 — Provider call wave 5 (671–680)

- [ ] 671. Test provider timeout cancels typed.
- [ ] 672. Test provider retry bounded.
- [ ] 673. Test provider error maps typed.
- [ ] 674. Test provider usage recorded.
- [ ] 675. Snapshot provider-call fixtures.
- [ ] 676. Verify no provider test needs credentials.
- [ ] 677. Verify no provider test uses a live tool.
- [ ] 678. Add a no-mock audit for provider-call code.
- [ ] 679. Add a secret scan for provider-call fixtures.
- [ ] 680. Document provider-call limits.

## W68 — Stream wave 5 (681–690)

- [ ] 681. Test delta ordering preserved.
- [ ] 682. Test stream abort marks turn unknown.
- [ ] 683. Test usage delta accumulates.
- [ ] 684. Test finish reason maps to outcome.
- [ ] 685. Snapshot stream fixtures.
- [ ] 686. Verify no stream test needs credentials.
- [ ] 687. Verify no stream test uses a live tool.
- [ ] 688. Add a no-mock audit for stream code.
- [ ] 689. Add a secret scan for stream fixtures.
- [ ] 690. Document stream limits.

## W69 — Tool call wave 5 (691–700)

- [ ] 691. Test single tool call dispatches once.
- [ ] 692. Test unknown tool fails typed.
- [ ] 693. Test tool timeout cancels typed.
- [ ] 694. Test tool result appended with metadata.
- [ ] 695. Snapshot tool-call fixtures.
- [ ] 696. Verify no tool-call test uses a live provider.
- [ ] 697. Verify no tool-call test needs credentials.
- [ ] 698. Add a no-mock audit for tool-call code.
- [ ] 699. Add a secret scan for tool-call fixtures.
- [ ] 700. Document tool-call limits.

## W70 — Sequential calls wave 5 (701–710)

- [ ] 701. Test two sequential calls order preserved.
- [ ] 702. Test second call sees first result.
- [ ] 703. Test call budget stops the chain typed.
- [ ] 704. Test chain audit complete.
- [ ] 705. Snapshot sequential fixtures.
- [ ] 706. Verify no sequential test uses a live provider.
- [ ] 707. Verify no sequential test needs credentials.
- [ ] 708. Add a no-mock audit for sequential code.
- [ ] 709. Add a secret scan for sequential fixtures.
- [ ] 710. Document sequential limits.

## W71 — Finalize wave 5 (711–720)

- [ ] 711. Test finalize persists transcript.
- [ ] 712. Test finalize records usage totals.
- [ ] 713. Test finalize with no events errors typed.
- [ ] 714. Test finalize audit logged.
- [ ] 715. Snapshot finalize fixtures.
- [ ] 716. Verify no finalize test uses a live provider.
- [ ] 717. Verify no finalize test needs credentials.
- [ ] 718. Add a no-mock audit for finalize code.
- [ ] 719. Add a secret scan for finalize fixtures.
- [ ] 720. Document finalize limits.

## W72 — Interrupt wave 5 (721–730)

- [ ] 721. Test interrupt aborts HTTP typed.
- [ ] 722. Test interrupt marks unknown when ambiguous.
- [ ] 723. Test interrupt audit logged.
- [ ] 724. Test double interrupt idempotent.
- [ ] 725. Snapshot interrupt fixtures.
- [ ] 726. Verify no interrupt test uses a live provider.
- [ ] 727. Verify no interrupt test needs credentials.
- [ ] 728. Add a no-mock audit for interrupt code.
- [ ] 729. Add a secret scan for interrupt fixtures.
- [ ] 730. Document interrupt limits.

## W73 — Approval wave 5 (731–740)

- [ ] 731. Test deny-by-default pinned.
- [ ] 732. Test timeout maps to deny.
- [ ] 733. Test approval audit redacted.
- [ ] 734. Test no auto-allow path exists.
- [ ] 735. Snapshot approval fixtures.
- [ ] 736. Verify no approval test auto-allows.
- [ ] 737. Verify no approval test uses a live provider.
- [ ] 738. Add a no-mock audit for approval code.
- [ ] 739. Add a secret scan for approval fixtures.
- [ ] 740. Document approval limits.

## W74 — Budget wave 5 (741–750)

- [ ] 741. Test token budget enforced typed.
- [ ] 742. Test turn budget enforced typed.
- [ ] 743. Test budget exhaustion stops cleanly.
- [ ] 744. Test budget audit logged.
- [ ] 745. Snapshot budget fixtures.
- [ ] 746. Verify no budget test uses a live provider.
- [ ] 747. Verify no budget test needs credentials.
- [ ] 748. Add a no-mock audit for budget code.
- [ ] 749. Add a secret scan for budget fixtures.
- [ ] 750. Document budget limits.

## W75 — Events wave 5 (751–760)

- [ ] 751. Test message.start/delta/complete sequence.
- [ ] 752. Test tool events pair correctly.
- [ ] 753. Test usage event totals.
- [ ] 754. Test error event shapes.
- [ ] 755. Snapshot event fixtures.
- [ ] 756. Verify no event test uses a live provider.
- [ ] 757. Verify no event test needs credentials.
- [ ] 758. Add a no-mock audit for event code.
- [ ] 759. Add a secret scan for event fixtures.
- [ ] 760. Document event limits.

## W76 — Retry wave 5 (761–770)

- [ ] 761. Test retry metadata recorded.
- [ ] 762. Test retry idempotency pinned.
- [ ] 763. Test retry exhaustion errors typed.
- [ ] 764. Test retry audit logged.
- [ ] 765. Snapshot retry fixtures.
- [ ] 766. Verify no retry test uses a live provider.
- [ ] 767. Verify no retry test needs credentials.
- [ ] 768. Add a no-mock audit for retry code.
- [ ] 769. Add a secret scan for retry fixtures.
- [ ] 770. Document retry limits.

## W77 — Cancel wave 5 (771–780)

- [ ] 771. Test cancelled turns report outcome.
- [ ] 772. Test cancel during tool call stops cleanly.
- [ ] 773. Test cancel audit logged.
- [ ] 774. Test cancel-then-reprompt works.
- [ ] 775. Snapshot cancel fixtures.
- [ ] 776. Verify no cancel test uses a live provider.
- [ ] 777. Verify no cancel test needs credentials.
- [ ] 778. Add a no-mock audit for cancel code.
- [ ] 779. Add a secret scan for cancel fixtures.
- [ ] 780. Document cancel limits.

## W78 — Registry wave 5 (781–790)

- [ ] 781. Test turn registry accepts one prompt.
- [ ] 782. Test concurrent turn rejects typed.
- [ ] 783. Test registry cleanup on turn end.
- [ ] 784. Test registry audit logged.
- [ ] 785. Snapshot registry fixtures.
- [ ] 786. Verify no registry test uses a live provider.
- [ ] 787. Verify no registry test needs credentials.
- [ ] 788. Add a no-mock audit for registry code.
- [ ] 789. Add a secret scan for registry fixtures.
- [ ] 790. Document registry limits.

## W79 — Snapshots wave 5 (791–800)

- [ ] 791. Test mid-turn snapshot captures state.
- [ ] 792. Test snapshot redacts tool args.
- [ ] 793. Test snapshot schema pinned.
- [ ] 794. Test snapshot audit logged.
- [ ] 795. Snapshot snapshot fixtures.
- [ ] 796. Verify no snapshot test uses a live provider.
- [ ] 797. Verify no snapshot test needs credentials.
- [ ] 798. Add a no-mock audit for snapshot code.
- [ ] 799. Add a secret scan for snapshot fixtures.
- [ ] 800. Document snapshot limits.

## W80 — Dispatch wave 5 (801–810)

- [ ] 801. Test unknown tool maps typed.
- [ ] 802. Test alias resolves correctly.
- [ ] 803. Test dispatch timeout cancels typed.
- [ ] 804. Test dispatch audit logged.
- [ ] 805. Snapshot dispatch fixtures.
- [ ] 806. Verify no dispatch test uses a live provider.
- [ ] 807. Verify no dispatch test needs credentials.
- [ ] 808. Add a no-mock audit for dispatch code.
- [ ] 809. Add a secret scan for dispatch fixtures.
- [ ] 810. Document dispatch limits.

## W81 — Lifecycle wave 5 (811–820)

- [ ] 811. Test outcome coverage complete.
- [ ] 812. Test precedence rules pinned.
- [ ] 813. Test interrupted outcome reachable.
- [ ] 814. Test lifecycle audit complete.
- [ ] 815. Snapshot lifecycle fixtures.
- [ ] 816. Verify no lifecycle test uses a live provider.
- [ ] 817. Verify no lifecycle test needs credentials.
- [ ] 818. Add a no-mock audit for lifecycle code.
- [ ] 819. Add a secret scan for lifecycle fixtures.
- [ ] 820. Document lifecycle limits.

## W82 — Transitions wave 5 (821–830)

- [ ] 821. Test phase transition matrix pinned.
- [ ] 822. Test invalid transitions reject typed.
- [ ] 823. Test skip transitions documented.
- [ ] 824. Test transition audit logged.
- [ ] 825. Snapshot transition fixtures.
- [ ] 826. Verify no transition test uses a live provider.
- [ ] 827. Verify no transition test needs credentials.
- [ ] 828. Add a no-mock audit for transition code.
- [ ] 829. Add a secret scan for transition fixtures.
- [ ] 830. Document transition limits.

## W83 — W65–W82 rollup (831–840)

- [ ] 831. Add a W65–W82 evidence rollup.
- [ ] 832. Reconcile W65–W82 with earlier rollups.
- [ ] 833. List every deferred executable check with its owner.
- [ ] 834. Add a no-mock audit for wave-5 paths.
- [ ] 835. Add a secret scan for wave-5 fixtures.
- [ ] 836. Verify no loop file imports provider, tool, or CLI code.
- [ ] 837. Verify no loop test uses a live provider.
- [ ] 838. Add a changelog entry for wave-5 edges.
- [ ] 839. Add a static review matrix for tasks 651–840.
- [ ] 840. Publish the W65–W82 rollup.

## W84 — Turn accept wave 6 (841–850)

- [ ] 841. Test accept with attachments validates.
- [ ] 842. Test accept with budget preset.
- [ ] 843. Test accept rejects concurrent typed.
- [ ] 844. Test accept with frozen clock deterministic.
- [ ] 845. Snapshot accept wave-6 fixtures.
- [ ] 846. Verify no accept test uses a live provider.
- [ ] 847. Verify no accept test needs credentials.
- [ ] 848. Add a no-mock audit for accept wave-6 code.
- [ ] 849. Add a secret scan for accept wave-6 fixtures.
- [ ] 850. Document accept wave-6 limits.

## W85 — Context slots wave 6 (851–860)

- [ ] 851. Test all slots load or degrade typed.
- [ ] 852. Test slot precedence pinned.
- [ ] 853. Test slot truncation reported.
- [ ] 854. Test slot audit logged.
- [ ] 855. Snapshot slot fixtures.
- [ ] 856. Verify no slot test uses a live provider.
- [ ] 857. Verify no slot test needs credentials.
- [ ] 858. Add a no-mock audit for slot code.
- [ ] 859. Add a secret scan for slot fixtures.
- [ ] 860. Document slot limits.

## W86 — Provider stream wave 6 (861–870)

- [ ] 861. Test reasoning deltas map correctly.
- [ ] 862. Test tool-call deltas accumulate.
- [ ] 863. Test finish with no text completes typed.
- [ ] 864. Test stream error maps typed.
- [ ] 865. Snapshot provider-stream fixtures.
- [ ] 866. Verify no stream test needs credentials.
- [ ] 867. Verify no stream test uses a live tool.
- [ ] 868. Add a no-mock audit for provider-stream code.
- [ ] 869. Add a secret scan for provider-stream fixtures.
- [ ] 870. Document provider-stream limits.

## W87 — Tool results wave 6 (871–880)

- [ ] 871. Test result output metadata recorded.
- [ ] 872. Test result truncation flagged.
- [ ] 873. Test result errors typed.
- [ ] 874. Test result audit logged.
- [ ] 875. Snapshot result fixtures.
- [ ] 876. Verify no result test uses a live provider.
- [ ] 877. Verify no result test needs credentials.
- [ ] 878. Add a no-mock audit for result code.
- [ ] 879. Add a secret scan for result fixtures.
- [ ] 880. Document result limits.

## W88 — Multi-call wave 6 (881–890)

- [ ] 881. Test three-call chains order preserved.
- [ ] 882. Test mixed success/failure aborts typed.
- [ ] 883. Test call fan-out bounded.
- [ ] 884. Test multi-call audit complete.
- [ ] 885. Snapshot multi-call fixtures.
- [ ] 886. Verify no multi-call test uses a live provider.
- [ ] 887. Verify no multi-call test needs credentials.
- [ ] 888. Add a no-mock audit for multi-call code.
- [ ] 889. Add a secret scan for multi-call fixtures.
- [ ] 890. Document multi-call limits.

## W89 — Persist wave 6 (891–900)

- [ ] 891. Test session persist round-trips.
- [ ] 892. Test usage totals persist.
- [ ] 893. Test corrupt store errors typed.
- [ ] 894. Test persist audit logged.
- [ ] 895. Snapshot persist fixtures.
- [ ] 896. Verify no persist test uses a live provider.
- [ ] 897. Verify no persist test needs credentials.
- [ ] 898. Add a no-mock audit for persist code.
- [ ] 899. Add a secret scan for persist fixtures.
- [ ] 900. Document persist limits.

## W90 — W84–W89 rollup (901–910)

- [ ] 901. Add a W84–W89 evidence rollup.
- [ ] 902. Reconcile W84–W89 with the wave-5 rollup.
- [ ] 903. List every deferred executable check with its owner.
- [ ] 904. Add a no-mock audit for wave-6 code.
- [ ] 905. Add a secret scan for wave-6 fixtures.
- [ ] 906. Verify no loop file imports provider, tool, or CLI code.
- [ ] 907. Verify no loop test uses a live provider.
- [ ] 908. Add a changelog entry for wave-6 edges.
- [ ] 909. Add a static review matrix for tasks 841–910.
- [ ] 910. Publish the W84–W89 rollup.

## W91 — Turn guard wave 6 (911–920)

- [ ] 911. Test guard rejects concurrent typed.
- [ ] 912. Test guard releases on turn end.
- [ ] 913. Test guard audit logged.
- [ ] 914. Test guard with frozen clock deterministic.
- [ ] 915. Snapshot guard fixtures.
- [ ] 916. Verify no guard test uses a live provider.
- [ ] 917. Verify no guard test needs credentials.
- [ ] 918. Add a no-mock audit for guard code.
- [ ] 919. Add a secret scan for guard fixtures.
- [ ] 920. Document guard limits.

## W92 — Approval prompt wave 6 (921–930)

- [ ] 921. Test prompt-required tools pause typed.
- [ ] 922. Test prompt timeout denies.
- [ ] 923. Test prompt audit redacted.
- [ ] 924. Test no prompt bypass exists.
- [ ] 925. Snapshot prompt fixtures.
- [ ] 926. Verify no prompt test auto-allows.
- [ ] 927. Verify no prompt test uses a live provider.
- [ ] 928. Add a no-mock audit for prompt code.
- [ ] 929. Add a secret scan for prompt fixtures.
- [ ] 930. Document prompt limits.

## W93 — Budget edge wave 6 (931–940)

- [ ] 931. Test zero budget rejects typed.
- [ ] 932. Test budget one-shot warning fires.
- [ ] 933. Test budget reset documented.
- [ ] 934. Test budget audit logged.
- [ ] 935. Snapshot budget-edge fixtures.
- [ ] 936. Verify no budget test uses a live provider.
- [ ] 937. Verify no budget test needs credentials.
- [ ] 938. Add a no-mock audit for budget-edge code.
- [ ] 939. Add a secret scan for budget-edge fixtures.
- [ ] 940. Document budget-edge limits.

## W94 — W91–W93 rollup (941–950)

- [ ] 941. Add a W91–W93 evidence rollup.
- [ ] 942. Reconcile W91–W93 with earlier rollups.
- [ ] 943. List every deferred executable check with its owner.
- [ ] 944. Add a no-mock audit for wave-6B code.
- [ ] 945. Add a secret scan for wave-6B fixtures.
- [ ] 946. Verify no loop file imports provider, tool, or CLI code.
- [ ] 947. Verify no loop test uses a live provider.
- [ ] 948. Add a changelog entry for wave-6B edges.
- [ ] 949. Add a static review matrix for tasks 911–950.
- [ ] 950. Publish the W91–W93 rollup.

## W95 — Turn phases wave 7 (951–960)

- [ ] 951. Test phase enum covers all states.
- [ ] 952. Test phase transitions validate.
- [ ] 953. Test terminal phases reject input.
- [ ] 954. Test phase audit logged.
- [ ] 955. Snapshot phase fixtures.
- [ ] 956. Verify no phase test uses a live provider.
- [ ] 957. Verify no phase test needs credentials.
- [ ] 958. Add a no-mock audit for phase code.
- [ ] 959. Add a secret scan for phase fixtures.
- [ ] 960. Document phase limits.

## W96 — Turn input wave 7 (961–970)

- [ ] 961. Test input with attachments validates.
- [ ] 962. Test input budget enforced.
- [ ] 963. Test malformed input rejects typed.
- [ ] 964. Test input audit logged.
- [ ] 965. Snapshot input fixtures.
- [ ] 966. Verify no input test uses a live provider.
- [ ] 967. Verify no input test needs credentials.
- [ ] 968. Add a no-mock audit for input code.
- [ ] 969. Add a secret scan for input fixtures.
- [ ] 970. Document input limits.

## W97 — Transport failure wave 7 (971–980)

- [ ] 971. Test transport failure maps typed.
- [ ] 972. Test failure outcome recorded.
- [ ] 973. Test failure audit logged.
- [ ] 974. Test failure redacts URLs.
- [ ] 975. Snapshot failure fixtures.
- [ ] 976. Verify no failure test needs credentials.
- [ ] 977. Verify no failure test uses a live tool.
- [ ] 978. Add a no-mock audit for failure code.
- [ ] 979. Add a secret scan for failure fixtures.
- [ ] 980. Document failure limits.

## W98 — Tool failure wave 7 (981–990)

- [ ] 981. Test tool failure vs denial distinguished.
- [ ] 982. Test failure outcome typed.
- [ ] 983. Test failure audit logged.
- [ ] 984. Test failure redacts args.
- [ ] 985. Snapshot tool-failure fixtures.
- [ ] 986. Verify no failure test uses a live provider.
- [ ] 987. Verify no failure test needs credentials.
- [ ] 988. Add a no-mock audit for tool-failure code.
- [ ] 989. Add a secret scan for tool-failure fixtures.
- [ ] 990. Document tool-failure limits.

## W99 — Snapshot outcomes wave 7 (991–1000)

- [ ] 991. Test redacted snapshot outcome pinned.
- [ ] 992. Test snapshot on every terminal outcome.
- [ ] 993. Test snapshot audit logged.
- [ ] 994. Test snapshot schema stable.
- [ ] 995. Snapshot outcome fixtures.
- [ ] 996. Verify no outcome test uses a live provider.
- [ ] 997. Verify no outcome test needs credentials.
- [ ] 998. Add a no-mock audit for outcome code.
- [ ] 999. Add a secret scan for outcome fixtures.
- [ ] 1000. Document outcome limits.

## W100 — Outcomes wave 7 (1001–1010)

- [ ] 1001. Test all lifecycle outcomes reachable.
- [ ] 1002. Test outcome matrix pinned.
- [ ] 1003. Test outcome audit complete.
- [ ] 1004. Test unknown outcome impossible typed.
- [ ] 1005. Snapshot lifecycle-outcome fixtures.
- [ ] 1006. Verify no outcome test uses a live provider.
- [ ] 1007. Verify no outcome test needs credentials.
- [ ] 1008. Add a no-mock audit for lifecycle-outcome code.
- [ ] 1009. Add a secret scan for lifecycle-outcome fixtures.
- [ ] 1010. Document lifecycle-outcome limits.

## W101 — Request builder wave 7 (1011–1020)

- [ ] 1011. Test request builder validates.
- [ ] 1012. Test builder defaults documented.
- [ ] 1013. Test builder errors typed.
- [ ] 1014. Test builder audit logged.
- [ ] 1015. Snapshot builder fixtures.
- [ ] 1016. Verify no builder test needs credentials.
- [ ] 1017. Verify no builder test uses a live tool.
- [ ] 1018. Add a no-mock audit for builder code.
- [ ] 1019. Add a secret scan for builder fixtures.
- [ ] 1020. Document builder limits.

## W102 — Stream events wave 7 (1021–1030)

- [ ] 1021. Test request/response event pairing.
- [ ] 1022. Test stream event ordering pinned.
- [ ] 1023. Test incomplete stream rejects typed.
- [ ] 1024. Test stream audit complete.
- [ ] 1025. Snapshot stream-event fixtures.
- [ ] 1026. Verify no stream test needs credentials.
- [ ] 1027. Verify no stream test uses a live tool.
- [ ] 1028. Add a no-mock audit for stream-event code.
- [ ] 1029. Add a secret scan for stream-event fixtures.
- [ ] 1030. Document stream-event limits.

## W103 — W95–W102 rollup (1031–1040)

- [ ] 1031. Add a W95–W102 evidence rollup.
- [ ] 1032. Reconcile W95–W102 with earlier rollups.
- [ ] 1033. List every deferred executable check with its owner.
- [ ] 1034. Add a no-mock audit for wave-7 paths.
- [ ] 1035. Add a secret scan for wave-7 fixtures.
- [ ] 1036. Verify no loop file imports provider, tool, or CLI code.
- [ ] 1037. Verify no loop test uses a live provider.
- [ ] 1038. Add a changelog entry for wave-7 edges.
- [ ] 1039. Add a static review matrix for tasks 951–1040.
- [ ] 1040. Publish the W95–W102 rollup.

## W104 — Credential pool wave 7 (1041–1050)

- [ ] 1041. Test no-credential errors typed.
- [ ] 1042. Test env credential labels only.
- [ ] 1043. Test pool fallback order pinned.
- [ ] 1044. Test credential never in Debug output.
- [ ] 1045. Snapshot credential fixtures redacted.
- [ ] 1046. Verify no credential test uses real keys.
- [ ] 1047. Verify no credential test uses a live provider.
- [ ] 1048. Add a no-mock audit for credential code.
- [ ] 1049. Add a secret scan for credential fixtures.
- [ ] 1050. Document credential limits.

## W105 — Handler seam wave 7 (1051–1060)

- [ ] 1051. Test handler maps TextDelta correctly.
- [ ] 1052. Test handler maps ToolCall to honest error.
- [ ] 1053. Test handler records usage.
- [ ] 1054. Test handler error events typed.
- [ ] 1055. Snapshot handler fixtures.
- [ ] 1056. Verify no handler test needs credentials.
- [ ] 1057. Verify no handler test uses a live tool.
- [ ] 1058. Add a no-mock audit for handler code.
- [ ] 1059. Add a secret scan for handler fixtures.
- [ ] 1060. Document handler limits.

## W106 — Live smoke wave 7 (1061–1070)

- [ ] 1061. Test ignored live smoke documented.
- [ ] 1062. Test smoke prints event names only.
- [ ] 1063. Test smoke never logs keys.
- [ ] 1064. Test smoke command recorded verbatim.
- [ ] 1065. Snapshot smoke docs.
- [ ] 1066. Verify smoke test ignored by default.
- [ ] 1067. Verify no smoke doc includes a key.
- [ ] 1068. Add a no-mock audit for smoke docs.
- [ ] 1069. Add a secret scan for smoke docs.
- [ ] 1070. Document smoke limits.

## W107 — W104–W106 rollup (1071–1080)

- [ ] 1071. Add a W104–W106 evidence rollup.
- [ ] 1072. Reconcile W104–W106 with earlier rollups.
- [ ] 1073. List every deferred executable check with its owner.
- [ ] 1074. Add a no-mock audit for wave-7B paths.
- [ ] 1075. Add a secret scan for wave-7B fixtures.
- [ ] 1076. Verify no loop file imports provider, tool, or CLI code.
- [ ] 1077. Verify no loop test uses a live provider.
- [ ] 1078. Add a changelog entry for wave-7B edges.
- [ ] 1079. Add a static review matrix for tasks 1041–1080.
- [ ] 1080. Publish the W104–W106 rollup.

## W108 — Turn deep wave 8 (1081–1090)

- [ ] 1081. Test deep turn nesting bounded.
- [ ] 1082. Test deep context chains bounded.
- [ ] 1083. Test deep call chains bounded.
- [ ] 1084. Test deep errors typed per level.
- [ ] 1085. Snapshot deep-turn fixtures.
- [ ] 1086. Verify no deep test uses a live provider.
- [ ] 1087. Verify no deep test needs credentials.
- [ ] 1088. Add a no-mock audit for deep-turn code.
- [ ] 1089. Add a secret scan for deep-turn fixtures.
- [ ] 1090. Document deep-turn limits.

## W109 — Event deep wave 8 (1091–1100)

- [ ] 1091. Test deep event trees bounded.
- [ ] 1092. Test deep subscription chains bounded.
- [ ] 1093. Test deep replay bounded.
- [ ] 1094. Test deep errors typed per level.
- [ ] 1095. Snapshot deep-event fixtures.
- [ ] 1096. Verify no deep test uses a live provider.
- [ ] 1097. Verify no deep test needs credentials.
- [ ] 1098. Add a no-mock audit for deep-event code.
- [ ] 1099. Add a secret scan for deep-event fixtures.
- [ ] 1100. Document deep-event limits.

## W110 — Approval deep wave 8 (1101–1110)

- [ ] 1101. Test deep approval chains bounded.
- [ ] 1102. Test deep policy nesting bounded.
- [ ] 1103. Test deep audit chains bounded.
- [ ] 1104. Test deep errors typed per level.
- [ ] 1105. Snapshot deep-approval fixtures.
- [ ] 1106. Verify no deep test auto-allows.
- [ ] 1107. Verify no deep test uses a live provider.
- [ ] 1108. Add a no-mock audit for deep-approval code.
- [ ] 1109. Add a secret scan for deep-approval fixtures.
- [ ] 1110. Document deep-approval limits.

## W111 — Dispatch deep wave 8 (1111–1120)

- [ ] 1111. Test deep dispatch chains bounded.
- [ ] 1112. Test deep alias chains bounded.
- [ ] 1113. Test deep timeout chains bounded.
- [ ] 1114. Test deep errors typed per level.
- [ ] 1115. Snapshot deep-dispatch fixtures.
- [ ] 1116. Verify no deep test uses a live provider.
- [ ] 1117. Verify no deep test needs credentials.
- [ ] 1118. Add a no-mock audit for deep-dispatch code.
- [ ] 1119. Add a secret scan for deep-dispatch fixtures.
- [ ] 1120. Document deep-dispatch limits.

## W112 — Rollup wave 8 (1121–1130)

- [ ] 1121. Add a W108–W111 evidence rollup.
- [ ] 1122. Reconcile W108–W111 with earlier rollups.
- [ ] 1123. List every deferred executable check with its owner.
- [ ] 1124. Add a no-mock audit for wave-8 paths.
- [ ] 1125. Add a secret scan for wave-8 fixtures.
- [ ] 1126. Verify no loop file imports provider, tool, or CLI code.
- [ ] 1127. Verify no loop test uses a live provider.
- [ ] 1128. Add a changelog entry for wave-8 edges.
- [ ] 1129. Add a static review matrix for tasks 1081–1130.
- [ ] 1130. Publish the W108–W111 rollup.

## W113 — Turn watch wave 8 (1131–1140)

- [ ] 1131. Test turn watch fires on completion.
- [ ] 1132. Test watch coalesces rapid turns.
- [ ] 1133. Test watch cancel stops events.
- [ ] 1134. Test watch audit logged.
- [ ] 1135. Snapshot watch fixtures.
- [ ] 1136. Verify no watch test uses a live provider.
- [ ] 1137. Verify no watch test needs credentials.
- [ ] 1138. Add a no-mock audit for watch code.
- [ ] 1139. Add a secret scan for watch fixtures.
- [ ] 1140. Document watch limits.

## W114 — Event lock wave 8 (1141–1150)

- [ ] 1141. Test event bus locks bounded.
- [ ] 1142. Test lock ordering avoids deadlock.
- [ ] 1143. Test lock release on error.
- [ ] 1144. Test lock audit logged.
- [ ] 1145. Snapshot lock fixtures.
- [ ] 1146. Verify no lock test deadlocks past bound.
- [ ] 1147. Verify no lock test needs credentials.
- [ ] 1148. Add a no-mock audit for lock code.
- [ ] 1149. Add a secret scan for lock fixtures.
- [ ] 1150. Document lock limits.

## W115 — Approval lease wave 8 (1151–1160)

- [ ] 1151. Test approval lease bounded.
- [ ] 1152. Test lease expiry denies.
- [ ] 1153. Test lease renewal documented.
- [ ] 1154. Test lease audit logged.
- [ ] 1155. Snapshot lease fixtures.
- [ ] 1156. Verify no lease test auto-allows.
- [ ] 1157. Verify no lease test uses a live provider.
- [ ] 1158. Add a no-mock audit for lease code.
- [ ] 1159. Add a secret scan for lease fixtures.
- [ ] 1160. Document lease limits.

## W116 — Dispatch quota wave 8 (1161–1170)

- [ ] 1161. Test dispatch quotas enforced.
- [ ] 1162. Test quota errors typed.
- [ ] 1163. Test quota reset documented.
- [ ] 1164. Test quota audit logged.
- [ ] 1165. Snapshot quota fixtures.
- [ ] 1166. Verify no quota test uses a live provider.
- [ ] 1167. Verify no quota test needs credentials.
- [ ] 1168. Add a no-mock audit for quota code.
- [ ] 1169. Add a secret scan for quota fixtures.
- [ ] 1170. Document quota limits.

## W117 — Fuzz wave 8 (1171–1180)

- [ ] 1171. Test random turns never panic.
- [ ] 1172. Test random events validate or reject typed.
- [ ] 1173. Test fuzzer corpus seeds checked in.
- [ ] 1174. Test fuzz time bounded.
- [ ] 1175. Snapshot fuzz fixtures.
- [ ] 1176. Verify no fuzz test uses a live provider.
- [ ] 1177. Verify no fuzz test needs credentials.
- [ ] 1178. Add a no-mock audit for fuzz code.
- [ ] 1179. Add a secret scan for fuzz fixtures.
- [ ] 1180. Document fuzz limits.

## W118 — Perf wave 8 (1181–1190)

- [ ] 1181. Test turn latency recorded.
- [ ] 1182. Test memory ceiling worst-case.
- [ ] 1183. Test contention bounded.
- [ ] 1184. Test perf numbers carry machine+date.
- [ ] 1185. Snapshot perf fixtures.
- [ ] 1186. Verify no perf test asserts wall-clock on CI.
- [ ] 1187. Verify no perf test needs credentials.
- [ ] 1188. Add a no-mock audit for perf code.
- [ ] 1189. Add a secret scan for perf fixtures.
- [ ] 1190. Document perf limits.

## W119 — Docs wave 8 (1191–1200)

- [ ] 1191. Test error-code docs complete.
- [ ] 1192. Test docs examples validate.
- [ ] 1193. Test link audit covers new docs.
- [ ] 1194. Test counts reconcile with lane file.
- [ ] 1195. Snapshot docs fixtures.
- [ ] 1196. Verify no docs test needs network.
- [ ] 1197. Verify no docs test needs credentials.
- [ ] 1198. Add a no-mock audit for docs code.
- [ ] 1199. Add a secret scan for docs fixtures.
- [ ] 1200. Document docs limits.

## W120 — Rollup wave 8B (1201–1210)

- [ ] 1201. Add a W113–W119 evidence rollup.
- [ ] 1202. Reconcile W113–W119 with the wave-8 rollup.
- [ ] 1203. List every deferred executable check with its owner.
- [ ] 1204. Add a no-mock audit for wave-8B paths.
- [ ] 1205. Add a secret scan for wave-8B fixtures.
- [ ] 1206. Verify no loop file imports provider, tool, or CLI code.
- [ ] 1207. Verify no loop test uses a live provider.
- [ ] 1208. Add a changelog entry for wave-8B edges.
- [ ] 1209. Add a static review matrix for tasks 1131–1210.
- [ ] 1210. Publish the W113–W119 rollup.

## W121 — Turn chain wave 9 (1211–1220)

- [ ] 1211. Test chained turns preserve order.
- [ ] 1212. Test chain failure aborts typed.
- [ ] 1213. Test chain budget enforced.
- [ ] 1214. Test chain audit logged.
- [ ] 1215. Snapshot chain fixtures.
- [ ] 1216. Verify no chain test uses a live provider.
- [ ] 1217. Verify no chain test needs credentials.
- [ ] 1218. Add a no-mock audit for chain code.
- [ ] 1219. Add a secret scan for chain fixtures.
- [ ] 1220. Document chain limits.

## W122 — Event index wave 9 (1221–1230)

- [ ] 1221. Test event index rebuild deterministic.
- [ ] 1222. Test index corruption detected typed.
- [ ] 1223. Test index query bounded.
- [ ] 1224. Test index audit logged.
- [ ] 1225. Snapshot index fixtures.
- [ ] 1226. Verify no index test uses a live provider.
- [ ] 1227. Verify no index test needs credentials.
- [ ] 1228. Add a no-mock audit for index code.
- [ ] 1229. Add a secret scan for index fixtures.
- [ ] 1230. Document index limits.

## W123 — Approval route wave 9 (1231–1240)

- [ ] 1231. Test approval routing deterministic.
- [ ] 1232. Test route changes versioned.
- [ ] 1233. Test route errors typed.
- [ ] 1234. Test route audit logged.
- [ ] 1235. Snapshot route fixtures.
- [ ] 1236. Verify no route test auto-allows.
- [ ] 1237. Verify no route test uses a live provider.
- [ ] 1238. Add a no-mock audit for route code.
- [ ] 1239. Add a secret scan for route fixtures.
- [ ] 1240. Document route limits.

## W124 — Rollup wave 9 (1241–1250)

- [ ] 1241. Add a W121–W123 evidence rollup.
- [ ] 1242. Reconcile W121–W123 with earlier rollups.
- [ ] 1243. List every deferred executable check with its owner.
- [ ] 1244. Add a no-mock audit for wave-9 paths.
- [ ] 1245. Add a secret scan for wave-9 fixtures.
- [ ] 1246. Verify no loop file imports provider, tool, or CLI code.
- [ ] 1247. Verify no loop test uses a live provider.
- [ ] 1248. Add a changelog entry for wave-9 edges.
- [ ] 1249. Add a static review matrix for tasks 1211–1250.
- [ ] 1250. Publish the W121–W123 rollup.

## W125 — Dispatch fallback wave 9 (1251–1260)

- [ ] 1251. Test fallback dispatch pinned.
- [ ] 1252. Test fallback triggers documented.
- [ ] 1253. Test fallback audit logged.
- [ ] 1254. Test fallback never loops.
- [ ] 1255. Snapshot fallback fixtures.
- [ ] 1256. Verify no fallback test uses a live provider.
- [ ] 1257. Verify no fallback test needs credentials.
- [ ] 1258. Add a no-mock audit for fallback code.
- [ ] 1259. Add a secret scan for fallback fixtures.
- [ ] 1260. Document fallback limits.

## W126 — Turn isolate wave 9 (1261–1270)

- [ ] 1261. Test tenant isolation enforced.
- [ ] 1262. Test quota per tenant.
- [ ] 1263. Test noisy-neighbor caps.
- [ ] 1264. Test isolation audit logged.
- [ ] 1265. Snapshot isolate fixtures.
- [ ] 1266. Verify no isolate test uses a live provider.
- [ ] 1267. Verify no isolate test needs credentials.
- [ ] 1268. Add a no-mock audit for isolate code.
- [ ] 1269. Add a secret scan for isolate fixtures.
- [ ] 1270. Document isolate limits.

## W127 — Event fork wave 9 (1271–1280)

- [ ] 1271. Test fork creates independent copy.
- [ ] 1272. Test fork audit logged.
- [ ] 1273. Test fork caps enforced.
- [ ] 1274. Test fork merge documented.
- [ ] 1275. Snapshot fork fixtures.
- [ ] 1276. Verify no fork test uses a live provider.
- [ ] 1277. Verify no fork test needs credentials.
- [ ] 1278. Add a no-mock audit for fork code.
- [ ] 1279. Add a secret scan for fork fixtures.
- [ ] 1280. Document fork limits.

## W128 — Approval sandbox wave 9 (1281–1290)

- [ ] 1281. Test approval sandbox denies network.
- [ ] 1282. Test sandbox denies parent reads.
- [ ] 1283. Test sandbox escapes logged typed.
- [ ] 1284. Test sandbox profile versioned.
- [ ] 1285. Snapshot sandbox fixtures.
- [ ] 1286. Verify no sandbox test auto-allows.
- [ ] 1287. Verify no sandbox test uses a live provider.
- [ ] 1288. Add a no-mock audit for sandbox code.
- [ ] 1289. Add a secret scan for sandbox fixtures.
- [ ] 1290. Document sandbox limits.

## W129 — Dispatch sign wave 9 (1291–1300)

- [ ] 1291. Test dispatch signatures verify.
- [ ] 1292. Test bad signatures reject typed.
- [ ] 1293. Test signature timestamps recorded.
- [ ] 1294. Test signature chain ordered.
- [ ] 1295. Snapshot dispatch-sign fixtures.
- [ ] 1296. Verify no sign test uses real keys.
- [ ] 1297. Verify no sign test needs credentials.
- [ ] 1298. Add a no-mock audit for dispatch-sign code.
- [ ] 1299. Add a secret scan for dispatch-sign fixtures.
- [ ] 1300. Document dispatch-sign limits.

## W130 — Turn lease wave 9 (1301–1310)

- [ ] 1301. Test turn lease bounded.
- [ ] 1302. Test lease expiry releases typed.
- [ ] 1303. Test lease renewal documented.
- [ ] 1304. Test lease audit logged.
- [ ] 1305. Snapshot lease fixtures.
- [ ] 1306. Verify no lease test uses a live provider.
- [ ] 1307. Verify no lease test needs credentials.
- [ ] 1308. Add a no-mock audit for lease code.
- [ ] 1309. Add a secret scan for lease fixtures.
- [ ] 1310. Document lease limits.

## W131 — Event alert wave 9 (1311–1320)

- [ ] 1311. Test alert thresholds pinned.
- [ ] 1312. Test alert delivery redacted.
- [ ] 1313. Test alert flapping damped.
- [ ] 1314. Test alert audit logged.
- [ ] 1315. Snapshot alert fixtures.
- [ ] 1316. Verify no alert test uses a live provider.
- [ ] 1317. Verify no alert test needs credentials.
- [ ] 1318. Add a no-mock audit for alert code.
- [ ] 1319. Add a secret scan for alert fixtures.
- [ ] 1320. Document alert limits.

## W132 — Hardening wave 9 (1321–1330)

- [ ] 1321. Test TOCTOU re-checks final.
- [ ] 1322. Test canonicalization final.
- [ ] 1323. Test error paths release locks.
- [ ] 1324. Test audit survival final.
- [ ] 1325. Snapshot hardening fixtures.
- [ ] 1326. Verify no hardening test uses a live provider.
- [ ] 1327. Verify no hardening test needs credentials.
- [ ] 1328. Add a no-mock audit for hardening code.
- [ ] 1329. Add a secret scan for hardening fixtures.
- [ ] 1330. Document hardening limits.

## W133 — Docs wave 9 (1331–1340)

- [ ] 1331. Test docs complete for wave-9.
- [ ] 1332. Test docs examples validate.
- [ ] 1333. Test link audit wave-9.
- [ ] 1334. Test counts reconcile.
- [ ] 1335. Snapshot docs wave-9 fixtures.
- [ ] 1336. Verify no docs test needs network.
- [ ] 1337. Verify no docs test needs credentials.
- [ ] 1338. Add a no-mock audit for docs wave-9 code.
- [ ] 1339. Add a secret scan for docs wave-9 fixtures.
- [ ] 1340. Document docs wave-9 limits.

## W134 — Rollup wave 9B (1341–1350)

- [ ] 1341. Add a W125–W133 evidence rollup.
- [ ] 1342. Reconcile W125–W133 with the wave-9 rollup.
- [ ] 1343. List every deferred executable check with its owner.
- [ ] 1344. Add a no-mock audit for wave-9B paths.
- [ ] 1345. Add a secret scan for wave-9B fixtures.
- [ ] 1346. Verify no loop file imports provider, tool, or CLI code.
- [ ] 1347. Verify no loop test uses a live provider.
- [ ] 1348. Add a changelog entry for wave-9B edges.
- [ ] 1349. Add a static review matrix for tasks 1251–1350.
- [ ] 1350. Publish the W125–W133 rollup.

## W135 — Turn final wave 10 (1351–1360)

- [ ] 1351. Final turn error catalog.
- [ ] 1352. Final turn docs.
- [ ] 1353. Final turn snapshot.
- [ ] 1354. Final turn fuzz.
- [ ] 1355. Snapshot final turn fixtures.
- [ ] 1356. Verify no final test uses a live provider.
- [ ] 1357. Verify no final test needs credentials.
- [ ] 1358. Add a no-mock audit for final turn code.
- [ ] 1359. Add a secret scan for final turn fixtures.
- [ ] 1360. Document final turn limits.

## W136 — Event final wave 10 (1361–1370)

- [ ] 1361. Final event error catalog.
- [ ] 1362. Final event docs.
- [ ] 1363. Final event snapshot.
- [ ] 1364. Final event fuzz.
- [ ] 1365. Snapshot final event fixtures.
- [ ] 1366. Verify no final test uses a live provider.
- [ ] 1367. Verify no final test needs credentials.
- [ ] 1368. Add a no-mock audit for final event code.
- [ ] 1369. Add a secret scan for final event fixtures.
- [ ] 1370. Document final event limits.

## W137 — Approval final wave 10 (1371–1380)

- [ ] 1371. Final approval error catalog.
- [ ] 1372. Final approval docs.
- [ ] 1373. Final approval snapshot.
- [ ] 1374. Final approval fuzz.
- [ ] 1375. Snapshot final approval fixtures.
- [ ] 1376. Verify no final test auto-allows.
- [ ] 1377. Verify no final test uses a live provider.
- [ ] 1378. Add a no-mock audit for final approval code.
- [ ] 1379. Add a secret scan for final approval fixtures.
- [ ] 1380. Document final approval limits.

## W138 — Dispatch final wave 10 (1381–1390)

- [ ] 1381. Final dispatch error catalog.
- [ ] 1382. Final dispatch docs.
- [ ] 1383. Final dispatch snapshot.
- [ ] 1384. Final dispatch fuzz.
- [ ] 1385. Snapshot final dispatch fixtures.
- [ ] 1386. Verify no final test uses a live provider.
- [ ] 1387. Verify no final test needs credentials.
- [ ] 1388. Add a no-mock audit for final dispatch code.
- [ ] 1389. Add a secret scan for final dispatch fixtures.
- [ ] 1390. Document final dispatch limits.

## W139 — Budget final wave 10 (1391–1400)

- [ ] 1391. Final budget error catalog.
- [ ] 1392. Final budget docs.
- [ ] 1393. Final budget snapshot.
- [ ] 1394. Final budget matrix.
- [ ] 1395. Snapshot final budget fixtures.
- [ ] 1396. Verify no final test uses a live provider.
- [ ] 1397. Verify no final test needs credentials.
- [ ] 1398. Add a no-mock audit for final budget code.
- [ ] 1399. Add a secret scan for final budget fixtures.
- [ ] 1400. Document final budget limits.

## W140 — Interrupt final wave 10 (1401–1410)

- [ ] 1401. Final interrupt error catalog.
- [ ] 1402. Final interrupt docs.
- [ ] 1403. Final interrupt snapshot.
- [ ] 1404. Final interrupt bounds matrix.
- [ ] 1405. Snapshot final interrupt fixtures.
- [ ] 1406. Verify no final test uses a live provider.
- [ ] 1407. Verify no final test needs credentials.
- [ ] 1408. Add a no-mock audit for final interrupt code.
- [ ] 1409. Add a secret scan for final interrupt fixtures.
- [ ] 1410. Document final interrupt limits.

## W141 — Retry final wave 10 (1411–1420)

- [ ] 1411. Final retry error catalog.
- [ ] 1412. Final retry docs.
- [ ] 1413. Final retry snapshot.
- [ ] 1414. Final retry bounds matrix.
- [ ] 1415. Snapshot final retry fixtures.
- [ ] 1416. Verify no final test uses a live provider.
- [ ] 1417. Verify no final test needs credentials.
- [ ] 1418. Add a no-mock audit for final retry code.
- [ ] 1419. Add a secret scan for final retry fixtures.
- [ ] 1420. Document final retry limits.

## W142 — Snapshot final wave 10 (1421–1430)

- [ ] 1421. Final snapshot error catalog.
- [ ] 1422. Final snapshot docs.
- [ ] 1423. Final snapshot snapshot.
- [ ] 1424. Final snapshot bounds matrix.
- [ ] 1425. Snapshot final snapshot fixtures.
- [ ] 1426. Verify no final test uses a live provider.
- [ ] 1427. Verify no final test needs credentials.
- [ ] 1428. Add a no-mock audit for final snapshot code.
- [ ] 1429. Add a secret scan for final snapshot fixtures.
- [ ] 1430. Document final snapshot limits.

## W143 — Registry final wave 10 (1431–1440)

- [ ] 1431. Final registry error catalog.
- [ ] 1432. Final registry docs.
- [ ] 1433. Final registry snapshot.
- [ ] 1434. Final registry bounds matrix.
- [ ] 1435. Snapshot final registry fixtures.
- [ ] 1436. Verify no final test uses a live provider.
- [ ] 1437. Verify no final test needs credentials.
- [ ] 1438. Add a no-mock audit for final registry code.
- [ ] 1439. Add a secret scan for final registry fixtures.
- [ ] 1440. Document final registry limits.

## W144 — Rollup wave 10 (1441–1450)

- [ ] 1441. Add a W135–W143 evidence rollup.
- [ ] 1442. Reconcile W135–W143 with earlier rollups.
- [ ] 1443. List every deferred executable check with its owner.
- [ ] 1444. Add a no-mock audit for wave-10 paths.
- [ ] 1445. Add a secret scan for wave-10 fixtures.
- [ ] 1446. Verify no loop file imports provider, tool, or CLI code.
- [ ] 1447. Verify no loop test uses a live provider.
- [ ] 1448. Add a changelog entry for wave-10 edges.
- [ ] 1449. Add a static review matrix for tasks 1351–1450.
- [ ] 1450. Publish the W135–W143 rollup.

## W145 — Turn interop wave 11 (1451–1460)

- [ ] 1451. Test turn+provider contract compose.
- [ ] 1452. Test turn+tool contract compose.
- [ ] 1453. Test interop errors name the layer.
- [ ] 1454. Test interop snapshot stable.
- [ ] 1455. Snapshot interop fixtures.
- [ ] 1456. Verify no interop test uses a live provider.
- [ ] 1457. Verify no interop test needs credentials.
- [ ] 1458. Add a no-mock audit for interop code.
- [ ] 1459. Add a secret scan for interop fixtures.
- [ ] 1460. Document interop limits.

## W146 — Event interop wave 11 (1461–1470)

- [ ] 1461. Test event+bus contract compose.
- [ ] 1462. Test event+snapshot compose.
- [ ] 1463. Test interop errors typed.
- [ ] 1464. Test interop snapshot stable.
- [ ] 1465. Snapshot event-interop fixtures.
- [ ] 1466. Verify no interop test uses a live provider.
- [ ] 1467. Verify no interop test needs credentials.
- [ ] 1468. Add a no-mock audit for event-interop code.
- [ ] 1469. Add a secret scan for event-interop fixtures.
- [ ] 1470. Document event-interop limits.

## W147 — Cross wave 11 (1471–1480)

- [ ] 1471. Test turn+event+approval+dispatch compose.
- [ ] 1472. Test cross errors name the layer.
- [ ] 1473. Test cross snapshot stable.
- [ ] 1474. Test cross fuzz never panics.
- [ ] 1475. Snapshot cross fixtures.
- [ ] 1476. Verify no cross test uses a live provider.
- [ ] 1477. Verify no cross test needs credentials.
- [ ] 1478. Add a no-mock audit for cross code.
- [ ] 1479. Add a secret scan for cross fixtures.
- [ ] 1480. Document cross limits.

## W148 — Fuzz final wave 11 (1481–1490)

- [ ] 1481. Final fuzz corpus coverage.
- [ ] 1482. Final fuzz regression pins.
- [ ] 1483. Final fuzz bound matrix.
- [ ] 1484. Final fuzz maintenance notes.
- [ ] 1485. Snapshot final fuzz fixtures.
- [ ] 1486. Verify no fuzz test uses a live provider.
- [ ] 1487. Verify no fuzz test needs credentials.
- [ ] 1488. Add a no-mock audit for final fuzz code.
- [ ] 1489. Add a secret scan for final fuzz fixtures.
- [ ] 1490. Document final fuzz limits.

## W149 — Perf final wave 11 (1491–1500)

- [ ] 1491. Final perf error catalog.
- [ ] 1492. Final perf docs.
- [ ] 1493. Final perf snapshot.
- [ ] 1494. Final perf budget matrix.
- [ ] 1495. Snapshot final perf fixtures.
- [ ] 1496. Verify no perf test asserts wall-clock on CI.
- [ ] 1497. Verify no perf test needs credentials.
- [ ] 1498. Add a no-mock audit for final perf code.
- [ ] 1499. Add a secret scan for final perf fixtures.
- [ ] 1500. Document final perf limits.

## W150 — Docs final wave 11 (1501–1510)

- [ ] 1501. Final error-code docs complete.
- [ ] 1502. Final docs examples validate.
- [ ] 1503. Final link audit.
- [ ] 1504. Final counts reconcile.
- [ ] 1505. Snapshot final docs fixtures.
- [ ] 1506. Verify no docs test needs network.
- [ ] 1507. Verify no docs test needs credentials.
- [ ] 1508. Add a no-mock audit for final docs code.
- [ ] 1509. Add a secret scan for final docs fixtures.
- [ ] 1510. Document final docs limits.

## W151 — Compat final wave 11 (1511–1520)

- [ ] 1511. Final oracle parity recorded.
- [ ] 1512. Final divergences with reasons.
- [ ] 1513. Final version skew typed.
- [ ] 1514. Final handler notes.
- [ ] 1515. Snapshot final compat fixtures.
- [ ] 1516. Verify no compat test needs live upstream.
- [ ] 1517. Verify no compat test needs credentials.
- [ ] 1518. Add a no-mock audit for final compat code.
- [ ] 1519. Add a secret scan for final compat fixtures.
- [ ] 1520. Document final compat limits.

## W152 — Hardening final wave 11 (1521–1530)

- [ ] 1521. Final TOCTOU audit.
- [ ] 1522. Final canonicalization audit.
- [ ] 1523. Final error-path audit.
- [ ] 1524. Final audit-survival audit.
- [ ] 1525. Snapshot final hardening fixtures.
- [ ] 1526. Verify no hardening test uses a live provider.
- [ ] 1527. Verify no hardening test needs credentials.
- [ ] 1528. Add a no-mock audit for final hardening code.
- [ ] 1529. Add a secret scan for final hardening fixtures.
- [ ] 1530. Document final hardening limits.

## W153 — Rollup wave 11B (1531–1540)

- [ ] 1531. Add a W145–W152 evidence rollup.
- [ ] 1532. Reconcile W145–W152 with the wave-10 rollup.
- [ ] 1533. List every deferred executable check with its owner.
- [ ] 1534. Add a no-mock audit for wave-11B paths.
- [ ] 1535. Add a secret scan for wave-11B fixtures.
- [ ] 1536. Verify no loop file imports provider, tool, or CLI code.
- [ ] 1537. Verify no loop test uses a live provider.
- [ ] 1538. Add a changelog entry for wave-11B edges.
- [ ] 1539. Add a static review matrix for tasks 1451–1540.
- [ ] 1540. Publish the W145–W152 rollup.

## W154 — Deep wave 12 (1541–1550)

- [ ] 1541. Test deep turn nesting bounded.
- [ ] 1542. Test deep event trees bounded.
- [ ] 1543. Test deep approval chains bounded.
- [ ] 1544. Test deep dispatch chains bounded.
- [ ] 1545. Snapshot deep fixtures.
- [ ] 1546. Verify no deep test uses a live provider.
- [ ] 1547. Verify no deep test needs credentials.
- [ ] 1548. Add a no-mock audit for deep code.
- [ ] 1549. Add a secret scan for deep fixtures.
- [ ] 1550. Document deep limits.

## W155 — Watch wave 12 (1551–1560)

- [ ] 1551. Test turn watch fires on completion.
- [ ] 1552. Test event watch coalesces.
- [ ] 1553. Test watch cancel stops events.
- [ ] 1554. Test watch audit logged.
- [ ] 1555. Snapshot watch fixtures.
- [ ] 1556. Verify no watch test uses a live provider.
- [ ] 1557. Verify no watch test needs credentials.
- [ ] 1558. Add a no-mock audit for watch code.
- [ ] 1559. Add a secret scan for watch fixtures.
- [ ] 1560. Document watch limits.

## W156 — Lock wave 12 (1561–1570)

- [ ] 1561. Test turn locks bounded.
- [ ] 1562. Test lock ordering avoids deadlock.
- [ ] 1563. Test lock release on error.
- [ ] 1564. Test lock audit logged.
- [ ] 1565. Snapshot lock fixtures.
- [ ] 1566. Verify no lock test deadlocks past bound.
- [ ] 1567. Verify no lock test needs credentials.
- [ ] 1568. Add a no-mock audit for lock code.
- [ ] 1569. Add a secret scan for lock fixtures.
- [ ] 1570. Document lock limits.

## W157 — Lease wave 12 (1571–1580)

- [ ] 1571. Test turn lease bounded.
- [ ] 1572. Test lease expiry releases.
- [ ] 1573. Test lease renewal documented.
- [ ] 1574. Test lease audit logged.
- [ ] 1575. Snapshot lease fixtures.
- [ ] 1576. Verify no lease test uses a live provider.
- [ ] 1577. Verify no lease test needs credentials.
- [ ] 1578. Add a no-mock audit for lease code.
- [ ] 1579. Add a secret scan for lease fixtures.
- [ ] 1580. Document lease limits.

## W158 — Quota wave 12 (1581–1590)

- [ ] 1581. Test turn quotas enforced.
- [ ] 1582. Test quota errors typed.
- [ ] 1583. Test quota reset documented.
- [ ] 1584. Test quota audit logged.
- [ ] 1585. Snapshot quota fixtures.
- [ ] 1586. Verify no quota test uses a live provider.
- [ ] 1587. Verify no quota test needs credentials.
- [ ] 1588. Add a no-mock audit for quota code.
- [ ] 1589. Add a secret scan for quota fixtures.
- [ ] 1590. Document quota limits.

## W159 — Alert wave 12 (1591–1600)

- [ ] 1591. Test alert thresholds pinned.
- [ ] 1592. Test alert delivery redacted.
- [ ] 1593. Test alert flapping damped.
- [ ] 1594. Test alert audit logged.
- [ ] 1595. Snapshot alert fixtures.
- [ ] 1596. Verify no alert test uses a live provider.
- [ ] 1597. Verify no alert test needs credentials.
- [ ] 1598. Add a no-mock audit for alert code.
- [ ] 1599. Add a secret scan for alert fixtures.
- [ ] 1600. Document alert limits.

## W160 — Chain wave 12 (1601–1610)

- [ ] 1601. Test chained turns preserve order.
- [ ] 1602. Test chain failure aborts typed.
- [ ] 1603. Test chain budget enforced.
- [ ] 1604. Test chain audit logged.
- [ ] 1605. Snapshot chain fixtures.
- [ ] 1606. Verify no chain test uses a live provider.
- [ ] 1607. Verify no chain test needs credentials.
- [ ] 1608. Add a no-mock audit for chain code.
- [ ] 1609. Add a secret scan for chain fixtures.
- [ ] 1610. Document chain limits.

## W161 — Index wave 12 (1611–1620)

- [ ] 1611. Test event index rebuild deterministic.
- [ ] 1612. Test index corruption detected typed.
- [ ] 1613. Test index query bounded.
- [ ] 1614. Test index audit logged.
- [ ] 1615. Snapshot index fixtures.
- [ ] 1616. Verify no index test uses a live provider.
- [ ] 1617. Verify no index test needs credentials.
- [ ] 1618. Add a no-mock audit for index code.
- [ ] 1619. Add a secret scan for index fixtures.
- [ ] 1620. Document index limits.

## W162 — Route wave 12 (1621–1630)

- [ ] 1621. Test approval routing deterministic.
- [ ] 1622. Test dispatch routing deterministic.
- [ ] 1623. Test route changes versioned.
- [ ] 1624. Test route audit logged.
- [ ] 1625. Snapshot route fixtures.
- [ ] 1626. Verify no route test auto-allows.
- [ ] 1627. Verify no route test uses a live provider.
- [ ] 1628. Add a no-mock audit for route code.
- [ ] 1629. Add a secret scan for route fixtures.
- [ ] 1630. Document route limits.

## W163 — Fallback wave 12 (1631–1640)

- [ ] 1631. Test fallback dispatch pinned.
- [ ] 1632. Test fallback triggers documented.
- [ ] 1633. Test fallback never loops.
- [ ] 1634. Test fallback audit logged.
- [ ] 1635. Snapshot fallback fixtures.
- [ ] 1636. Verify no fallback test uses a live provider.
- [ ] 1637. Verify no fallback test needs credentials.
- [ ] 1638. Add a no-mock audit for fallback code.
- [ ] 1639. Add a secret scan for fallback fixtures.
- [ ] 1640. Document fallback limits.

## W164 — Isolate wave 12 (1641–1650)

- [ ] 1641. Test tenant isolation enforced.
- [ ] 1642. Test quota per tenant.
- [ ] 1643. Test noisy-neighbor caps.
- [ ] 1644. Test isolation audit logged.
- [ ] 1645. Snapshot isolate fixtures.
- [ ] 1646. Verify no isolate test uses a live provider.
- [ ] 1647. Verify no isolate test needs credentials.
- [ ] 1648. Add a no-mock audit for isolate code.
- [ ] 1649. Add a secret scan for isolate fixtures.
- [ ] 1650. Document isolate limits.

## W165 — Rollup wave 12 (1651–1660)

- [ ] 1651. Add a W155–W164 evidence rollup.
- [ ] 1652. Reconcile W155–W164 with earlier rollups.
- [ ] 1653. List every deferred executable check with its owner.
- [ ] 1654. Add a no-mock audit for wave-12 paths.
- [ ] 1655. Add a secret scan for wave-12 fixtures.
- [ ] 1656. Verify no loop file imports provider, tool, or CLI code.
- [ ] 1657. Verify no loop test uses a live provider.
- [ ] 1658. Add a changelog entry for wave-12 edges.
- [ ] 1659. Add a static review matrix for tasks 1551–1660.
- [ ] 1660. Publish the W155–W164 rollup.

## W166 — Turn policy wave 13 (1661–1670)

- [ ] 1661. Test turn policy file versioned.
- [ ] 1662. Test unknown policy keys reject typed.
- [ ] 1663. Test policy reload without restart.
- [ ] 1664. Test default-deny when policy missing.
- [ ] 1665. Snapshot policy fixtures.
- [ ] 1666. Verify no policy test uses a live provider.
- [ ] 1667. Verify no policy test needs credentials.
- [ ] 1668. Add a no-mock audit for policy code.
- [ ] 1669. Add a secret scan for policy fixtures.
- [ ] 1670. Document policy limits.

## W167 — Event policy wave 13 (1671–1680)

- [ ] 1671. Test event retention policy pinned.
- [ ] 1672. Test retention enforcement bounded.
- [ ] 1673. Test policy audit logged.
- [ ] 1674. Test policy version snapshot.
- [ ] 1675. Snapshot event-policy fixtures.
- [ ] 1676. Verify no policy test uses a live provider.
- [ ] 1677. Verify no policy test needs credentials.
- [ ] 1678. Add a no-mock audit for event-policy code.
- [ ] 1679. Add a secret scan for event-policy fixtures.
- [ ] 1680. Document event-policy limits.

## W168 — Approval version wave 13 (1681–1690)

- [ ] 1681. Test approval versions pinned.
- [ ] 1682. Test version drift fails loudly.
- [ ] 1683. Test version matrix snapshot.
- [ ] 1684. Test version audit logged.
- [ ] 1685. Snapshot version fixtures.
- [ ] 1686. Verify no version test auto-allows.
- [ ] 1687. Verify no version test uses a live provider.
- [ ] 1688. Add a no-mock audit for version code.
- [ ] 1689. Add a secret scan for version fixtures.
- [ ] 1690. Document version limits.

## W169 — Dispatch version wave 13 (1691–1700)

- [ ] 1691. Test dispatch versions pinned.
- [ ] 1692. Test version matrix snapshot.
- [ ] 1693. Test version errors typed.
- [ ] 1694. Test version audit logged.
- [ ] 1695. Snapshot dispatch-version fixtures.
- [ ] 1696. Verify no version test uses a live provider.
- [ ] 1697. Verify no version test needs credentials.
- [ ] 1698. Add a no-mock audit for dispatch-version code.
- [ ] 1699. Add a secret scan for dispatch-version fixtures.
- [ ] 1700. Document dispatch-version limits.

## W170 — Rollup wave 13 (1701–1710)

- [ ] 1701. Add a W166–W169 evidence rollup.
- [ ] 1702. Reconcile W166–W169 with earlier rollups.
- [ ] 1703. List every deferred executable check with its owner.
- [ ] 1704. Add a no-mock audit for wave-13 paths.
- [ ] 1705. Add a secret scan for wave-13 fixtures.
- [ ] 1706. Verify no loop file imports provider, tool, or CLI code.
- [ ] 1707. Verify no loop test uses a live provider.
- [ ] 1708. Add a changelog entry for wave-13 edges.
- [ ] 1709. Add a static review matrix for tasks 1661–1710.
- [ ] 1710. Publish the W166–W169 rollup.

## W171 — Turn audit wave 13 (1711–1720)

- [ ] 1711. Test turn audit append-only.
- [ ] 1712. Test tamper detected typed.
- [ ] 1713. Test rotation preserves head.
- [ ] 1714. Test readback redacts secrets.
- [ ] 1715. Snapshot turn-audit fixtures.
- [ ] 1716. Verify no audit test writes real secrets.
- [ ] 1717. Verify no audit test uses a live provider.
- [ ] 1718. Add a no-mock audit for turn-audit code.
- [ ] 1719. Add a secret scan for turn-audit fixtures.
- [ ] 1720. Document turn-audit limits.

## W172 — Event audit wave 13 (1721–1730)

- [ ] 1721. Test event audit append-only.
- [ ] 1722. Test tamper detected typed.
- [ ] 1723. Test rotation preserves head.
- [ ] 1724. Test readback redacts secrets.
- [ ] 1725. Snapshot event-audit fixtures.
- [ ] 1726. Verify no audit test writes real secrets.
- [ ] 1727. Verify no audit test uses a live provider.
- [ ] 1728. Add a no-mock audit for event-audit code.
- [ ] 1729. Add a secret scan for event-audit fixtures.
- [ ] 1730. Document event-audit limits.

## W173 — Budget audit wave 13 (1731–1740)

- [ ] 1731. Test budget audit append-only.
- [ ] 1732. Test tamper detected typed.
- [ ] 1733. Test rotation preserves head.
- [ ] 1734. Test readback redacts secrets.
- [ ] 1735. Snapshot budget-audit fixtures.
- [ ] 1736. Verify no audit test writes real secrets.
- [ ] 1737. Verify no audit test uses a live provider.
- [ ] 1738. Add a no-mock audit for budget-audit code.
- [ ] 1739. Add a secret scan for budget-audit fixtures.
- [ ] 1740. Document budget-audit limits.

## W174 — Compat wave 13 (1741–1750)

- [ ] 1741. Test oracle parity recorded.
- [ ] 1742. Test divergences with reasons.
- [ ] 1743. Test version skew typed.
- [ ] 1744. Test handler notes current.
- [ ] 1745. Snapshot compat fixtures.
- [ ] 1746. Verify no compat test needs live upstream.
- [ ] 1747. Verify no compat test needs credentials.
- [ ] 1748. Add a no-mock audit for compat code.
- [ ] 1749. Add a secret scan for compat fixtures.
- [ ] 1750. Document compat limits.

## W175 — Rollup wave 13B (1751–1760)

- [ ] 1751. Add a W171–W174 evidence rollup.
- [ ] 1752. Reconcile W171–W174 with the wave-13 rollup.
- [ ] 1753. List every deferred executable check with its owner.
- [ ] 1754. Add a no-mock audit for wave-13B paths.
- [ ] 1755. Add a secret scan for wave-13B fixtures.
- [ ] 1756. Verify no loop file imports provider, tool, or CLI code.
- [ ] 1757. Verify no loop test uses a live provider.
- [ ] 1758. Add a changelog entry for wave-13B edges.
- [ ] 1759. Add a static review matrix for tasks 1711–1760.
- [ ] 1760. Publish the W171–W174 rollup.

## W176 — Final boxes wave 14 (1761–1770)

- [ ] 1761. Test max-turn-budget boundary typed.
- [ ] 1762. Test max-event-bus boundary typed.
- [ ] 1763. Test combined budgets enforced.
- [ ] 1764. Test all errors carry stable codes.
- [ ] 1765. Snapshot final-boundary fixtures.
- [ ] 1766. Verify no final test uses a live provider.
- [ ] 1767. Verify no final test needs credentials.
- [ ] 1768. Add a no-mock audit for final-boundary code.
- [ ] 1769. Add a secret scan for final-boundary fixtures.
- [ ] 1770. Document final-boundary limits.

## W177 — Rollup wave 14A (1771–1780)

- [ ] 1771. Add a W176 evidence rollup.
- [ ] 1772. Reconcile W176 with earlier rollups.
- [ ] 1773. List every deferred executable check with its owner.
- [ ] 1774. Add a no-mock audit for wave-14A paths.
- [ ] 1775. Add a secret scan for wave-14A fixtures.
- [ ] 1776. Verify no loop file imports provider, tool, or CLI code.
- [ ] 1777. Verify no loop test uses a live provider.
- [ ] 1778. Add a changelog entry for wave-14A edges.
- [ ] 1779. Add a static review matrix for tasks 1761–1780.
- [ ] 1780. Publish the W176 rollup.

## W178 — Evidence master wave 14 (1781–1790)

- [ ] 1781. Master evidence index all W boxes.
- [ ] 1782. Master deferred list with owners.
- [ ] 1783. Master fixture inventory with SHAs.
- [ ] 1784. Master changelog coverage audit.
- [ ] 1785. Snapshot evidence master.
- [ ] 1786. Verify every entry cited.
- [ ] 1787. Verify no entry needs credentials.
- [ ] 1788. Add a no-mock audit for evidence-master paths.
- [ ] 1789. Add a secret scan for evidence-master fixtures.
- [ ] 1790. Publish the evidence master.

## W179 — Matrix master wave 14 (1791–1800)

- [ ] 1791. Master phase matrix all turns.
- [ ] 1792. Master outcome matrix.
- [ ] 1793. Master error catalog.
- [ ] 1794. Master budget catalog.
- [ ] 1795. Snapshot matrix master.
- [ ] 1796. Verify no matrix claims an unbuilt path.
- [ ] 1797. Verify no matrix test needs credentials.
- [ ] 1798. Add a no-mock audit for matrix-master tooling.
- [ ] 1799. Add a secret scan for matrix-master fixtures.
- [ ] 1800. Publish the matrix master.

## W180 — Audit master wave 14 (1801–1810)

- [ ] 1801. Master redaction matrix all waves.
- [ ] 1802. Master no-mock coverage.
- [ ] 1803. Master secret-scan coverage.
- [ ] 1804. Master findings disposition.
- [ ] 1805. Snapshot audit master.
- [ ] 1806. Verify no audit modifies frozen files.
- [ ] 1807. Verify findings recorded with severity.
- [ ] 1808. Add a no-mock audit for audit-master tooling.
- [ ] 1809. Add a secret scan for audit-master outputs.
- [ ] 1810. Publish the audit master.

## W181 — Notes master wave 14 (1811–1820)

- [ ] 1811. Master compat notes all waves.
- [ ] 1812. Master deviation closure status.
- [ ] 1813. Master migration path index.
- [ ] 1814. Master handler rule index.
- [ ] 1815. Snapshot notes master.
- [ ] 1816. Verify notes match frozen contracts.
- [ ] 1817. Verify no note claims unmerged work.
- [ ] 1818. Add a no-mock audit for notes-master tooling.
- [ ] 1819. Add a secret scan for notes-master fixtures.
- [ ] 1820. Publish the notes master.

## W182 — Oracle master wave 14 (1821–1830)

- [ ] 1821. Master turn command reference.
- [ ] 1822. Master per-outcome evidence index.
- [ ] 1823. Master rerun instructions.
- [ ] 1824. Master troubleshooting index.
- [ ] 1825. Snapshot oracle master.
- [ ] 1826. Verify no oracle doc needs network.
- [ ] 1827. Verify no oracle doc needs credentials.
- [ ] 1828. Add a no-mock audit for oracle-master docs.
- [ ] 1829. Add a secret scan for oracle-master fixtures.
- [ ] 1830. Publish the oracle master.

## W183 — Rollup master wave 14 (1831–1840)

- [ ] 1831. Master rollup of all W rollups.
- [ ] 1832. Reconcile all wave rollups.
- [ ] 1833. Final deferred list with owners.
- [ ] 1834. Final no-mock audit for the lane.
- [ ] 1835. Final secret scan for the lane.
- [ ] 1836. Verify no loop file imports provider, tool, or CLI code.
- [ ] 1837. Verify no loop test uses a live provider.
- [ ] 1838. Add a changelog entry for the master rollup.
- [ ] 1839. Add a static review matrix for tasks 1831–1840.
- [ ] 1840. Publish the rollup master.

## W184 — Lane evidence final (1841–1850)

- [ ] 1841. Final evidence index all W boxes.
- [ ] 1842. Final deferred-check master with owners.
- [ ] 1843. Final fixture master inventory.
- [ ] 1844. Final changelog coverage audit.
- [ ] 1845. Snapshot lane-final index.
- [ ] 1846. Verify every index entry cited.
- [ ] 1847. Verify no index entry needs credentials.
- [ ] 1848. Add a no-mock audit for lane-final paths.
- [ ] 1849. Add a secret scan for lane-final fixtures.
- [ ] 1850. Publish the lane-final index.

## W185 — Lane matrix final (1851–1860)

- [ ] 1851. Final phase matrix all turns.
- [ ] 1852. Final outcome matrix.
- [ ] 1853. Final error catalog.
- [ ] 1854. Final budget catalog.
- [ ] 1855. Snapshot lane-final matrices.
- [ ] 1856. Verify no matrix claims an unbuilt path.
- [ ] 1857. Verify no matrix test needs credentials.
- [ ] 1858. Add a no-mock audit for lane-final tooling.
- [ ] 1859. Add a secret scan for lane-final fixtures.
- [ ] 1860. Publish the lane-final matrices.

## W186 — Lane audit final (1861–1870)

- [ ] 1861. Final redaction matrix all waves.
- [ ] 1862. Final no-mock coverage.
- [ ] 1863. Final secret-scan coverage.
- [ ] 1864. Final findings disposition.
- [ ] 1865. Snapshot lane-final audit.
- [ ] 1866. Verify no audit modifies frozen files.
- [ ] 1867. Verify findings recorded with severity.
- [ ] 1868. Add a no-mock audit for lane-final tooling.
- [ ] 1869. Add a secret scan for lane-final outputs.
- [ ] 1870. Publish the lane-final audit.

## W187 — Lane notes final (1871–1880)

- [ ] 1871. Final compat notes all waves.
- [ ] 1872. Final deviation closure status.
- [ ] 1873. Final migration path index.
- [ ] 1874. Final handler rule index.
- [ ] 1875. Snapshot lane-final notes.
- [ ] 1876. Verify notes match frozen contracts.
- [ ] 1877. Verify no note claims unmerged work.
- [ ] 1878. Add a no-mock audit for lane-final tooling.
- [ ] 1879. Add a secret scan for lane-final fixtures.
- [ ] 1880. Publish the lane-final notes.

## W188 — Lane oracle final (1881–1890)

- [ ] 1881. Final turn command reference.
- [ ] 1882. Final per-outcome evidence index.
- [ ] 1883. Final rerun instructions.
- [ ] 1884. Final troubleshooting index.
- [ ] 1885. Snapshot lane-final oracle.
- [ ] 1886. Verify no oracle doc needs network.
- [ ] 1887. Verify no oracle doc needs credentials.
- [ ] 1888. Add a no-mock audit for lane-final docs.
- [ ] 1889. Add a secret scan for lane-final fixtures.
- [ ] 1890. Publish the lane-final oracle.

## W189 — Lane rollup final (1891–1900)

- [ ] 1891. Final rollup of all W rollups.
- [ ] 1892. Reconcile all wave rollups.
- [ ] 1893. Final deferred list with owners.
- [ ] 1894. Final no-mock audit for the lane.
- [ ] 1895. Final secret scan for the lane.
- [ ] 1896. Verify no loop file imports provider, tool, or CLI code.
- [ ] 1897. Verify no loop test uses a live provider.
- [ ] 1898. Add a changelog entry for the final rollup.
- [ ] 1899. Add a static review matrix for tasks 1891–1900.
- [ ] 1900. Publish the lane-final rollup.

## W190 — Lane evidence deep (1901–1910)

- [ ] 1901. Evidence for every merged turn PR.
- [ ] 1902. Evidence for every merged event PR.
- [ ] 1903. Evidence for every merged approval PR.
- [ ] 1904. Evidence for every merged dispatch PR.
- [ ] 1905. Snapshot evidence-deep index.
- [ ] 1906. Verify every entry cited.
- [ ] 1907. Verify no entry needs credentials.
- [ ] 1908. Add a no-mock audit for evidence-deep paths.
- [ ] 1909. Add a secret scan for evidence-deep fixtures.
- [ ] 1910. Publish the evidence-deep index.

## W191 — Lane gaps deep (1911–1920)

- [ ] 1911. Age every known gap in days.
- [ ] 1912. Owner for every gap.
- [ ] 1913. Closure criteria per gap.
- [ ] 1914. Stale-gap escalation list.
- [ ] 1915. Snapshot gap-deep ledger.
- [ ] 1916. Verify no gap claimed closed without cite.
- [ ] 1917. Verify no gap needs credentials.
- [ ] 1918. Add a no-mock audit for gap-deep tooling.
- [ ] 1919. Add a secret scan for gap-deep outputs.
- [ ] 1920. Publish the gap-deep ledger.

## W192 — Lane fixtures deep (1921–1930)

- [ ] 1921. Per-fixture consumer list.
- [ ] 1922. Per-fixture freshness date.
- [ ] 1923. Per-fixture SHA ledger.
- [ ] 1924. Orphan-fixture verdicts.
- [ ] 1925. Snapshot fixture-deep ledger.
- [ ] 1926. Verify no step modifies frozen fixtures.
- [ ] 1927. Verify no step needs credentials.
- [ ] 1928. Add a no-mock audit for fixture-deep tooling.
- [ ] 1929. Add a secret scan for fixture-deep outputs.
- [ ] 1930. Publish the fixture-deep ledger.

## W193 — Lane compat deep (1931–1940)

- [ ] 1931. Per-PR compat note.
- [ ] 1932. Per-deviation closure status.
- [ ] 1933. Per-migration path index.
- [ ] 1934. Per-handler rule index.
- [ ] 1935. Snapshot compat-deep index.
- [ ] 1936. Verify notes match frozen contracts.
- [ ] 1937. Verify no note claims unmerged work.
- [ ] 1938. Add a no-mock audit for compat-deep tooling.
- [ ] 1939. Add a secret scan for compat-deep fixtures.
- [ ] 1940. Publish the compat-deep index.

## W194 — Lane handler deep (1941–1950)

- [ ] 1941. Per-outcome handler mapping.
- [ ] 1942. Per-error handler mapping.
- [ ] 1943. Per-budget handler mapping.
- [ ] 1944. Per-interrupt handler mapping.
- [ ] 1945. Snapshot handler-deep index.
- [ ] 1946. Verify mappings cite merged code.
- [ ] 1947. Verify no mapping needs credentials.
- [ ] 1948. Add a no-mock audit for handler-deep code.
- [ ] 1949. Add a secret scan for handler-deep fixtures.
- [ ] 1950. Publish the handler-deep index.

## W195 — Lane chain deep (1951–1960)

- [ ] 1951. Per-level chain bound.
- [ ] 1952. Per-level error mapping.
- [ ] 1953. Per-level audit rule.
- [ ] 1954. Per-level budget rule.
- [ ] 1955. Snapshot chain-deep index.
- [ ] 1956. Verify bounds cite merged code.
- [ ] 1957. Verify no mapping needs credentials.
- [ ] 1958. Add a no-mock audit for chain-deep code.
- [ ] 1959. Add a secret scan for chain-deep fixtures.
- [ ] 1960. Publish the chain-deep index.

## W196 — Lane perf deep (1961–1970)

- [ ] 1961. Per-turn perf budget.
- [ ] 1962. Per-event perf budget.
- [ ] 1963. Per-dispatch perf budget.
- [ ] 1964. Per-outcome perf budget.
- [ ] 1965. Snapshot perf-deep index.
- [ ] 1966. Verify no perf test asserts wall-clock on CI.
- [ ] 1967. Verify no perf test needs credentials.
- [ ] 1968. Add a no-mock audit for perf-deep code.
- [ ] 1969. Add a secret scan for perf-deep fixtures.
- [ ] 1970. Publish the perf-deep index.

## W197 — Lane pre-final (1971–1980)

- [ ] 1971. Pre-final evidence sweep all W boxes.
- [ ] 1972. Pre-final deferred sweep with owners.
- [ ] 1973. Pre-final fixture sweep with SHAs.
- [ ] 1974. Pre-final changelog sweep.
- [ ] 1975. Snapshot pre-final index.
- [ ] 1976. Verify every entry cited.
- [ ] 1977. Verify no entry needs credentials.
- [ ] 1978. Add a no-mock audit for pre-final paths.
- [ ] 1979. Add a secret scan for pre-final fixtures.
- [ ] 1980. Publish the pre-final index.

## W198 — Lane review (1981–1990)

- [ ] 1981. Review matrix waves 5–14.
- [ ] 1982. Review deferred list final.
- [ ] 1983. Review fixture inventory final.
- [ ] 1984. Review changelog coverage final.
- [ ] 1985. Snapshot review index.
- [ ] 1986. Verify every entry cited.
- [ ] 1987. Verify no entry needs credentials.
- [ ] 1988. Add a no-mock audit for review paths.
- [ ] 1989. Add a secret scan for review fixtures.
- [ ] 1990. Publish the review index.

## W199 — Wave-12 completion (1991–2000)

- [ ] 1991. Add a final W65–W198 evidence rollup.
- [ ] 1992. Reconcile all W rollups 1–2000 (wave scope).
- [ ] 1993. List every deferred executable check with its owner.
- [ ] 1994. Add a no-mock audit for the full lane.
- [ ] 1995. Add a secret scan for the full lane.
- [ ] 1996. Verify no loop file imports provider, tool, or CLI code.
- [ ] 1997. Verify no loop test uses a live provider.
- [ ] 1998. Add a changelog entry for the 2000-box wave.
- [ ] 1999. Add a static review matrix for tasks 1–2000.
- [ ] 2000. Publish the wave completion report for the loop.

## W200 — Event edges wave 13 (2001–2010)

- [ ] 2001. Test message-start event carries session + model.
- [ ] 2002. Test message-delta coalescing preserves order.
- [ ] 2003. Test message-complete carries usage + stop reason.
- [ ] 2004. Test retry event metadata pinned.
- [ ] 2005. Test turn-cancelled event distinct from error.
- [ ] 2006. Test tool-call event redacts secret args.
- [ ] 2007. Test tool-result event carries output metadata.
- [ ] 2008. Test error event taxonomy snapshot.
- [ ] 2009. Snapshot the W200 event matrix.
- [ ] 2010. Add a static review matrix for tasks 2001–2010.

## W201 — Turn registry wave 13 (2011–2020)

- [ ] 2011. Test turn registry accepts one active turn per session.
- [ ] 2012. Test concurrent-turn guard rejects second turn typed.
- [ ] 2013. Test turn input with attachments + budget pinned.
- [ ] 2014. Test turn phase transitions validated in order.
- [ ] 2015. Test turn snapshot captures pending tools redacted.
- [ ] 2016. Test turn phase enum round-trips via serde.
- [ ] 2017. Test turn budgets enforced per turn.
- [ ] 2018. Test turn stop reasons taxonomy pinned.
- [ ] 2019. Snapshot the W201 turn matrix.
- [ ] 2020. Add a static review matrix for tasks 2011–2020.

## W202 — Approval wave 13 (2021–2030)

- [ ] 2021. Test approval fail-closed matrix (deny default).
- [ ] 2022. Test approval timeout defaults to deny, recorded.
- [ ] 2023. Test approval prompt-required paths listed.
- [ ] 2024. Test approval-denied turn stops safely.
- [ ] 2025. Test approval-allowed turn continues with record.
- [ ] 2026. Test approval prompt redacts secret fields.
- [ ] 2027. Test approval cache never spans sessions.
- [ ] 2028. Test approval denial error carries tool id.
- [ ] 2029. Snapshot the W202 approval matrix.
- [ ] 2030. Add a static review matrix for tasks 2021–2030.

## W203 — Dispatch wave 13 (2031–2040)

- [ ] 2031. Test dispatch unknown-tool error typed.
- [ ] 2032. Test dispatch alias resolution recorded.
- [ ] 2033. Test dispatch timeout per tool call.
- [ ] 2034. Test dispatch seam over hermes-tools pinned.
- [ ] 2035. Test dispatch with disabled tool fails closed.
- [ ] 2036. Test dispatch result pairing by call id.
- [ ] 2037. Test dispatch concurrency cap enforced.
- [ ] 2038. Test dispatch validates args pre-call.
- [ ] 2039. Snapshot the W203 dispatch matrix.
- [ ] 2040. Add a static review matrix for tasks 2031–2040.

## W204 — Budget wave 13 (2041–2050)

- [ ] 2041. Test token-cap budget edges pinned.
- [ ] 2042. Test one-shot budget warning event fires once.
- [ ] 2043. Test turn-budget exceeded stops typed.
- [ ] 2044. Test tool-budget exceeded stops typed.
- [ ] 2045. Test budget reset per turn documented.
- [ ] 2046. Test budget accounting excludes redacted bytes note.
- [ ] 2047. Test budget warning redacts values.
- [ ] 2048. Test zero-budget turn rejected typed.
- [ ] 2049. Snapshot the W204 budget matrix.
- [ ] 2050. Add a static review matrix for tasks 2041–2050.

## W205 — Outcome wave 13 (2051–2060)

- [ ] 2051. Test outcome wire names pinned.
- [ ] 2052. Test outcome serde round-trips.
- [ ] 2053. Test first-terminal-wins across outcomes.
- [ ] 2054. Test tool-failure vs approval-denial outcomes distinct.
- [ ] 2055. Test provider-failure outcome mapping pinned.
- [ ] 2056. Test interrupted outcome recorded with partial state.
- [ ] 2057. Test outcome coverage matrix complete.
- [ ] 2058. Test outcome precedence documented.
- [ ] 2059. Snapshot the W205 outcome matrix.
- [ ] 2060. Add a static review matrix for tasks 2051–2060.

## W206 — Lifecycle wave 13 (2061–2070)

- [ ] 2061. Test turn lifecycle happy path end to end (fixture provider).
- [ ] 2062. Test lifecycle with one tool call completes.
- [ ] 2063. Test lifecycle with sequential tool calls completes.
- [ ] 2064. Test interrupt mid-stream marks unknown if ambiguous.
- [ ] 2065. Test cancel aborts HTTP, recorded.
- [ ] 2066. Test lifecycle with provider double, temp sandbox.
- [ ] 2067. Test lifecycle determinism on fixtures.
- [ ] 2068. Test lifecycle rejects second concurrent turn.
- [ ] 2069. Snapshot the W206 lifecycle matrix.
- [ ] 2070. Add a static review matrix for tasks 2061–2070.

## W207 — Transition wave 13 (2071–2080)

- [ ] 2071. Test turn transition matrix complete.
- [ ] 2072. Test skip transition rejected typed.
- [ ] 2073. Test retry idempotency pinned.
- [ ] 2074. Test phase docs match transition code.
- [ ] 2075. Test invalid transition errors typed.
- [ ] 2076. Test transition audit log redacted.
- [ ] 2077. Test transition with budget-exhaustion path.
- [ ] 2078. Test transition with approval-denial path.
- [ ] 2079. Snapshot the W207 transition matrix.
- [ ] 2080. Add a static review matrix for tasks 2071–2080.

## W208 — Snapshot wave 13 (2081–2090)

- [ ] 2081. Test mid-turn snapshot captures state.
- [ ] 2082. Test snapshot redacts pending tool args.
- [ ] 2083. Test snapshot schema fixture pinned.
- [ ] 2084. Test snapshot restore note (no live claim).
- [ ] 2085. Test snapshot with 1k tool calls capped.
- [ ] 2086. Test snapshot ids unique per turn.
- [ ] 2087. Test snapshot export redacted.
- [ ] 2088. Test snapshot import validates version.
- [ ] 2089. Snapshot the W208 snapshot matrix.
- [ ] 2090. Add a static review matrix for tasks 2081–2090.

## W209 — Failure wave 13 (2091–2100)

- [ ] 2091. Test provider failure maps to typed outcome.
- [ ] 2092. Test transport failure maps to typed outcome.
- [ ] 2093. Test auth failure maps to typed outcome.
- [ ] 2094. Test rate-limit failure maps to typed outcome.
- [ ] 2095. Test context-exhaustion maps to typed outcome.
- [ ] 2096. Test payment failure maps to typed outcome.
- [ ] 2097. Test failure fixtures carry exact messages.
- [ ] 2098. Test failure redaction applied.
- [ ] 2099. Snapshot the W209 failure matrix.
- [ ] 2100. Add a static review matrix for tasks 2091–2100.

## W210 — Event edges wave 14 (2101–2110)

- [ ] 2101. Test event ordering stable across replays.
- [ ] 2102. Test event ids unique per turn.
- [ ] 2103. Test event timestamps monotonic.
- [ ] 2104. Test event serde stability across runs.
- [ ] 2105. Test event redaction at emission time.
- [ ] 2106. Test event bus backpressure drops-or-blocks noted.
- [ ] 2107. Test event replay reconstructs transcript.
- [ ] 2108. Test event with 10k deltas capped.
- [ ] 2109. Snapshot the W210 event matrix.
- [ ] 2110. Add a static review matrix for tasks 2101–2110.

## W211 — Turn wave 14 (2111–2120)

- [ ] 2111. Test turn with 100 tool calls sequenced.
- [ ] 2112. Test turn with nested approvals fails closed.
- [ ] 2113. Test turn timeout aborts with typed outcome.
- [ ] 2114. Test turn with empty prompt rejected typed.
- [ ] 2115. Test turn with 1MB prompt capped typed.
- [ ] 2116. Test turn registry eviction on session end.
- [ ] 2117. Test turn idempotency keys pinned.
- [ ] 2118. Test turn with attachments capped.
- [ ] 2119. Snapshot the W211 turn matrix.
- [ ] 2120. Add a static review matrix for tasks 2111–2120.

## W212 — Approval/dispatch wave 14 (2121–2130)

- [ ] 2121. Test approval with 100 pending calls queued.
- [ ] 2122. Test approval bulk-deny stops turn.
- [ ] 2123. Test dispatch with 100 queued calls capped.
- [ ] 2124. Test dispatch retry-once on transport error.
- [ ] 2125. Test dispatch no-retry on deterministic error.
- [ ] 2126. Test approval+dispatch combined matrix.
- [ ] 2127. Test dispatch result-size cap enforced.
- [ ] 2128. Test approval prompt for each destructive call.
- [ ] 2129. Snapshot the W212 matrix.
- [ ] 2130. Add a static review matrix for tasks 2121–2130.

## W213 — Budget/outcome wave 14 (2131–2140)

- [ ] 2131. Test combined turn+tool budget enforced.
- [ ] 2132. Test budget exhaustion mid-tool-call aborts typed.
- [ ] 2133. Test outcome for budget-exhaustion pinned.
- [ ] 2134. Test outcome for cancelled-with-partial pinned.
- [ ] 2135. Test outcome wire compat with W205 fixtures.
- [ ] 2136. Test budget events redacted.
- [ ] 2137. Test budget with 1M-token cap typed.
- [ ] 2138. Test outcome for unknown-ambiguous marked unknown.
- [ ] 2139. Snapshot the W213 matrix.
- [ ] 2140. Add a static review matrix for tasks 2131–2140.

## W214 — Lifecycle wave 14 (2141–2150)

- [ ] 2141. Test lifecycle with 10 sequential calls completes.
- [ ] 2142. Test lifecycle with mixed success/failure aggregates.
- [ ] 2143. Test lifecycle with approval at step 5 continues.
- [ ] 2144. Test lifecycle with denial at step 5 stops.
- [ ] 2145. Test lifecycle with interrupt at each phase.
- [ ] 2146. Test lifecycle with provider double latency note.
- [ ] 2147. Test lifecycle temp sandbox cleaned post-run.
- [ ] 2148. Test lifecycle with redacted transcript export.
- [ ] 2149. Snapshot the W214 lifecycle matrix.
- [ ] 2150. Add a static review matrix for tasks 2141–2150.

## W215 — Rollup waves 13–14 (2151–2160)

- [ ] 2151. Roll up W200–W209 evidence into one index.
- [ ] 2152. Roll up W210–W214 evidence into one index.
- [ ] 2153. Reconcile W200–W214 with W65–W199.
- [ ] 2154. List deferred executable checks with owners.
- [ ] 2155. Verify no box counted without test or blocker.
- [ ] 2156. Verify rollup cites merge commits.
- [ ] 2157. Verify open PRs cited as open.
- [ ] 2158. Date-stamp the rollup with main commit.
- [ ] 2159. Snapshot the W215 rollup index.
- [ ] 2160. Add a static review matrix for tasks 2151–2160.

## W216 — Event edges wave 15 (2161–2170)

- [ ] 2161. Test event with unicode payload preserved.
- [ ] 2162. Test event with 1MB delta capped typed.
- [ ] 2163. Test event with 100k events per turn capped.
- [ ] 2164. Test event filter by type with cap.
- [ ] 2165. Test event export redacted.
- [ ] 2166. Test event import validates version.
- [ ] 2167. Test event with corrupt entry rejected typed.
- [ ] 2168. Test event compaction preserves audit fields.
- [ ] 2169. Snapshot the W216 event matrix.
- [ ] 2170. Add a static review matrix for tasks 2161–2170.

## W217 — Turn wave 15 (2171–2180)

- [ ] 2171. Test turn with 1k tool calls capped typed.
- [ ] 2172. Test turn with deep argument nesting capped.
- [ ] 2173. Test turn with 10MB args capped typed.
- [ ] 2174. Test turn priority lanes documented.
- [ ] 2175. Test turn with 100 attachments capped.
- [ ] 2176. Test turn registry with 10k sessions capped.
- [ ] 2177. Test turn with expired session rejected typed.
- [ ] 2178. Test turn resume-by-id with token counts.
- [ ] 2179. Snapshot the W217 turn matrix.
- [ ] 2180. Add a static review matrix for tasks 2171–2180.

## W218 — Approval/dispatch wave 15 (2181–2190)

- [ ] 2181. Test approval with 1k pending capped typed.
- [ ] 2182. Test dispatch with 1k queued capped typed.
- [ ] 2183. Test dispatch with 10MB results capped.
- [ ] 2184. Test approval delegation blocked (no scope).
- [ ] 2185. Test dispatch with sticky approvals noted.
- [ ] 2186. Test approval audit log redacted.
- [ ] 2187. Test dispatch circuit-breaker note (no claim).
- [ ] 2188. Test approval with expired grant fails closed.
- [ ] 2189. Snapshot the W218 matrix.
- [ ] 2190. Add a static review matrix for tasks 2181–2190.

## W219 — Budget/outcome wave 15 (2191–2200)

- [ ] 2191. Test budget with 10M-token cap typed.
- [ ] 2192. Test outcome for quota-exceeded pinned.
- [ ] 2193. Test outcome wire compat with W213 fixtures.
- [ ] 2194. Test budget events at 1M scale capped.
- [ ] 2195. Test outcome for preempted turn pinned.
- [ ] 2196. Test budget rollover note (no rollover claim).
- [ ] 2197. Test outcome for shutdown-drain pinned.
- [ ] 2198. Test budget with negative values rejected typed.
- [ ] 2199. Snapshot the W219 matrix.
- [ ] 2200. Add a static review matrix for tasks 2191–2200.

## W220 — Lifecycle wave 15 (2201–2210)

- [ ] 2201. Test lifecycle with 100 sequential calls capped.
- [ ] 2202. Test lifecycle with 10MB transcript capped.
- [ ] 2203. Test lifecycle with 1k approvals queued.
- [ ] 2204. Test lifecycle with flaky provider retries pinned.
- [ ] 2205. Test lifecycle with poison tool isolates failure.
- [ ] 2206. Test lifecycle with mixed redaction levels.
- [ ] 2207. Test lifecycle sandbox cleanup verified.
- [ ] 2208. Test lifecycle with deterministic replay note.
- [ ] 2209. Snapshot the W220 lifecycle matrix.
- [ ] 2210. Add a static review matrix for tasks 2201–2210.

## W221 — Rollup wave 15 (2211–2220)

- [ ] 2211. Roll up W216–W220 evidence into one index.
- [ ] 2212. Reconcile W216–W220 with W65–W215.
- [ ] 2213. List deferred executable checks with owners.
- [ ] 2214. Verify no box counted without test or blocker.
- [ ] 2215. Verify rollup cites merge commits.
- [ ] 2216. Verify open PRs cited as open.
- [ ] 2217. Verify tables consistent across waves 13–15.
- [ ] 2218. Date-stamp the rollup with main commit.
- [ ] 2219. Snapshot the W221 rollup index.
- [ ] 2220. Add a static review matrix for tasks 2211–2220.

## W222 — Event/turn wave 16 (2221–2230)

- [ ] 2221. Test event with 10M deltas capped typed.
- [ ] 2222. Test turn with 10k tool calls capped typed.
- [ ] 2223. Test event/turn linkage by turn id.
- [ ] 2224. Test turn export redacted.
- [ ] 2225. Test event import validates version.
- [ ] 2226. Re-audit W222 fixtures for leakage.
- [ ] 2227. Verify temp sandboxes for turn tests.
- [ ] 2228. Verify no live provider touched.
- [ ] 2229. Snapshot the W222 matrix.
- [ ] 2230. Add a static review matrix for tasks 2221–2230.

## W223 — Approval/dispatch/budget wave 16 (2231–2240)

- [ ] 2231. Test approval with 10k pending capped typed.
- [ ] 2232. Test dispatch with 10k queued capped typed.
- [ ] 2233. Test budget with 100M-token cap typed.
- [ ] 2234. Test outcome wire compat with W219 fixtures.
- [ ] 2235. Re-audit W223 fixtures for leakage.
- [ ] 2236. Verify deny-by-default doubles in approval tests.
- [ ] 2237. Verify dispatch tests use real dispatch seam.
- [ ] 2238. Verify budget tests assert real caps.
- [ ] 2239. Snapshot the W223 matrix.
- [ ] 2240. Add a static review matrix for tasks 2231–2240.

## W224 — Lifecycle/outcome wave 16 (2241–2250)

- [ ] 2241. Test lifecycle with 1k sequential calls capped.
- [ ] 2242. Test lifecycle with 100MB transcript capped.
- [ ] 2243. Test outcome for all failure kinds pinned.
- [ ] 2244. Test outcome for all terminal kinds pinned.
- [ ] 2245. Test lifecycle with 10k approvals capped.
- [ ] 2246. Re-audit W224 fixtures for leakage.
- [ ] 2247. Verify lifecycle tests use fixture provider.
- [ ] 2248. Verify outcome fixtures match wire names.
- [ ] 2249. Snapshot the W224 matrix.
- [ ] 2250. Add a static review matrix for tasks 2241–2250.

## W225 — Rollup wave 16 (2251–2260)

- [ ] 2251. Roll up W222–W224 evidence into one index.
- [ ] 2252. Reconcile with W65–W225.
- [ ] 2253. List deferred executable checks with owners.
- [ ] 2254. Verify no box counted without test or blocker.
- [ ] 2255. Verify tables consistent across waves 13–16.
- [ ] 2256. Verify audits pass the scanners.
- [ ] 2257. Date-stamp the rollup with main commit.
- [ ] 2258. Verify merge commits cited for merged PRs.
- [ ] 2259. Snapshot the W225 rollup index.
- [ ] 2260. Add a static review matrix for tasks 2251–2260.

## W226 — Event/turn wave 17 (2261–2270)

- [ ] 2261. Test event with 100M deltas capped typed.
- [ ] 2262. Test turn with 100k tool calls capped typed.
- [ ] 2263. Test event payload hash pinned.
- [ ] 2264. Test turn transcript hash pinned.
- [ ] 2265. Test hash excludes redacted fields.
- [ ] 2266. Re-audit W226 fixtures for leakage.
- [ ] 2267. Verify temp sandboxes throughout.
- [ ] 2268. Verify no live provider touched.
- [ ] 2269. Snapshot the W226 matrix.
- [ ] 2270. Add a static review matrix for tasks 2261–2270.

## W227 — Approval/dispatch wave 17 (2271–2280)

- [ ] 2271. Test approval with 100k pending capped typed.
- [ ] 2272. Test dispatch with 100k queued capped typed.
- [ ] 2273. Test approval with 10MB prompts capped.
- [ ] 2274. Test dispatch with 100MB results capped.
- [ ] 2275. Test approval/turn linkage by approval id.
- [ ] 2276. Re-audit W227 fixtures for leakage.
- [ ] 2277. Verify real deny paths in approval tests.
- [ ] 2278. Verify real dispatch seam in dispatch tests.
- [ ] 2279. Snapshot the W227 matrix.
- [ ] 2280. Add a static review matrix for tasks 2271–2280.

## W228 — Budget/outcome/lifecycle wave 17 (2281–2290)

- [ ] 2281. Test budget with 1B-token cap typed.
- [ ] 2282. Test outcome for every budget kind pinned.
- [ ] 2283. Test lifecycle with 10k sequential calls capped.
- [ ] 2284. Test lifecycle with 1GB transcript capped.
- [ ] 2285. Test outcome wire compat across waves 13–17.
- [ ] 2286. Re-audit W228 fixtures for leakage.
- [ ] 2287. Verify fixture provider in lifecycle tests.
- [ ] 2288. Verify outcome taxonomy matches code.
- [ ] 2289. Snapshot the W228 matrix.
- [ ] 2290. Add a static review matrix for tasks 2281–2290.

## W229 — Rollup wave 17 (2291–2300)

- [ ] 2291. Roll up W226–W228 evidence into one index.
- [ ] 2292. Reconcile with W65–W229.
- [ ] 2293. List deferred executable checks with owners.
- [ ] 2294. Verify no box counted without test or blocker.
- [ ] 2295. Verify tables consistent across waves 13–17.
- [ ] 2296. Verify audits pass the scanners.
- [ ] 2297. Date-stamp the rollup with main commit.
- [ ] 2298. Verify open PRs cited as open.
- [ ] 2299. Snapshot the W229 rollup index.
- [ ] 2300. Add a static review matrix for tasks 2291–2300.

## W230 — Event/turn wave 18 (2301–2310)

- [ ] 2301. Test event with 1B deltas capped typed.
- [ ] 2302. Test turn with 1M tool calls capped typed.
- [ ] 2303. Test event/turn cross-index by ids.
- [ ] 2304. Test turn with 1GB args capped typed.
- [ ] 2305. Test event retention note (no claim).
- [ ] 2306. Re-audit W230 fixtures for leakage.
- [ ] 2307. Verify temp sandboxes throughout.
- [ ] 2308. Verify taxonomy matches code on main.
- [ ] 2309. Snapshot the W230 matrix.
- [ ] 2310. Add a static review matrix for tasks 2301–2310.

## W231 — Approval/dispatch wave 18 (2311–2320)

- [ ] 2311. Test approval with 1M pending capped typed.
- [ ] 2312. Test dispatch with 1M queued capped typed.
- [ ] 2313. Test dispatch with 1GB results capped typed.
- [ ] 2314. Test approval with 100MB prompts capped.
- [ ] 2315. Test dispatch priority lanes documented.
- [ ] 2316. Re-audit W231 fixtures for leakage.
- [ ] 2317. Verify real deny paths throughout.
- [ ] 2318. Verify real dispatch seam throughout.
- [ ] 2319. Snapshot the W231 matrix.
- [ ] 2320. Add a static review matrix for tasks 2311–2320.

## W232 — Budget/outcome/lifecycle wave 18 (2321–2330)

- [ ] 2321. Test budget with 10B-token cap typed.
- [ ] 2322. Test outcome for shed-load pinned.
- [ ] 2323. Test lifecycle with 100k sequential calls capped.
- [ ] 2324. Test lifecycle with 10GB transcript capped.
- [ ] 2325. Test outcome wire compat across waves 13–18.
- [ ] 2326. Re-audit W232 fixtures for leakage.
- [ ] 2327. Verify fixture provider throughout.
- [ ] 2328. Verify budget caps real, not stubbed.
- [ ] 2329. Snapshot the W232 matrix.
- [ ] 2330. Add a static review matrix for tasks 2321–2330.

## W233 — Rollup wave 18 (2331–2340)

- [ ] 2331. Roll up W230–W232 evidence into one index.
- [ ] 2332. Reconcile with W65–W233.
- [ ] 2333. List deferred executable checks with owners.
- [ ] 2334. Verify no box counted without test or blocker.
- [ ] 2335. Verify tables consistent across waves 13–18.
- [ ] 2336. Verify audits pass the scanners.
- [ ] 2337. Date-stamp the rollup with main commit.
- [ ] 2338. Verify merge commits cited for merged PRs.
- [ ] 2339. Snapshot the W233 rollup index.
- [ ] 2340. Add a static review matrix for tasks 2331–2340.

## W234 — Wave 19 mixed (2341–2350)

- [ ] 2341. Test event with 10B deltas capped typed.
- [ ] 2342. Test turn with 10M tool calls capped typed.
- [ ] 2343. Test approval with 10M pending capped typed.
- [ ] 2344. Test dispatch with 10M queued capped typed.
- [ ] 2345. Test budget with 100B-token cap typed.
- [ ] 2346. Test lifecycle with 1M sequential calls capped.
- [ ] 2347. Re-audit W234 fixtures for leakage.
- [ ] 2348. Verify no live provider in any wave-19 test.
- [ ] 2349. Snapshot the W234 matrix.
- [ ] 2350. Add a static review matrix for tasks 2341–2350.

## W235 — Wave 19 outcomes (2351–2360)

- [ ] 2351. Test outcome for every wave-19 cap pinned.
- [ ] 2352. Test outcome wire compat across waves 13–19.
- [ ] 2353. Test lifecycle redaction at 1M-call scale.
- [ ] 2354. Test turn export at 10M-call scale capped.
- [ ] 2355. Test approval audit at 10M-pending scale.
- [ ] 2356. Re-audit W235 fixtures for leakage.
- [ ] 2357. Verify outcome taxonomy matches code.
- [ ] 2358. Verify all caps assert real typed errors.
- [ ] 2359. Snapshot the W235 matrix.
- [ ] 2360. Add a static review matrix for tasks 2351–2360.

## W236 — Rollup wave 19 (2361–2370)

- [ ] 2361. Roll up W234–W235 evidence into one index.
- [ ] 2362. Reconcile with W65–W236.
- [ ] 2363. List deferred executable checks with owners.
- [ ] 2364. Verify no box counted without test or blocker.
- [ ] 2365. Verify tables consistent across waves 13–19.
- [ ] 2366. Verify audits pass the scanners.
- [ ] 2367. Date-stamp the rollup with main commit.
- [ ] 2368. Verify open PRs cited as open.
- [ ] 2369. Snapshot the W236 rollup index.
- [ ] 2370. Add a static review matrix for tasks 2361–2370.

## W237 — Wave 20 mixed (2371–2380)

- [ ] 2371. Test event with 100B deltas capped typed.
- [ ] 2372. Test turn with 100M tool calls capped typed.
- [ ] 2373. Test approval with 100M pending capped typed.
- [ ] 2374. Test dispatch with 100M queued capped typed.
- [ ] 2375. Test budget with 1T-token cap typed.
- [ ] 2376. Test lifecycle with 10M sequential calls capped.
- [ ] 2377. Re-audit W237 fixtures for leakage.
- [ ] 2378. Verify real seams in every wave-20 test.
- [ ] 2379. Snapshot the W237 matrix.
- [ ] 2380. Add a static review matrix for tasks 2371–2380.

## W238 — Wave 20 outcomes (2381–2390)

- [ ] 2381. Test outcome for every wave-20 cap pinned.
- [ ] 2382. Test outcome wire compat across waves 13–20.
- [ ] 2383. Test lifecycle redaction at 10M-call scale.
- [ ] 2384. Test turn export at 100M-call scale capped.
- [ ] 2385. Test approval audit at 100M-pending scale.
- [ ] 2386. Re-audit W238 fixtures for leakage.
- [ ] 2387. Verify outcome taxonomy matches code.
- [ ] 2388. Verify all caps assert real typed errors.
- [ ] 2389. Snapshot the W238 matrix.
- [ ] 2390. Add a static review matrix for tasks 2381–2390.

## W239 — Rollup wave 20 (2391–2400)

- [ ] 2391. Roll up W237–W238 evidence into one index.
- [ ] 2392. Reconcile with W65–W239.
- [ ] 2393. List deferred executable checks with owners.
- [ ] 2394. Verify no box counted without test or blocker.
- [ ] 2395. Verify tables consistent across waves 13–20.
- [ ] 2396. Verify audits pass the scanners.
- [ ] 2397. Date-stamp the rollup with main commit.
- [ ] 2398. Verify merge commits cited for merged PRs.
- [ ] 2399. Snapshot the W239 rollup index.
- [ ] 2400. Add a static review matrix for tasks 2391–2400.

## W240 — Final sweep A (2401–2410)

- [ ] 2401. Sweep event surfaces for untested edges.
- [ ] 2402. Sweep turn surfaces for untested edges.
- [ ] 2403. Sweep approval surfaces for untested edges.
- [ ] 2404. Sweep dispatch surfaces for untested edges.
- [ ] 2405. Sweep budget surfaces for untested edges.
- [ ] 2406. File new tests or named blockers for each gap.
- [ ] 2407. Verify every surface has a test or a blocker.
- [ ] 2408. Re-audit sweep fixtures for leakage.
- [ ] 2409. Snapshot the W240 sweep index.
- [ ] 2410. Add a static review matrix for tasks 2401–2410.

## W241 — Final sweep B (2411–2420)

- [ ] 2411. Sweep outcome surfaces for untested edges.
- [ ] 2412. Sweep lifecycle surfaces for untested edges.
- [ ] 2413. Sweep capacity edges for missing caps.
- [ ] 2414. Verify every cap has a typed error.
- [ ] 2415. Verify every pin cites an event fixture.
- [ ] 2416. Verify no cap invented without code.
- [ ] 2417. Re-audit sweep fixtures for leakage.
- [ ] 2418. Verify no live provider in sweep tests.
- [ ] 2419. Snapshot the W241 sweep index.
- [ ] 2420. Add a static review matrix for tasks 2411–2420.

## W242 — Evidence rollup 19–20 (2421–2430)

- [ ] 2421. Roll up W234–W239 evidence into one index.
- [ ] 2422. Roll up W240–W241 evidence into one index.
- [ ] 2423. Reconcile W234–W242 with W65–W233.
- [ ] 2424. List deferred executable checks with owners.
- [ ] 2425. Verify no box counted without test or blocker.
- [ ] 2426. Verify rollup cites merge commits.
- [ ] 2427. Verify open PRs cited as open.
- [ ] 2428. Date-stamp the rollup with main commit.
- [ ] 2429. Snapshot the W242 rollup index.
- [ ] 2430. Add a static review matrix for tasks 2421–2430.

## W243 — Pre-final reconcile (2431–2440)

- [ ] 2431. Reconcile all W rollups 2001–2430.
- [ ] 2432. Verify numbering sequential 1..2500 with no gaps.
- [ ] 2433. Verify open boxes map to open PRs or named blockers.
- [ ] 2434. Verify no loop file imports provider/tool/CLI code.
- [ ] 2435. List every deferred executable check with its owner.
- [ ] 2436. Publish the pre-final index for the loop.
- [ ] 2437. Verify tables mutually consistent.
- [ ] 2438. Date-stamp the reconcile with main commit.
- [ ] 2439. Snapshot the W243 checklist.
- [ ] 2440. Add a static review matrix for tasks 2431–2440.

## W244 — Pre-final audit (2441–2450)

- [ ] 2441. Full redaction audit for W200–W243.
- [ ] 2442. Full no-mock audit for W200–W243.
- [ ] 2443. Verify scanner covers all new fixture dirs.
- [ ] 2444. Verify no live provider claimed by any test.
- [ ] 2445. Verify turn tests use temp sandboxes.
- [ ] 2446. Verify approval tests use real deny logic.
- [ ] 2447. Verify dispatch tests use the real seam.
- [ ] 2448. Verify outcome tests match wire names.
- [ ] 2449. Snapshot the W244 checklist.
- [ ] 2450. Add a static review matrix for tasks 2441–2450.

## W245 — Closeout A (2451–2460)

- [ ] 2451. Reconcile W checkbox ticks against merged PRs.
- [ ] 2452. Verify no box ticked by an unmerged PR.
- [ ] 2453. Verify no merged box left unticked past one session.
- [ ] 2454. Verify W200–W245 headers state correct ranges.
- [ ] 2455. Verify TASK-INDEX Vibe-2 row reads 2500.
- [ ] 2456. Verify ASSIGNMENTS Vibe-2 ranges cover 1–2500.
- [ ] 2457. Verify docs-gate Vibe-2 count reads 2500.
- [ ] 2458. Verify open Vibe-2 boxes have owners or blockers.
- [ ] 2459. Snapshot the W245 closeout index.
- [ ] 2460. Add a static review matrix for tasks 2451–2460.

## W246 — Closeout B (2461–2470)

- [ ] 2461. Verify no Vibe-2 task waits on another active lane.
- [ ] 2462. Verify Vibe-2 paths stay loop/turn-owned.
- [ ] 2463. Verify W200–W246 blocks hold 10 boxes each.
- [ ] 2464. Verify all Vibe-2 tables cite `main` code.
- [ ] 2465. Verify all Vibe-2 audits ran the real scanners (CI).
- [ ] 2466. Verify open boxes have owners or blockers.
- [ ] 2467. Refresh the next-open-ranges note for Vibe-2.
- [ ] 2468. Date-stamp the Vibe-2 2500 completion with main commit.
- [ ] 2469. Snapshot the Vibe-2 lane-closeout index.
- [ ] 2470. Add a static review matrix for tasks 2461–2470.

## W247 — Closeout C (2471–2480)

- [ ] 2471. Verify event matrices cover all event kinds.
- [ ] 2472. Verify turn matrices cover all turn shapes.
- [ ] 2473. Verify approval matrices cover all deny paths.
- [ ] 2474. Verify dispatch matrices cover all edges.
- [ ] 2475. Verify budget matrices cover all cap kinds.
- [ ] 2476. Verify outcome matrices cover all terminal kinds.
- [ ] 2477. Verify lifecycle matrices cover all phases.
- [ ] 2478. Verify redaction audits covered new fixtures.
- [ ] 2479. Snapshot the W247 coverage index.
- [ ] 2480. Add a static review matrix for tasks 2471–2480.

## W248 — Closeout D (2481–2490)

- [ ] 2481. Roll up closeout A–C evidence into one index.
- [ ] 2482. Verify closeout ranges contiguous 2001–2500.
- [ ] 2483. Verify W200–W248 headers state correct ranges.
- [ ] 2484. Verify no Vibe-2 box edits another lane's paths.
- [ ] 2485. Verify decision tables cite `main` code.
- [ ] 2486. Verify no Vibe-2 test uses a live provider.
- [ ] 2487. Verify no Vibe-2 test touches provider paths.
- [ ] 2488. Publish the Vibe-2 2500-task lane report.
- [ ] 2489. Snapshot the Vibe-2 2500-task evidence map.
- [ ] 2490. Add a static review matrix for tasks 2481–2490.

## W249 — Lane 2500 completion (2491–2500)

- [ ] 2491. Add a final W200–W248 evidence rollup.
- [ ] 2492. Reconcile all W rollups 1–2500.
- [ ] 2493. List every deferred executable check with its owner.
- [ ] 2494. Add a no-mock audit for the full lane.
- [ ] 2495. Add a secret scan for the full lane.
- [ ] 2496. Verify no loop file imports provider, tool, or CLI code.
- [ ] 2497. Verify no loop test uses a live provider.
- [ ] 2498. Add a changelog entry for the 2500-task lane.
- [ ] 2499. Add a static review matrix for all 2500 tasks.
- [ ] 2500. Publish the lane completion report for the loop.

Acceptance per task: its code or documented evidence is complete; no cross-lane
stub. Executable checks are deferred to CI/Buffy because agent execution is
disabled. Package acceptance: one prompt with one tool call completes end to end
against the existing provider and tool contracts.
