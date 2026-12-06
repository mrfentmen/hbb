# Hermes — 400 tasks

Owner: Hermes. Branch prefix: `agent/hermes/`.
Read [`RULES.md`](../RULES.md), [`ASSIGNMENTS.md`](ASSIGNMENTS.md), [`SPEC.md`](../SPEC.md),
and [`research/option-b/week-one.md`](../research/option-b/week-one.md) first.

Owned paths: `verification/**`, `crates/hermes-gateway/**`,
`crates/hermes-cron/**`, `crates/hermes-acp/**`.

## Independence rule

Oracle tasks use the pinned upstream tree and committed fixtures. Gateway,
cron, and ACP tasks own their protocol types and test doubles. No task waits on
another lane's unmerged branch; use `hermes-config`, `hermes-providers`, and
`hermes-state` as already merged. Live evidence tasks that need the M1 runtime
record `blocked`, never a fake pass.

No production code in the M1 lanes.

> **Execution disabled:** re-read `RULES.md` §0.1 before every task. Do not run
> `cargo`, tests, scripts, binaries, package managers, the oracle, fixture
> servers, or project code. Write fixtures and evidence; CI or Buffy runs them.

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

## H0 — Oracle harness (1–10)

- [x] 1. Keep one documented oracle command for tests, capture, and all.
- [x] 2. Record the Python version and pin commit in every run log.
- [x] 3. Add a preflight check for the pinned tree and venv.
- [x] 4. Fail with a typed error when the pin tree is missing.
- [x] 5. Run the M1 upstream config tests and record pass/fail.
- [x] 6. Run the M1 session/state tests and record pass/fail.
- [x] 7. Run the M1 provider/prompt tests and record pass/fail.
- [x] 8. Run the M1 tool tests and record pass/fail.
- [x] 9. Publish per-file counts, not only a total.
- [x] 10. Add a rerun check that reproduces identical logs.

## H1 — Fixtures and redaction (11–20)

- [x] 11. Capture a prompt fixture from a fresh temp home.
- [x] 12. Capture a provider request fixture with no HTTP.
- [x] 13. Capture a tool fixture for terminal, read, and todo.
- [x] 14. Redact API keys, bearer tokens, cookies, and query credentials.
- [x] 15. Redact temp paths, home paths, and user names.
- [x] 16. Fail redaction when the result is not valid JSON.
- [x] 17. Add a negative scan test that must trip on a planted key.
- [x] 18. Scan every fixture for secrets before commit.
- [x] 19. Store provenance for every fixture: script, pin, inputs.
- [x] 20. Verify fixture regeneration is byte-identical.

## H2 — Rust versus oracle (21–30)

- [x] 21. Compare prompt slot order and the joined prompt.
- [x] 22. Compare prompt truncation metadata and reported budgets.
- [x] 23. Compare provider request body shape and headers.
- [x] 24. Compare streamed text, reasoning, usage, and finish events.
- [x] 25. Compare typed error classes for 401, 429, 402, and 5xx.
- [x] 26. Compare terminal argv, cwd, output, and truncation.
- [x] 27. Compare read ranges, binary detection, and caps.
- [x] 28. Compare todo write/read-back and ordering.
- [x] 29. Compare CLI stdout, stderr, and exit codes where the binary exists.
- [x] 30. Report the first differing field without patching either side.

## H3 — Live evidence (31–40)

- [ ] 31. Run one live one-shot turn and record the exact command.
- [ ] 32. Redact the live output before storing it.
- [ ] 33. Run one approval-denied turn and record the denial.
- [ ] 34. Run one approval-allowed terminal turn and record the result.
- [ ] 35. Create, list, and resume one session on a disposable DB.
- [ ] 36. Record transcript shape and usage counts.
- [ ] 37. Exercise auth, rate-limit, timeout, and cancel error mapping.
- [ ] 38. Publish `verification/week-one.md` with pass/blocked/fail.
- [x] 39. Mark missing credentials as blocked, never passed.
- [x] 40. Add a rerun checklist for the live evidence.

## H4 — Gateway contract (41–50)

