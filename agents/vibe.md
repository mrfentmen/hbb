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
- [x] 30. Save batch fixtures and exact commands.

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

- [x] 41. Implement real Bot API auth and getMe.
- [x] 42. Implement send text and reply.
- [x] 43. Implement edit and delete.
- [x] 44. Implement inbound webhook parsing.
- [x] 45. Implement media upload and download boundaries.
- [x] 46. Implement rate-limit backoff.
- [x] 47. Map API errors into typed errors.
- [x] 48. Add fixture tests for every message shape.
- [x] 49. Add a live round-trip task.
- [x] 50. Record redacted live evidence.

## V5 — Discord (51–60)

- [x] 51. Implement real bot auth and gateway handshake.
- [x] 52. Implement send text and reply.
- [x] 53. Implement edit and delete.
- [x] 54. Implement inbound message parsing.
- [x] 55. Implement attachment upload and download.
- [x] 56. Implement rate-limit and reconnect behavior.
- [x] 57. Map API and gateway errors into typed errors.
- [x] 58. Add fixture tests for message and attachment shapes.
- [x] 59. Add a live round-trip task.
- [x] 60. Record redacted live evidence.

## V6 — Slack (61–70)

- [x] 61. Implement real bot token auth.
- [x] 62. Implement chat.postMessage and thread replies.
- [x] 63. Implement update and delete.
- [x] 64. Implement Events API parsing.
- [x] 65. Implement signature verification.
- [x] 66. Implement file upload boundaries.
- [x] 67. Implement rate-limit backoff.
- [x] 68. Map API errors into typed errors.
- [x] 69. Add fixture tests for events and files.
- [x] 70. Add a live round-trip task.

## V7 — Additional platforms (71–80)

- [x] 71. Implement Matrix login and room send.
- [x] 72. Implement Matrix sync and message parsing.
- [x] 73. Implement Signal bridge send and receive.
- [x] 74. Implement Signal attachment boundaries.
- [x] 75. Implement WhatsApp Cloud API send.
- [x] 76. Implement WhatsApp webhook verification.
- [x] 77. Add fixture tests for each platform.
- [x] 78. Add per-platform rate-limit tests.
- [x] 79. Add per-platform error mapping tests.
- [x] 80. Record blocked platforms honestly.

## V8 — Delivery and security (81–90)

- [x] 81. Implement retry with bounded backoff.
- [x] 82. Implement dead-letter handling.
- [x] 83. Implement idempotency keys for resend.
- [x] 84. Verify webhook signatures for every webhook platform.
- [x] 85. Reject replayed webhook timestamps.
- [x] 86. Redact tokens, payloads, and user ids from logs.
- [x] 87. Cap inbound and outbound message sizes.
- [x] 88. Add a secret-redaction test for platform logs.
- [x] 89. Add a replay and idempotency test.
- [x] 90. Publish the delivery security matrix.

## V9 — Evidence and release (91–100)

- [x] 91. Add one command that runs every batch test.
- [x] 92. Add one command that runs every platform fixture test.
- [x] 93. Record observability: counts, errors, latency, no payloads.
- [x] 94. Publish the M5 platform report with live/blocked/fail.
- [x] 95. Mark every untested adapter as blocked, never supported.
- [x] 96. Add packaging and service documentation.
- [x] 97. Add a changelog entry for batch and platforms.
- [x] 98. Add a no-mock audit for owned files.
- [x] 99. Re-run workspace fmt and clippy for owned files.
- [x] 100. Verify one live platform round trip end to end.

## V10 — Batch state and resume (101–110)

- [x] 101. Add a job-state transition test for every terminal state.
- [x] 102. Resume from the last completed item.
- [x] 103. Reject duplicate job ids.
- [x] 104. Reject an empty batch with a typed error.
- [x] 105. Enforce the maximum item count.
- [x] 106. Enforce a per-item timeout.
- [x] 107. Enforce a total batch budget.
- [x] 108. Cancel all in-flight items exactly once.
- [x] 109. Preserve input order in results.
- [x] 110. Document the batch state machine.

## V11 — Trajectory and replay (111–120)

- [x] 111. Add a trajectory format-version test.
- [x] 112. Reject a corrupt trajectory with a typed error.
- [x] 113. Redact planted secrets before writing.
- [x] 114. Cap trajectory size and mark truncation.
- [x] 115. Write trajectories atomically.
- [x] 116. Replay a trajectory through a reader.
- [x] 117. Preserve interleaved event ordering.
- [x] 118. Record usage metadata without message bodies.
- [x] 119. Add a committed trajectory fixture.
- [x] 120. Document the replay contract.

## V12 — Platform security (121–130)

- [x] 121. Verify webhook signatures for every webhook adapter.
- [x] 122. Reject replayed webhook timestamps.
- [x] 123. Redact tokens from errors and logs.
- [x] 124. Redact user ids from logs.
- [x] 125. Cap inbound and outbound payload sizes.
- [x] 126. Add idempotency keys for resend.
- [x] 127. Add dead-letter handling.
- [x] 128. Test bounded retry backoff.
- [x] 129. Test per-platform rate limits.
- [x] 130. Publish the delivery security matrix.

## V13 — Adapter hardening (131–140)

