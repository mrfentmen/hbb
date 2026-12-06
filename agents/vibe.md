# Vibe — 2500 tasks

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

- [ ] 1. Freeze the batch input format and job id rules.
- [ ] 2. Define batch job states: queued, running, done, failed, cancelled.
- [ ] 3. Define a batch result with per-item status and usage.
- [ ] 4. Define a typed batch error.
- [ ] 5. Define input discovery from a file and a directory.
- [ ] 6. Reject an empty batch with a typed error.
- [ ] 7. Reject duplicate job ids.
- [ ] 8. Enforce a maximum item count.
- [ ] 9. Add contract tests for ids, states, and errors.
- [ ] 10. Document the batch contract.

## V1 — Batch runner (11–20)

- [ ] 11. Implement a sequential runner with one item at a time.
- [ ] 12. Implement a bounded parallel runner.
- [ ] 13. Preserve input order in results.
- [ ] 14. Cancel all in-flight items on request.
- [ ] 15. Stop scheduling new items after a fatal error.
- [ ] 16. Report progress per completed item.
- [ ] 17. Enforce per-item timeout.
- [ ] 18. Enforce a total batch budget.
- [ ] 19. Add tests for success, failure, cancel, and timeout.
- [ ] 20. Add a resume from a completed item.

## V2 — Trajectories (21–30)

- [ ] 21. Capture one trajectory per item.
- [ ] 22. Record prompt, events, tool calls, usage, and outcome.
- [ ] 23. Redact secrets before writing a trajectory.
- [ ] 24. Write trajectories atomically.
- [ ] 25. Cap trajectory size and report truncation.
- [ ] 26. Add a stable trajectory format version.
- [ ] 27. Add a trajectory reader for replay.
- [ ] 28. Add a corrupt-trajectory rejection test.
- [ ] 29. Add a redaction test with planted secrets.
- [ ] 30. Save batch fixtures and exact commands.

## V3 — Platform contract (31–40)

- [ ] 31. Freeze `PlatformAdapter`: send, receive, edit, delete, media.
- [ ] 32. Define a normalized inbound message.
- [ ] 33. Define a normalized outbound message.
- [ ] 34. Define reply and thread references.
- [ ] 35. Define typed platform errors.
- [ ] 36. Define rate-limit and retry metadata.
- [ ] 37. Define credential loading from config.
- [ ] 38. Implement the adapter registry.
- [ ] 39. Reject duplicate adapter names.
- [ ] 40. Add contract tests with a test adapter only in tests.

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

## V70 — Batch scheduling wave 5 (701–710)

- [ ] 701. Test batch DAG ordering deterministic.
- [ ] 702. Test batch cycle detection rejects typed.
- [ ] 703. Test batch priority scheduling stable.
- [ ] 704. Test batch starvation impossible by policy.
- [ ] 705. Snapshot batch fixtures with orders.
- [ ] 706. Verify no batch test needs a real caller.
- [ ] 707. Verify no batch test uses live credentials.
- [ ] 708. Add a no-mock audit for batch wave-5 code.
- [ ] 709. Add a secret scan for batch wave-5 fixtures.
- [ ] 710. Document batch wave-5 limits.

## V71 — Trajectory durability wave 5 (711–720)

- [ ] 711. Test trajectory append crash-safe.
- [ ] 712. Test trajectory replay deterministic.
- [ ] 713. Test trajectory truncation caps size.
- [ ] 714. Test corrupt trajectory rejects typed.
- [ ] 715. Snapshot trajectory fixtures.
- [ ] 716. Verify no trajectory test needs a real caller.
- [ ] 717. Verify no trajectory test uses live credentials.
- [ ] 718. Add a no-mock audit for trajectory code.
- [ ] 719. Add a secret scan for trajectory fixtures.
- [ ] 720. Document trajectory limits.

## V72 — Platform semantics wave 5 (721–730)

- [ ] 721. Test platform message mapping lossless.
- [ ] 722. Test platform error mapping typed.
- [ ] 723. Test platform rate limits honored.
- [ ] 724. Test platform disconnects typed.
- [ ] 725. Snapshot platform fixtures.
- [ ] 726. Verify no platform test needs a live backend.
- [ ] 727. Verify no platform test uses live credentials.
- [ ] 728. Add a no-mock audit for platform code.
- [ ] 729. Add a secret scan for platform fixtures.
- [ ] 730. Document platform limits.

## V73 — Adapter resilience wave 5 (731–740)

- [ ] 731. Test adapter retry bounded.
- [ ] 732. Test adapter timeout typed.
- [ ] 733. Test adapter backoff deterministic.
- [ ] 734. Test adapter failure isolates sessions.
- [ ] 735. Snapshot resilience fixtures.
- [ ] 736. Verify no resilience test needs a live backend.
- [ ] 737. Verify no resilience test uses live credentials.
- [ ] 738. Add a no-mock audit for resilience code.
- [ ] 739. Add a secret scan for resilience fixtures.
- [ ] 740. Document resilience limits.

## V74 — Release evidence wave 5 (741–750)

- [ ] 741. Test every adapter has a real caller or is blocked.
- [ ] 742. Test evidence commands reproduce from main.
- [ ] 743. Test evidence has no live claims.
- [ ] 744. Test blocked adapters list owners.
- [ ] 745. Snapshot evidence fixtures.
- [ ] 746. Verify no evidence test needs network.
- [ ] 747. Verify no evidence test uses live credentials.
- [ ] 748. Add a no-mock audit for evidence code.
- [ ] 749. Add a secret scan for evidence fixtures.
- [ ] 750. Document evidence limits.

## V75 — Batch throughput wave 5 (751–760)

- [ ] 751. Test parallel batch throughput recorded.
- [ ] 752. Test throughput degrades gracefully under load.
- [ ] 753. Test throughput numbers carry machine+date.
- [ ] 754. Test throughput with caps enforced.
- [ ] 755. Snapshot throughput fixtures.
- [ ] 756. Verify no throughput test asserts wall-clock on CI.
- [ ] 757. Verify no throughput test uses live credentials.
- [ ] 758. Add a no-mock audit for throughput code.
- [ ] 759. Add a secret scan for throughput fixtures.
- [ ] 760. Document throughput limits.

## V76 — Batch fairness wave 5 (761–770)

- [ ] 761. Test fair-share scheduling across sessions.
- [ ] 762. Test priority inversion impossible.
- [ ] 763. Test fairness snapshot stable.
- [ ] 764. Test fairness with mixed workloads.
- [ ] 765. Snapshot fairness fixtures.
- [ ] 766. Verify no fairness test needs a real caller.
- [ ] 767. Verify no fairness test uses live credentials.
- [ ] 768. Add a no-mock audit for fairness code.
- [ ] 769. Add a secret scan for fairness fixtures.
- [ ] 770. Document fairness limits.

## V77 — Trajectory query wave 5 (771–780)

- [ ] 771. Test trajectory search by session.
- [ ] 772. Test trajectory filter by outcome.
- [ ] 773. Test trajectory export redacts secrets.
- [ ] 774. Test trajectory query caps enforced.
- [ ] 775. Snapshot query fixtures.
- [ ] 776. Verify no query test needs a real caller.
- [ ] 777. Verify no query test uses live credentials.
- [ ] 778. Add a no-mock audit for query code.
- [ ] 779. Add a secret scan for query fixtures.
- [ ] 780. Document query limits.

## V78 — Platform matrix wave 5 (781–790)

- [ ] 781. Matrix platform features per adapter.
- [ ] 782. Matrix platform gaps with owners.
- [ ] 783. Matrix platform error codes.
- [ ] 784. Matrix platform caps.
- [ ] 785. Snapshot platform matrix.
- [ ] 786. Verify no matrix claims an unbuilt adapter.
- [ ] 787. Verify no matrix test uses live credentials.
- [ ] 788. Add a no-mock audit for matrix tooling.
- [ ] 789. Add a secret scan for matrix fixtures.
- [ ] 790. Publish the platform matrix.

## V79 — Adapter hardening wave 5 (791–800)

- [ ] 791. Test adapter input validation strict.
- [ ] 792. Test adapter output schemas pinned.
- [ ] 793. Test adapter secret handling redacted.
- [ ] 794. Test adapter audit logged.
- [ ] 795. Snapshot hardening fixtures.
- [ ] 796. Verify no hardening test needs a live backend.
- [ ] 797. Verify no hardening test uses live credentials.
- [ ] 798. Add a no-mock audit for hardening code.
- [ ] 799. Add a secret scan for hardening fixtures.
- [ ] 800. Document hardening limits.

## V80 — Rollup wave 5 (801–810)

- [ ] 801. Add a V70–V79 evidence rollup.
- [ ] 802. Reconcile V70–V79 with earlier rollups.
- [ ] 803. List every deferred executable check with its owner.
- [ ] 804. Add a no-mock audit for wave-5 code.
- [ ] 805. Add a secret scan for wave-5 fixtures.
- [ ] 806. Verify no adapter claims support without a real caller.
- [ ] 807. Verify no platform test uses live credentials.
- [ ] 808. Add a changelog entry for wave-5 edges.
- [ ] 809. Add a static review matrix for tasks 701–810.
- [ ] 810. Publish the wave-5 rollup.

## V81 — Batch DAG wave 6 (811–820)

- [ ] 811. Test diamond dependencies order correctly.
- [ ] 812. Test fan-out/fan-in aggregates results.
- [ ] 813. Test DAG cancellation propagates.
- [ ] 814. Test DAG audit complete.
- [ ] 815. Snapshot DAG fixtures.
- [ ] 816. Verify no DAG test needs a real caller.
- [ ] 817. Verify no DAG test uses live credentials.
- [ ] 818. Add a no-mock audit for DAG code.
- [ ] 819. Add a secret scan for DAG fixtures.
- [ ] 820. Document DAG limits.

## V82 — Trajectory branch wave 6 (821–830)

- [ ] 821. Test trajectory branching deterministic.
- [ ] 822. Test branch merge resolves typed.
- [ ] 823. Test branch pruning caps size.
- [ ] 824. Test branch audit logged.
- [ ] 825. Snapshot branch fixtures.
- [ ] 826. Verify no branch test needs a real caller.
- [ ] 827. Verify no branch test uses live credentials.
- [ ] 828. Add a no-mock audit for branch code.
- [ ] 829. Add a secret scan for branch fixtures.
- [ ] 830. Document branch limits.

## V83 — Platform auth wave 6 (831–840)

- [ ] 831. Test platform auth presence without values.
- [ ] 832. Test auth failure maps typed.
- [ ] 833. Test token refresh without logging values.
- [ ] 834. Test auth audit redacted.
- [ ] 835. Snapshot auth fixtures redacted.
- [ ] 836. Verify no auth test uses real credentials.
- [ ] 837. Verify no auth test touches live backends.
- [ ] 838. Add a no-mock audit for auth code.
- [ ] 839. Add a secret scan for auth fixtures.
- [ ] 840. Document auth limits.

## V84 — Adapter deploy wave 6 (841–850)

- [ ] 841. Test adapter packaging reproducible.
- [ ] 842. Test adapter version pinned.
- [ ] 843. Test adapter health checks typed.
- [ ] 844. Test adapter rollback documented.
- [ ] 845. Snapshot deploy fixtures.
- [ ] 846. Verify no deploy test needs a live backend.
- [ ] 847. Verify no deploy test uses live credentials.
- [ ] 848. Add a no-mock audit for deploy code.
- [ ] 849. Add a secret scan for deploy fixtures.
- [ ] 850. Document deploy limits.

## V85 — Media wave 6 (851–860)

- [ ] 851. Test media upload caps enforced.
- [ ] 852. Test media download redacts by policy.
- [ ] 853. Test media type allowlist pinned.
- [ ] 854. Test media errors typed.
- [ ] 855. Snapshot media fixtures.
- [ ] 856. Verify no media test needs a live backend.
- [ ] 857. Verify no media test uses live credentials.
- [ ] 858. Add a no-mock audit for media code.
- [ ] 859. Add a secret scan for media fixtures.
- [ ] 860. Document media limits.

## V86 — Blocking wave 6 (861–870)

- [ ] 861. Test blocking receive with timeout typed.
- [ ] 862. Test wake on message delivery.
- [ ] 863. Test blocking cancel propagates.
- [ ] 864. Test blocking metrics recorded.
- [ ] 865. Snapshot blocking fixtures.
- [ ] 866. Verify no blocking test deadlocks past bound.
- [ ] 867. Verify no blocking test uses live credentials.
- [ ] 868. Add a no-mock audit for blocking code.
- [ ] 869. Add a secret scan for blocking fixtures.
- [ ] 870. Document blocking limits.

## V87 — Metrics wave 6 (871–880)

- [ ] 871. Test delivery metrics recorded per adapter.
- [ ] 872. Test metric overflow saturates typed.
- [ ] 873. Test metrics endpoint redacts args.
- [ ] 874. Test average div-by-zero guarded.
- [ ] 875. Snapshot metrics fixtures.
- [ ] 876. Verify no metrics test needs a live backend.
- [ ] 877. Verify no metrics test uses live credentials.
- [ ] 878. Add a no-mock audit for metrics code.
- [ ] 879. Add a secret scan for metrics fixtures.
- [ ] 880. Document metrics limits.

## V88 — Error wave 6 (881–890)

- [ ] 881. Test every batch error carries a stable code.
- [ ] 882. Test every platform error carries a stable code.
- [ ] 883. Test error docs cover every code.
- [ ] 884. Test unknown errors map to fallback.
- [ ] 885. Snapshot error fixtures.
- [ ] 886. Verify no error test needs a live backend.
- [ ] 887. Verify no error test uses live credentials.
- [ ] 888. Add a no-mock audit for error code.
- [ ] 889. Add a secret scan for error fixtures.
- [ ] 890. Document error limits.

## V89 — Perf wave 6 (891–900)

- [ ] 891. Test batch throughput within budget.
- [ ] 892. Test adapter latency recorded.
- [ ] 893. Test memory ceiling worst-case.
- [ ] 894. Test perf numbers carry machine+date.
- [ ] 895. Snapshot perf fixtures.
- [ ] 896. Verify no perf test asserts wall-clock on CI.
- [ ] 897. Verify no perf test uses live credentials.
- [ ] 898. Add a no-mock audit for perf code.
- [ ] 899. Add a secret scan for perf fixtures.
- [ ] 900. Document perf limits.

## V90 — Rollup wave 6 (901–910)

- [ ] 901. Add a V81–V89 evidence rollup.
- [ ] 902. Reconcile V81–V89 with the wave-5 rollup.
- [ ] 903. List every deferred executable check with its owner.
- [ ] 904. Add a no-mock audit for wave-6 code.
- [ ] 905. Add a secret scan for wave-6 fixtures.
- [ ] 906. Verify no adapter claims support without a real caller.
- [ ] 907. Verify no platform test uses live credentials.
- [ ] 908. Add a changelog entry for wave-6 edges.
- [ ] 909. Add a static review matrix for tasks 811–910.
- [ ] 910. Publish the wave-6 rollup.