- [x] 41. Freeze the gateway handshake and capability message.
- [x] 42. Freeze session create, resume, list, and history shapes.
- [x] 43. Freeze prompt submit, stream event, and interrupt shapes.
- [x] 44. Freeze approval, clarify, and server-request replies.
- [x] 45. Freeze error codes and reconnect behavior.
- [x] 46. Document protocol version negotiation.
- [x] 47. Add golden JSON fixtures for every message type.
- [x] 48. Add a compatibility test against the installed client schema.
- [x] 49. Reject unknown message types with a typed error.
- [x] 50. Publish the protocol contract in `verification/`.

## H5 — Gateway server (51–60)

- [ ] 51. Implement the listener and authenticated handshake.
- [ ] 52. Implement capability reporting from real crate features.
- [ ] 53. Implement session create/resume/list/history.
- [ ] 54. Implement prompt submit and stream fan-out.
- [ ] 55. Implement interrupt and stream shutdown.
- [ ] 56. Implement approvals and clarify round trips.
- [ ] 57. Implement reconnect with replay from a sequence id.
- [ ] 58. Add a real-client attach test.
- [ ] 59. Add a malformed-frame and oversized-frame test.
- [ ] 60. Add a slow-consumer and disconnect test.

## H6 — Cron (61–70)

- [x] 61. Freeze the cron job schema and schedule syntax.
- [x] 62. Implement timezone-aware next-fire calculation.
- [x] 63. Implement the scheduler loop with no drift accumulation.
- [x] 64. Implement overlap policy: skip, queue, or replace.
- [x] 65. Persist run history with status and duration.
- [x] 66. Implement failure retry with a bounded budget.
- [x] 67. Add tests for DST, leap day, and timezone changes.
- [x] 68. Add tests for overlap and missed-run recovery.
- [x] 69. Add a real local job that fires on a short schedule.
- [x] 70. Publish cron evidence with exact commands.

## H7 — ACP (71–80)

- [x] 71. Freeze the ACP method surface from the installed adapter.
- [x] 72. Implement initialize and capability negotiation.
- [x] 73. Implement new session and load session.
- [x] 74. Implement prompt submit and streamed updates.
- [x] 75. Implement tool-call notifications and results.
- [x] 76. Implement permission request and denial defaults.
- [x] 77. Implement cancel and session close.
- [x] 78. Add an IDE-style client fixture test.
- [x] 79. Add a permission-denied test.
- [ ] 80. Publish ACP evidence with a real session.

## H8 — Security and performance (81–90)

- [x] 81. Audit gateway logs for secret leakage.
- [x] 82. Audit cron logs and run history for payload leakage.
- [x] 83. Audit ACP logs for prompt and credential leakage.
- [ ] 84. Add a max-frame and max-payload test for each server.
- [ ] 85. Add auth failure and replay tests.
- [ ] 86. Measure gateway startup and first-event latency.
- [ ] 87. Measure cron scheduling jitter.
- [ ] 88. Measure ACP session open latency.
- [ ] 89. Add resource cleanup tests for disconnect and cancel.
- [ ] 90. Publish performance numbers with machine and date.

## H9 — Release evidence (91–100)

- [x] 91. Add one command that runs every Hermes gate.
- [x] 92. Publish a pass/blocked/fail matrix per surface.
- [x] 93. Record known gaps without promoting partial work.
- [x] 94. Add compatibility notes for clients and adapters.
- [x] 95. Add a changelog entry for each shipped surface.
- [x] 96. Add a release checklist for gateway, cron, and ACP.
- [x] 97. Verify clean-clone reproduction of the oracle.
- [x] 98. Verify fixture scans on a clean checkout.
- [x] 99. Audit no-mock and secret scans for owned paths.
- [x] 100. Re-run workspace fmt, clippy, and tests; record output.

## H10 — Gateway hardening (101–110)

