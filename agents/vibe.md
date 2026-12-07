# Vibe — 700 tasks

Owner: Vibe. Branch prefix: `agent/vibe/`.
Read [`RULES.md`](../RULES.md), [`ASSIGNMENTS.md`](ASSIGNMENTS.md), [`SPEC.md`](../SPEC.md),
and [`research/option-b/week-one.md`](../research/option-b/week-one.md) first.

Owned paths: `crates/hermes-batch/**`, `crates/hermes-platforms/**`.

> **Execution disabled:** Do not run `cargo`, tests, scripts, binaries, package
> managers, or project code (RULES §0.1). Write code and tests, then open a PR;
> CI or Buffy runs verification. Any task step that says “run” is deferred.

## Independence rule

Batch tasks use `hermes-state`, `hermes-config`, and `hermes-providers` already
on `main`. Platform tasks own their adapter trait and per-platform types; they
do not wait for the gateway server. No fake platform adapter, no fake send.

## Velocity protocol (standing — applies to every task, not a task box, and
applies to Vibe-2 branches as well)

- Small PRs: max 3 task boxes per PR. One PR per branch; one branch per PR.
- Before push: `cargo fmt --check` clean, rebased on latest `origin/main`,
  zero conflicts.
- After push: watch CI to green in the same session. Fix red (fmt, clippy,
  test) and re-push the same day — never leave a PR red overnight.
- A red or conflicted PR older than 1 day gets re-cut fresh off `main`;
  do not stack fixes on a stale base.
- Tick a box only when its PR is merged to `main`. Work sitting in an open
  PR stays unticked.

## V0 — Batch contract (1–10)

- [x] 1. Freeze the batch input format and job id rules.
- [x] 2. Define batch job states: queued, running, done, failed, cancelled.
- [x] 3. Define a batch result with per-item status and usage.
- [x] 4. Define a typed batch error.
- [x] 5. Define input discovery from a file and a directory.
- [x] 6. Reject an empty batch with a typed error.
- [x] 7. Reject duplicate job ids.
- [x] 8. Enforce a maximum item count.
- [x] 9. Add contract tests for ids, states, and errors.
- [x] 10. Document the batch contract.

## V1 — Batch runner (11–20)

- [x] 11. Implement a sequential runner with one item at a time.
- [x] 12. Implement a bounded parallel runner.
- [x] 13. Preserve input order in results.
- [x] 14. Cancel all in-flight items on request.
- [x] 15. Stop scheduling new items after a fatal error.
- [x] 16. Report progress per completed item.
- [x] 17. Enforce per-item timeout.
- [x] 18. Enforce a total batch budget.
- [x] 19. Add tests for success, failure, cancel, and timeout.
- [x] 20. Add a resume from a completed item.

## V2 — Trajectories (21–30)

- [x] 21. Capture one trajectory per item.
- [x] 22. Record prompt, events, tool calls, usage, and outcome.
- [x] 23. Redact secrets before writing a trajectory.
- [x] 24. Write trajectories atomically.
- [x] 25. Cap trajectory size and report truncation.
- [x] 26. Add a stable trajectory format version.
- [x] 27. Add a trajectory reader for replay.
- [x] 28. Add a corrupt-trajectory rejection test.
- [x] 29. Add a redaction test with planted secrets.
- [ ] 30. Save batch fixtures and exact commands.

## V3 — Platform contract (31–40)

- [x] 31. Freeze `PlatformAdapter`: send, receive, edit, delete, media.
- [x] 32. Define a normalized inbound message.
- [x] 33. Define a normalized outbound message.
- [x] 34. Define reply and thread references.
- [x] 35. Define typed platform errors.
- [x] 36. Define rate-limit and retry metadata.
- [x] 37. Define credential loading from config.
- [x] 38. Implement the adapter registry.
- [x] 39. Reject duplicate adapter names.
- [x] 40. Add contract tests with a test adapter only in tests.

## V4 — Telegram (41–50)

- [ ] 41. Implement real Bot API auth and getMe.
- [ ] 42. Implement send text and reply.
- [ ] 43. Implement edit and delete.
- [ ] 44. Implement inbound webhook parsing.
- [ ] 45. Implement media upload and download boundaries.
- [ ] 46. Implement rate-limit backoff.
- [ ] 47. Map API errors into typed errors.
- [ ] 48. Add fixture tests for every message shape.
- [ ] 49. Add a live round-trip task.
- [ ] 50. Record redacted live evidence.

## V5 — Discord (51–60)

- [ ] 51. Implement real bot auth and gateway handshake.
- [ ] 52. Implement send text and reply.
- [ ] 53. Implement edit and delete.
- [ ] 54. Implement inbound message parsing.
- [ ] 55. Implement attachment upload and download.
- [ ] 56. Implement rate-limit and reconnect behavior.
- [ ] 57. Map API and gateway errors into typed errors.
- [ ] 58. Add fixture tests for message and attachment shapes.
- [ ] 59. Add a live round-trip task.
- [ ] 60. Record redacted live evidence.

## V6 — Slack (61–70)

- [ ] 61. Implement real bot token auth.
- [ ] 62. Implement chat.postMessage and thread replies.
- [ ] 63. Implement update and delete.
- [ ] 64. Implement Events API parsing.
- [ ] 65. Implement signature verification.
- [ ] 66. Implement file upload boundaries.
- [ ] 67. Implement rate-limit backoff.
- [ ] 68. Map API errors into typed errors.
- [ ] 69. Add fixture tests for events and files.
- [ ] 70. Add a live round-trip task.

## V7 — Additional platforms (71–80)

- [ ] 71. Implement Matrix login and room send.
- [ ] 72. Implement Matrix sync and message parsing.
- [ ] 73. Implement Signal bridge send and receive.
- [ ] 74. Implement Signal attachment boundaries.
- [ ] 75. Implement WhatsApp Cloud API send.
- [ ] 76. Implement WhatsApp webhook verification.
- [ ] 77. Add fixture tests for each platform.
- [ ] 78. Add per-platform rate-limit tests.
- [ ] 79. Add per-platform error mapping tests.
- [ ] 80. Record blocked platforms honestly.