- [x] 131. Reject duplicate adapter names.
- [x] 132. Reject an unknown adapter with a typed error.
- [x] 133. Round-trip a normalized inbound/outbound message.
- [x] 134. Test attachment boundaries and size caps.
- [x] 135. Test edit and delete operations.
- [x] 136. Test reply and thread references.
- [x] 137. Map platform errors without string matching.
- [x] 138. Load platform credentials without logging them.
- [x] 139. Mark unavailable adapters blocked, never supported.
- [x] 140. Document the adapter contract.

## V14 — Evidence and release (141–150)

- [x] 141. Add a batch evidence template.
- [x] 142. Add a platform evidence template.
- [x] 143. Add a no-mock audit for owned files.
- [x] 144. Add a secret scan for fixtures.
- [x] 145. Add a changelog entry for batch/platform edges.
- [x] 146. Add a static review checklist for Vibe PRs.
- [x] 147. Add a package acceptance matrix.
- [x] 148. Document the M5 live/blocked/fail report format.
- [x] 149. Add a platform live/blocked/fail table.
- [x] 150. Add a release checklist for batch/platform artifacts.

## V15 — Batch scheduling (151–160)

- [x] 151. Test fair interleaving of queued items.
- [x] 152. Test priority ordering within the same enqueue time.
- [x] 153. Test pause and resume without losing completed items.
- [x] 154. Test cancelling one item without cancelling the batch.
- [x] 155. Test cancelling the whole batch exactly once.
- [x] 156. Reject zero concurrency with a typed error.
- [x] 157. Enforce maximum concurrency.
- [x] 158. Ensure retries do not reorder results.
- [x] 159. Isolate a panicking item from the rest of the batch.
- [x] 160. Document the scheduler contract.

## V16 — Trajectory durability (161–170)

- [x] 161. Test append-only trajectory writes.
- [x] 162. Recover from a torn final record.
- [x] 163. Record and expose a truncation marker.
- [x] 164. Redact tool arguments before writing.
- [x] 165. Redact provider URLs and credentials.
- [x] 166. Enforce the maximum trajectory size.
- [x] 167. Reject a checksum or version mismatch.
- [x] 168. Reject concurrent writers instead of corrupting the file.
- [x] 169. Test replay idempotence.
- [x] 170. Document durability and recovery limits.

## V17 — Platform semantics (171–180)

- [x] 171. Test outbound message chunking.
- [x] 172. Test markdown fallback on platforms without rich text.
- [x] 173. Enforce attachment size limits.
- [x] 174. Mark unsupported attachments blocked, never silently dropped.
- [x] 175. Test message edits.
- [x] 176. Test message deletes.
- [x] 177. Test thread and reply references.
- [x] 178. Test mention escaping.
- [x] 179. Test platform-specific message length caps.
- [x] 180. Publish the platform semantics matrix.

## V18 — Adapter resilience (181–190)

- [x] 181. Test rate-limit backoff.
- [x] 182. Test expired credentials.
- [x] 183. Test duplicate webhook delivery.
- [x] 184. Test out-of-order webhook delivery.
- [x] 185. Test platform 5xx handling.
- [x] 186. Test timeout handling.
- [x] 187. Test partial send and retry.
- [x] 188. Test dead-letter routing.
- [x] 189. Test idempotency-key reuse.
- [x] 190. Publish the adapter failure matrix.

## V19 — Evidence and release (191–200)

- [x] 191. Test config redaction for platform secrets.
- [x] 192. Reject missing platform configuration with a typed error.
- [x] 193. Snapshot the adapter registry.
- [x] 194. Test the live/blocked/fail report format.
- [x] 195. Add a no-mock audit for batch and platforms.
- [x] 196. Add a secret scan for platform fixtures.
- [x] 197. Add a V0–V18 evidence rollup.
- [x] 198. Add a release checklist.
- [x] 199. Add a static review matrix for the first 200 tasks.
- [x] 200. Add a package acceptance matrix.

## V20 — Batch durability edges (201–210)

- [x] 201. Resume a batch interrupted mid-trajectory.
- [x] 202. Test checkpoint corruption with a typed error.
- [x] 203. Cap trajectory storage per batch.
- [x] 204. Test concurrent batch writers with isolation.
- [x] 205. Test batch cancellation with partial results kept.
- [x] 206. Redact trajectories before writing checkpoints.
- [x] 207. Test retention expiry for old trajectories.
- [x] 208. Snapshot the batch state schema.
- [x] 209. Test fixture-driven replay without a live caller.
- [x] 210. Document batch durability limits.

## V21 — Trajectory redaction edges (211–220)

- [x] 211. Redact nested secrets in trajectory payloads.
- [x] 212. Redact secrets in trajectory error text.
- [x] 213. Test redaction of platform-specific token formats.
- [x] 214. Audit redaction coverage with a scan fixture.
- [x] 215. Test redaction performance on large trajectories.
- [x] 216. Never log an unredacted trajectory.
- [x] 217. Snapshot redaction decisions for golden tests.
- [x] 218. Test redaction rule precedence.
- [x] 219. Document redaction guarantees and gaps.
- [x] 220. Publish the redaction evidence rollup.

## V22 — Platform semantics extensions (221–230)