## V91 — Batch quota wave 7 (911–920)

- [ ] 911. Test per-session batch quotas enforced.
- [ ] 912. Test quota exhaustion errors typed.
- [ ] 913. Test quota reset documented.
- [ ] 914. Test quota audit logged.
- [ ] 915. Snapshot quota fixtures.
- [ ] 916. Verify no quota test needs a real caller.
- [ ] 917. Verify no quota test uses live credentials.
- [ ] 918. Add a no-mock audit for quota code.
- [ ] 919. Add a secret scan for quota fixtures.
- [ ] 920. Document quota limits.

## V92 — Trajectory compact wave 7 (921–930)

- [ ] 921. Test compaction preserves query results.
- [ ] 922. Test compaction caps size.
- [ ] 923. Test compaction audit logged.
- [ ] 924. Test compaction reversible flag documented.
- [ ] 925. Snapshot compact fixtures.
- [ ] 926. Verify no compact test needs a real caller.
- [ ] 927. Verify no compact test uses live credentials.
- [ ] 928. Add a no-mock audit for compact code.
- [ ] 929. Add a secret scan for compact fixtures.
- [ ] 930. Document compact limits.

## V93 — Platform batch wave 7 (931–940)

- [ ] 931. Test platform batching composes with caps.
- [ ] 932. Test batch failures isolate per message.
- [ ] 933. Test batch audit per message.
- [ ] 934. Test batch redaction per message.
- [ ] 935. Snapshot platform-batch fixtures.
- [ ] 936. Verify no test needs a live backend.
- [ ] 937. Verify no test uses live credentials.
- [ ] 938. Add a no-mock audit for platform-batch code.
- [ ] 939. Add a secret scan for platform-batch fixtures.
- [ ] 940. Document platform-batch limits.

## V94 — Adapter cache wave 7 (941–950)

- [ ] 941. Test adapter cache hits identical.
- [ ] 942. Test cache invalidates on config change.
- [ ] 943. Test cache memory bounded.
- [ ] 944. Test cache bypass documented.
- [ ] 945. Snapshot adapter-cache fixtures.
- [ ] 946. Verify no cache test needs a live backend.
- [ ] 947. Verify no cache test uses live credentials.
- [ ] 948. Add a no-mock audit for adapter-cache code.
- [ ] 949. Add a secret scan for adapter-cache fixtures.
- [ ] 950. Document adapter-cache limits.

## V95 — Media edge wave 7 (951–960)

- [ ] 951. Test oversized media rejects typed.
- [ ] 952. Test disallowed types reject typed.
- [ ] 953. Test media redaction audit.
- [ ] 954. Test media quota enforced.
- [ ] 955. Snapshot media-edge fixtures.
- [ ] 956. Verify no media test needs a live backend.
- [ ] 957. Verify no media test uses live credentials.
- [ ] 958. Add a no-mock audit for media-edge code.
- [ ] 959. Add a secret scan for media-edge fixtures.
- [ ] 960. Document media-edge limits.

## V96 — Blocking edge wave 7 (961–970)

- [ ] 961. Test nested blocking receives compose.
- [ ] 962. Test blocking with closed channel typed.
- [ ] 963. Test blocking fairness across sessions.
- [ ] 964. Test blocking audit logged.
- [ ] 965. Snapshot blocking-edge fixtures.
- [ ] 966. Verify no blocking test deadlocks past bound.
- [ ] 967. Verify no blocking test uses live credentials.
- [ ] 968. Add a no-mock audit for blocking-edge code.
- [ ] 969. Add a secret scan for blocking-edge fixtures.
- [ ] 970. Document blocking-edge limits.

## V97 — Metrics edge wave 7 (971–980)

- [ ] 971. Test per-message metrics recorded.
- [ ] 972. Test metric label cardinality capped.
- [ ] 973. Test metric reset documented.
- [ ] 974. Test metric export redacts secrets.
- [ ] 975. Snapshot metrics-edge fixtures.
- [ ] 976. Verify no metrics test needs a live backend.
- [ ] 977. Verify no metrics test uses live credentials.
- [ ] 978. Add a no-mock audit for metrics-edge code.
- [ ] 979. Add a secret scan for metrics-edge fixtures.
- [ ] 980. Document metrics-edge limits.

## V98 — Fuzz wave 7 (981–990)

- [ ] 981. Test random batches never panic.
- [ ] 982. Test random trajectories validate or reject typed.
- [ ] 983. Test fuzzer corpus seeds checked in.
- [ ] 984. Test fuzz time bounded per case.
- [ ] 985. Snapshot fuzz fixtures.
- [ ] 986. Verify no fuzz test needs a live backend.
- [ ] 987. Verify no fuzz test uses live credentials.
- [ ] 988. Add a no-mock audit for fuzz code.
- [ ] 989. Add a secret scan for fuzz fixtures.
- [ ] 990. Document fuzz limits.

## V99 — Docs wave 7 (991–1000)

- [ ] 991. Test every error code documented.
- [ ] 992. Test docs examples validate.
- [ ] 993. Test link audit covers new docs.
- [ ] 994. Test counts reconcile with lane file.
- [ ] 995. Snapshot docs fixtures.
- [ ] 996. Verify no docs test needs network.
- [ ] 997. Verify no docs test needs credentials.
- [ ] 998. Add a no-mock audit for docs code.
- [ ] 999. Add a secret scan for docs fixtures.
- [ ] 1000. Document docs limits.

## V100 — Rollup wave 7 (1001–1010)

- [ ] 1001. Add a V91–V99 evidence rollup.
- [ ] 1002. Reconcile V91–V99 with earlier rollups.
- [ ] 1003. List every deferred executable check with its owner.
- [ ] 1004. Add a no-mock audit for wave-7 code.
- [ ] 1005. Add a secret scan for wave-7 fixtures.
- [ ] 1006. Verify no adapter claims support without a real caller.
- [ ] 1007. Verify no platform test uses live credentials.
- [ ] 1008. Add a changelog entry for wave-7 edges.
- [ ] 1009. Add a static review matrix for tasks 911–1010.
- [ ] 1010. Publish the wave-7 rollup.

## V101 — Batch retry wave 8 (1011–1020)

- [ ] 1011. Test batch retry bounded per item.
- [ ] 1012. Test retry gives up typed after N attempts.
- [ ] 1013. Test no retry on deterministic errors.
- [ ] 1014. Test retry audit logged.
- [ ] 1015. Snapshot retry fixtures.
- [ ] 1016. Verify no retry test needs a real caller.
- [ ] 1017. Verify no retry test uses live credentials.
- [ ] 1018. Add a no-mock audit for retry code.
- [ ] 1019. Add a secret scan for retry fixtures.
- [ ] 1020. Document retry limits.

## V102 — Batch backpressure wave 8 (1021–1030)

- [ ] 1021. Test queue caps reject typed.
- [ ] 1022. Test backpressure signals propagate.
- [ ] 1023. Test drain resumes automatically.
- [ ] 1024. Test backpressure metrics recorded.
- [ ] 1025. Snapshot backpressure fixtures.
- [ ] 1026. Verify no backpressure test needs a real caller.
- [ ] 1027. Verify no backpressure test uses live credentials.
- [ ] 1028. Add a no-mock audit for backpressure code.
- [ ] 1029. Add a secret scan for backpressure fixtures.
- [ ] 1030. Document backpressure limits.

## V103 — Trajectory sign wave 8 (1031–1040)

- [ ] 1031. Test trajectory signatures verify.
- [ ] 1032. Test bad signatures reject typed.
- [ ] 1033. Test signature timestamps recorded.
- [ ] 1034. Test signature chain ordered.
- [ ] 1035. Snapshot sign fixtures.
- [ ] 1036. Verify no sign test uses real keys.
- [ ] 1037. Verify no sign test uses live credentials.
- [ ] 1038. Add a no-mock audit for sign code.
- [ ] 1039. Add a secret scan for sign fixtures.
- [ ] 1040. Document sign limits.

## V104 — Trajectory migrate wave 8 (1041–1050)

- [ ] 1041. Test old trajectory versions migrate.
- [ ] 1042. Test unknown versions reject typed.
- [ ] 1043. Test migration audit logged.
- [ ] 1044. Test migration snapshot stable.
- [ ] 1045. Snapshot migrate fixtures.
- [ ] 1046. Verify no migrate test needs a real caller.
- [ ] 1047. Verify no migrate test uses live credentials.
- [ ] 1048. Add a no-mock audit for migrate code.
- [ ] 1049. Add a secret scan for migrate fixtures.
- [ ] 1050. Document migrate limits.

## V105 — Platform proxy wave 8 (1051–1060)

- [ ] 1051. Test proxy env honored per policy.
- [ ] 1052. Test proxy bypass for local addresses.
- [ ] 1053. Test proxy auth redacted in errors.
- [ ] 1054. Test no-proxy without env direct-connects.
- [ ] 1055. Snapshot proxy fixtures.
- [ ] 1056. Verify no proxy test needs a live backend.
- [ ] 1057. Verify no proxy test needs credentials.
- [ ] 1058. Add a no-mock audit for proxy code.
- [ ] 1059. Add a secret scan for proxy fixtures.
- [ ] 1060. Document proxy limits.

## V106 — Platform TLS wave 8 (1061–1070)

- [ ] 1061. Test TLS verification on by default.
- [ ] 1062. Test insecure flag requires explicit opt-in.
- [ ] 1063. Test cert errors typed.
- [ ] 1064. Test TLS audit logged without secrets.
- [ ] 1065. Snapshot TLS fixtures.
- [ ] 1066. Verify no TLS test needs a live backend.
- [ ] 1067. Verify no TLS test uses live credentials.
- [ ] 1068. Add a no-mock audit for TLS code.
- [ ] 1069. Add a secret scan for TLS fixtures.
- [ ] 1070. Document TLS limits.

## V107 — Adapter quota wave 8 (1071–1080)

- [ ] 1071. Test per-adapter quotas enforced.
- [ ] 1072. Test quota errors typed with retry-after.
- [ ] 1073. Test quota reset documented.
- [ ] 1074. Test quota metrics recorded.
- [ ] 1075. Snapshot adapter-quota fixtures.
- [ ] 1076. Verify no quota test needs a live backend.
- [ ] 1077. Verify no quota test uses live credentials.
- [ ] 1078. Add a no-mock audit for adapter-quota code.
- [ ] 1079. Add a secret scan for adapter-quota fixtures.
- [ ] 1080. Document adapter-quota limits.

## V108 — Adapter trace wave 8 (1081–1090)

- [ ] 1081. Test trace ids propagate end to end.
- [ ] 1082. Test trace redacts secrets.
- [ ] 1083. Test trace rotation caps size.
- [ ] 1084. Test trace readback per session.
- [ ] 1085. Snapshot trace fixtures.
- [ ] 1086. Verify no trace test needs a live backend.
- [ ] 1087. Verify no trace test uses live credentials.
- [ ] 1088. Add a no-mock audit for trace code.
- [ ] 1089. Add a secret scan for trace fixtures.
- [ ] 1090. Document trace limits.

## V109 — Media transcode wave 8 (1091–1100)

- [ ] 1091. Test transcode caps enforced.
- [ ] 1092. Test transcode errors typed.
- [ ] 1093. Test transcode audit redacted.
- [ ] 1094. Test transcode budget documented.
- [ ] 1095. Snapshot transcode fixtures.
- [ ] 1096. Verify no transcode test needs a live backend.
- [ ] 1097. Verify no transcode test uses live credentials.
- [ ] 1098. Add a no-mock audit for transcode code.
- [ ] 1099. Add a secret scan for transcode fixtures.
- [ ] 1100. Document transcode limits.

## V110 — Rollup wave 8 (1101–1110)

- [ ] 1101. Add a V101–V109 evidence rollup.
- [ ] 1102. Reconcile V101–V109 with earlier rollups.
- [ ] 1103. List every deferred executable check with its owner.
- [ ] 1104. Add a no-mock audit for wave-8 code.
- [ ] 1105. Add a secret scan for wave-8 fixtures.
- [ ] 1106. Verify no adapter claims support without a real caller.
- [ ] 1107. Verify no platform test uses live credentials.
- [ ] 1108. Add a changelog entry for wave-8 edges.
- [ ] 1109. Add a static review matrix for tasks 1011–1110.
- [ ] 1110. Publish the wave-8 rollup.

## V111 — Batch archive wave 9 (1111–1120)

- [ ] 1111. Test completed batches archive automatically.
- [ ] 1112. Test archive restorable by id.
- [ ] 1113. Test archive cap evicts oldest with a note.
- [ ] 1114. Test archive survives restart.
- [ ] 1115. Snapshot archive fixtures.
- [ ] 1116. Verify no archive test needs a real caller.
- [ ] 1117. Verify no archive test uses live credentials.
- [ ] 1118. Add a no-mock audit for archive code.
- [ ] 1119. Add a secret scan for archive fixtures.
- [ ] 1120. Document archive limits.

## V112 — Trajectory share wave 9 (1121–1130)

- [ ] 1121. Test shared trajectories read-only.
- [ ] 1122. Test mutation of shared rejects typed.
- [ ] 1123. Test share versioning pinned.
- [ ] 1124. Test share audit logged.
- [ ] 1125. Snapshot share fixtures.
- [ ] 1126. Verify no share test needs a real caller.
- [ ] 1127. Verify no share test uses live credentials.
- [ ] 1128. Add a no-mock audit for share code.
- [ ] 1129. Add a secret scan for share fixtures.
- [ ] 1130. Document share limits.

## V113 — Platform webhook wave 9 (1131–1140)

- [ ] 1131. Test webhook signature verification.
- [ ] 1132. Test bad signatures reject typed.
- [ ] 1133. Test webhook replay rejected.
- [ ] 1134. Test webhook audit logged.
- [ ] 1135. Snapshot webhook fixtures.
- [ ] 1136. Verify no webhook test uses real secrets.
- [ ] 1137. Verify no webhook test needs a live backend.
- [ ] 1138. Add a no-mock audit for webhook code.
- [ ] 1139. Add a secret scan for webhook fixtures.
- [ ] 1140. Document webhook limits.

## V114 — Adapter policy wave 9 (1141–1150)