- [ ] 101. Fuzz gateway frame parsing with malformed frames.
- [ ] 102. Test oversized payload rejection before buffering.
- [ ] 103. Test unknown-method handling with a typed error.
- [ ] 104. Test concurrent sessions with isolated state.
- [ ] 105. Test session cleanup after abrupt disconnect.
- [ ] 106. Audit gateway error text for leaked paths and secrets.
- [ ] 107. Test auth-token expiry mid-session.
- [ ] 108. Test rapid reconnect without session duplication.
- [ ] 109. Snapshot the gateway protocol error catalog.
- [ ] 110. Publish gateway hardening evidence.

## H11 — Cron hardening (111–120)

- [ ] 111. Test overlapping run prevention for the same job.
- [ ] 112. Test missed-run catch-up policy.
- [ ] 113. Test timezone transitions for scheduled jobs.
- [ ] 114. Test run-history rotation and caps.
- [ ] 115. Audit cron logs for payload and secret leakage.
- [ ] 116. Test job timeout and forced termination.
- [ ] 117. Test scheduler restart with persisted jobs.
- [ ] 118. Test disabled-job semantics.
- [ ] 119. Snapshot the cron status and history schema.
- [ ] 120. Publish cron hardening evidence.

## H12 — ACP hardening (121–130)

- [ ] 121. Test ACP capability renegotiation.
- [ ] 122. Test session load with a missing session id.
- [ ] 123. Test prompt submit after session close.
- [ ] 124. Test tool-call notification ordering.
- [ ] 125. Test permission-request timeout defaults to deny.
- [ ] 126. Audit ACP transcripts for credential leakage.
- [ ] 127. Test cancel during a streamed update.
- [ ] 128. Test client disconnect with an open session.
- [ ] 129. Snapshot the ACP error catalog.
- [ ] 130. Publish ACP hardening evidence.

## H13 — Cross-surface evidence (131–140)

- [ ] 131. Compare gateway, cron, and ACP auth handling.
- [ ] 132. Compare redaction behavior across all three surfaces.
- [ ] 133. Compare shutdown and cleanup behavior.
- [ ] 134. Record a cross-surface failure-mode matrix.
- [ ] 135. Test fixture reuse without cross-surface leakage.
- [ ] 136. Verify scan tooling covers all three surfaces.
- [ ] 137. Record latency numbers on one machine with date.
- [ ] 138. Document which surfaces are contract-only versus runtime.
- [ ] 139. Mark every untested path blocked, never passed.
- [ ] 140. Publish the cross-surface evidence rollup.

## H14 — Verification rollup (141–150)

- [ ] 141. Add an H0–H9 evidence rollup.
- [ ] 142. Add an H10–H13 evidence rollup.
- [ ] 143. List every deferred executable check with its owner.
- [ ] 144. Verify the oracle reproduces from a clean clone.
- [ ] 145. Add a fixture-inventory audit.
- [ ] 146. Add a no-mock audit for verification-owned paths.
- [ ] 147. Add a secret scan for all verification fixtures.
- [ ] 148. Add a changelog entry for the verification work.
- [ ] 149. Add a static review matrix for all 200 tasks.
- [ ] 150. Add a package acceptance matrix for verification.

Acceptance per task: its command and raw result are recorded. Package
acceptance: the oracle is reproducible, fixtures are clean, and every shipped
surface has a real-client or real-job test.

## H15 — Gateway runtime probes (151–160)

- [ ] 151. Probe gateway handshake against a fixture server.
- [ ] 152. Probe session create/resume against recorded fixtures.
- [ ] 153. Probe prompt submit/stream against recorded fixtures.
- [ ] 154. Record approval round-trip latency with date and machine.
- [ ] 155. Probe unknown-method handling (-32601) with fixtures.
- [ ] 156. Probe reconnect replay ordering with fixtures.
- [ ] 157. Record which gateway methods are contract-only versus probed.
- [ ] 158. Add a no-mock audit for gateway probe code.
- [ ] 159. Add a secret scan for all gateway probe fixtures.
- [ ] 160. Publish the gateway probe matrix.

## H16 — Cron runtime evidence (161–170)

