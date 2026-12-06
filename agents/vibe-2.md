# Vibe-2 — 350 tasks

Owner: Vibe-2. Branch prefix: `agent/vibe-2/`.
Read [`RULES.md`](../RULES.md), [`ASSIGNMENTS.md`](ASSIGNMENTS.md), [`SPEC.md`](../SPEC.md),
and [`research/option-b/week-one.md`](../research/option-b/week-one.md) first.

Owned paths: `crates/hermes-agent/src/loop*`, `turn*`, `event*`, `approval*`,
`dispatch*`, and the loop tests. Taken over from the cut Codex lane; the six
conflicted Codex PRs (#69, #71, #73, #75, #102, #103) are re-cut here as
W0–W5 against current `main`. Never touch another lane's paths.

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

Acceptance per task: its code or documented evidence is complete; no cross-lane
stub. Executable checks are deferred to CI/Buffy because agent execution is
disabled. Package acceptance: one prompt with one tool call completes end to end
against the existing provider and tool contracts.