- [ ] 1141. Test adapter policy file versioned.
- [ ] 1142. Test unknown policy keys reject typed.
- [ ] 1143. Test policy reload without restart.
- [ ] 1144. Test default-deny when policy missing.
- [ ] 1145. Snapshot policy fixtures.
- [ ] 1146. Verify no policy test needs a live backend.
- [ ] 1147. Verify no policy test uses live credentials.
- [ ] 1148. Add a no-mock audit for policy code.
- [ ] 1149. Add a secret scan for policy fixtures.
- [ ] 1150. Document policy limits.

## V115 — Media cache wave 9 (1151–1160)

- [ ] 1151. Test media cache hits identical.
- [ ] 1152. Test cache invalidates on policy change.
- [ ] 1153. Test cache memory bounded.
- [ ] 1154. Test cache bypass documented.
- [ ] 1155. Snapshot media-cache fixtures.
- [ ] 1156. Verify no cache test needs a live backend.
- [ ] 1157. Verify no cache test uses live credentials.
- [ ] 1158. Add a no-mock audit for media-cache code.
- [ ] 1159. Add a secret scan for media-cache fixtures.
- [ ] 1160. Document media-cache limits.

## V116 — Blocking pool wave 9 (1161–1170)

- [ ] 1161. Test blocking thread pool bounded.
- [ ] 1162. Test pool exhaustion errors typed.
- [ ] 1163. Test pool metrics recorded.
- [ ] 1164. Test pool shutdown drains gracefully.
- [ ] 1165. Snapshot pool fixtures.
- [ ] 1166. Verify no pool test deadlocks past bound.
- [ ] 1167. Verify no pool test uses live credentials.
- [ ] 1168. Add a no-mock audit for pool code.
- [ ] 1169. Add a secret scan for pool fixtures.
- [ ] 1170. Document pool limits.

## V117 — Metrics export wave 9 (1171–1180)

- [ ] 1171. Test metrics export format versioned.
- [ ] 1172. Test export redacts secrets.
- [ ] 1173. Test export with empty metrics valid.
- [ ] 1174. Test export stable key order.
- [ ] 1175. Snapshot export fixtures.
- [ ] 1176. Verify no export test needs a live backend.
- [ ] 1177. Verify no export test uses live credentials.
- [ ] 1178. Add a no-mock audit for export code.
- [ ] 1179. Add a secret scan for export fixtures.
- [ ] 1180. Document export limits.

## V118 — Hardening wave 9 (1181–1190)

- [ ] 1181. Test TOCTOU re-checks on batch paths.
- [ ] 1182. Test error paths release all locks.
- [ ] 1183. Test audit records survive rotation.
- [ ] 1184. Test lock poisoning handled typed.
- [ ] 1185. Snapshot hardening fixtures.
- [ ] 1186. Verify no hardening test needs a live backend.
- [ ] 1187. Verify no hardening test uses live credentials.
- [ ] 1188. Add a no-mock audit for hardening code.
- [ ] 1189. Add a secret scan for hardening fixtures.
- [ ] 1190. Document hardening limits.

## V119 — Compat wave 9 (1191–1200)

- [ ] 1191. Test oracle parity recorded per adapter.
- [ ] 1192. Test divergences with reasons.
- [ ] 1193. Test version skew typed.
- [ ] 1194. Test platform notes per OS.
- [ ] 1195. Snapshot compat fixtures.
- [ ] 1196. Verify no compat test needs live upstream.
- [ ] 1197. Verify no compat test needs credentials.
- [ ] 1198. Add a no-mock audit for compat code.
- [ ] 1199. Add a secret scan for compat fixtures.
- [ ] 1200. Document compat limits.

## V120 — Rollup wave 9 (1201–1210)

- [ ] 1201. Add a V111–V119 evidence rollup.
- [ ] 1202. Reconcile V111–V119 with earlier rollups.
- [ ] 1203. List every deferred executable check with its owner.
- [ ] 1204. Add a no-mock audit for wave-9 code.
- [ ] 1205. Add a secret scan for wave-9 fixtures.
- [ ] 1206. Verify no adapter claims support without a real caller.
- [ ] 1207. Verify no platform test uses live credentials.
- [ ] 1208. Add a changelog entry for wave-9 edges.
- [ ] 1209. Add a static review matrix for tasks 1111–1210.
- [ ] 1210. Publish the wave-9 rollup.

## V121 — Batch final wave 10 (1211–1220)

- [ ] 1211. Test all batch errors carry stable codes.
- [ ] 1212. Test batch docs cover every error.
- [ ] 1213. Test batch snapshot byte-stable.
- [ ] 1214. Test batch fuzz never panics.
- [ ] 1215. Snapshot final batch fixtures.
- [ ] 1216. Verify no final test needs a real caller.
- [ ] 1217. Verify no final test uses live credentials.
- [ ] 1218. Add a no-mock audit for final batch code.
- [ ] 1219. Add a secret scan for final batch fixtures.
- [ ] 1220. Document final batch limits.

## V122 — Trajectory final wave 10 (1221–1230)

- [ ] 1221. Test all trajectory errors carry stable codes.
- [ ] 1222. Test trajectory docs cover every error.
- [ ] 1223. Test trajectory snapshot byte-stable.
- [ ] 1224. Test trajectory fuzz never panics.
- [ ] 1225. Snapshot final trajectory fixtures.
- [ ] 1226. Verify no final test needs a real caller.
- [ ] 1227. Verify no final test uses live credentials.
- [ ] 1228. Add a no-mock audit for final trajectory code.
- [ ] 1229. Add a secret scan for final trajectory fixtures.
- [ ] 1230. Document final trajectory limits.

## V123 — Platform final wave 10 (1231–1240)

- [ ] 1231. Test all platform errors carry stable codes.
- [ ] 1232. Test platform docs cover every error.
- [ ] 1233. Test platform snapshot byte-stable.
- [ ] 1234. Test platform gaps listed explicitly.
- [ ] 1235. Snapshot final platform fixtures.
- [ ] 1236. Verify no final test needs a live backend.
- [ ] 1237. Verify no final test uses live credentials.
- [ ] 1238. Add a no-mock audit for final platform code.
- [ ] 1239. Add a secret scan for final platform fixtures.
- [ ] 1240. Document final platform limits.

## V124 — Adapter final wave 10 (1241–1250)

- [ ] 1241. Test all adapter errors carry stable codes.
- [ ] 1242. Test adapter docs cover every error.
- [ ] 1243. Test adapter snapshot byte-stable.
- [ ] 1244. Test unbuilt adapters blocked with owners.
- [ ] 1245. Snapshot final adapter fixtures.
- [ ] 1246. Verify no final test needs a live backend.
- [ ] 1247. Verify no final test uses live credentials.
- [ ] 1248. Add a no-mock audit for final adapter code.
- [ ] 1249. Add a secret scan for final adapter fixtures.
- [ ] 1250. Document final adapter limits.

## V125 — Media final wave 10 (1251–1260)

- [ ] 1251. Test all media errors carry stable codes.
- [ ] 1252. Test media docs cover every error.
- [ ] 1253. Test media snapshot byte-stable.
- [ ] 1254. Test media policy matrix pinned.
- [ ] 1255. Snapshot final media fixtures.
- [ ] 1256. Verify no final test needs a live backend.
- [ ] 1257. Verify no final test uses live credentials.
- [ ] 1258. Add a no-mock audit for final media code.
- [ ] 1259. Add a secret scan for final media fixtures.
- [ ] 1260. Document final media limits.

## V126 — Metrics final wave 10 (1261–1270)

- [ ] 1261. Test all metrics errors carry stable codes.
- [ ] 1262. Test metrics docs cover every error.
- [ ] 1263. Test metrics snapshot byte-stable.
- [ ] 1264. Test metrics matrix pinned.
- [ ] 1265. Snapshot final metrics fixtures.
- [ ] 1266. Verify no final test needs a live backend.
- [ ] 1267. Verify no final test uses live credentials.
- [ ] 1268. Add a no-mock audit for final metrics code.
- [ ] 1269. Add a secret scan for final metrics fixtures.
- [ ] 1270. Document final metrics limits.

## V127 — Rollup wave 10A (1271–1280)

- [ ] 1271. Add a V121–V126 evidence rollup.
- [ ] 1272. Reconcile V121–V126 with earlier rollups.
- [ ] 1273. List every deferred executable check with its owner.
- [ ] 1274. Add a no-mock audit for wave-10A code.
- [ ] 1275. Add a secret scan for wave-10A fixtures.
- [ ] 1276. Verify no adapter claims support without a real caller.
- [ ] 1277. Verify no platform test uses live credentials.
- [ ] 1278. Add a changelog entry for wave-10A edges.
- [ ] 1279. Add a static review matrix for tasks 1211–1280.
- [ ] 1280. Publish the wave-10A rollup.

## V128 — Batch interop wave 11 (1281–1290)

- [ ] 1281. Test batch+trajectory compose.
- [ ] 1282. Test batch+platform compose.
- [ ] 1283. Test interop errors name the layer.
- [ ] 1284. Test interop snapshot stable.
- [ ] 1285. Snapshot interop fixtures.
- [ ] 1286. Verify no interop test needs a live backend.
- [ ] 1287. Verify no interop test uses live credentials.
- [ ] 1288. Add a no-mock audit for interop code.
- [ ] 1289. Add a secret scan for interop fixtures.
- [ ] 1290. Document interop limits.

## V129 — Rollup wave 11 (1291–1300)

- [ ] 1291. Add a V128 evidence rollup.
- [ ] 1292. Reconcile V128 with earlier rollups.
- [ ] 1293. List every deferred executable check with its owner.
- [ ] 1294. Add a no-mock audit for wave-11 code.
- [ ] 1295. Add a secret scan for wave-11 fixtures.
- [ ] 1296. Verify no adapter claims support without a real caller.
- [ ] 1297. Verify no platform test uses live credentials.
- [ ] 1298. Add a changelog entry for wave-11 edges.
- [ ] 1299. Add a static review matrix for tasks 1281–1300.
- [ ] 1300. Publish the wave-11 rollup.

## V130 — Batch isolate wave 11 (1301–1310)

- [ ] 1301. Test tenant isolation enforced.
- [ ] 1302. Test quota per tenant.
- [ ] 1303. Test noisy-neighbor caps.
- [ ] 1304. Test isolation audit logged.
- [ ] 1305. Snapshot isolate fixtures.
- [ ] 1306. Verify no isolate test needs a real caller.
- [ ] 1307. Verify no isolate test uses live credentials.
- [ ] 1308. Add a no-mock audit for isolate code.
- [ ] 1309. Add a secret scan for isolate fixtures.
- [ ] 1310. Document isolate limits.

## V131 — Trajectory fork wave 11 (1311–1320)

- [ ] 1311. Test fork creates independent copy.
- [ ] 1312. Test fork audit logged.
- [ ] 1313. Test fork caps enforced.
- [ ] 1314. Test fork merge documented.
- [ ] 1315. Snapshot fork fixtures.
- [ ] 1316. Verify no fork test needs a real caller.
- [ ] 1317. Verify no fork test uses live credentials.
- [ ] 1318. Add a no-mock audit for fork code.
- [ ] 1319. Add a secret scan for fork fixtures.
- [ ] 1320. Document fork limits.

## V132 — Platform fanout wave 11 (1321–1330)

- [ ] 1321. Test fanout delivery per adapter.
- [ ] 1322. Test fanout failures isolate.
- [ ] 1323. Test fanout caps enforced.
- [ ] 1324. Test fanout audit logged.
- [ ] 1325. Snapshot fanout fixtures.
- [ ] 1326. Verify no fanout test needs a live backend.
- [ ] 1327. Verify no fanout test uses live credentials.
- [ ] 1328. Add a no-mock audit for fanout code.
- [ ] 1329. Add a secret scan for fanout fixtures.
- [ ] 1330. Document fanout limits.

## V133 — Adapter sandbox wave 11 (1331–1340)

- [ ] 1331. Test adapter sandbox denies network.
- [ ] 1332. Test sandbox denies parent reads.
- [ ] 1333. Test sandbox escapes logged typed.
- [ ] 1334. Test sandbox profile versioned.
- [ ] 1335. Snapshot sandbox fixtures.
- [ ] 1336. Verify no sandbox test weakens the host.
- [ ] 1337. Verify no sandbox test uses live credentials.
- [ ] 1338. Add a no-mock audit for sandbox code.
- [ ] 1339. Add a secret scan for sandbox fixtures.
- [ ] 1340. Document sandbox limits.

## V134 — Media sign wave 11 (1341–1350)

- [ ] 1341. Test media signatures verify.
- [ ] 1342. Test bad signatures reject typed.
- [ ] 1343. Test signature timestamps recorded.
- [ ] 1344. Test signature chain ordered.
- [ ] 1345. Snapshot media-sign fixtures.
- [ ] 1346. Verify no sign test uses real keys.
- [ ] 1347. Verify no sign test uses live credentials.
- [ ] 1348. Add a no-mock audit for media-sign code.
- [ ] 1349. Add a secret scan for media-sign fixtures.
- [ ] 1350. Document media-sign limits.

## V135 — Blocking lease wave 11 (1351–1360)

- [ ] 1351. Test lease acquisition bounded.
- [ ] 1352. Test lease expiry releases typed.
- [ ] 1353. Test lease renewal documented.
- [ ] 1354. Test lease audit logged.
- [ ] 1355. Snapshot lease fixtures.
- [ ] 1356. Verify no lease test deadlocks past bound.
- [ ] 1357. Verify no lease test uses live credentials.
- [ ] 1358. Add a no-mock audit for lease code.
- [ ] 1359. Add a secret scan for lease fixtures.
- [ ] 1360. Document lease limits.

## V136 — Metrics alert wave 11 (1361–1370)

- [ ] 1361. Test alert thresholds pinned.
- [ ] 1362. Test alert delivery redacted.
- [ ] 1363. Test alert flapping damped.
- [ ] 1364. Test alert audit logged.
- [ ] 1365. Snapshot alert fixtures.
- [ ] 1366. Verify no alert test needs a live backend.
- [ ] 1367. Verify no alert test uses live credentials.
- [ ] 1368. Add a no-mock audit for alert code.
- [ ] 1369. Add a secret scan for alert fixtures.
- [ ] 1370. Document alert limits.

## V137 — Hardening final wave 11 (1371–1380)

- [ ] 1371. Test TOCTOU re-checks final.
- [ ] 1372. Test canonicalization final.
- [ ] 1373. Test error paths final.
- [ ] 1374. Test audit survival final.
- [ ] 1375. Snapshot hardening-final fixtures.
- [ ] 1376. Verify no hardening test needs a live backend.
- [ ] 1377. Verify no hardening test uses live credentials.
- [ ] 1378. Add a no-mock audit for hardening-final code.
- [ ] 1379. Add a secret scan for hardening-final fixtures.
- [ ] 1380. Document hardening-final limits.

## V138 — Docs final wave 11 (1381–1390)