- [ ] 161. Record a real cron job schedule/trigger cycle with evidence.
- [ ] 162. Record missed-tick and catch-up behavior with fixtures.
- [ ] 163. Record cron health endpoint responses with dates.
- [ ] 164. Compare cron auth handling against gateway auth.
- [ ] 165. Record cron cleanup behavior on job delete.
- [ ] 166. Mark every unprobed cron path blocked, not passed.
- [ ] 167. Add a no-mock audit for cron evidence code.
- [ ] 168. Add a secret scan for all cron fixtures.
- [ ] 169. Record cron failure-mode matrix.
- [ ] 170. Publish the cron runtime evidence rollup.

## H17 — ACP runtime evidence (171–180)

- [ ] 171. Replay ACP golden fixtures against the frozen surface.
- [ ] 172. Record ACP method coverage with per-method verdicts.
- [ ] 173. Record ACP error-path fixtures for every error code.
- [ ] 174. Compare ACP redaction against gateway redaction.
- [ ] 175. Record ACP fixture freshness dates and pin.
- [ ] 176. Mark every untested ACP method blocked, not passed.
- [ ] 177. Add a no-mock audit for ACP evidence code.
- [ ] 178. Add a secret scan for all ACP fixtures.
- [ ] 179. Record the ACP failure-mode matrix.
- [ ] 180. Publish the ACP runtime evidence rollup.

## H18 — Ledger and docs hardening (181–190)

- [ ] 181. Reconcile the conversion ledger against the current tree.
- [ ] 182. Audit every PROVENANCE.md for pin, date, and scope.
- [ ] 183. Verify all fixture JSON parses with a committed script.
- [ ] 184. Record per-surface fixture counts with dates.
- [ ] 185. Document the fixture freshness policy.
- [ ] 186. Add a broken-link audit for verification docs.
- [ ] 187. Record the oracle runtime on one machine with date.
- [ ] 188. Mark stale-ledger rows blocked until re-verified.
- [ ] 189. Add a changelog entry for the ledger work.
- [ ] 190. Publish the ledger audit rollup.

## H19 — Second verification rollup (191–200)

- [ ] 191. Add an H15–H18 evidence rollup.
- [ ] 192. Reconcile the H0–H14 rollups with H15–H18.
- [ ] 193. List every deferred executable check with its owner.
- [ ] 194. Verify the oracle reproduces from a clean clone.
- [ ] 195. Add a fixture-inventory audit for the new surfaces.
- [ ] 196. Add a no-mock audit for verification-owned paths.
- [ ] 197. Add a secret scan for all verification fixtures.
- [ ] 198. Add a changelog entry for the verification work.
- [ ] 199. Add a static review matrix for all 250 tasks.
- [ ] 200. Add a package acceptance matrix for verification.

## H20 — Gateway probe hardening (201–210)

- [ ] 201. Probe every gateway method family with a recorded fixture.
- [ ] 202. Record unknown-method and malformed-frame rejections.
- [ ] 203. Probe approval round-trip with redaction verified.
- [ ] 204. Probe session resume after server restart with fixtures.
- [ ] 205. Snapshot the gateway probe coverage table.
- [ ] 206. Mark every unprobed method blocked, not passed.
- [ ] 207. Add a no-mock audit for probe code.
- [ ] 208. Add a secret scan for all probe fixtures.
- [ ] 209. Record probe machine, date, and pin with every run.
- [ ] 210. Publish the gateway probe rollup.

## H21 — Cron probe hardening (211–220)

- [ ] 211. Probe schedule trigger with a recorded fixture.
- [ ] 212. Probe missed-tick catch-up with fixtures.
- [ ] 213. Probe overlap policies with fixtures.
- [ ] 214. Probe retry ladder with a bounded fixture run.
- [ ] 215. Snapshot the cron probe coverage table.
- [ ] 216. Mark every unprobed cron path blocked, not passed.
- [ ] 217. Add a no-mock audit for cron probe code.
- [ ] 218. Add a secret scan for all cron probe fixtures.
- [ ] 219. Record probe machine, date, and pin with every run.
- [ ] 220. Publish the cron probe rollup.

## H22 — ACP probe hardening (221–230)