## V8 — Delivery and security (81–90)

- [ ] 81. Implement retry with bounded backoff.
- [ ] 82. Implement dead-letter handling.
- [ ] 83. Implement idempotency keys for resend.
- [ ] 84. Verify webhook signatures for every webhook platform.
- [ ] 85. Reject replayed webhook timestamps.
- [ ] 86. Redact tokens, payloads, and user ids from logs.
- [ ] 87. Cap inbound and outbound message sizes.
- [ ] 88. Add a secret-redaction test for platform logs.
- [ ] 89. Add a replay and idempotency test.
- [ ] 90. Publish the delivery security matrix.

## V9 — Evidence and release (91–100)

- [ ] 91. Add one command that runs every batch test.
- [ ] 92. Add one command that runs every platform fixture test.
- [ ] 93. Record observability: counts, errors, latency, no payloads.
- [ ] 94. Publish the M5 platform report with live/blocked/fail.
- [ ] 95. Mark every untested adapter as blocked, never supported.
- [ ] 96. Add packaging and service documentation.
- [ ] 97. Add a changelog entry for batch and platforms.
- [ ] 98. Add a no-mock audit for owned files.
- [ ] 99. Re-run workspace fmt and clippy for owned files.
- [ ] 100. Verify one live platform round trip end to end.

## V10 — Batch state and resume (101–110)

- [ ] 101. Add a job-state transition test for every terminal state.
- [ ] 102. Resume from the last completed item.
- [ ] 103. Reject duplicate job ids.
- [ ] 104. Reject an empty batch with a typed error.
- [ ] 105. Enforce the maximum item count.
- [ ] 106. Enforce a per-item timeout.
- [ ] 107. Enforce a total batch budget.
- [ ] 108. Cancel all in-flight items exactly once.
- [ ] 109. Preserve input order in results.
- [ ] 110. Document the batch state machine.

## V11 — Trajectory and replay (111–120)

- [ ] 111. Add a trajectory format-version test.
- [ ] 112. Reject a corrupt trajectory with a typed error.
- [ ] 113. Redact planted secrets before writing.
- [ ] 114. Cap trajectory size and mark truncation.
- [ ] 115. Write trajectories atomically.
- [ ] 116. Replay a trajectory through a reader.
- [ ] 117. Preserve interleaved event ordering.
- [ ] 118. Record usage metadata without message bodies.
- [ ] 119. Add a committed trajectory fixture.
- [ ] 120. Document the replay contract.

## V12 — Platform security (121–130)

- [ ] 121. Verify webhook signatures for every webhook adapter.
- [ ] 122. Reject replayed webhook timestamps.
- [ ] 123. Redact tokens from errors and logs.
- [ ] 124. Redact user ids from logs.
- [ ] 125. Cap inbound and outbound payload sizes.
- [ ] 126. Add idempotency keys for resend.
- [ ] 127. Add dead-letter handling.
- [ ] 128. Test bounded retry backoff.
- [ ] 129. Test per-platform rate limits.
- [ ] 130. Publish the delivery security matrix.

## V13 — Adapter hardening (131–140)

- [ ] 131. Reject duplicate adapter names.
- [ ] 132. Reject an unknown adapter with a typed error.
- [ ] 133. Round-trip a normalized inbound/outbound message.
- [ ] 134. Test attachment boundaries and size caps.
- [ ] 135. Test edit and delete operations.
- [ ] 136. Test reply and thread references.
- [ ] 137. Map platform errors without string matching.
- [ ] 138. Load platform credentials without logging them.
- [ ] 139. Mark unavailable adapters blocked, never supported.
- [ ] 140. Document the adapter contract.

## V14 — Evidence and release (141–150)

- [ ] 141. Add a batch evidence template.
- [ ] 142. Add a platform evidence template.
- [ ] 143. Add a no-mock audit for owned files.
- [ ] 144. Add a secret scan for fixtures.
- [ ] 145. Add a changelog entry for batch/platform edges.
- [ ] 146. Add a static review checklist for Vibe PRs.
- [ ] 147. Add a package acceptance matrix.
- [ ] 148. Document the M5 live/blocked/fail report format.
- [ ] 149. Add a platform live/blocked/fail table.
- [ ] 150. Add a release checklist for batch/platform artifacts.

## V15 — Batch scheduling (151–160)

- [ ] 151. Test fair interleaving of queued items.
- [ ] 152. Test priority ordering within the same enqueue time.
- [ ] 153. Test pause and resume without losing completed items.
- [ ] 154. Test cancelling one item without cancelling the batch.
- [ ] 155. Test cancelling the whole batch exactly once.
- [ ] 156. Reject zero concurrency with a typed error.
- [ ] 157. Enforce maximum concurrency.
- [ ] 158. Ensure retries do not reorder results.
- [ ] 159. Isolate a panicking item from the rest of the batch.
- [ ] 160. Document the scheduler contract.

## V16 — Trajectory durability (161–170)

- [ ] 161. Test append-only trajectory writes.
- [ ] 162. Recover from a torn final record.
- [ ] 163. Record and expose a truncation marker.
- [ ] 164. Redact tool arguments before writing.
- [ ] 165. Redact provider URLs and credentials.
- [ ] 166. Enforce the maximum trajectory size.
- [ ] 167. Reject a checksum or version mismatch.
- [ ] 168. Reject concurrent writers instead of corrupting the file.
- [ ] 169. Test replay idempotence.
- [ ] 170. Document durability and recovery limits.

## V17 — Platform semantics (171–180)