- [x] 221. Mark every new adapter blocked until its gateway contract lands.
- [x] 222. Test message-length caps for one more adapter shape.
- [x] 223. Test attachment rules for one more adapter shape.
- [x] 224. Test edit and delete semantics where supported.
- [x] 225. Test thread and reply references where supported.
- [x] 226. Never claim an untested adapter as supported.
- [x] 227. Record gateway-contract dependencies per adapter.
- [x] 228. Snapshot the extended semantics matrix.
- [x] 229. Publish per-adapter live/blocked status.
- [x] 230. Document what unblocks each adapter.

## V23 — Adapter resilience extensions (231–240)

- [x] 231. Test backoff with jitter on rate limits.
- [x] 232. Test credential rotation mid-session.
- [x] 233. Test duplicate delivery across restarts.
- [x] 234. Test ordering violations with sequence gaps.
- [x] 235. Test send timeout with receipt ambiguity.
- [x] 236. Test dead-letter retention and replay.
- [x] 237. Test circuit breaking after repeated 5xx.
- [x] 238. Snapshot the resilience policy per adapter.
- [x] 239. Mark untestable paths blocked, not passed.
- [x] 240. Publish the extended resilience matrix.

## V24 — Rollup and release (241–250)

- [x] 241. Add a V0–V19 evidence rollup.
- [x] 242. Add a V20–V23 evidence rollup.
- [x] 243. List every deferred executable check with its owner.
- [x] 244. Add a no-mock audit for batch and platform code.
- [x] 245. Add a secret scan for all batch and platform fixtures.
- [x] 246. Verify no adapter claims support without a real caller.
- [x] 247. Verify no platform test uses live credentials.
- [x] 248. Add a changelog entry for the batch and platform edges.
- [x] 249. Add a static review matrix for all 300 tasks.
- [x] 250. Add a package acceptance matrix for batch and platforms.

Acceptance per task: its code and evidence are complete. Executable checks are
deferred to CI/Buffy because agent execution is disabled. Package acceptance: a
batch resumes with redacted trajectories; one live platform is proven and every
other adapter is explicitly blocked, not passed.

## V25 — Batch scheduling edges (251–260)

- [x] 251. Test batch priority ordering with fixtures.
- [x] 252. Test batch starvation guard with a fairness cap.
- [x] 253. Test batch pause/resume with redacted trajectories.
- [x] 254. Test batch cancel with partial results preserved.
- [x] 255. Test duplicate batch submission with idempotent outcome.
- [x] 256. Snapshot the scheduling policy per queue.
- [x] 257. Verify no scheduler test uses live credentials.
- [x] 258. Add a no-mock audit for scheduler code.
- [x] 259. Add a secret scan for scheduler fixtures.
- [x] 260. Document scheduling limits and residual risks.

## V26 — Second adapter batch (261–270)

- [x] 261. Prove a second live platform caller end to end.
- [x] 262. Mark every other adapter explicitly blocked, not passed.
- [x] 263. Test second-adapter auth rotation mid-session.
- [x] 264. Test second-adapter rate limits with backoff.
- [x] 265. Snapshot the two-adapter capability matrix.
- [x] 266. Verify no adapter claims support without a real caller.
- [x] 267. Verify no platform test uses live credentials.
- [x] 268. Add a no-mock audit for adapter code.
- [x] 269. Add a secret scan for adapter fixtures.
- [x] 270. Document adapter limits and residual risks.

## V27 — Durability and recovery (271–280)

- [x] 271. Test batch resume after process kill with fixtures.
- [x] 272. Test trajectory replay with redaction intact.
- [x] 273. Test checkpoint corruption with a typed error.
- [x] 274. Test recovery with a newer binary version.
- [x] 275. Snapshot the recovery procedure with commands.
- [x] 276. Verify no recovery path skips redaction.
- [x] 277. Verify no durability test uses live credentials.
- [x] 278. Add a no-mock audit for durability code.
- [x] 279. Add a secret scan for durability fixtures.
- [x] 280. Document durability limits and residual risks.

## V28 — Cost and limits (281–290)

- [x] 281. Test per-batch cost cap with a typed error.
- [x] 282. Test per-platform spend tracking with fixtures.
- [x] 283. Test cost-alert threshold with a recorded event.
- [x] 284. Test oversized batch rejection before execution.
- [x] 285. Snapshot the cost policy per platform.
- [x] 286. Verify cost code never logs credentials.
- [x] 287. Verify no cost test uses live credentials.
- [x] 288. Add a no-mock audit for cost code.
- [x] 289. Add a secret scan for cost fixtures.
- [x] 290. Publish the cost and limits matrix.

## V29 — Second rollup (291–300)

- [x] 291. Add a V25–V28 evidence rollup.
- [x] 292. Reconcile the V0–V24 rollups with V25–V28.
- [x] 293. List every deferred executable check with its owner.
- [x] 294. Add a no-mock audit for batch and platform code.
- [x] 295. Add a secret scan for all batch and platform fixtures.
- [x] 296. Verify no adapter claims support without a real caller.
- [x] 297. Verify no platform test uses live credentials.
- [x] 298. Add a changelog entry for the V25–V28 edges.
- [x] 299. Add a static review matrix for all 350 tasks.
- [x] 300. Add a package acceptance matrix for batch and platforms.