- [ ] 221. Probe ACP initialize negotiation with fixtures.
- [ ] 222. Probe session new/load with golden fixtures.
- [ ] 223. Probe prompt submit with streamed updates recorded.
- [ ] 224. Probe permission request/denial round trips.
- [ ] 225. Snapshot the ACP probe coverage table.
- [ ] 226. Mark every unprobed ACP method blocked, not passed.
- [ ] 227. Add a no-mock audit for ACP probe code.
- [ ] 228. Add a secret scan for all ACP probe fixtures.
- [ ] 229. Record probe machine, date, and pin with every run.
- [ ] 230. Publish the ACP probe rollup.

## H23 — Fixture lifecycle (231–240)

- [ ] 231. Record fixture freshness dates for every surface.
- [ ] 232. Re-record stale fixtures against the current pin.
- [ ] 233. Document the fixture refresh cadence.
- [ ] 234. Audit fixture provenance files for pin and scope.
- [ ] 235. Snapshot per-surface fixture counts with dates.
- [ ] 236. Mark unrefreshable fixtures blocked, not passed.
- [ ] 237. Add a no-mock audit for fixture tooling.
- [ ] 238. Add a secret scan for all refreshed fixtures.
- [ ] 239. Record the refresh machine, date, and pin.
- [ ] 240. Publish the fixture lifecycle rollup.

## H24 — Third verification rollup (241–250)

- [ ] 241. Add an H20–H23 evidence rollup.
- [ ] 242. Reconcile the H0–H19 rollups with H20–H23.
- [ ] 243. List every deferred executable check with its owner.
- [ ] 244. Verify the oracle reproduces from a clean clone.
- [ ] 245. Add a fixture-inventory audit for the new surfaces.
- [ ] 246. Add a no-mock audit for verification-owned paths.
- [ ] 247. Add a secret scan for all verification fixtures.
- [ ] 248. Add a changelog entry for the verification work.
- [ ] 249. Add a static review matrix for all 300 tasks.
- [ ] 250. Add a package acceptance matrix for verification.

## H25 — Second gateway probe wave (251–260)

- [ ] 251. Probe error-code paths with recorded fixtures.
- [ ] 252. Probe reconnect ordering with fixtures.
- [ ] 253. Probe capability re-advertisement on reconnect.
- [ ] 254. Record per-method latency with machine and date.
- [ ] 255. Snapshot the extended probe coverage table.
- [ ] 256. Mark every still-unprobed method blocked, not passed.
- [ ] 257. Add a no-mock audit for probe code.
- [ ] 258. Add a secret scan for all probe fixtures.
- [ ] 259. Record probe pin and upstream paths cited.
- [ ] 260. Publish the second gateway probe rollup.

## H26 — Second cron probe wave (261–270)

- [ ] 261. Probe retry-ladder exhaustion with fixtures.
- [ ] 262. Probe run-history pagination with fixtures.
- [ ] 263. Probe overlapping-job policies with fixtures.
- [ ] 264. Record cron probe latency with machine and date.
- [ ] 265. Snapshot the extended cron coverage table.
- [ ] 266. Mark every still-unprobed cron path blocked, not passed.
- [ ] 267. Add a no-mock audit for cron probe code.
- [ ] 268. Add a secret scan for all cron probe fixtures.
- [ ] 269. Record probe pin and upstream paths cited.
- [ ] 270. Publish the second cron probe rollup.

## H27 — Second ACP probe wave (271–280)

- [ ] 271. Probe cancel and session-close paths with fixtures.
- [ ] 272. Probe tool-call notification shapes.
- [ ] 273. Probe permission-denial defaults matrix.
- [ ] 274. Record ACP probe latency with machine and date.
- [ ] 275. Snapshot the extended ACP coverage table.
- [ ] 276. Mark every still-unprobed ACP method blocked, not passed.
- [ ] 277. Add a no-mock audit for ACP probe code.
- [ ] 278. Add a secret scan for all ACP probe fixtures.
- [ ] 279. Record probe pin and upstream paths cited.
- [ ] 280. Publish the second ACP probe rollup.

## H28 — Ledger automation (281–290)