- [ ] 1381. Test docs complete for wave-11.
- [ ] 1382. Test docs examples validate.
- [ ] 1383. Test link audit wave-11.
- [ ] 1384. Test counts reconcile.
- [ ] 1385. Snapshot docs wave-11 fixtures.
- [ ] 1386. Verify no docs test needs network.
- [ ] 1387. Verify no docs test needs credentials.
- [ ] 1388. Add a no-mock audit for docs wave-11 code.
- [ ] 1389. Add a secret scan for docs wave-11 fixtures.
- [ ] 1390. Document docs wave-11 limits.

## V139 — Rollup wave 12 (1391–1400)

- [ ] 1391. Add a V130–V138 evidence rollup.
- [ ] 1392. Reconcile V130–V138 with earlier rollups.
- [ ] 1393. List every deferred executable check with its owner.
- [ ] 1394. Add a no-mock audit for wave-12 code.
- [ ] 1395. Add a secret scan for wave-12 fixtures.
- [ ] 1396. Verify no adapter claims support without a real caller.
- [ ] 1397. Verify no platform test uses live credentials.
- [ ] 1398. Add a changelog entry for wave-12 edges.
- [ ] 1399. Add a static review matrix for tasks 1301–1400.
- [ ] 1400. Publish the wave-12 rollup.

## V140 — Batch chain wave 12 (1401–1410)

- [ ] 1401. Test chained batches preserve order.
- [ ] 1402. Test chain failure aborts typed.
- [ ] 1403. Test chain budget enforced.
- [ ] 1404. Test chain audit logged.
- [ ] 1405. Snapshot chain fixtures.
- [ ] 1406. Verify no chain test needs a real caller.
- [ ] 1407. Verify no chain test uses live credentials.
- [ ] 1408. Add a no-mock audit for chain code.
- [ ] 1409. Add a secret scan for chain fixtures.
- [ ] 1410. Document chain limits.

## V141 — Trajectory index wave 12 (1411–1420)

- [ ] 1411. Test index rebuild deterministic.
- [ ] 1412. Test index corruption detected typed.
- [ ] 1413. Test index query bounded.
- [ ] 1414. Test index audit logged.
- [ ] 1415. Snapshot index fixtures.
- [ ] 1416. Verify no index test needs a real caller.
- [ ] 1417. Verify no index test uses live credentials.
- [ ] 1418. Add a no-mock audit for index code.
- [ ] 1419. Add a secret scan for index fixtures.
- [ ] 1420. Document index limits.

## V142 — Platform poll wave 12 (1421–1430)

- [ ] 1421. Test poll intervals bounded.
- [ ] 1422. Test poll backoff deterministic.
- [ ] 1423. Test poll errors typed.
- [ ] 1424. Test poll audit logged.
- [ ] 1425. Snapshot poll fixtures.
- [ ] 1426. Verify no poll test needs a live backend.
- [ ] 1427. Verify no poll test uses live credentials.
- [ ] 1428. Add a no-mock audit for poll code.
- [ ] 1429. Add a secret scan for poll fixtures.
- [ ] 1430. Document poll limits.

## V143 — Adapter version wave 12 (1431–1440)

- [ ] 1431. Test adapter versions pinned.
- [ ] 1432. Test version drift fails loudly.
- [ ] 1433. Test version matrix snapshot.
- [ ] 1434. Test version audit logged.
- [ ] 1435. Snapshot version fixtures.
- [ ] 1436. Verify no version test needs a live backend.
- [ ] 1437. Verify no version test uses live credentials.
- [ ] 1438. Add a no-mock audit for version code.
- [ ] 1439. Add a secret scan for version fixtures.
- [ ] 1440. Document version limits.

## V144 — Media purge wave 12 (1441–1450)

- [ ] 1441. Test media purge caps enforced.
- [ ] 1442. Test purge audit logged.
- [ ] 1443. Test purge restorable window documented.
- [ ] 1444. Test purge errors typed.
- [ ] 1445. Snapshot purge fixtures.
- [ ] 1446. Verify no purge test needs a live backend.
- [ ] 1447. Verify no purge test uses live credentials.
- [ ] 1448. Add a no-mock audit for purge code.
- [ ] 1449. Add a secret scan for purge fixtures.
- [ ] 1450. Document purge limits.

## V145 — Blocking drain wave 12 (1451–1460)

- [ ] 1451. Test drain completes within bound.
- [ ] 1452. Test drain errors typed.
- [ ] 1453. Test drain audit logged.
- [ ] 1454. Test drain cancel propagates.
- [ ] 1455. Snapshot drain fixtures.
- [ ] 1456. Verify no drain test deadlocks past bound.
- [ ] 1457. Verify no drain test uses live credentials.
- [ ] 1458. Add a no-mock audit for drain code.
- [ ] 1459. Add a secret scan for drain fixtures.
- [ ] 1460. Document drain limits.

## V146 — Metrics aggregate wave 12 (1461–1470)

- [ ] 1461. Test aggregation windows pinned.
- [ ] 1462. Test aggregate overflow saturates.
- [ ] 1463. Test aggregate export redacted.
- [ ] 1464. Test aggregate audit logged.
- [ ] 1465. Snapshot aggregate fixtures.
- [ ] 1466. Verify no aggregate test needs a live backend.
- [ ] 1467. Verify no aggregate test uses live credentials.
- [ ] 1468. Add a no-mock audit for aggregate code.
- [ ] 1469. Add a secret scan for aggregate fixtures.
- [ ] 1470. Document aggregate limits.

## V147 — Fuzz wave 12 (1471–1480)

- [ ] 1471. Test random adapters never panic.
- [ ] 1472. Test random payloads reject or parse typed.
- [ ] 1473. Test fuzzer corpus seeds checked in.
- [ ] 1474. Test fuzz time bounded.
- [ ] 1475. Snapshot fuzz wave-12 fixtures.
- [ ] 1476. Verify no fuzz test needs a live backend.
- [ ] 1477. Verify no fuzz test uses live credentials.
- [ ] 1478. Add a no-mock audit for fuzz wave-12 code.
- [ ] 1479. Add a secret scan for fuzz wave-12 fixtures.
- [ ] 1480. Document fuzz wave-12 limits.

## V148 — Perf wave 12 (1481–1490)

- [ ] 1481. Test cold-start within budget.
- [ ] 1482. Test memory ceiling worst-case.
- [ ] 1483. Test contention bounded.
- [ ] 1484. Test perf numbers carry machine+date.
- [ ] 1485. Snapshot perf wave-12 fixtures.
- [ ] 1486. Verify no perf test asserts wall-clock on CI.
- [ ] 1487. Verify no perf test uses live credentials.
- [ ] 1488. Add a no-mock audit for perf wave-12 code.
- [ ] 1489. Add a secret scan for perf wave-12 fixtures.
- [ ] 1490. Document perf wave-12 limits.

## V149 — Rollup wave 12B (1491–1500)

- [ ] 1491. Add a V140–V148 evidence rollup.
- [ ] 1492. Reconcile V140–V148 with the wave-12 rollup.
- [ ] 1493. List every deferred executable check with its owner.
- [ ] 1494. Add a no-mock audit for wave-12B code.
- [ ] 1495. Add a secret scan for wave-12B fixtures.
- [ ] 1496. Verify no adapter claims support without a real caller.
- [ ] 1497. Verify no platform test uses live credentials.
- [ ] 1498. Add a changelog entry for wave-12B edges.
- [ ] 1499. Add a static review matrix for tasks 1401–1500.
- [ ] 1500. Publish the wave-12B rollup.

## V150 — Cross wave 12 (1501–1510)

- [ ] 1501. Test batch+trajectory+platform compose.
- [ ] 1502. Test cross errors name the layer.
- [ ] 1503. Test cross snapshot stable.
- [ ] 1504. Test cross fuzz never panics.
- [ ] 1505. Snapshot cross fixtures.
- [ ] 1506. Verify no cross test needs a live backend.
- [ ] 1507. Verify no cross test uses live credentials.
- [ ] 1508. Add a no-mock audit for cross code.
- [ ] 1509. Add a secret scan for cross fixtures.
- [ ] 1510. Document cross limits.

## V151 — Docs wave 12 (1511–1520)

- [ ] 1511. Test error-code docs complete.
- [ ] 1512. Test docs examples validate.
- [ ] 1513. Test link audit wave-12.
- [ ] 1514. Test counts reconcile.
- [ ] 1515. Snapshot docs wave-12 fixtures.
- [ ] 1516. Verify no docs test needs network.
- [ ] 1517. Verify no docs test needs credentials.
- [ ] 1518. Add a no-mock audit for docs wave-12 code.
- [ ] 1519. Add a secret scan for docs wave-12 fixtures.
- [ ] 1520. Document docs wave-12 limits.

## V152 — Compat wave 12 (1521–1530)

- [ ] 1521. Test oracle parity recorded.
- [ ] 1522. Test divergences with reasons.
- [ ] 1523. Test version skew typed.
- [ ] 1524. Test platform notes per OS.
- [ ] 1525. Snapshot compat wave-12 fixtures.
- [ ] 1526. Verify no compat test needs live upstream.
- [ ] 1527. Verify no compat test needs credentials.
- [ ] 1528. Add a no-mock audit for compat wave-12 code.
- [ ] 1529. Add a secret scan for compat wave-12 fixtures.
- [ ] 1530. Document compat wave-12 limits.

## V153 — Hardening wave 12 (1531–1540)

- [ ] 1531. Test TOCTOU final.
- [ ] 1532. Test canonicalization final.
- [ ] 1533. Test error paths final.
- [ ] 1534. Test audit survival final.
- [ ] 1535. Snapshot hardening wave-12 fixtures.
- [ ] 1536. Verify no hardening test needs a live backend.
- [ ] 1537. Verify no hardening test uses live credentials.
- [ ] 1538. Add a no-mock audit for hardening wave-12 code.
- [ ] 1539. Add a secret scan for hardening wave-12 fixtures.
- [ ] 1540. Document hardening wave-12 limits.

## V154 — Rollup wave 12C (1541–1550)

- [ ] 1541. Add a V150–V153 evidence rollup.
- [ ] 1542. Reconcile V150–V153 with earlier rollups.
- [ ] 1543. List every deferred executable check with its owner.
- [ ] 1544. Add a no-mock audit for wave-12C code.
- [ ] 1545. Add a secret scan for wave-12C fixtures.
- [ ] 1546. Verify no adapter claims support without a real caller.
- [ ] 1547. Verify no platform test uses live credentials.
- [ ] 1548. Add a changelog entry for wave-12C edges.
- [ ] 1549. Add a static review matrix for tasks 1501–1550.
- [ ] 1550. Publish the wave-12C rollup.

## V155 — Batch deep wave 13 (1551–1560)

- [ ] 1551. Test deep DAG nesting bounded.
- [ ] 1552. Test deep trajectory chains bounded.
- [ ] 1553. Test deep fanout bounded.
- [ ] 1554. Test deep errors typed per level.
- [ ] 1555. Snapshot deep fixtures.
- [ ] 1556. Verify no deep test needs a live backend.
- [ ] 1557. Verify no deep test uses live credentials.
- [ ] 1558. Add a no-mock audit for deep code.
- [ ] 1559. Add a secret scan for deep fixtures.
- [ ] 1560. Document deep limits.

## V156 — Platform deep wave 13 (1561–1570)

- [ ] 1561. Test deep adapter chains bounded.
- [ ] 1562. Test deep webhook chains bounded.
- [ ] 1563. Test deep poll chains bounded.
- [ ] 1564. Test deep errors typed per level.
- [ ] 1565. Snapshot platform-deep fixtures.
- [ ] 1566. Verify no deep test needs a live backend.
- [ ] 1567. Verify no deep test uses live credentials.
- [ ] 1568. Add a no-mock audit for platform-deep code.
- [ ] 1569. Add a secret scan for platform-deep fixtures.
- [ ] 1570. Document platform-deep limits.

## V157 — Media deep wave 13 (1571–1580)

- [ ] 1571. Test deep media pipelines bounded.
- [ ] 1572. Test deep transcode chains bounded.
- [ ] 1573. Test deep cache chains bounded.
- [ ] 1574. Test deep errors typed per level.
- [ ] 1575. Snapshot media-deep fixtures.
- [ ] 1576. Verify no deep test needs a live backend.
- [ ] 1577. Verify no deep test uses live credentials.
- [ ] 1578. Add a no-mock audit for media-deep code.
- [ ] 1579. Add a secret scan for media-deep fixtures.
- [ ] 1580. Document media-deep limits.

## V158 — Metrics deep wave 13 (1581–1590)

- [ ] 1581. Test deep metric trees bounded.
- [ ] 1582. Test deep aggregation bounded.
- [ ] 1583. Test deep alert chains bounded.
- [ ] 1584. Test deep errors typed per level.
- [ ] 1585. Snapshot metrics-deep fixtures.
- [ ] 1586. Verify no deep test needs a live backend.
- [ ] 1587. Verify no deep test uses live credentials.
- [ ] 1588. Add a no-mock audit for metrics-deep code.
- [ ] 1589. Add a secret scan for metrics-deep fixtures.
- [ ] 1590. Document metrics-deep limits.

## V159 — Rollup wave 13A (1591–1600)

- [ ] 1591. Add a V155–V158 evidence rollup.
- [ ] 1592. Reconcile V155–V158 with earlier rollups.
- [ ] 1593. List every deferred executable check with its owner.
- [ ] 1594. Add a no-mock audit for wave-13A code.
- [ ] 1595. Add a secret scan for wave-13A fixtures.
- [ ] 1596. Verify no adapter claims support without a real caller.
- [ ] 1597. Verify no platform test uses live credentials.
- [ ] 1598. Add a changelog entry for wave-13A edges.
- [ ] 1599. Add a static review matrix for tasks 1551–1600.
- [ ] 1600. Publish the wave-13A rollup.

## V160 — Batch watch wave 13 (1601–1610)

- [ ] 1601. Test batch watch fires on completion.
- [ ] 1602. Test watch coalesces rapid completions.
- [ ] 1603. Test watch cancel stops events.
- [ ] 1604. Test watch audit logged.
- [ ] 1605. Snapshot watch fixtures.
- [ ] 1606. Verify no watch test exceeds its bound.
- [ ] 1607. Verify no watch test uses live credentials.
- [ ] 1608. Add a no-mock audit for watch code.
- [ ] 1609. Add a secret scan for watch fixtures.
- [ ] 1610. Document watch limits.

## V161 — Trajectory lock wave 13 (1611–1620)