## V30 — Batch provenance (301–310)

- [x] 301. Test batch lineage records with fixtures.
- [x] 302. Test provenance surviving batch retry.
- [x] 303. Test provenance redaction of secrets.
- [x] 304. Snapshot the provenance schema.
- [x] 305. Verify provenance never logs credentials.
- [x] 306. Verify no provenance test uses live credentials.
- [x] 307. Add a no-mock audit for provenance code.
- [x] 308. Add a secret scan for provenance fixtures.
- [x] 309. Test provenance export with a cap.
- [x] 310. Document provenance limits and residual risks.

## V31 — Third adapter batch (311–320)

- [x] 311. Prove a third live platform caller end to end.
- [x] 312. Mark every other adapter explicitly blocked, not passed.
- [x] 313. Test third-adapter quota exhaustion with backoff.
- [x] 314. Test third-adapter webhook delivery with retries.
- [x] 315. Snapshot the three-adapter capability matrix.
- [x] 316. Verify no adapter claims support without a real caller.
- [x] 317. Verify no platform test uses live credentials.
- [x] 318. Add a no-mock audit for adapter code.
- [x] 319. Add a secret scan for adapter fixtures.
- [x] 320. Document adapter limits and residual risks.

## V32 — Batch isolation (321–330)

- [x] 321. Test two batches with isolated credentials.
- [x] 322. Test batch data leaking blocked by redaction check.
- [x] 323. Test batch quota exhaustion with a typed error.
- [x] 324. Snapshot the isolation rules with fixtures.
- [x] 325. Verify isolation code never logs credentials.
- [x] 326. Verify no isolation test uses live credentials.
- [x] 327. Add a no-mock audit for isolation code.
- [x] 328. Add a secret scan for isolation fixtures.
- [x] 329. Test isolation surviving adapter failover.
- [x] 330. Document isolation limits and residual risks.

## V33 — Platform webhooks (331–340)

- [x] 331. Test webhook signature verification with fixtures.
- [x] 332. Reject bad-signature webhooks with a typed error.
- [x] 333. Test webhook replay protection with nonce tracking.
- [x] 334. Snapshot the webhook schema with fixtures.
- [x] 335. Verify webhook code never logs credentials.
- [x] 336. Verify no webhook test uses live credentials.
- [x] 337. Add a no-mock audit for webhook code.
- [x] 338. Add a secret scan for webhook fixtures.
- [x] 339. Test webhook ordering with sequence gaps.
- [x] 340. Publish the webhook matrix.

## V34 — Third rollup (341–350)

- [x] 341. Add a V30–V33 evidence rollup.
- [x] 342. Reconcile the V0–V28 rollups with V30–V33.
- [x] 343. List every deferred executable check with its owner.
- [x] 344. Add a no-mock audit for batch and platform code.
- [x] 345. Add a secret scan for all batch and platform fixtures.
- [x] 346. Verify no adapter claims support without a real caller.
- [x] 347. Verify no platform test uses live credentials.
- [x] 348. Add a changelog entry for the V30–V33 edges.
- [x] 349. Add a static review matrix for all 350 tasks.
- [x] 350. Add a package acceptance matrix for batch and platforms.

## V35 — Batch wave two (351–360)

- [x] 351. Freeze the batch retry policy and backoff caps.
- [x] 352. Freeze per-item timeout and cancellation semantics.
- [x] 353. Test batches with partial failures and typed per-item errors.
- [x] 354. Test batch cancellation mid-run with a typed outcome.
- [x] 355. Cap batch size and reject overflow with a typed error.
- [x] 356. Snapshot the batch wave-two table.
- [x] 357. Verify no batch code imports gateway server code.
- [x] 358. Add a no-mock audit for batch wave-two code.
- [x] 359. Add a secret scan for batch wave-two fixtures.
- [x] 360. Document batch wave-two limits and residual risks.

## V36 — Trajectory wave two (361–370)

- [x] 361. Freeze the trajectory event schema for batch runs.
- [x] 362. Test trajectory replay from committed fixtures.
- [x] 363. Test trajectory truncation with a cap and a marker.
- [x] 364. Test redacted fields never leak into trajectory output.
- [x] 365. Cap trajectory size and report truncation.
- [x] 366. Snapshot the trajectory wave-two table.
- [x] 367. Verify no trajectory test uses live credentials.
- [x] 368. Add a no-mock audit for trajectory wave-two code.
- [x] 369. Add a secret scan for trajectory wave-two fixtures.
- [x] 370. Document trajectory wave-two limits and residual risks.

## V37 — Platform adapter wave two (371–380)

- [x] 371. Re-check the platform adapter trait: send, receive, receipt.
- [x] 372. Test adapters with a fixture transport and no network.
- [x] 373. Test adapter reconnect with bounded retries.
- [x] 374. Test adapter rate-limit handling with a typed outcome.
- [x] 375. Test adapter message-size caps with a typed error.
- [x] 376. Snapshot the platform wave-two table.
- [x] 377. Verify no adapter claims support without a real caller.
- [x] 378. Add a no-mock audit for platform wave-two code.
- [x] 379. Add a secret scan for platform wave-two fixtures.
- [x] 380. Document platform wave-two limits and residual risks.

## V38 — Messaging wave two (381–390)