- [ ] 171. Test outbound message chunking.
- [ ] 172. Test markdown fallback on platforms without rich text.
- [ ] 173. Enforce attachment size limits.
- [ ] 174. Mark unsupported attachments blocked, never silently dropped.
- [ ] 175. Test message edits.
- [ ] 176. Test message deletes.
- [ ] 177. Test thread and reply references.
- [ ] 178. Test mention escaping.
- [ ] 179. Test platform-specific message length caps.
- [ ] 180. Publish the platform semantics matrix.

## V18 — Adapter resilience (181–190)

- [ ] 181. Test rate-limit backoff.
- [ ] 182. Test expired credentials.
- [ ] 183. Test duplicate webhook delivery.
- [ ] 184. Test out-of-order webhook delivery.
- [ ] 185. Test platform 5xx handling.
- [ ] 186. Test timeout handling.
- [ ] 187. Test partial send and retry.
- [ ] 188. Test dead-letter routing.
- [ ] 189. Test idempotency-key reuse.
- [ ] 190. Publish the adapter failure matrix.

## V19 — Evidence and release (191–200)

- [ ] 191. Test config redaction for platform secrets.
- [ ] 192. Reject missing platform configuration with a typed error.
- [ ] 193. Snapshot the adapter registry.
- [ ] 194. Test the live/blocked/fail report format.
- [ ] 195. Add a no-mock audit for batch and platforms.
- [ ] 196. Add a secret scan for platform fixtures.
- [ ] 197. Add a V0–V18 evidence rollup.
- [ ] 198. Add a release checklist.
- [ ] 199. Add a static review matrix for the first 200 tasks.
- [ ] 200. Add a package acceptance matrix.

## V20 — Batch durability edges (201–210)

- [ ] 201. Resume a batch interrupted mid-trajectory.
- [ ] 202. Test checkpoint corruption with a typed error.
- [ ] 203. Cap trajectory storage per batch.
- [ ] 204. Test concurrent batch writers with isolation.
- [ ] 205. Test batch cancellation with partial results kept.
- [ ] 206. Redact trajectories before writing checkpoints.
- [ ] 207. Test retention expiry for old trajectories.
- [ ] 208. Snapshot the batch state schema.
- [ ] 209. Test fixture-driven replay without a live caller.
- [ ] 210. Document batch durability limits.

## V21 — Trajectory redaction edges (211–220)

- [ ] 211. Redact nested secrets in trajectory payloads.
- [ ] 212. Redact secrets in trajectory error text.
- [ ] 213. Test redaction of platform-specific token formats.
- [ ] 214. Audit redaction coverage with a scan fixture.
- [ ] 215. Test redaction performance on large trajectories.
- [ ] 216. Never log an unredacted trajectory.
- [ ] 217. Snapshot redaction decisions for golden tests.
- [ ] 218. Test redaction rule precedence.
- [ ] 219. Document redaction guarantees and gaps.
- [ ] 220. Publish the redaction evidence rollup.

## V22 — Platform semantics extensions (221–230)

- [ ] 221. Mark every new adapter blocked until its gateway contract lands.
- [ ] 222. Test message-length caps for one more adapter shape.
- [ ] 223. Test attachment rules for one more adapter shape.
- [ ] 224. Test edit and delete semantics where supported.
- [ ] 225. Test thread and reply references where supported.
- [ ] 226. Never claim an untested adapter as supported.
- [ ] 227. Record gateway-contract dependencies per adapter.
- [ ] 228. Snapshot the extended semantics matrix.
- [ ] 229. Publish per-adapter live/blocked status.
- [ ] 230. Document what unblocks each adapter.

## V23 — Adapter resilience extensions (231–240)

- [ ] 231. Test backoff with jitter on rate limits.
- [ ] 232. Test credential rotation mid-session.
- [ ] 233. Test duplicate delivery across restarts.
- [ ] 234. Test ordering violations with sequence gaps.
- [ ] 235. Test send timeout with receipt ambiguity.
- [ ] 236. Test dead-letter retention and replay.
- [ ] 237. Test circuit breaking after repeated 5xx.
- [ ] 238. Snapshot the resilience policy per adapter.
- [ ] 239. Mark untestable paths blocked, not passed.
- [ ] 240. Publish the extended resilience matrix.

## V24 — Rollup and release (241–250)

- [ ] 241. Add a V0–V19 evidence rollup.
- [ ] 242. Add a V20–V23 evidence rollup.
- [ ] 243. List every deferred executable check with its owner.
- [ ] 244. Add a no-mock audit for batch and platform code.
- [ ] 245. Add a secret scan for all batch and platform fixtures.
- [ ] 246. Verify no adapter claims support without a real caller.
- [ ] 247. Verify no platform test uses live credentials.
- [ ] 248. Add a changelog entry for the batch and platform edges.
- [ ] 249. Add a static review matrix for all 300 tasks.
- [ ] 250. Add a package acceptance matrix for batch and platforms.

Acceptance per task: its code and evidence are complete. Executable checks are
deferred to CI/Buffy because agent execution is disabled. Package acceptance: a
batch resumes with redacted trajectories; one live platform is proven and every
other adapter is explicitly blocked, not passed.

## V25 — Batch scheduling edges (251–260)

- [ ] 251. Test batch priority ordering with fixtures.
- [ ] 252. Test batch starvation guard with a fairness cap.
- [ ] 253. Test batch pause/resume with redacted trajectories.
- [ ] 254. Test batch cancel with partial results preserved.
- [ ] 255. Test duplicate batch submission with idempotent outcome.
- [ ] 256. Snapshot the scheduling policy per queue.
- [ ] 257. Verify no scheduler test uses live credentials.
- [ ] 258. Add a no-mock audit for scheduler code.
- [ ] 259. Add a secret scan for scheduler fixtures.
- [ ] 260. Document scheduling limits and residual risks.

## V26 — Second adapter batch (261–270)