- [ ] 1611. Test trajectory locks bounded.
- [ ] 1612. Test lock ordering avoids deadlock.
- [ ] 1613. Test lock release on error.
- [ ] 1614. Test lock audit logged.
- [ ] 1615. Snapshot lock fixtures.
- [ ] 1616. Verify no lock test deadlocks past bound.
- [ ] 1617. Verify no lock test uses live credentials.
- [ ] 1618. Add a no-mock audit for lock code.
- [ ] 1619. Add a secret scan for lock fixtures.
- [ ] 1620. Document lock limits.

## V162 — Platform route wave 13 (1621–1630)

- [ ] 1621. Test message routing deterministic.
- [ ] 1622. Test route changes versioned.
- [ ] 1623. Test route errors typed.
- [ ] 1624. Test route audit logged.
- [ ] 1625. Snapshot route fixtures.
- [ ] 1626. Verify no route test needs a live backend.
- [ ] 1627. Verify no route test uses live credentials.
- [ ] 1628. Add a no-mock audit for route code.
- [ ] 1629. Add a secret scan for route fixtures.
- [ ] 1630. Document route limits.

## V163 — Adapter fallback wave 13 (1631–1640)

- [ ] 1631. Test fallback adapters pinned.
- [ ] 1632. Test fallback triggers documented.
- [ ] 1633. Test fallback audit logged.
- [ ] 1634. Test fallback never loops.
- [ ] 1635. Snapshot fallback fixtures.
- [ ] 1636. Verify no fallback test needs a live backend.
- [ ] 1637. Verify no fallback test uses live credentials.
- [ ] 1638. Add a no-mock audit for fallback code.
- [ ] 1639. Add a secret scan for fallback fixtures.
- [ ] 1640. Document fallback limits.

## V164 — Media stream wave 13 (1641–1650)

- [ ] 1641. Test media streaming chunks ordered.
- [ ] 1642. Test stream cancel stops promptly.
- [ ] 1643. Test stream errors typed mid-way.
- [ ] 1644. Test empty stream completes.
- [ ] 1645. Snapshot stream fixtures.
- [ ] 1646. Verify no stream test needs a live backend.
- [ ] 1647. Verify no stream test uses live credentials.
- [ ] 1648. Add a no-mock audit for stream code.
- [ ] 1649. Add a secret scan for stream fixtures.
- [ ] 1650. Document stream limits.

## V165 — Blocking priority wave 13 (1651–1660)

- [ ] 1651. Test priority wake ordering.
- [ ] 1652. Test priority inversion impossible.
- [ ] 1653. Test priority audit logged.
- [ ] 1654. Test priority caps enforced.
- [ ] 1655. Snapshot priority fixtures.
- [ ] 1656. Verify no priority test deadlocks past bound.
- [ ] 1657. Verify no priority test uses live credentials.
- [ ] 1658. Add a no-mock audit for priority code.
- [ ] 1659. Add a secret scan for priority fixtures.
- [ ] 1660. Document priority limits.

## V166 — Metrics cardinal wave 13 (1661–1670)

- [ ] 1661. Test label cardinality capped.
- [ ] 1662. Test overflow drops oldest with a note.
- [ ] 1663. Test cardinal audit logged.
- [ ] 1664. Test cardinal reset documented.
- [ ] 1665. Snapshot cardinal fixtures.
- [ ] 1666. Verify no cardinal test needs a live backend.
- [ ] 1667. Verify no cardinal test uses live credentials.
- [ ] 1668. Add a no-mock audit for cardinal code.
- [ ] 1669. Add a secret scan for cardinal fixtures.
- [ ] 1670. Document cardinal limits.

## V167 — Perf isolate wave 13 (1671–1680)

- [ ] 1671. Test tenant perf isolation.
- [ ] 1672. Test noisy-neighbor caps.
- [ ] 1673. Test isolation metrics recorded.
- [ ] 1674. Test isolation audit logged.
- [ ] 1675. Snapshot isolate-perf fixtures.
- [ ] 1676. Verify no perf test asserts wall-clock on CI.
- [ ] 1677. Verify no perf test uses live credentials.
- [ ] 1678. Add a no-mock audit for isolate-perf code.
- [ ] 1679. Add a secret scan for isolate-perf fixtures.
- [ ] 1680. Document isolate-perf limits.

## V168 — Docs deep wave 13 (1681–1690)

- [ ] 1681. Test docs for every wave-13 box.
- [ ] 1682. Test docs examples validate.
- [ ] 1683. Test link audit wave-13.
- [ ] 1684. Test counts reconcile.
- [ ] 1685. Snapshot docs wave-13 fixtures.
- [ ] 1686. Verify no docs test needs network.
- [ ] 1687. Verify no docs test needs credentials.
- [ ] 1688. Add a no-mock audit for docs wave-13 code.
- [ ] 1689. Add a secret scan for docs wave-13 fixtures.
- [ ] 1690. Document docs wave-13 limits.

## V169 — Rollup wave 13B (1691–1700)

- [ ] 1691. Add a V160–V168 evidence rollup.
- [ ] 1692. Reconcile V160–V168 with the wave-13A rollup.
- [ ] 1693. List every deferred executable check with its owner.
- [ ] 1694. Add a no-mock audit for wave-13B code.
- [ ] 1695. Add a secret scan for wave-13B fixtures.
- [ ] 1696. Verify no adapter claims support without a real caller.
- [ ] 1697. Verify no platform test uses live credentials.
- [ ] 1698. Add a changelog entry for wave-13B edges.
- [ ] 1699. Add a static review matrix for tasks 1601–1700.
- [ ] 1700. Publish the wave-13B rollup.

## V170 — Batch final wave 14 (1701–1710)

- [ ] 1701. Final batch error catalog.
- [ ] 1702. Final batch docs.
- [ ] 1703. Final batch snapshot.
- [ ] 1704. Final batch fuzz.
- [ ] 1705. Snapshot final batch fixtures.
- [ ] 1706. Verify no final test needs a real caller.
- [ ] 1707. Verify no final test uses live credentials.
- [ ] 1708. Add a no-mock audit for final batch code.
- [ ] 1709. Add a secret scan for final batch fixtures.
- [ ] 1710. Document final batch limits.

## V171 — Trajectory final wave 14 (1711–1720)

- [ ] 1711. Final trajectory error catalog.
- [ ] 1712. Final trajectory docs.
- [ ] 1713. Final trajectory snapshot.
- [ ] 1714. Final trajectory fuzz.
- [ ] 1715. Snapshot final trajectory fixtures.
- [ ] 1716. Verify no final test needs a real caller.
- [ ] 1717. Verify no final test uses live credentials.
- [ ] 1718. Add a no-mock audit for final trajectory code.
- [ ] 1719. Add a secret scan for final trajectory fixtures.
- [ ] 1720. Document final trajectory limits.

## V172 — Platform final wave 14 (1721–1730)

- [ ] 1721. Final platform error catalog.
- [ ] 1722. Final platform docs.
- [ ] 1723. Final platform snapshot.
- [ ] 1724. Final platform gaps explicit.
- [ ] 1725. Snapshot final platform fixtures.
- [ ] 1726. Verify no final test needs a live backend.
- [ ] 1727. Verify no final test uses live credentials.
- [ ] 1728. Add a no-mock audit for final platform code.
- [ ] 1729. Add a secret scan for final platform fixtures.
- [ ] 1730. Document final platform limits.

## V173 — Adapter final wave 14 (1731–1740)

- [ ] 1731. Final adapter error catalog.
- [ ] 1732. Final adapter docs.
- [ ] 1733. Final adapter snapshot.
- [ ] 1734. Final unbuilt list with owners.
- [ ] 1735. Snapshot final adapter fixtures.
- [ ] 1736. Verify no final test needs a live backend.
- [ ] 1737. Verify no final test uses live credentials.
- [ ] 1738. Add a no-mock audit for final adapter code.
- [ ] 1739. Add a secret scan for final adapter fixtures.
- [ ] 1740. Document final adapter limits.

## V174 — Media final wave 14 (1741–1750)

- [ ] 1741. Final media error catalog.
- [ ] 1742. Final media docs.
- [ ] 1743. Final media snapshot.
- [ ] 1744. Final media policy matrix.
- [ ] 1745. Snapshot final media fixtures.
- [ ] 1746. Verify no final test needs a live backend.
- [ ] 1747. Verify no final test uses live credentials.
- [ ] 1748. Add a no-mock audit for final media code.
- [ ] 1749. Add a secret scan for final media fixtures.
- [ ] 1750. Document final media limits.

## V175 — Metrics final wave 14 (1751–1760)

- [ ] 1751. Final metrics error catalog.
- [ ] 1752. Final metrics docs.
- [ ] 1753. Final metrics snapshot.
- [ ] 1754. Final metrics matrix.
- [ ] 1755. Snapshot final metrics fixtures.
- [ ] 1756. Verify no final test needs a live backend.
- [ ] 1757. Verify no final test uses live credentials.
- [ ] 1758. Add a no-mock audit for final metrics code.
- [ ] 1759. Add a secret scan for final metrics fixtures.
- [ ] 1760. Document final metrics limits.

## V176 — Blocking final wave 14 (1761–1770)

- [ ] 1761. Final blocking error catalog.
- [ ] 1762. Final blocking docs.
- [ ] 1763. Final blocking snapshot.
- [ ] 1764. Final blocking bounds matrix.
- [ ] 1765. Snapshot final blocking fixtures.
- [ ] 1766. Verify no final test deadlocks past bound.
- [ ] 1767. Verify no final test uses live credentials.
- [ ] 1768. Add a no-mock audit for final blocking code.
- [ ] 1769. Add a secret scan for final blocking fixtures.
- [ ] 1770. Document final blocking limits.

## V177 — Perf final wave 14 (1771–1780)

- [ ] 1771. Final perf error catalog.
- [ ] 1772. Final perf docs.
- [ ] 1773. Final perf snapshot.
- [ ] 1774. Final perf budget matrix.
- [ ] 1775. Snapshot final perf fixtures.
- [ ] 1776. Verify no perf test asserts wall-clock on CI.
- [ ] 1777. Verify no perf test uses live credentials.
- [ ] 1778. Add a no-mock audit for final perf code.
- [ ] 1779. Add a secret scan for final perf fixtures.
- [ ] 1780. Document final perf limits.

## V178 — Fuzz final wave 14 (1781–1790)

- [ ] 1781. Final fuzz corpus coverage.
- [ ] 1782. Final fuzz regression pins.
- [ ] 1783. Final fuzz bound matrix.
- [ ] 1784. Final fuzz maintenance notes.
- [ ] 1785. Snapshot final fuzz fixtures.
- [ ] 1786. Verify no fuzz test needs a live backend.
- [ ] 1787. Verify no fuzz test uses live credentials.
- [ ] 1788. Add a no-mock audit for final fuzz code.
- [ ] 1789. Add a secret scan for final fuzz fixtures.
- [ ] 1790. Document final fuzz limits.

## V179 — Rollup wave 14 (1791–1800)

- [ ] 1791. Add a V170–V178 evidence rollup.
- [ ] 1792. Reconcile V170–V178 with earlier rollups.
- [ ] 1793. List every deferred executable check with its owner.
- [ ] 1794. Add a no-mock audit for wave-14 code.
- [ ] 1795. Add a secret scan for wave-14 fixtures.
- [ ] 1796. Verify no adapter claims support without a real caller.
- [ ] 1797. Verify no platform test uses live credentials.
- [ ] 1798. Add a changelog entry for wave-14 edges.
- [ ] 1799. Add a static review matrix for tasks 1701–1800.
- [ ] 1800. Publish the wave-14 rollup.

## V180 — Cross final wave 14 (1801–1810)

- [ ] 1801. Test batch+trajectory+platform+media compose.
- [ ] 1802. Test cross errors name the layer.
- [ ] 1803. Test cross snapshot stable.
- [ ] 1804. Test cross fuzz never panics.
- [ ] 1805. Snapshot cross-final fixtures.
- [ ] 1806. Verify no cross test needs a live backend.
- [ ] 1807. Verify no cross test uses live credentials.
- [ ] 1808. Add a no-mock audit for cross-final code.
- [ ] 1809. Add a secret scan for cross-final fixtures.
- [ ] 1810. Document cross-final limits.

## V181 — Docs final wave 14 (1811–1820)

- [ ] 1811. Final error-code docs complete.
- [ ] 1812. Final docs examples validate.
- [ ] 1813. Final link audit.
- [ ] 1814. Final counts reconcile.
- [ ] 1815. Snapshot docs-final fixtures.
- [ ] 1816. Verify no docs test needs network.
- [ ] 1817. Verify no docs test needs credentials.
- [ ] 1818. Add a no-mock audit for docs-final code.
- [ ] 1819. Add a secret scan for docs-final fixtures.
- [ ] 1820. Document docs-final limits.

## V182 — Compat final wave 14 (1821–1830)

- [ ] 1821. Final oracle parity recorded.
- [ ] 1822. Final divergences with reasons.
- [ ] 1823. Final version skew typed.
- [ ] 1824. Final platform notes per OS.
- [ ] 1825. Snapshot compat-final fixtures.
- [ ] 1826. Verify no compat test needs live upstream.
- [ ] 1827. Verify no compat test needs credentials.
- [ ] 1828. Add a no-mock audit for compat-final code.
- [ ] 1829. Add a secret scan for compat-final fixtures.
- [ ] 1830. Document compat-final limits.

## V183 — Hardening final wave 14 (1831–1840)

- [ ] 1831. Final TOCTOU audit.
- [ ] 1832. Final canonicalization audit.
- [ ] 1833. Final error-path audit.
- [ ] 1834. Final audit-survival audit.
- [ ] 1835. Snapshot hardening-final fixtures.
- [ ] 1836. Verify no hardening test needs a live backend.
- [ ] 1837. Verify no hardening test uses live credentials.
- [ ] 1838. Add a no-mock audit for hardening-final code.
- [ ] 1839. Add a secret scan for hardening-final fixtures.
- [ ] 1840. Document hardening-final limits.

## V184 — Rollup wave 14B (1841–1850)

- [ ] 1841. Add a V180–V183 evidence rollup.
- [ ] 1842. Reconcile V180–V183 with the wave-14 rollup.
- [ ] 1843. List every deferred executable check with its owner.
- [ ] 1844. Add a no-mock audit for wave-14B code.
- [ ] 1845. Add a secret scan for wave-14B fixtures.
- [ ] 1846. Verify no adapter claims support without a real caller.
- [ ] 1847. Verify no platform test uses live credentials.
- [ ] 1848. Add a changelog entry for wave-14B edges.
- [ ] 1849. Add a static review matrix for tasks 1801–1850.
- [ ] 1850. Publish the wave-14B rollup.

## V185 — Evidence master wave 15 (1851–1860)