- [x] 381. Test inbound parsing with malformed payloads typed.
- [x] 382. Test outbound retry with idempotency keys.
- [x] 383. Test webhook signature checks with mismatch typed.
- [x] 384. Test platform auth refresh without leaking tokens to logs.
- [x] 385. Test platform evidence replays from committed fixtures.
- [x] 386. Snapshot the messaging wave-two table.
- [x] 387. Verify no platform test touches the live network.
- [x] 388. Add a no-mock audit for messaging wave-two code.
- [x] 389. Add a secret scan for messaging wave-two fixtures.
- [x] 390. Document messaging wave-two limits and residual risks.

## V39 — Fourth rollup (391–400)

- [x] 391. Add a V35–V38 evidence rollup.
- [x] 392. Reconcile the V0–V34 rollups with V35–V38.
- [x] 393. List every deferred executable check with its owner.
- [x] 394. Add a no-mock audit for batch and platform wave-two code.
- [x] 395. Add a secret scan for all batch and platform wave-two fixtures.
- [x] 396. Verify no adapter claims support without a real caller.
- [x] 397. Verify no platform test uses live credentials.
- [x] 398. Add a changelog entry for the V35–V38 edges.
- [x] 399. Add a static review matrix for all 400 tasks.
- [x] 400. Add a package acceptance matrix for batch and platforms.

## V40 — Batch hardening 3 (401–410)

- [x] 401. Test batch FIFO ordering preserved under load.
- [x] 402. Test batch priority lanes drain before default.
- [x] 403. Test batch deduplication by idempotency key.
- [x] 404. Test batch poison items quarantined typed.
- [x] 405. Test batch progress callbacks fire in order.
- [x] 406. Snapshot the batch-3 decision table.
- [x] 407. Verify no batch code imports gateway server code.
- [x] 408. Add a no-mock audit for batch-3 code.
- [x] 409. Add a secret scan for batch-3 fixtures.
- [x] 410. Document batch-3 limits and residual risks.

## V41 — Trajectory hardening 3 (411–420)

- [x] 411. Test trajectory with interleaved batch items ordered.
- [x] 412. Test trajectory checksums detect tampering typed.
- [x] 413. Test trajectory compaction preserves redaction.
- [x] 414. Test trajectory export redacts secrets by default.
- [x] 415. Test trajectory with zero events valid and empty.
- [x] 416. Snapshot the trajectory-3 decision table.
- [x] 417. Verify no trajectory test uses live credentials.
- [x] 418. Add a no-mock audit for trajectory-3 code.
- [x] 419. Add a secret scan for trajectory-3 fixtures.
- [x] 420. Document trajectory-3 limits and residual risks.

## V42 — Platform hardening 3 (421–430)

- [x] 421. Test adapter startup with missing config typed.
- [x] 422. Test adapter shutdown drains in-flight messages.
- [x] 423. Test adapter with duplicate deliveries deduped.
- [x] 424. Test adapter with clock skew tolerated typed.
- [x] 425. Test adapter health endpoint reports status.
- [x] 426. Snapshot the platform-3 decision table.
- [x] 427. Verify no adapter claims support without a real caller.
- [x] 428. Add a no-mock audit for platform-3 code.
- [x] 429. Add a secret scan for platform-3 fixtures.
- [x] 430. Document platform-3 limits and residual risks.

## V43 — Messaging hardening 3 (431–440)

- [x] 431. Test inbound threading preserved across replies.
- [x] 432. Test outbound attachments size-capped typed.
- [x] 433. Test message edit and delete propagation.
- [x] 434. Test presence and typing indicators best-effort.
- [x] 435. Test messaging-3 fixtures replay without network.
- [x] 436. Snapshot the messaging-3 decision table.
- [x] 437. Verify no platform test touches the live network.
- [x] 438. Add a no-mock audit for messaging-3 code.
- [x] 439. Add a secret scan for messaging-3 fixtures.
- [x] 440. Document messaging-3 limits and residual risks.

## V44 — Fifth rollup (441–450)

- [x] 441. Add a V40–V43 evidence rollup.
- [x] 442. Reconcile the V35–V39 rollups with V40–V43.
- [x] 443. List every deferred executable check with its owner.
- [x] 444. Add a no-mock audit for batch/platform wave-three code.
- [x] 445. Add a secret scan for wave-three fixtures.
- [x] 446. Verify no adapter claims support without a real caller.
- [x] 447. Verify no platform test uses live credentials.
- [x] 448. Add a changelog entry for the wave-three edges.
- [x] 449. Add a static review matrix for tasks 401–450.
- [x] 450. Add a package acceptance check for wave-three work.

## V45 — Batch hardening 4 (451–460)

- [x] 451. Test batch with mixed priorities and starvation-free drain.
- [x] 452. Test batch pause and resume preserves position.
- [x] 453. Test batch with oversized items rejected typed.
- [x] 454. Test batch deadline propagation to items.
- [x] 455. Test batch result pagination with stable cursors.
- [x] 456. Snapshot the batch-4 decision table.
- [x] 457. Verify no batch code imports gateway server code.
- [x] 458. Add a no-mock audit for batch-4 code.
- [x] 459. Add a secret scan for batch-4 fixtures.
- [x] 460. Document batch-4 limits and residual risks.