- [ ] 261. Prove a second live platform caller end to end.
- [ ] 262. Mark every other adapter explicitly blocked, not passed.
- [ ] 263. Test second-adapter auth rotation mid-session.
- [ ] 264. Test second-adapter rate limits with backoff.
- [ ] 265. Snapshot the two-adapter capability matrix.
- [ ] 266. Verify no adapter claims support without a real caller.
- [ ] 267. Verify no platform test uses live credentials.
- [ ] 268. Add a no-mock audit for adapter code.
- [ ] 269. Add a secret scan for adapter fixtures.
- [ ] 270. Document adapter limits and residual risks.

## V27 — Durability and recovery (271–280)

- [ ] 271. Test batch resume after process kill with fixtures.
- [ ] 272. Test trajectory replay with redaction intact.
- [ ] 273. Test checkpoint corruption with a typed error.
- [ ] 274. Test recovery with a newer binary version.
- [ ] 275. Snapshot the recovery procedure with commands.
- [ ] 276. Verify no recovery path skips redaction.
- [ ] 277. Verify no durability test uses live credentials.
- [ ] 278. Add a no-mock audit for durability code.
- [ ] 279. Add a secret scan for durability fixtures.
- [ ] 280. Document durability limits and residual risks.

## V28 — Cost and limits (281–290)

- [ ] 281. Test per-batch cost cap with a typed error.
- [ ] 282. Test per-platform spend tracking with fixtures.
- [ ] 283. Test cost-alert threshold with a recorded event.
- [ ] 284. Test oversized batch rejection before execution.
- [ ] 285. Snapshot the cost policy per platform.
- [ ] 286. Verify cost code never logs credentials.
- [ ] 287. Verify no cost test uses live credentials.
- [ ] 288. Add a no-mock audit for cost code.
- [ ] 289. Add a secret scan for cost fixtures.
- [ ] 290. Publish the cost and limits matrix.

## V29 — Second rollup (291–300)

- [ ] 291. Add a V25–V28 evidence rollup.
- [ ] 292. Reconcile the V0–V24 rollups with V25–V28.
- [ ] 293. List every deferred executable check with its owner.
- [ ] 294. Add a no-mock audit for batch and platform code.
- [ ] 295. Add a secret scan for all batch and platform fixtures.
- [ ] 296. Verify no adapter claims support without a real caller.
- [ ] 297. Verify no platform test uses live credentials.
- [ ] 298. Add a changelog entry for the V25–V28 edges.
- [ ] 299. Add a static review matrix for all 350 tasks.
- [ ] 300. Add a package acceptance matrix for batch and platforms.

## V30 — Batch provenance (301–310)

- [ ] 301. Test batch lineage records with fixtures.
- [ ] 302. Test provenance surviving batch retry.
- [ ] 303. Test provenance redaction of secrets.
- [ ] 304. Snapshot the provenance schema.
- [ ] 305. Verify provenance never logs credentials.
- [ ] 306. Verify no provenance test uses live credentials.
- [ ] 307. Add a no-mock audit for provenance code.
- [ ] 308. Add a secret scan for provenance fixtures.
- [ ] 309. Test provenance export with a cap.
- [ ] 310. Document provenance limits and residual risks.

## V31 — Third adapter batch (311–320)

- [ ] 311. Prove a third live platform caller end to end.
- [ ] 312. Mark every other adapter explicitly blocked, not passed.
- [ ] 313. Test third-adapter quota exhaustion with backoff.
- [ ] 314. Test third-adapter webhook delivery with retries.
- [ ] 315. Snapshot the three-adapter capability matrix.
- [ ] 316. Verify no adapter claims support without a real caller.
- [ ] 317. Verify no platform test uses live credentials.
- [ ] 318. Add a no-mock audit for adapter code.
- [ ] 319. Add a secret scan for adapter fixtures.
- [ ] 320. Document adapter limits and residual risks.

## V32 — Batch isolation (321–330)

- [ ] 321. Test two batches with isolated credentials.
- [ ] 322. Test batch data leaking blocked by redaction check.
- [ ] 323. Test batch quota exhaustion with a typed error.
- [ ] 324. Snapshot the isolation rules with fixtures.
- [ ] 325. Verify isolation code never logs credentials.
- [ ] 326. Verify no isolation test uses live credentials.
- [ ] 327. Add a no-mock audit for isolation code.
- [ ] 328. Add a secret scan for isolation fixtures.
- [ ] 329. Test isolation surviving adapter failover.
- [ ] 330. Document isolation limits and residual risks.

## V33 — Platform webhooks (331–340)

- [ ] 331. Test webhook signature verification with fixtures.
- [ ] 332. Reject bad-signature webhooks with a typed error.
- [ ] 333. Test webhook replay protection with nonce tracking.
- [ ] 334. Snapshot the webhook schema with fixtures.
- [ ] 335. Verify webhook code never logs credentials.
- [ ] 336. Verify no webhook test uses live credentials.
- [ ] 337. Add a no-mock audit for webhook code.
- [ ] 338. Add a secret scan for webhook fixtures.
- [ ] 339. Test webhook ordering with sequence gaps.
- [ ] 340. Publish the webhook matrix.

## V34 — Third rollup (341–350)

- [ ] 341. Add a V30–V33 evidence rollup.
- [ ] 342. Reconcile the V0–V28 rollups with V30–V33.
- [ ] 343. List every deferred executable check with its owner.
- [ ] 344. Add a no-mock audit for batch and platform code.
- [ ] 345. Add a secret scan for all batch and platform fixtures.
- [ ] 346. Verify no adapter claims support without a real caller.
- [ ] 347. Verify no platform test uses live credentials.
- [ ] 348. Add a changelog entry for the V30–V33 edges.
- [ ] 349. Add a static review matrix for all 350 tasks.
- [ ] 350. Add a package acceptance matrix for batch and platforms.

## V35 — Batch wave two (351–360)