- [ ] 1851. Master evidence index all V boxes.
- [ ] 1852. Master deferred-check list with owners.
- [ ] 1853. Master fixture inventory with SHAs.
- [ ] 1854. Master changelog coverage audit.
- [ ] 1855. Snapshot evidence master.
- [ ] 1856. Verify every entry cited.
- [ ] 1857. Verify no entry needs credentials.
- [ ] 1858. Add a no-mock audit for evidence-master paths.
- [ ] 1859. Add a secret scan for evidence-master fixtures.
- [ ] 1860. Publish the evidence master.

## V186 — Matrix master wave 15 (1861–1870)

- [ ] 1861. Master feature matrix all adapters.
- [ ] 1862. Master gap list with owners.
- [ ] 1863. Master error catalog.
- [ ] 1864. Master cap catalog.
- [ ] 1865. Snapshot matrix master.
- [ ] 1866. Verify no matrix claims an unbuilt adapter.
- [ ] 1867. Verify no matrix test uses live credentials.
- [ ] 1868. Add a no-mock audit for matrix-master tooling.
- [ ] 1869. Add a secret scan for matrix-master fixtures.
- [ ] 1870. Publish the matrix master.

## V187 — Audit master wave 15 (1871–1880)

- [ ] 1871. Master redaction matrix all waves.
- [ ] 1872. Master no-mock coverage.
- [ ] 1873. Master secret-scan coverage.
- [ ] 1874. Master findings disposition.
- [ ] 1875. Snapshot audit master.
- [ ] 1876. Verify no audit modifies frozen files.
- [ ] 1877. Verify findings recorded with severity.
- [ ] 1878. Add a no-mock audit for audit-master tooling.
- [ ] 1879. Add a secret scan for audit-master outputs.
- [ ] 1880. Publish the audit master.

## V188 — Rollup master wave 15 (1881–1890)

- [ ] 1881. Master rollup of all V rollups.
- [ ] 1882. Reconcile all wave rollups.
- [ ] 1883. Final deferred list with owners.
- [ ] 1884. Final no-mock audit for the lane.
- [ ] 1885. Final secret scan for the lane.
- [ ] 1886. Verify no adapter claims support without a real caller.
- [ ] 1887. Verify no platform test uses live credentials.
- [ ] 1888. Add a changelog entry for the master rollup.
- [ ] 1889. Add a static review matrix for tasks 1851–1890.
- [ ] 1890. Publish the rollup master.

## V189 — Lane evidence final (1891–1900)

- [ ] 1891. Final evidence index all V boxes.
- [ ] 1892. Final deferred-check master with owners.
- [ ] 1893. Final fixture master inventory.
- [ ] 1894. Final changelog coverage audit.
- [ ] 1895. Snapshot lane-final index.
- [ ] 1896. Verify every index entry cited.
- [ ] 1897. Verify no index entry needs credentials.
- [ ] 1898. Add a no-mock audit for lane-final paths.
- [ ] 1899. Add a secret scan for lane-final fixtures.
- [ ] 1900. Publish the lane-final index.

## V190 — Lane matrix final (1901–1910)

- [ ] 1901. Final feature matrix all adapters.
- [ ] 1902. Final gap list with owners.
- [ ] 1903. Final error catalog.
- [ ] 1904. Final cap catalog.
- [ ] 1905. Snapshot lane-final matrices.
- [ ] 1906. Verify no matrix claims an unbuilt adapter.
- [ ] 1907. Verify no matrix test uses live credentials.
- [ ] 1908. Add a no-mock audit for lane-final tooling.
- [ ] 1909. Add a secret scan for lane-final fixtures.
- [ ] 1910. Publish the lane-final matrices.

## V191 — Lane audit final (1911–1920)

- [ ] 1911. Final redaction matrix all waves.
- [ ] 1912. Final no-mock coverage.
- [ ] 1913. Final secret-scan coverage.
- [ ] 1914. Final findings disposition.
- [ ] 1915. Snapshot lane-final audit.
- [ ] 1916. Verify no audit modifies frozen files.
- [ ] 1917. Verify findings recorded with severity.
- [ ] 1918. Add a no-mock audit for lane-final tooling.
- [ ] 1919. Add a secret scan for lane-final outputs.
- [ ] 1920. Publish the lane-final audit.

## V192 — Lane notes final (1921–1930)

- [ ] 1921. Final compat notes all waves.
- [ ] 1922. Final deviation closure status.
- [ ] 1923. Final migration path index.
- [ ] 1924. Final adapter rule index.
- [ ] 1925. Snapshot lane-final notes.
- [ ] 1926. Verify notes match frozen contracts.
- [ ] 1927. Verify no note claims unmerged work.
- [ ] 1928. Add a no-mock audit for lane-final tooling.
- [ ] 1929. Add a secret scan for lane-final fixtures.
- [ ] 1930. Publish the lane-final notes.

## V193 — Lane oracle final (1931–1940)

- [ ] 1931. Final oracle command reference.
- [ ] 1932. Final per-module evidence index.
- [ ] 1933. Final rerun instructions.
- [ ] 1934. Final troubleshooting index.
- [ ] 1935. Snapshot lane-final oracle.
- [ ] 1936. Verify no oracle doc needs network.
- [ ] 1937. Verify no oracle doc needs credentials.
- [ ] 1938. Add a no-mock audit for lane-final docs.
- [ ] 1939. Add a secret scan for lane-final fixtures.
- [ ] 1940. Publish the lane-final oracle.

## V194 — Lane rollup final (1941–1950)

- [ ] 1941. Final rollup of all V rollups.
- [ ] 1942. Reconcile all wave rollups.
- [ ] 1943. Final deferred list with owners.
- [ ] 1944. Final no-mock audit for the lane.
- [ ] 1945. Final secret scan for the lane.
- [ ] 1946. Verify no adapter claims support without a real caller.
- [ ] 1947. Verify no platform test uses live credentials.
- [ ] 1948. Add a changelog entry for the final rollup.
- [ ] 1949. Add a static review matrix for tasks 1941–1950.
- [ ] 1950. Publish the lane-final rollup.

## V195 — Lane evidence deep (1951–1960)

- [ ] 1951. Evidence for every merged batch PR.
- [ ] 1952. Evidence for every merged platform PR.
- [ ] 1953. Evidence for every merged media PR.
- [ ] 1954. Evidence for every merged metrics PR.
- [ ] 1955. Snapshot evidence-deep index.
- [ ] 1956. Verify every entry cited.
- [ ] 1957. Verify no entry needs credentials.
- [ ] 1958. Add a no-mock audit for evidence-deep paths.
- [ ] 1959. Add a secret scan for evidence-deep fixtures.
- [ ] 1960. Publish the evidence-deep index.

## V196 — Lane gaps deep (1961–1970)

- [ ] 1961. Age every known gap in days.
- [ ] 1962. Owner for every gap.
- [ ] 1963. Closure criteria per gap.
- [ ] 1964. Stale-gap escalation list.
- [ ] 1965. Snapshot gap-deep ledger.
- [ ] 1966. Verify no gap claimed closed without cite.
- [ ] 1967. Verify no gap needs credentials.
- [ ] 1968. Add a no-mock audit for gap-deep tooling.
- [ ] 1969. Add a secret scan for gap-deep outputs.
- [ ] 1970. Publish the gap-deep ledger.

## V197 — Lane fixtures deep (1971–1980)

- [ ] 1971. Per-fixture consumer list.
- [ ] 1972. Per-fixture freshness date.
- [ ] 1973. Per-fixture SHA ledger.
- [ ] 1974. Orphan-fixture verdicts.
- [ ] 1975. Snapshot fixture-deep ledger.
- [ ] 1976. Verify no step modifies frozen fixtures.
- [ ] 1977. Verify no step needs credentials.
- [ ] 1978. Add a no-mock audit for fixture-deep tooling.
- [ ] 1979. Add a secret scan for fixture-deep outputs.
- [ ] 1980. Publish the fixture-deep ledger.

## V198 — Wave-12 pre-final (1981–1990)

- [ ] 1981. Pre-final evidence sweep all V boxes.
- [ ] 1982. Pre-final deferred sweep with owners.
- [ ] 1983. Pre-final fixture sweep with SHAs.
- [ ] 1984. Pre-final changelog sweep.
- [ ] 1985. Snapshot pre-final index.
- [ ] 1986. Verify every entry cited.
- [ ] 1987. Verify no entry needs credentials.
- [ ] 1988. Add a no-mock audit for pre-final paths.
- [ ] 1989. Add a secret scan for pre-final fixtures.
- [ ] 1990. Publish the pre-final index.

## V199 — Wave-12 completion (1991–2000)

- [ ] 1991. Add a final V70–V198 evidence rollup.
- [ ] 1992. Reconcile all V rollups 1–2000 (wave scope).
- [ ] 1993. List every deferred executable check with its owner.
- [ ] 1994. Add a no-mock audit for the full lane.
- [ ] 1995. Add a secret scan for the full lane.
- [ ] 1996. Verify no adapter claims support without a real caller.
- [ ] 1997. Verify no platform test uses live credentials.
- [ ] 1998. Add a changelog entry for the 2000-box wave.
- [ ] 1999. Add a static review matrix for tasks 1–2000.
- [ ] 2000. Publish the wave completion report for batch and platforms.

## V200 — Batch bounds wave 13 (2001–2010)

- [ ] 2001. Test batch runner with zero jobs completes immediately.
- [ ] 2002. Test batch runner with one failing job reports typed.
- [ ] 2003. Test batch parallelism cap enforced with count.
- [ ] 2004. Test batch job timeout aborts with typed error.
- [ ] 2005. Test batch cancellation stops queued jobs.
- [ ] 2006. Test batch results preserve submission order.
- [ ] 2007. Test batch with 10k jobs paged, capped.
- [ ] 2008. Test batch retry-once semantics pinned.
- [ ] 2009. Snapshot the batch-bounds-13 decision table.
- [ ] 2010. Add a static review matrix for tasks 2001–2010.

## V201 — Batch redaction wave 13 (2011–2020)

- [ ] 2011. Test batch job args redact secret fields.
- [ ] 2012. Test batch results redact secret outputs.
- [ ] 2013. Test batch logs redact token-shaped values.
- [ ] 2014. Test batch export redacts credentials.
- [ ] 2015. Audit batch fixtures for secret leakage.
- [ ] 2016. Verify scanner covers batch fixture dirs.
- [ ] 2017. Verify no bearer tokens in batch fixtures.
- [ ] 2018. Verify `.env` content absent from batch tests.
- [ ] 2019. Snapshot the batch-redaction-13 checklist.
- [ ] 2020. Add a static review matrix for tasks 2011–2020.

## V202 — Trajectory helpers wave 13 (2021–2030)

- [ ] 2021. Test trajectory record shape pinned.
- [ ] 2022. Test trajectory step redaction applied.
- [ ] 2023. Test trajectory export with cap.
- [ ] 2024. Test trajectory import validates schema version.
- [ ] 2025. Test trajectory with tool calls paired.
- [ ] 2026. Test trajectory truncation keeps head+tail, noted.
- [ ] 2027. Test trajectory with 10k steps capped typed.
- [ ] 2028. Test trajectory ids unique per run.
- [ ] 2029. Snapshot the trajectory-13 decision table.
- [ ] 2030. Add a static review matrix for tasks 2021–2030.

## V203 — Platform contracts wave 13 (2031–2040)

- [ ] 2031. Pin platform adapter trait shape (no behavior claim).
- [ ] 2032. Pin platform message shape (schema only).
- [ ] 2033. Pin platform receipt shape (schema only).
- [ ] 2034. Verify no adapter claims support without a real caller.
- [ ] 2035. Verify no platform test uses live credentials.
- [ ] 2036. Document the gateway-freeze precondition for messaging.
- [ ] 2037. Verify adapter tests use fixture transports.
- [ ] 2038. Verify platform errors carry typed variants.
- [ ] 2039. Snapshot the platform-contract-13 decision table.
- [ ] 2040. Add a static review matrix for tasks 2031–2040.

## V204 — Batch edges wave 13 (2041–2050)

- [ ] 2041. Test batch with duplicate job ids rejected typed.
- [ ] 2042. Test batch with priority ordering stable.
- [ ] 2043. Test batch with dependency chain topologically run.
- [ ] 2044. Test batch cycle rejected typed.
- [ ] 2045. Test batch with 5-level fan-out capped.
- [ ] 2046. Test batch progress events bounded.
- [ ] 2047. Test batch with flaky job retries once, recorded.
- [ ] 2048. Test batch with poison job isolates failure.
- [ ] 2049. Snapshot the batch-edges-13 decision table.
- [ ] 2050. Add a static review matrix for tasks 2041–2050.

## V205 — No-mock audit wave 13 (2051–2060)

- [ ] 2051. Audit batch tests for fake-success patterns.
- [ ] 2052. Audit trajectory tests for real pairing.
- [ ] 2053. Audit platform tests for fixture-only transports.
- [ ] 2054. Verify test doubles live in `tests/` only.
- [ ] 2055. Verify no test asserts on unread strings.
- [ ] 2056. Verify no live network touched.
- [ ] 2057. Verify no live credentials in any test.
- [ ] 2058. Verify timeout tests use short real timeouts.
- [ ] 2059. Snapshot the no-mock-13 checklist.
- [ ] 2060. Add a static review matrix for tasks 2051–2060.

## V206 — Batch bounds wave 14 (2061–2070)

- [ ] 2061. Test batch with 50k jobs capped typed.
- [ ] 2062. Test batch memory cap enforced with marker.
- [ ] 2063. Test batch with slow jobs progress-reported.
- [ ] 2064. Test batch deadline aborts with partial results.
- [ ] 2065. Test batch with 1k parallel workers capped.
- [ ] 2066. Test batch result-size cap enforced.
- [ ] 2067. Test batch with giant single job capped typed.
- [ ] 2068. Test batch checkpoint/resume note (no daemon claim).
- [ ] 2069. Snapshot the batch-bounds-14 decision table.
- [ ] 2070. Add a static review matrix for tasks 2061–2070.

## V207 — Trajectory wave 14 (2071–2080)

- [ ] 2071. Test trajectory with interleaved sessions isolated.
- [ ] 2072. Test trajectory compaction preserves audit fields.
- [ ] 2073. Test trajectory with redacted steps re-exportable.
- [ ] 2074. Test trajectory diff between runs reported.
- [ ] 2075. Test trajectory with 100k steps capped typed.
- [ ] 2076. Test trajectory storage backend temp-only.
- [ ] 2077. Test trajectory with corrupt entry rejected typed.
- [ ] 2078. Test trajectory version migration noted.
- [ ] 2079. Snapshot the trajectory-14 decision table.
- [ ] 2080. Add a static review matrix for tasks 2071–2080.

## V208 — Platform wave 14 (2081–2090)