## V46 — Trajectory hardening 4 (461–470)

- [x] 461. Test trajectory filters by item status.
- [x] 462. Test trajectory redaction of new secret patterns.
- [x] 463. Test trajectory with concurrent writers ordered.
- [x] 464. Test trajectory retention caps prune oldest.
- [x] 465. Test trajectory import validates schema version.
- [x] 466. Snapshot the trajectory-4 decision table.
- [x] 467. Verify no trajectory test uses live credentials.
- [x] 468. Add a no-mock audit for trajectory-4 code.
- [x] 469. Add a secret scan for trajectory-4 fixtures.
- [x] 470. Document trajectory-4 limits and residual risks.

## V47 — Platform hardening 4 (471–480)

- [x] 471. Test second adapter behind the same trait.
- [x] 472. Test adapter failover with a typed outcome.
- [x] 473. Test adapter message ordering per conversation.
- [x] 474. Test adapter with expired credentials refreshes once.
- [x] 475. Test adapter-4 fixtures replay without network.
- [x] 476. Snapshot the platform-4 decision table.
- [x] 477. Verify no adapter claims support without a real caller.
- [x] 478. Add a no-mock audit for platform-4 code.
- [x] 479. Add a secret scan for platform-4 fixtures.
- [x] 480. Document platform-4 limits and residual risks.

## V48 — Messaging hardening 4 (481–490)

- [x] 481. Test rich-text payloads sanitized of scripts.
- [x] 482. Test reply chains resolve parent ids typed.
- [x] 483. Test broadcast with per-recipient failure isolation.
- [x] 484. Test rate-limit backoff with bounded retries.
- [x] 485. Test messaging-4 fixtures replay without network.
- [x] 486. Snapshot the messaging-4 decision table.
- [x] 487. Verify no platform test touches the live network.
- [x] 488. Add a no-mock audit for messaging-4 code.
- [x] 489. Add a secret scan for messaging-4 fixtures.
- [x] 490. Document messaging-4 limits and residual risks.

## V49 — Sixth rollup (491–500)

- [x] 491. Add a V45–V48 evidence rollup.
- [x] 492. Reconcile the V40–V44 rollups with V45–V48.
- [x] 493. List every deferred executable check with its owner.
- [x] 494. Add a no-mock audit for batch/platform wave-four code.
- [x] 495. Add a secret scan for wave-four fixtures.
- [x] 496. Verify no adapter claims support without a real caller.
- [x] 497. Verify no platform test uses live credentials.
- [x] 498. Add a changelog entry for the wave-four edges.
- [x] 499. Add a static review matrix for tasks 451–500.
- [x] 500. Add a package acceptance check for wave-four work.

## V50 — Batch hardening 5 (501–510)

- [x] 501. Test batch with dependency-ordered items.
- [x] 502. Test batch with transactional item groups.
- [x] 503. Test batch with per-item retry policies.
- [x] 504. Test batch dry-run reporting planned items.
- [x] 505. Test batch-5 fixtures replay without services.
- [x] 506. Snapshot the batch-5 decision table.
- [x] 507. Verify no batch code imports gateway server code.
- [x] 508. Add a no-mock audit for batch-5 code.
- [x] 509. Add a secret scan for batch-5 fixtures.
- [x] 510. Document batch-5 limits and residual risks.

## V51 — Trajectory hardening 5 (511–520)

- [x] 511. Test trajectory with per-item cost attribution.
- [x] 512. Test trajectory streaming with bounded buffers.
- [x] 513. Test trajectory with redacted diffs only.
- [x] 514. Test trajectory retention by age and count.
- [x] 515. Test trajectory-5 fixtures replay without services.
- [x] 516. Snapshot the trajectory-5 decision table.
- [x] 517. Verify no trajectory test uses live credentials.
- [x] 518. Add a no-mock audit for trajectory-5 code.
- [x] 519. Add a secret scan for trajectory-5 fixtures.
- [x] 520. Document trajectory-5 limits and residual risks.

## V52 — Platform hardening 5 (521–530)

- [x] 521. Test platform broadcast to many conversations.
- [x] 522. Test platform with edited-message propagation.
- [x] 523. Test platform with deleted-message tombstones.
- [x] 524. Test platform with reaction events best-effort.
- [x] 525. Test platform-5 fixtures replay without network.
- [x] 526. Snapshot the platform-5 decision table.
- [x] 527. Verify no adapter claims support without a real caller.
- [x] 528. Add a no-mock audit for platform-5 code.
- [x] 529. Add a secret scan for platform-5 fixtures.
- [x] 530. Document platform-5 limits and residual risks.

## V53 — Messaging hardening 5 (531–540)

- [x] 531. Test messaging with quoted replies resolved.
- [x] 532. Test messaging with attachment virus-scan hooks stubbed.
- [x] 533. Test messaging with scheduled sends.
- [x] 534. Test messaging with do-not-disturb windows.
- [x] 535. Test messaging-5 fixtures replay without network.
- [x] 536. Snapshot the messaging-5 decision table.
- [x] 537. Verify no platform test touches the live network.
- [x] 538. Add a no-mock audit for messaging-5 code.
- [x] 539. Add a secret scan for messaging-5 fixtures.
- [x] 540. Document messaging-5 limits and residual risks.