- [ ] 351. Freeze the batch retry policy and backoff caps.
- [ ] 352. Freeze per-item timeout and cancellation semantics.
- [ ] 353. Test batches with partial failures and typed per-item errors.
- [ ] 354. Test batch cancellation mid-run with a typed outcome.
- [ ] 355. Cap batch size and reject overflow with a typed error.
- [ ] 356. Snapshot the batch wave-two table.
- [ ] 357. Verify no batch code imports gateway server code.
- [ ] 358. Add a no-mock audit for batch wave-two code.
- [ ] 359. Add a secret scan for batch wave-two fixtures.
- [ ] 360. Document batch wave-two limits and residual risks.

## V36 — Trajectory wave two (361–370)

- [ ] 361. Freeze the trajectory event schema for batch runs.
- [ ] 362. Test trajectory replay from committed fixtures.
- [ ] 363. Test trajectory truncation with a cap and a marker.
- [ ] 364. Test redacted fields never leak into trajectory output.
- [ ] 365. Cap trajectory size and report truncation.
- [ ] 366. Snapshot the trajectory wave-two table.
- [ ] 367. Verify no trajectory test uses live credentials.
- [ ] 368. Add a no-mock audit for trajectory wave-two code.
- [ ] 369. Add a secret scan for trajectory wave-two fixtures.
- [ ] 370. Document trajectory wave-two limits and residual risks.

## V37 — Platform adapter wave two (371–380)

- [ ] 371. Re-check the platform adapter trait: send, receive, receipt.
- [ ] 372. Test adapters with a fixture transport and no network.
- [ ] 373. Test adapter reconnect with bounded retries.
- [ ] 374. Test adapter rate-limit handling with a typed outcome.
- [ ] 375. Test adapter message-size caps with a typed error.
- [ ] 376. Snapshot the platform wave-two table.
- [ ] 377. Verify no adapter claims support without a real caller.
- [ ] 378. Add a no-mock audit for platform wave-two code.
- [ ] 379. Add a secret scan for platform wave-two fixtures.
- [ ] 380. Document platform wave-two limits and residual risks.

## V38 — Messaging wave two (381–390)

- [ ] 381. Test inbound parsing with malformed payloads typed.
- [ ] 382. Test outbound retry with idempotency keys.
- [ ] 383. Test webhook signature checks with mismatch typed.
- [ ] 384. Test platform auth refresh without leaking tokens to logs.
- [ ] 385. Test platform evidence replays from committed fixtures.
- [ ] 386. Snapshot the messaging wave-two table.
- [ ] 387. Verify no platform test touches the live network.
- [ ] 388. Add a no-mock audit for messaging wave-two code.
- [ ] 389. Add a secret scan for messaging wave-two fixtures.
- [ ] 390. Document messaging wave-two limits and residual risks.

## V39 — Fourth rollup (391–400)

- [ ] 391. Add a V35–V38 evidence rollup.
- [ ] 392. Reconcile the V0–V34 rollups with V35–V38.
- [ ] 393. List every deferred executable check with its owner.
- [ ] 394. Add a no-mock audit for batch and platform wave-two code.
- [ ] 395. Add a secret scan for all batch and platform wave-two fixtures.
- [ ] 396. Verify no adapter claims support without a real caller.
- [ ] 397. Verify no platform test uses live credentials.
- [ ] 398. Add a changelog entry for the V35–V38 edges.
- [ ] 399. Add a static review matrix for all 400 tasks.
- [ ] 400. Add a package acceptance matrix for batch and platforms.

## V40 — Batch hardening 3 (401–410)

- [ ] 401. Test batch FIFO ordering preserved under load.
- [ ] 402. Test batch priority lanes drain before default.
- [ ] 403. Test batch deduplication by idempotency key.
- [ ] 404. Test batch poison items quarantined typed.
- [ ] 405. Test batch progress callbacks fire in order.
- [ ] 406. Snapshot the batch-3 decision table.
- [ ] 407. Verify no batch code imports gateway server code.
- [ ] 408. Add a no-mock audit for batch-3 code.
- [ ] 409. Add a secret scan for batch-3 fixtures.
- [ ] 410. Document batch-3 limits and residual risks.

## V41 — Trajectory hardening 3 (411–420)

- [ ] 411. Test trajectory with interleaved batch items ordered.
- [ ] 412. Test trajectory checksums detect tampering typed.
- [ ] 413. Test trajectory compaction preserves redaction.
- [ ] 414. Test trajectory export redacts secrets by default.
- [ ] 415. Test trajectory with zero events valid and empty.
- [ ] 416. Snapshot the trajectory-3 decision table.
- [ ] 417. Verify no trajectory test uses live credentials.
- [ ] 418. Add a no-mock audit for trajectory-3 code.
- [ ] 419. Add a secret scan for trajectory-3 fixtures.
- [ ] 420. Document trajectory-3 limits and residual risks.

## V42 — Platform hardening 3 (421–430)

- [ ] 421. Test adapter startup with missing config typed.
- [ ] 422. Test adapter shutdown drains in-flight messages.
- [ ] 423. Test adapter with duplicate deliveries deduped.
- [ ] 424. Test adapter with clock skew tolerated typed.
- [ ] 425. Test adapter health endpoint reports status.
- [ ] 426. Snapshot the platform-3 decision table.
- [ ] 427. Verify no adapter claims support without a real caller.
- [ ] 428. Add a no-mock audit for platform-3 code.
- [ ] 429. Add a secret scan for platform-3 fixtures.
- [ ] 430. Document platform-3 limits and residual risks.

## V43 — Messaging hardening 3 (431–440)

- [ ] 431. Test inbound threading preserved across replies.
- [ ] 432. Test outbound attachments size-capped typed.
- [ ] 433. Test message edit and delete propagation.
- [ ] 434. Test presence and typing indicators best-effort.
- [ ] 435. Test messaging-3 fixtures replay without network.
- [ ] 436. Snapshot the messaging-3 decision table.
- [ ] 437. Verify no platform test touches the live network.
- [ ] 438. Add a no-mock audit for messaging-3 code.
- [ ] 439. Add a secret scan for messaging-3 fixtures.
- [ ] 440. Document messaging-3 limits and residual risks.