- [ ] 2081. Pin second platform adapter trait (schema only).
- [ ] 2082. Pin platform rate-limit shape (schema only).
- [ ] 2083. Pin platform webhook shape (schema only).
- [ ] 2084. Verify messaging stays blocked until gateway frozen.
- [ ] 2085. Verify no live test for platform sends.
- [ ] 2086. Document per-platform credential env names (no values).
- [ ] 2087. Verify platform fixtures carry no secrets.
- [ ] 2088. Verify platform errors typed across adapters.
- [ ] 2089. Snapshot the platform-14 decision table.
- [ ] 2090. Add a static review matrix for tasks 2081–2090.

## V209 — Batch redaction wave 14 (2091–2100)

- [ ] 2091. Re-audit batch-14 fixtures for leakage.
- [ ] 2092. Re-audit trajectory-14 fixtures for leakage.
- [ ] 2093. Re-audit platform-14 fixtures for leakage.
- [ ] 2094. Verify scanner patterns cover trajectory outputs.
- [ ] 2095. Verify no session tokens in batch exports.
- [ ] 2096. Verify no API keys in platform fixtures.
- [ ] 2097. Verify log redaction on retried jobs.
- [ ] 2098. Verify export redaction on 10k-job batches.
- [ ] 2099. Snapshot the batch-redaction-14 checklist.
- [ ] 2100. Add a static review matrix for tasks 2091–2100.

## V210 — Rollup wave 13–14 (2101–2110)

- [ ] 2101. Roll up V200–V205 evidence into one index.
- [ ] 2102. Roll up V206–V209 evidence into one index.
- [ ] 2103. Reconcile V200–V209 with V70–V199.
- [ ] 2104. List deferred executable checks with owners.
- [ ] 2105. Verify no box counted without test or blocker.
- [ ] 2106. Verify rollup cites merge commits for merged PRs.
- [ ] 2107. Verify open PRs cited as open, not merged.
- [ ] 2108. Date-stamp the rollup with the main commit.
- [ ] 2109. Snapshot the V210 rollup index.
- [ ] 2110. Add a static review matrix for tasks 2101–2110.

## V211 — Batch bounds wave 15 (2111–2120)

- [ ] 2111. Test batch with 100k jobs capped typed.
- [ ] 2112. Test batch fair-share scheduling noted.
- [ ] 2113. Test batch with starving job detected, reported.
- [ ] 2114. Test batch preempt policy documented (no claim).
- [ ] 2115. Test batch with 10k parallel capped.
- [ ] 2116. Test batch aggregate result cap enforced.
- [ ] 2117. Test batch with nested batches capped at depth 3.
- [ ] 2118. Test batch nesting cycle rejected typed.
- [ ] 2119. Snapshot the batch-bounds-15 decision table.
- [ ] 2120. Add a static review matrix for tasks 2111–2120.

## V212 — Trajectory wave 15 (2121–2130)

- [ ] 2121. Test trajectory streaming export bounded.
- [ ] 2122. Test trajectory with 1M steps capped typed.
- [ ] 2123. Test trajectory index by tool name.
- [ ] 2124. Test trajectory index by session with cap.
- [ ] 2125. Test trajectory garbage-collect policy noted.
- [ ] 2126. Test trajectory encryption note (no claim).
- [ ] 2127. Re-audit trajectory-15 fixtures for leakage.
- [ ] 2128. Verify temp-only storage for trajectory data.
- [ ] 2129. Snapshot the trajectory-15 decision table.
- [ ] 2130. Add a static review matrix for tasks 2121–2130.

## V213 — Platform wave 15 (2131–2140)

- [ ] 2131. Pin third platform adapter trait (schema only).
- [ ] 2132. Pin platform media-attachment shape (schema only).
- [ ] 2133. Pin platform reaction shape (schema only).
- [ ] 2134. Verify live-send tests blocked with owner.
- [ ] 2135. Verify fixture-only transports for all adapters.
- [ ] 2136. Document adapter readiness vs gateway freeze.
- [ ] 2137. Re-audit platform-15 fixtures for leakage.
- [ ] 2138. Verify no credentials in adapter tests.
- [ ] 2139. Snapshot the platform-15 decision table.
- [ ] 2140. Add a static review matrix for tasks 2131–2140.

## V214 — Edges + audits wave 15 (2141–2150)

- [ ] 2141. Test batch/trajectory linkage by run id.
- [ ] 2142. Test platform/trajectory linkage redacted.
- [ ] 2143. Full redaction audit for V211–V213.
- [ ] 2144. Full no-mock audit for V211–V213.
- [ ] 2145. Verify scanner covers new fixture dirs.
- [ ] 2146. Verify taxonomy matches batch code on main.
- [ ] 2147. Verify no live backend claimed.
- [ ] 2148. Verify decision tables 13–15 consistent.
- [ ] 2149. Snapshot the V214 checklist.
- [ ] 2150. Add a static review matrix for tasks 2141–2150.

## V215 — Batch bounds wave 16 (2151–2160)

- [ ] 2151. Test batch with 1M jobs capped typed.
- [ ] 2152. Test batch disk-spill note (no behavior claim).
- [ ] 2153. Test batch with 100k parallel capped typed.
- [ ] 2154. Test batch shard policy documented.
- [ ] 2155. Test batch with heterogeneous timeouts honored.
- [ ] 2156. Test batch straggler-mitigation note (no claim).
- [ ] 2157. Test batch with 1GB aggregate capped typed.
- [ ] 2158. Test batch idempotency-key shape pinned.
- [ ] 2159. Snapshot the batch-bounds-16 decision table.
- [ ] 2160. Add a static review matrix for tasks 2151–2160.

## V216 — Trajectory/platform wave 16 (2161–2170)

- [ ] 2161. Test trajectory with 10M steps capped typed.
- [ ] 2162. Test trajectory segment pruning documented.
- [ ] 2163. Pin fourth platform adapter trait (schema only).
- [ ] 2164. Pin platform thread-shape (schema only).
- [ ] 2165. Verify live tests blocked with owners.
- [ ] 2166. Re-audit V215–V216 fixtures for leakage.
- [ ] 2167. Verify temp-only storage throughout.
- [ ] 2168. Verify no credentials in new tests.
- [ ] 2169. Snapshot the V216 decision table.
- [ ] 2170. Add a static review matrix for tasks 2161–2170.

## V217 — Rollup waves 15–16 (2171–2180)

- [ ] 2171. Roll up V211–V216 evidence into one index.
- [ ] 2172. Reconcile V211–V216 with V70–V210.
- [ ] 2173. List deferred executable checks with owners.
- [ ] 2174. Verify no box counted without test or blocker.
- [ ] 2175. Verify rollup cites merge commits.
- [ ] 2176. Verify open PRs cited as open.
- [ ] 2177. Verify tables 13–16 mutually consistent.
- [ ] 2178. Date-stamp the rollup with main commit.
- [ ] 2179. Snapshot the V217 rollup index.
- [ ] 2180. Add a static review matrix for tasks 2171–2180.

## V218 — Batch wave 17 (2181–2190)

- [ ] 2181. Test batch with DAG depth 10 capped.
- [ ] 2182. Test batch with 10k-edge DAG handled.
- [ ] 2183. Test batch topological-sort stability.
- [ ] 2184. Test batch with diamond dependencies run once.
- [ ] 2185. Test batch artifact passing redacted.
- [ ] 2186. Test batch artifact cap enforced.
- [ ] 2187. Re-audit batch-17 fixtures for leakage.
- [ ] 2188. Verify temp-only artifacts.
- [ ] 2189. Snapshot the batch-17 decision table.
- [ ] 2190. Add a static review matrix for tasks 2181–2190.

## V219 — Trajectory/platform wave 17 (2191–2200)

- [ ] 2191. Test trajectory replay note (no execution claim).
- [ ] 2192. Test trajectory with 100M steps capped typed.
- [ ] 2193. Pin fifth platform adapter trait (schema only).
- [ ] 2194. Pin platform poll-shape (schema only).
- [ ] 2195. Verify live tests blocked with owners.
- [ ] 2196. Re-audit V218–V219 fixtures for leakage.
- [ ] 2197. Verify taxonomy matches code on main.
- [ ] 2198. Verify decision tables consistent.
- [ ] 2199. Snapshot the V219 decision table.
- [ ] 2200. Add a static review matrix for tasks 2191–2200.

## V220 — Rollup wave 17 (2201–2210)

- [ ] 2201. Roll up V218–V219 evidence into one index.
- [ ] 2202. Reconcile V218–V220 with V70–V217.
- [ ] 2203. List deferred executable checks with owners.
- [ ] 2204. Verify no box counted without test or blocker.
- [ ] 2205. Verify rollup cites merge commits.
- [ ] 2206. Verify open PRs cited as open.
- [ ] 2207. Date-stamp the rollup with main commit.
- [ ] 2208. Verify redaction checklists pass the scanner.
- [ ] 2209. Snapshot the V220 rollup index.
- [ ] 2210. Add a static review matrix for tasks 2201–2210.

## V221 — Batch wave 18 (2211–2220)

- [ ] 2211. Test batch with 10M jobs capped typed.
- [ ] 2212. Test batch elastic-worker note (no claim).
- [ ] 2213. Test batch with 1M parallel capped typed.
- [ ] 2214. Test batch multi-tenant isolation noted.
- [ ] 2215. Test batch quota-exceeded shape pinned.
- [ ] 2216. Test batch usage-reporting shape pinned.
- [ ] 2217. Re-audit batch-18 fixtures for leakage.
- [ ] 2218. Verify temp-only results.
- [ ] 2219. Snapshot the batch-18 decision table.
- [ ] 2220. Add a static review matrix for tasks 2211–2220.

## V222 — Trajectory/platform wave 18 (2221–2230)

- [ ] 2221. Test trajectory with 1B-step cap typed.
- [ ] 2222. Test trajectory cold-storage note (no claim).
- [ ] 2223. Pin sixth platform adapter trait (schema only).
- [ ] 2224. Pin platform edit-message shape (schema only).
- [ ] 2225. Verify live tests blocked with owners.
- [ ] 2226. Re-audit V221–V222 fixtures for leakage.
- [ ] 2227. Verify no credentials in new tests.
- [ ] 2228. Verify taxonomy matches code on main.
- [ ] 2229. Snapshot the V222 decision table.
- [ ] 2230. Add a static review matrix for tasks 2221–2230.

## V223 — Rollup wave 18 (2231–2240)

- [ ] 2231. Roll up V221–V222 evidence into one index.
- [ ] 2232. Reconcile with V70–V223.
- [ ] 2233. List deferred executable checks with owners.
- [ ] 2234. Verify no box counted without test or blocker.
- [ ] 2235. Verify tables 13–18 mutually consistent.
- [ ] 2236. Verify redaction checklists pass the scanner.
- [ ] 2237. Verify no-mock checklists pass the scanner.
- [ ] 2238. Date-stamp the rollup with main commit.
- [ ] 2239. Snapshot the V223 rollup index.
- [ ] 2240. Add a static review matrix for tasks 2231–2240.

## V224 — Pre-final audit (2241–2250)

- [ ] 2241. Full redaction audit for V200–V223.
- [ ] 2242. Full no-mock audit for V200–V223.
- [ ] 2243. Verify scanner covers all new fixture dirs.
- [ ] 2244. Verify no live backend claimed by any test.
- [ ] 2245. Verify platform surfaces stay schema-only.
- [ ] 2246. Verify batch tests use temp dirs.
- [ ] 2247. Verify trajectory tests use temp storage.
- [ ] 2248. Verify adapter tests use fixture transports.
- [ ] 2249. Snapshot the V224 checklist.
- [ ] 2250. Add a static review matrix for tasks 2241–2250.

## V225 — Batch wave 19 (2251–2260)

- [ ] 2251. Test batch with 100M jobs capped typed.
- [ ] 2252. Test batch global-fairness note (no claim).
- [ ] 2253. Test batch with 10M parallel capped typed.
- [ ] 2254. Test batch preemption-safety note (no claim).
- [ ] 2255. Test batch ledger-shape pinned.
- [ ] 2256. Test batch billing-shape pinned (no values).
- [ ] 2257. Re-audit batch-19 fixtures for leakage.
- [ ] 2258. Verify temp-only results.
- [ ] 2259. Snapshot the batch-19 decision table.
- [ ] 2260. Add a static review matrix for tasks 2251–2260.

## V226 — Trajectory/platform wave 19 (2261–2270)

- [ ] 2261. Test trajectory retention-policy note (no claim).
- [ ] 2262. Test trajectory with 10B-step cap typed.
- [ ] 2263. Pin seventh platform adapter trait (schema only).
- [ ] 2264. Pin platform delete-message shape (schema only).
- [ ] 2265. Verify live tests blocked with owners.
- [ ] 2266. Re-audit V225–V226 fixtures for leakage.
- [ ] 2267. Verify no credentials in new tests.
- [ ] 2268. Verify taxonomy matches code on main.
- [ ] 2269. Snapshot the V226 decision table.
- [ ] 2270. Add a static review matrix for tasks 2261–2270.

## V227 — Rollup wave 19 (2271–2280)

- [ ] 2271. Roll up V225–V226 evidence into one index.
- [ ] 2272. Reconcile with V70–V227.
- [ ] 2273. List deferred executable checks with owners.
- [ ] 2274. Verify no box counted without test or blocker.
- [ ] 2275. Verify tables consistent across waves 13–19.
- [ ] 2276. Verify audits pass the scanners.
- [ ] 2277. Date-stamp the rollup with main commit.
- [ ] 2278. Verify open PRs cited as open.
- [ ] 2279. Snapshot the V227 rollup index.
- [ ] 2280. Add a static review matrix for tasks 2271–2280.

## V228 — Batch wave 20 (2281–2290)

- [ ] 2281. Test batch with 1B jobs capped typed.
- [ ] 2282. Test batch federation note (no claim).
- [ ] 2283. Test batch with 100M parallel capped typed.
- [ ] 2284. Test batch cross-region note (no claim).
- [ ] 2285. Test batch SLA-shape pinned (no values).
- [ ] 2286. Test batch SLO-breach shape pinned.
- [ ] 2287. Re-audit batch-20 fixtures for leakage.
- [ ] 2288. Verify temp-only results.
- [ ] 2289. Snapshot the batch-20 decision table.
- [ ] 2290. Add a static review matrix for tasks 2281–2290.

## V229 — Trajectory/platform wave 20 (2291–2300)

- [ ] 2291. Test trajectory with 100B-step cap typed.
- [ ] 2292. Test trajectory legal-hold note (no claim).
- [ ] 2293. Pin eighth platform adapter trait (schema only).
- [ ] 2294. Pin platform thread-reply shape (schema only).
- [ ] 2295. Verify live tests blocked with owners.
- [ ] 2296. Re-audit V228–V229 fixtures for leakage.
- [ ] 2297. Verify no credentials in new tests.
- [ ] 2298. Verify taxonomy matches code on main.
- [ ] 2299. Snapshot the V229 decision table.
- [ ] 2300. Add a static review matrix for tasks 2291–2300.