## V54 — Seventh rollup (541–550)

- [x] 541. Add a V50–V53 evidence rollup.
- [x] 542. Reconcile the V45–V49 rollups with V50–V53.
- [x] 543. List every deferred executable check with its owner.
- [x] 544. Add a no-mock audit for batch/platform wave-five code.
- [x] 545. Add a secret scan for wave-five fixtures.
- [x] 546. Verify no adapter claims support without a real caller.
- [x] 547. Verify no platform test uses live credentials.
- [x] 548. Add a changelog entry for the wave-five edges.
- [x] 549. Add a static review matrix for tasks 501–550.
- [x] 550. Add a package acceptance check for wave-five work.

## V55 — Batch hardening 6 (551–560)

- [x] 551. Test batch with cron-triggered schedules.
- [x] 552. Test batch with webhook-triggered runs.
- [x] 553. Test batch with manual approval gates.
- [x] 554. Test batch with SLA deadlines and alerts.
- [x] 555. Test batch-6 fixtures replay without services.
- [x] 556. Snapshot the batch-6 decision table.
- [x] 557. Verify no batch code imports gateway server code.
- [x] 558. Add a no-mock audit for batch-6 code.
- [x] 559. Add a secret scan for batch-6 fixtures.
- [x] 560. Document batch-6 limits and residual risks.

## V56 — Webhook hardening 1 (561–570)

- [x] 561. Test webhook registration with secret rotation.
- [x] 562. Test webhook delivery retries with backoff.
- [x] 563. Test webhook signature verification enforced.
- [x] 564. Test webhook with replay attacks rejected.
- [x] 565. Test webhook-1 fixtures replay without network.
- [x] 566. Snapshot the webhook-1 decision table.
- [x] 567. Verify no webhook test touches the live network.
- [x] 568. Add a no-mock audit for webhook-1 code.
- [x] 569. Add a secret scan for webhook-1 fixtures.
- [x] 570. Document webhook-1 limits and residual risks.

## V57 — Receipts hardening 1 (571–580)

- [x] 571. Test delivery receipts tracked per message.
- [x] 572. Test read receipts best-effort without blocking.
- [x] 573. Test receipt ordering with out-of-order arrivals.
- [x] 574. Test receipt gaps detected and reported.
- [x] 575. Test receipts-1 fixtures replay without network.
- [x] 576. Snapshot the receipts-1 decision table.
- [x] 577. Verify no receipts test touches the live network.
- [x] 578. Add a no-mock audit for receipts-1 code.
- [x] 579. Add a secret scan for receipts-1 fixtures.
- [x] 580. Document receipts-1 limits and residual risks.

## V58 — Multiplatform hardening 1 (581–590)

- [x] 581. Test two adapters behind one router.
- [x] 582. Test cross-platform message forwarding redacted.
- [x] 583. Test per-platform caps enforced independently.
- [x] 584. Test platform outage isolates one adapter.
- [x] 585. Test multiplatform-1 fixtures replay without network.
- [x] 586. Snapshot the multiplatform-1 decision table.
- [x] 587. Verify no adapter claims support without a real caller.
- [x] 588. Add a no-mock audit for multiplatform-1 code.
- [x] 589. Add a secret scan for multiplatform-1 fixtures.
- [x] 590. Document multiplatform-1 limits and residual risks.

## V59 — Eighth rollup (591–600)

- [x] 591. Add a V55–V58 evidence rollup.
- [x] 592. Reconcile the V50–V54 rollups with V55–V58.
- [x] 593. List every deferred executable check with its owner.
- [x] 594. Add a no-mock audit for batch/webhook/receipts wave-five code.
- [x] 595. Add a secret scan for wave-five-b fixtures.
- [x] 596. Verify no adapter claims support without a real caller.
- [x] 597. Verify no platform test uses live credentials.
- [x] 598. Add a changelog entry for the wave-five-b edges.
- [x] 599. Add a static review matrix for tasks 551–600.
- [x] 600. Add a package acceptance check for wave-five-b work.

## V60 — Batch hardening 7 (601–610)

- [x] 601. Test batch with recurring schedules versioned.
- [x] 602. Test batch with timezone-aware fire times.
- [x] 603. Test batch-7 fixtures replay without services.
- [x] 604. Snapshot the batch-7 decision table.
- [x] 605. Verify no batch code imports gateway server code.
- [x] 606. Add a no-mock audit for batch-7 code.
- [x] 607. Add a secret scan for batch-7 fixtures.
- [x] 608. Document batch-7 limits and residual risks.
- [x] 609. Verify schedule edits re-baseline cleanly.
- [x] 610. Add a changelog entry for the batch-7 edges.

## V61 — Platform hardening 6 (611–620)

- [x] 611. Test platform with thread-safe client reuse.
- [x] 612. Test platform with connection pooling bounded.
- [x] 613. Test platform-6 fixtures replay without network.
- [x] 614. Snapshot the platform-6 decision table.
- [x] 615. Verify no adapter claims support without a real caller.
- [x] 616. Add a no-mock audit for platform-6 code.
- [x] 617. Add a secret scan for platform-6 fixtures.
- [x] 618. Document platform-6 limits and residual risks.
- [x] 619. Verify adapter errors typed per platform.
- [x] 620. Add a changelog entry for the platform-6 edges.