## V44 — Fifth rollup (441–450)

- [ ] 441. Add a V40–V43 evidence rollup.
- [ ] 442. Reconcile the V35–V39 rollups with V40–V43.
- [ ] 443. List every deferred executable check with its owner.
- [ ] 444. Add a no-mock audit for batch/platform wave-three code.
- [ ] 445. Add a secret scan for wave-three fixtures.
- [ ] 446. Verify no adapter claims support without a real caller.
- [ ] 447. Verify no platform test uses live credentials.
- [ ] 448. Add a changelog entry for the wave-three edges.
- [ ] 449. Add a static review matrix for tasks 401–450.
- [ ] 450. Add a package acceptance check for wave-three work.

## V45 — Batch hardening 4 (451–460)

- [ ] 451. Test batch with mixed priorities and starvation-free drain.
- [ ] 452. Test batch pause and resume preserves position.
- [ ] 453. Test batch with oversized items rejected typed.
- [ ] 454. Test batch deadline propagation to items.
- [ ] 455. Test batch result pagination with stable cursors.
- [ ] 456. Snapshot the batch-4 decision table.
- [ ] 457. Verify no batch code imports gateway server code.
- [ ] 458. Add a no-mock audit for batch-4 code.
- [ ] 459. Add a secret scan for batch-4 fixtures.
- [ ] 460. Document batch-4 limits and residual risks.

## V46 — Trajectory hardening 4 (461–470)

- [ ] 461. Test trajectory filters by item status.
- [ ] 462. Test trajectory redaction of new secret patterns.
- [ ] 463. Test trajectory with concurrent writers ordered.
- [ ] 464. Test trajectory retention caps prune oldest.
- [ ] 465. Test trajectory import validates schema version.
- [ ] 466. Snapshot the trajectory-4 decision table.
- [ ] 467. Verify no trajectory test uses live credentials.
- [ ] 468. Add a no-mock audit for trajectory-4 code.
- [ ] 469. Add a secret scan for trajectory-4 fixtures.
- [ ] 470. Document trajectory-4 limits and residual risks.

## V47 — Platform hardening 4 (471–480)

- [ ] 471. Test second adapter behind the same trait.
- [ ] 472. Test adapter failover with a typed outcome.
- [ ] 473. Test adapter message ordering per conversation.
- [ ] 474. Test adapter with expired credentials refreshes once.
- [ ] 475. Test adapter-4 fixtures replay without network.
- [ ] 476. Snapshot the platform-4 decision table.
- [ ] 477. Verify no adapter claims support without a real caller.
- [ ] 478. Add a no-mock audit for platform-4 code.
- [ ] 479. Add a secret scan for platform-4 fixtures.
- [ ] 480. Document platform-4 limits and residual risks.

## V48 — Messaging hardening 4 (481–490)

- [ ] 481. Test rich-text payloads sanitized of scripts.
- [ ] 482. Test reply chains resolve parent ids typed.
- [ ] 483. Test broadcast with per-recipient failure isolation.
- [ ] 484. Test rate-limit backoff with bounded retries.
- [ ] 485. Test messaging-4 fixtures replay without network.
- [ ] 486. Snapshot the messaging-4 decision table.
- [ ] 487. Verify no platform test touches the live network.
- [ ] 488. Add a no-mock audit for messaging-4 code.
- [ ] 489. Add a secret scan for messaging-4 fixtures.
- [ ] 490. Document messaging-4 limits and residual risks.

## V49 — Sixth rollup (491–500)

- [ ] 491. Add a V45–V48 evidence rollup.
- [ ] 492. Reconcile the V40–V44 rollups with V45–V48.
- [ ] 493. List every deferred executable check with its owner.
- [ ] 494. Add a no-mock audit for batch/platform wave-four code.
- [ ] 495. Add a secret scan for wave-four fixtures.
- [ ] 496. Verify no adapter claims support without a real caller.
- [ ] 497. Verify no platform test uses live credentials.
- [ ] 498. Add a changelog entry for the wave-four edges.
- [ ] 499. Add a static review matrix for tasks 451–500.
- [ ] 500. Add a package acceptance check for wave-four work.

## V50 — Batch hardening 5 (501–510)

- [ ] 501. Test batch with dependency-ordered items.
- [ ] 502. Test batch with transactional item groups.
- [ ] 503. Test batch with per-item retry policies.
- [ ] 504. Test batch dry-run reporting planned items.
- [ ] 505. Test batch-5 fixtures replay without services.
- [ ] 506. Snapshot the batch-5 decision table.
- [ ] 507. Verify no batch code imports gateway server code.
- [ ] 508. Add a no-mock audit for batch-5 code.
- [ ] 509. Add a secret scan for batch-5 fixtures.
- [ ] 510. Document batch-5 limits and residual risks.

## V51 — Trajectory hardening 5 (511–520)

- [ ] 511. Test trajectory with per-item cost attribution.
- [ ] 512. Test trajectory streaming with bounded buffers.
- [ ] 513. Test trajectory with redacted diffs only.
- [ ] 514. Test trajectory retention by age and count.
- [ ] 515. Test trajectory-5 fixtures replay without services.
- [ ] 516. Snapshot the trajectory-5 decision table.
- [ ] 517. Verify no trajectory test uses live credentials.
- [ ] 518. Add a no-mock audit for trajectory-5 code.
- [ ] 519. Add a secret scan for trajectory-5 fixtures.
- [ ] 520. Document trajectory-5 limits and residual risks.

## V52 — Platform hardening 5 (521–530)

- [ ] 521. Test platform broadcast to many conversations.
- [ ] 522. Test platform with edited-message propagation.
- [ ] 523. Test platform with deleted-message tombstones.
- [ ] 524. Test platform with reaction events best-effort.
- [ ] 525. Test platform-5 fixtures replay without network.
- [ ] 526. Snapshot the platform-5 decision table.
- [ ] 527. Verify no adapter claims support without a real caller.
- [ ] 528. Add a no-mock audit for platform-5 code.
- [ ] 529. Add a secret scan for platform-5 fixtures.
- [ ] 530. Document platform-5 limits and residual risks.