- [ ] 281. Automate ledger regeneration with one committed command.
- [ ] 282. Audit ledger rows against the current tree.
- [ ] 283. Record ledger run machine, date, and pin.
- [ ] 284. Document the ledger refresh cadence.
- [ ] 285. Snapshot ledger outputs with fixtures.
- [ ] 286. Mark stale rows blocked until re-verified.
- [ ] 287. Add a no-mock audit for ledger tooling.
- [ ] 288. Add a secret scan for ledger fixtures.
- [ ] 289. Publish the ledger automation rollup.
- [ ] 290. Add a changelog entry for the ledger work.

## H29 — Third verification rollup (291–300)

- [ ] 291. Add an H25–H28 evidence rollup.
- [ ] 292. Reconcile the H0–H24 rollups with H25–H28.
- [ ] 293. List every deferred executable check with its owner.
- [ ] 294. Verify the oracle reproduces from a clean clone.
- [ ] 295. Add a fixture-inventory audit for the new surfaces.
- [ ] 296. Add a no-mock audit for verification-owned paths.
- [ ] 297. Add a secret scan for all verification fixtures.
- [ ] 298. Add a changelog entry for the verification work.
- [ ] 299. Add a static review matrix for all 350 tasks.
- [ ] 300. Add a package acceptance matrix for verification.

## H30 — Redaction audit wave two (301–310)

- [ ] 301. Re-audit gateway fixtures for credential leakage.
- [ ] 302. Re-audit cron fixtures for credential leakage.
- [ ] 303. Re-audit ACP fixtures for credential leakage.
- [ ] 304. Audit probe scripts for hardcoded secrets.
- [ ] 305. Snapshot the second redaction matrix.
- [ ] 306. Mark any leaking fixture blocked until re-redacted.
- [ ] 307. Add a no-mock audit for redaction tooling.
- [ ] 308. Add a secret scan for all re-audited fixtures.
- [ ] 309. Record audit machine, date, and pin.
- [ ] 310. Publish the second redaction rollup.

## H31 — Compatibility notes wave two (311–320)

- [ ] 311. Record client-visible changes since the first notes.
- [ ] 312. Record adapter-visible changes with examples.
- [ ] 313. Document deprecations with migration paths.
- [ ] 314. Snapshot the compatibility table with dates.
- [ ] 315. Mark unverified claims blocked, not passed.
- [ ] 316. Verify notes match the frozen contracts.
- [ ] 317. Add a no-mock audit for notes tooling.
- [ ] 318. Add a secret scan for notes fixtures.
- [ ] 319. Publish the second compatibility rollup.
- [ ] 320. Add a changelog entry for the notes work.

## H32 — Oracle harness hardening (321–330)

- [ ] 321. Pin the oracle venv python version with a check.
- [ ] 322. Test preflight failure on a missing pin tree.
- [ ] 323. Test preflight failure on a wrong python version.
- [ ] 324. Snapshot preflight outputs with fixtures.
- [ ] 325. Document the oracle setup procedure.
- [ ] 326. Mark unrunnable setups blocked, not passed.
- [ ] 327. Add a no-mock audit for harness scripts.
- [ ] 328. Add a secret scan for harness fixtures.
- [ ] 329. Record harness machine, date, and pin.
- [ ] 330. Publish the harness hardening rollup.

## H33 — Failure-mode matrices (331–340)

- [ ] 331. Record gateway failure modes with fixtures.
- [ ] 332. Record cron failure modes with fixtures.
- [ ] 333. Record ACP failure modes with fixtures.
- [ ] 334. Record oracle failure modes with fixtures.
- [ ] 335. Snapshot the cross-surface failure matrix.
- [ ] 336. Mark untestable modes blocked, not passed.
- [ ] 337. Add a no-mock audit for matrix tooling.
- [ ] 338. Add a secret scan for matrix fixtures.
- [ ] 339. Record matrix machine, date, and pin.
- [ ] 340. Publish the failure-mode rollup.

## H34 — Fourth verification rollup (341–350)