## V62 — Messaging hardening 6 (621–630)

- [x] 621. Test messaging with ephemeral messages expiring.
- [x] 622. Test messaging with pinned messages listed.
- [x] 623. Test messaging-6 fixtures replay without network.
- [x] 624. Snapshot the messaging-6 decision table.
- [x] 625. Verify no platform test touches the live network.
- [x] 626. Add a no-mock audit for messaging-6 code.
- [x] 627. Add a secret scan for messaging-6 fixtures.
- [x] 628. Document messaging-6 limits and residual risks.
- [x] 629. Verify edit history preserved typed.
- [x] 630. Add a changelog entry for the messaging-6 edges.

## V63 — Adapter matrix (631–640)

- [x] 631. Publish the adapter capability matrix.
- [x] 632. Verify each adapter row links a real caller.
- [x] 633. Verify matrix-3 cites per-adapter evidence.
- [x] 634. Test adapter-3 fixtures replay without network.
- [x] 635. Snapshot the adapter-matrix table.
- [x] 636. Verify no adapter claims support without a real caller.
- [x] 637. Add a no-mock audit for adapter-matrix code.
- [x] 638. Add a secret scan for adapter-matrix fixtures.
- [x] 639. Document adapter-matrix limits and residual risks.
- [x] 640. Add a changelog entry for the adapter matrix.

## V64 — Ninth rollup (641–650)

- [x] 641. Add a V60–V63 evidence rollup.
- [x] 642. Reconcile the V55–V59 rollups with V60–V63.
- [x] 643. List every deferred executable check with its owner.
- [x] 644. Add a no-mock audit for batch/platform wave-six code.
- [x] 645. Add a secret scan for wave-six fixtures.
- [x] 646. Verify no adapter claims support without a real caller.
- [x] 647. Verify no platform test uses live credentials.
- [x] 648. Add a changelog entry for the wave-six edges.
- [x] 649. Add a static review matrix for tasks 601–650.
- [x] 650. Add a package acceptance check for wave-six work.

## V65 — Scale hardening 1 (651–660)

- [x] 651. Test batch with 10k items paginated.
- [x] 652. Test trajectory with 10k events compacted.
- [x] 653. Test scale-1 fixtures replay without services.
- [x] 654. Snapshot the scale-1 decision table.
- [x] 655. Verify no scale test touches the live network.
- [x] 656. Add a no-mock audit for scale-1 code.
- [x] 657. Add a secret scan for scale-1 fixtures.
- [x] 658. Document scale-1 limits and residual risks.
- [x] 659. Verify memory caps hold under load notes.
- [x] 660. Add a changelog entry for the scale-1 edges.

## V66 — Reliability hardening 1 (661–670)

- [x] 661. Test adapter reconnect storms debounced.
- [x] 662. Test batch worker crashes restart cleanly.
- [x] 663. Test reliability-1 fixtures replay without services.
- [x] 664. Snapshot the reliability-1 decision table.
- [x] 665. Verify no reliability test uses live credentials.
- [x] 666. Add a no-mock audit for reliability-1 code.
- [x] 667. Add a secret scan for reliability-1 fixtures.
- [x] 668. Document reliability-1 limits and residual risks.
- [x] 669. Verify failure modes mapped typed.
- [x] 670. Add a changelog entry for the reliability-1 edges.

## V67 — Docs sweep (671–680)

- [x] 671. Document every batch error with recovery steps.
- [x] 672. Document every platform error with retry guidance.
- [x] 673. Document adapter setup per platform.
- [x] 674. Verify docs-1 examples replay from fixtures.
- [x] 675. Snapshot the docs-sweep table.
- [x] 676. Verify no docs example uses live credentials.
- [x] 677. Add a no-mock audit for docs-1 code samples.
- [x] 678. Add a secret scan for docs-1 fixtures.
- [x] 679. Publish the docs-sweep evidence.
- [x] 680. Add a changelog entry for the docs sweep.

## V68 — Audit sweep (681–690)

- [x] 681. Audit all batch error types typed.
- [x] 682. Audit all platform caps in one table.
- [x] 683. Audit all redaction paths cover new fields.
- [x] 684. Audit all fixtures for secret leakage.
- [x] 685. Audit all adapters link real callers.
- [x] 686. Snapshot the audit-sweep table.
- [x] 687. Verify no audit target uses live credentials.
- [x] 688. Add a no-mock audit for the audit-sweep itself.
- [x] 689. Publish the audit-sweep evidence.
- [x] 690. Document audit-sweep limits and residual risks.

## V69 — Lane completion rollup (691–700)

- [x] 691. Add a V65–V68 evidence rollup.
- [x] 692. Reconcile all V rollups 1–700.
- [x] 693. List every deferred executable check with its owner.
- [x] 694. Add a no-mock audit for all batch/platform code.
- [x] 695. Add a secret scan for all batch/platform fixtures.
- [x] 696. Verify no adapter claims support without a real caller.
- [x] 697. Verify no platform test uses live credentials.
- [x] 698. Add a changelog entry for the completion wave.
- [x] 699. Add a static review matrix for all 700 tasks.
- [x] 700. Publish the lane completion report for batch and platforms.