## V53 — Messaging hardening 5 (531–540)

- [ ] 531. Test messaging with quoted replies resolved.
- [ ] 532. Test messaging with attachment virus-scan hooks stubbed.
- [ ] 533. Test messaging with scheduled sends.
- [ ] 534. Test messaging with do-not-disturb windows.
- [ ] 535. Test messaging-5 fixtures replay without network.
- [ ] 536. Snapshot the messaging-5 decision table.
- [ ] 537. Verify no platform test touches the live network.
- [ ] 538. Add a no-mock audit for messaging-5 code.
- [ ] 539. Add a secret scan for messaging-5 fixtures.
- [ ] 540. Document messaging-5 limits and residual risks.

## V54 — Seventh rollup (541–550)

- [ ] 541. Add a V50–V53 evidence rollup.
- [ ] 542. Reconcile the V45–V49 rollups with V50–V53.
- [ ] 543. List every deferred executable check with its owner.
- [ ] 544. Add a no-mock audit for batch/platform wave-five code.
- [ ] 545. Add a secret scan for wave-five fixtures.
- [ ] 546. Verify no adapter claims support without a real caller.
- [ ] 547. Verify no platform test uses live credentials.
- [ ] 548. Add a changelog entry for the wave-five edges.
- [ ] 549. Add a static review matrix for tasks 501–550.
- [ ] 550. Add a package acceptance check for wave-five work.

## V55 — Batch hardening 6 (551–560)

- [ ] 551. Test batch with cron-triggered schedules.
- [ ] 552. Test batch with webhook-triggered runs.
- [ ] 553. Test batch with manual approval gates.
- [ ] 554. Test batch with SLA deadlines and alerts.
- [ ] 555. Test batch-6 fixtures replay without services.
- [ ] 556. Snapshot the batch-6 decision table.
- [ ] 557. Verify no batch code imports gateway server code.
- [ ] 558. Add a no-mock audit for batch-6 code.
- [ ] 559. Add a secret scan for batch-6 fixtures.
- [ ] 560. Document batch-6 limits and residual risks.

## V56 — Webhook hardening 1 (561–570)

- [ ] 561. Test webhook registration with secret rotation.
- [ ] 562. Test webhook delivery retries with backoff.
- [ ] 563. Test webhook signature verification enforced.
- [ ] 564. Test webhook with replay attacks rejected.
- [ ] 565. Test webhook-1 fixtures replay without network.
- [ ] 566. Snapshot the webhook-1 decision table.
- [ ] 567. Verify no webhook test touches the live network.
- [ ] 568. Add a no-mock audit for webhook-1 code.
- [ ] 569. Add a secret scan for webhook-1 fixtures.
- [ ] 570. Document webhook-1 limits and residual risks.

## V57 — Receipts hardening 1 (571–580)

- [ ] 571. Test delivery receipts tracked per message.
- [ ] 572. Test read receipts best-effort without blocking.
- [ ] 573. Test receipt ordering with out-of-order arrivals.
- [ ] 574. Test receipt gaps detected and reported.
- [ ] 575. Test receipts-1 fixtures replay without network.
- [ ] 576. Snapshot the receipts-1 decision table.
- [ ] 577. Verify no receipts test touches the live network.
- [ ] 578. Add a no-mock audit for receipts-1 code.
- [ ] 579. Add a secret scan for receipts-1 fixtures.
- [ ] 580. Document receipts-1 limits and residual risks.

## V58 — Multiplatform hardening 1 (581–590)

- [ ] 581. Test two adapters behind one router.
- [ ] 582. Test cross-platform message forwarding redacted.
- [ ] 583. Test per-platform caps enforced independently.
- [ ] 584. Test platform outage isolates one adapter.
- [ ] 585. Test multiplatform-1 fixtures replay without network.
- [ ] 586. Snapshot the multiplatform-1 decision table.
- [ ] 587. Verify no adapter claims support without a real caller.
- [ ] 588. Add a no-mock audit for multiplatform-1 code.
- [ ] 589. Add a secret scan for multiplatform-1 fixtures.
- [ ] 590. Document multiplatform-1 limits and residual risks.

## V59 — Eighth rollup (591–600)

- [ ] 591. Add a V55–V58 evidence rollup.
- [ ] 592. Reconcile the V50–V54 rollups with V55–V58.
- [ ] 593. List every deferred executable check with its owner.
- [ ] 594. Add a no-mock audit for batch/webhook/receipts wave-five code.
- [ ] 595. Add a secret scan for wave-five-b fixtures.
- [ ] 596. Verify no adapter claims support without a real caller.
- [ ] 597. Verify no platform test uses live credentials.
- [ ] 598. Add a changelog entry for the wave-five-b edges.
- [ ] 599. Add a static review matrix for tasks 551–600.
- [ ] 600. Add a package acceptance check for wave-five-b work.

## V60 — Batch hardening 7 (601–610)

- [ ] 601. Test batch with recurring schedules versioned.
- [ ] 602. Test batch with timezone-aware fire times.
- [ ] 603. Test batch-7 fixtures replay without services.
- [ ] 604. Snapshot the batch-7 decision table.
- [ ] 605. Verify no batch code imports gateway server code.
- [ ] 606. Add a no-mock audit for batch-7 code.
- [ ] 607. Add a secret scan for batch-7 fixtures.
- [ ] 608. Document batch-7 limits and residual risks.
- [ ] 609. Verify schedule edits re-baseline cleanly.
- [ ] 610. Add a changelog entry for the batch-7 edges.

## V61 — Platform hardening 6 (611–620)