## V230 — Rollup wave 20 (2301–2310)

- [ ] 2301. Roll up V228–V229 evidence into one index.
- [ ] 2302. Reconcile with V70–V230.
- [ ] 2303. List deferred executable checks with owners.
- [ ] 2304. Verify no box counted without test or blocker.
- [ ] 2305. Verify tables consistent across waves 13–20.
- [ ] 2306. Verify audits pass the scanners.
- [ ] 2307. Date-stamp the rollup with main commit.
- [ ] 2308. Verify merge commits cited for merged PRs.
- [ ] 2309. Snapshot the V230 rollup index.
- [ ] 2310. Add a static review matrix for tasks 2301–2310.

## V231 — Batch wave 21 (2311–2320)

- [ ] 2311. Test batch with 10B jobs capped typed.
- [ ] 2312. Test batch carbon-aware note (no claim).
- [ ] 2313. Test batch with 1B parallel capped typed.
- [ ] 2314. Test batch chaos-safety note (no claim).
- [ ] 2315. Test batch dry-run shape pinned.
- [ ] 2316. Test batch what-if shape pinned.
- [ ] 2317. Re-audit batch-21 fixtures for leakage.
- [ ] 2318. Verify temp-only results.
- [ ] 2319. Snapshot the batch-21 decision table.
- [ ] 2320. Add a static review matrix for tasks 2311–2320.

## V232 — Trajectory/platform wave 21 (2321–2330)

- [ ] 2321. Test trajectory with 1T-step cap typed.
- [ ] 2322. Test trajectory export-format version pinned.
- [ ] 2323. Pin ninth platform adapter trait (schema only).
- [ ] 2324. Pin platform edit-history shape (schema only).
- [ ] 2325. Verify live tests blocked with owners.
- [ ] 2326. Re-audit V231–V232 fixtures for leakage.
- [ ] 2327. Verify no credentials in new tests.
- [ ] 2328. Verify taxonomy matches code on main.
- [ ] 2329. Snapshot the V232 decision table.
- [ ] 2330. Add a static review matrix for tasks 2321–2330.

## V233 — Rollup wave 21 (2331–2340)

- [ ] 2331. Roll up V231–V232 evidence into one index.
- [ ] 2332. Reconcile with V70–V233.
- [ ] 2333. List deferred executable checks with owners.
- [ ] 2334. Verify no box counted without test or blocker.
- [ ] 2335. Verify tables consistent across waves 13–21.
- [ ] 2336. Verify audits pass the scanners.
- [ ] 2337. Date-stamp the rollup with main commit.
- [ ] 2338. Verify open PRs cited as open.
- [ ] 2339. Snapshot the V233 rollup index.
- [ ] 2340. Add a static review matrix for tasks 2331–2340.

## V234 — Batch wave 22 (2341–2350)

- [ ] 2341. Test batch with 100B jobs capped typed.
- [ ] 2342. Test batch multi-cluster note (no claim).
- [ ] 2343. Test batch with 10B parallel capped typed.
- [ ] 2344. Test batch disaster-recovery note (no claim).
- [ ] 2345. Test batch cost-cap shape pinned.
- [ ] 2346. Test batch budget-alert shape pinned.
- [ ] 2347. Re-audit batch-22 fixtures for leakage.
- [ ] 2348. Verify temp-only results.
- [ ] 2349. Snapshot the batch-22 decision table.
- [ ] 2350. Add a static review matrix for tasks 2341–2350.

## V235 — Trajectory/platform wave 22 (2351–2360)

- [ ] 2351. Test trajectory with 10T-step cap typed.
- [ ] 2352. Test trajectory schema-registry note (no claim).
- [ ] 2353. Pin tenth platform adapter trait (schema only).
- [ ] 2354. Pin platform pin-message shape (schema only).
- [ ] 2355. Verify live tests blocked with owners.
- [ ] 2356. Re-audit V234–V235 fixtures for leakage.
- [ ] 2357. Verify no credentials in new tests.
- [ ] 2358. Verify taxonomy matches code on main.
- [ ] 2359. Snapshot the V235 decision table.
- [ ] 2360. Add a static review matrix for tasks 2351–2360.

## V236 — Rollup wave 22 (2361–2370)

- [ ] 2361. Roll up V234–V235 evidence into one index.
- [ ] 2362. Reconcile with V70–V236.
- [ ] 2363. List deferred executable checks with owners.
- [ ] 2364. Verify no box counted without test or blocker.
- [ ] 2365. Verify tables consistent across waves 13–22.
- [ ] 2366. Verify audits pass the scanners.
- [ ] 2367. Date-stamp the rollup with main commit.
- [ ] 2368. Verify merge commits cited for merged PRs.
- [ ] 2369. Snapshot the V236 rollup index.
- [ ] 2370. Add a static review matrix for tasks 2361–2370.

## V237 — Final sweep A (2371–2380)

- [ ] 2371. Sweep batch surfaces for untested edges.
- [ ] 2372. Sweep trajectory surfaces for untested edges.
- [ ] 2373. Sweep platform surfaces for untested edges.
- [ ] 2374. File new tests or named blockers for each gap.
- [ ] 2375. Verify every surface has a test or a blocker.
- [ ] 2376. Verify no invented work (real caller required).
- [ ] 2377. Re-audit sweep fixtures for leakage.
- [ ] 2378. Verify no live credentials anywhere.
- [ ] 2379. Snapshot the V237 sweep index.
- [ ] 2380. Add a static review matrix for tasks 2371–2380.

## V238 — Final sweep B (2381–2390)

- [ ] 2381. Sweep batch capacity edges for missing caps.
- [ ] 2382. Sweep trajectory capacity edges for missing caps.
- [ ] 2383. Sweep platform schema edges for missing pins.
- [ ] 2384. Verify every cap has a typed error.
- [ ] 2385. Verify every pin cites a schema fixture.
- [ ] 2386. Verify no cap invented without code.
- [ ] 2387. Re-audit sweep fixtures for leakage.
- [ ] 2388. Verify taxonomy matches code on main.
- [ ] 2389. Snapshot the V238 sweep index.
- [ ] 2390. Add a static review matrix for tasks 2381–2390.

## V239 — Final sweep C (2391–2400)

- [ ] 2391. Sweep batch redaction for missed fields.
- [ ] 2392. Sweep trajectory redaction for missed fields.
- [ ] 2393. Sweep platform redaction for missed fields.
- [ ] 2394. Verify scanner covers every new dir.
- [ ] 2395. Verify no secret in any test name.
- [ ] 2396. Verify `.env` absent from every fixture.
- [ ] 2397. Verify approval fences use real deny logic.
- [ ] 2398. Verify timeout tests use real timeouts.
- [ ] 2399. Snapshot the V239 sweep index.
- [ ] 2400. Add a static review matrix for tasks 2391–2400.

## V240 — Evidence rollup 20–22 (2401–2410)

- [ ] 2401. Roll up V225–V233 evidence into one index.
- [ ] 2402. Roll up V234–V239 evidence into one index.
- [ ] 2403. Reconcile V225–V240 with V70–V224.
- [ ] 2404. List deferred executable checks with owners.
- [ ] 2405. Verify no box counted without test or blocker.
- [ ] 2406. Verify rollup cites merge commits.
- [ ] 2407. Verify open PRs cited as open.
- [ ] 2408. Date-stamp the rollup with main commit.
- [ ] 2409. Snapshot the V240 rollup index.
- [ ] 2410. Add a static review matrix for tasks 2401–2410.

## V241 — Pre-final audit (2411–2420)

- [ ] 2411. Full redaction audit for V200–V240.
- [ ] 2412. Full no-mock audit for V200–V240.
- [ ] 2413. Verify scanner covers all new fixture dirs.
- [ ] 2414. Verify no live backend claimed.
- [ ] 2415. Verify platform surfaces stay schema-only.
- [ ] 2416. Verify batch tests use temp dirs.
- [ ] 2417. Verify trajectory tests use temp storage.
- [ ] 2418. Verify adapter tests use fixture transports.
- [ ] 2419. Snapshot the V241 checklist.
- [ ] 2420. Add a static review matrix for tasks 2411–2420.

## V242 — Pre-final reconcile (2421–2430)

- [ ] 2421. Reconcile all V rollups 2001–2420.
- [ ] 2422. Verify numbering sequential 1..2500 with no gaps.
- [ ] 2423. Verify open boxes map to open PRs or named blockers.
- [ ] 2424. Verify no invented work in any box.
- [ ] 2425. List every deferred executable check with its owner.
- [ ] 2426. Publish the pre-final index for batch and platforms.
- [ ] 2427. Verify tables mutually consistent.
- [ ] 2428. Date-stamp the reconcile with main commit.
- [ ] 2429. Snapshot the V242 checklist.
- [ ] 2430. Add a static review matrix for tasks 2421–2430.

## V243 — Closeout A (2431–2440)

- [ ] 2431. Reconcile V checkbox ticks against merged PRs.
- [ ] 2432. Verify no box ticked by an unmerged PR.
- [ ] 2433. Verify no merged box left unticked past one session.
- [ ] 2434. Verify V200–V243 headers state correct ranges.
- [ ] 2435. Verify TASK-INDEX Vibe-1 row reads 2500.
- [ ] 2436. Verify ASSIGNMENTS Vibe-1 ranges cover 1–2500.
- [ ] 2437. Verify docs-gate Vibe-1 count reads 2500.
- [ ] 2438. Verify open Vibe-1 boxes have owners or blockers.
- [ ] 2439. Snapshot the V243 closeout index.
- [ ] 2440. Add a static review matrix for tasks 2431–2440.

## V244 — Closeout B (2441–2450)

- [ ] 2441. Verify no Vibe-1 task waits on another active lane.
- [ ] 2442. Verify Vibe-1 paths stay batch/platform-owned.
- [ ] 2443. Verify messaging work waits on gateway freeze.
- [ ] 2444. Verify Buffy merge-log covers Vibe-1 merges in order.
- [ ] 2445. Verify CHANGELOG covers Vibe-1 waves in order.
- [ ] 2446. Close resolved Vibe-1 blockers with clearing PR.
- [ ] 2447. Carry open Vibe-1 blockers with named owners.
- [ ] 2448. Add a changelog entry for the Vibe-1 2500-box wave.
- [ ] 2449. Snapshot the V244 evidence map.
- [ ] 2450. Add a static review matrix for tasks 2441–2450.

## V245 — Closeout C (2451–2460)

- [ ] 2451. Verify batch matrices cover all batch surfaces.
- [ ] 2452. Verify trajectory matrices cover all step shapes.
- [ ] 2453. Verify platform pins cover all adapter traits.
- [ ] 2454. Verify failure tables cover probed surfaces.
- [ ] 2455. Verify redaction audits covered new fixtures.
- [ ] 2456. Verify no-mock audits covered new tests.
- [ ] 2457. Verify inventories cover waves 13–22 fixtures.
- [ ] 2458. Verify link health across Vibe-1 docs.
- [ ] 2459. Snapshot the V245 coverage index.
- [ ] 2460. Add a static review matrix for tasks 2451–2460.

## V246 — Closeout D (2461–2470)

- [ ] 2461. Roll up closeout A–C evidence into one index.
- [ ] 2462. Verify closeout ranges contiguous 2001–2500.
- [ ] 2463. Verify each V200–V246 block holds 10 boxes.
- [ ] 2464. Verify all Vibe-1 tables cite `main` code.
- [ ] 2465. Verify all Vibe-1 audits ran the real scanners (CI).
- [ ] 2466. Verify open boxes have owners or blockers.
- [ ] 2467. Refresh the next-open-ranges note for Vibe-1.
- [ ] 2468. Date-stamp the Vibe-1 2500 completion with main commit.
- [ ] 2469. Snapshot the Vibe-1 lane-closeout index.
- [ ] 2470. Add a static review matrix for tasks 2461–2470.

## V247 — Lane 2500 completion A (2471–2480)

- [ ] 2471. Add a final V200–V246 evidence rollup.
- [ ] 2472. Reconcile all V rollups 1–2500.
- [ ] 2473. List every deferred executable check with its owner.
- [ ] 2474. Add a no-mock audit for the full lane.
- [ ] 2475. Add a secret scan for the full lane.
- [ ] 2476. Verify no adapter claims support without a real caller.
- [ ] 2477. Verify no platform test uses live credentials.
- [ ] 2478. Add a changelog entry for the 2500-task lane.
- [ ] 2479. Add a static review matrix for all 2500 tasks.
- [ ] 2480. Publish the wave completion report for batch and platforms.

## V248 — Lane 2500 completion B (2481–2490)

- [ ] 2481. Verify V block ranges contiguous 1..2500.
- [ ] 2482. Verify V200–V248 headers state correct ranges.
- [ ] 2483. Verify no Vibe-1 box edits another lane's paths.
- [ ] 2484. Verify all Vibe-1 decision tables cite `main` code.
- [ ] 2485. Verify open Vibe-1 boxes map to PRs or blockers.
- [ ] 2486. Verify closed blockers cite clearing PRs.
- [ ] 2487. Verify docs-gate counts hold at 2500.
- [ ] 2488. Publish the Vibe-1 2500-task lane report.
- [ ] 2489. Snapshot the Vibe-1 2500-task evidence map.
- [ ] 2490. Add a static review matrix for tasks 2481–2490.

## V249 — Lane 2500 completion (2491–2500)

- [ ] 2491. Add a final V200–V248 evidence rollup.
- [ ] 2492. Reconcile all V rollups 1–2500.
- [ ] 2493. List every deferred executable check with its owner.
- [ ] 2494. Verify no invented work in the lane.
- [ ] 2495. Add a fixture-inventory audit for all surfaces.
- [ ] 2496. Add a no-mock audit for batch/platform paths.
- [ ] 2497. Add a secret scan for all Vibe-1 fixtures.
- [ ] 2498. Add a changelog entry for the 2500-task lane.
- [ ] 2499. Add a static review matrix for all 2500 tasks.
- [ ] 2500. Publish the lane completion report for batch and platforms.

## Adopted Vibe-2 scope (W166–W249, tasks 1661–2500)

Worked in place in `agents/vibe-2.md` (boxes keep W-numbers; ticked by
Vibe-2 merge desk on merge). Loop paths owned for these boxes only:
`crates/hermes-agent/src/loop*`, lifecycle, rollups, audits.
Same rules: max 3 boxes per PR, lowest-open first, fixture
provider/doubles only, no live provider, no invented work.