- [ ] 341. Add an H30–H33 evidence rollup.
- [ ] 342. Reconcile the H0–H29 rollups with H30–H33.
- [ ] 343. List every deferred executable check with its owner.
- [ ] 344. Verify the oracle reproduces from a clean clone.
- [ ] 345. Add a fixture-inventory audit for the new surfaces.
- [ ] 346. Add a no-mock audit for verification-owned paths.
- [ ] 347. Add a secret scan for all verification fixtures.
- [ ] 348. Add a changelog entry for the verification work.
- [ ] 349. Add a static review matrix for all 350 tasks.
- [ ] 350. Add a package acceptance matrix for verification.

## H35 — Oracle compatibility wave (351–360)

- [ ] 351. Record oracle pass/fail on the newest pinned module set.
- [ ] 352. Diff fixture inventory against the previous pin; document deltas.
- [ ] 353. Add a compatibility note for version-skewed clients.
- [ ] 354. Verify redaction covers the new fixture fields.
- [ ] 355. Snapshot the oracle compat table.
- [ ] 356. Verify no oracle fixture contains a secret.
- [ ] 357. Add a no-mock audit for oracle wave-two fixtures.
- [ ] 358. Publish the compat evidence with exact commands.
- [ ] 359. Document oracle wave-two limits and residual risks.
- [ ] 360. Add a changelog entry for the oracle compat wave.

## H36 — Gateway edge verification (361–370)

- [ ] 361. Verify handshake rejects unknown protocol versions typed.
- [ ] 362. Verify session resume with an unknown id returns typed.
- [ ] 363. Verify interrupt mid-stream leaves no orphaned turn.
- [ ] 364. Verify approval-denied prompts never reach the provider.
- [ ] 365. Verify error codes match the frozen contract for five modes.
- [ ] 366. Snapshot the gateway edge table.
- [ ] 367. Add a no-mock audit for gateway edge fixtures.
- [ ] 368. Add a secret scan for gateway edge fixtures.
- [ ] 369. Publish the gateway edge evidence with exact commands.
- [ ] 370. Document gateway edge limits and residual risks.

## H37 — Cron edge verification (371–380)

- [ ] 371. Verify schedule parse rejects five malformed inputs typed.
- [ ] 372. Verify next-fire across a DST fold with fixture timestamps.
- [ ] 373. Verify overlap skip/queue/replace with fixture histories.
- [ ] 374. Verify missed-run recovery classifies on_time/late/catch_up.
- [ ] 375. Verify cron evidence commands reproduce on a clean checkout.
- [ ] 376. Snapshot the cron edge table.
- [ ] 377. Add a no-mock audit for cron edge fixtures.
- [ ] 378. Add a secret scan for cron edge fixtures.
- [ ] 379. Publish the cron edge evidence with exact commands.
- [ ] 380. Document cron edge limits and residual risks.

## H38 — ACP edge verification (381–390)

- [ ] 381. Verify initialize rejects an unknown client version typed.
- [ ] 382. Verify session close releases resources with no leak.
- [ ] 383. Verify cancel mid-prompt stops streaming.
- [ ] 384. Verify permission-denied defaults for five destructive actions.
- [ ] 385. Verify the ACP evidence session replays from fixtures.
- [ ] 386. Snapshot the ACP edge table.
- [ ] 387. Add a no-mock audit for ACP edge fixtures.
- [ ] 388. Add a secret scan for ACP edge fixtures.
- [ ] 389. Publish the ACP edge evidence with exact commands.
- [ ] 390. Document ACP edge limits and residual risks.

## H39 — Fifth verification rollup (391–400)

- [ ] 391. Add an H35–H38 evidence rollup.
- [ ] 392. Reconcile the H0–H34 rollups with H35–H38.
- [ ] 393. List every deferred executable check with its owner.
- [ ] 394. Verify the oracle reproduces from a clean clone.
- [ ] 395. Add a fixture-inventory audit for the new surfaces.
- [ ] 396. Add a no-mock audit for verification-owned paths.
- [ ] 397. Add a secret scan for all verification fixtures.
- [ ] 398. Add a changelog entry for the verification work.
- [ ] 399. Add a static review matrix for all 400 tasks.
- [ ] 400. Add a package acceptance matrix for verification.