- [ ] 611. Test platform with thread-safe client reuse.
- [ ] 612. Test platform with connection pooling bounded.
- [ ] 613. Test platform-6 fixtures replay without network.
- [ ] 614. Snapshot the platform-6 decision table.
- [ ] 615. Verify no adapter claims support without a real caller.
- [ ] 616. Add a no-mock audit for platform-6 code.
- [ ] 617. Add a secret scan for platform-6 fixtures.
- [ ] 618. Document platform-6 limits and residual risks.
- [ ] 619. Verify adapter errors typed per platform.
- [ ] 620. Add a changelog entry for the platform-6 edges.

## V62 — Messaging hardening 6 (621–630)

- [ ] 621. Test messaging with ephemeral messages expiring.
- [ ] 622. Test messaging with pinned messages listed.
- [ ] 623. Test messaging-6 fixtures replay without network.
- [ ] 624. Snapshot the messaging-6 decision table.
- [ ] 625. Verify no platform test touches the live network.
- [ ] 626. Add a no-mock audit for messaging-6 code.
- [ ] 627. Add a secret scan for messaging-6 fixtures.
- [ ] 628. Document messaging-6 limits and residual risks.
- [ ] 629. Verify edit history preserved typed.
- [ ] 630. Add a changelog entry for the messaging-6 edges.

## V63 — Adapter matrix (631–640)

- [ ] 631. Publish the adapter capability matrix.
- [ ] 632. Verify each adapter row links a real caller.
- [ ] 633. Verify matrix-3 cites per-adapter evidence.
- [ ] 634. Test adapter-3 fixtures replay without network.
- [ ] 635. Snapshot the adapter-matrix table.
- [ ] 636. Verify no adapter claims support without a real caller.
- [ ] 637. Add a no-mock audit for adapter-matrix code.
- [ ] 638. Add a secret scan for adapter-matrix fixtures.
- [ ] 639. Document adapter-matrix limits and residual risks.
- [ ] 640. Add a changelog entry for the adapter matrix.

## V64 — Ninth rollup (641–650)

- [ ] 641. Add a V60–V63 evidence rollup.
- [ ] 642. Reconcile the V55–V59 rollups with V60–V63.
- [ ] 643. List every deferred executable check with its owner.
- [ ] 644. Add a no-mock audit for batch/platform wave-six code.
- [ ] 645. Add a secret scan for wave-six fixtures.
- [ ] 646. Verify no adapter claims support without a real caller.
- [ ] 647. Verify no platform test uses live credentials.
- [ ] 648. Add a changelog entry for the wave-six edges.
- [ ] 649. Add a static review matrix for tasks 601–650.
- [ ] 650. Add a package acceptance check for wave-six work.

## V65 — Scale hardening 1 (651–660)

- [ ] 651. Test batch with 10k items paginated.
- [ ] 652. Test trajectory with 10k events compacted.
- [ ] 653. Test scale-1 fixtures replay without services.
- [ ] 654. Snapshot the scale-1 decision table.
- [ ] 655. Verify no scale test touches the live network.
- [ ] 656. Add a no-mock audit for scale-1 code.
- [ ] 657. Add a secret scan for scale-1 fixtures.
- [ ] 658. Document scale-1 limits and residual risks.
- [ ] 659. Verify memory caps hold under load notes.
- [ ] 660. Add a changelog entry for the scale-1 edges.

## V66 — Reliability hardening 1 (661–670)

- [ ] 661. Test adapter reconnect storms debounced.
- [ ] 662. Test batch worker crashes restart cleanly.
- [ ] 663. Test reliability-1 fixtures replay without services.
- [ ] 664. Snapshot the reliability-1 decision table.
- [ ] 665. Verify no reliability test uses live credentials.
- [ ] 666. Add a no-mock audit for reliability-1 code.
- [ ] 667. Add a secret scan for reliability-1 fixtures.
- [ ] 668. Document reliability-1 limits and residual risks.
- [ ] 669. Verify failure modes mapped typed.
- [ ] 670. Add a changelog entry for the reliability-1 edges.

## V67 — Docs sweep (671–680)

- [ ] 671. Document every batch error with recovery steps.
- [ ] 672. Document every platform error with retry guidance.
- [ ] 673. Document adapter setup per platform.
- [ ] 674. Verify docs-1 examples replay from fixtures.
- [ ] 675. Snapshot the docs-sweep table.
- [ ] 676. Verify no docs example uses live credentials.
- [ ] 677. Add a no-mock audit for docs-1 code samples.
- [ ] 678. Add a secret scan for docs-1 fixtures.
- [ ] 679. Publish the docs-sweep evidence.
- [ ] 680. Add a changelog entry for the docs sweep.

## V68 — Audit sweep (681–690)

- [ ] 681. Audit all batch error types typed.
- [ ] 682. Audit all platform caps in one table.
- [ ] 683. Audit all redaction paths cover new fields.
- [ ] 684. Audit all fixtures for secret leakage.
- [ ] 685. Audit all adapters link real callers.
- [ ] 686. Snapshot the audit-sweep table.
- [ ] 687. Verify no audit target uses live credentials.
- [ ] 688. Add a no-mock audit for the audit-sweep itself.
- [ ] 689. Publish the audit-sweep evidence.
- [ ] 690. Document audit-sweep limits and residual risks.

## V69 — Lane completion rollup (691–700)

- [ ] 691. Add a V65–V68 evidence rollup.
- [ ] 692. Reconcile all V rollups 1–700.
- [ ] 693. List every deferred executable check with its owner.
- [ ] 694. Add a no-mock audit for all batch/platform code.
- [ ] 695. Add a secret scan for all batch/platform fixtures.
- [ ] 696. Verify no adapter claims support without a real caller.
- [ ] 697. Verify no platform test uses live credentials.
- [ ] 698. Add a changelog entry for the completion wave.
- [ ] 699. Add a static review matrix for all 700 tasks.
- [ ] 700. Publish the lane completion report for batch and platforms.
