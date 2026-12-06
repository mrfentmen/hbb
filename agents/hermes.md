# Hermes — 2500 tasks (verification only: no production Rust)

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
- [x] 38. Publish `verification/week-one.md` with pass/blocked/fail.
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

- [x] 51. Implement the listener and authenticated handshake.
- [x] 52. Implement capability reporting from real crate features.
- [x] 53. Implement session create/resume/list/history.
- [x] 54. Implement prompt submit and stream fan-out.
- [x] 55. Implement interrupt and stream shutdown.
- [x] 56. Implement approvals and clarify round trips.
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

- [x] 111. Test overlapping run prevention for the same job.
- [x] 112. Test missed-run catch-up policy.
- [x] 113. Test timezone transitions for scheduled jobs.
- [x] 114. Test run-history rotation and caps.
- [x] 115. Audit cron logs for payload and secret leakage.
- [x] 116. Test job timeout and forced termination.
- [x] 117. Test scheduler restart with persisted jobs.
- [x] 118. Test disabled-job semantics.
- [x] 119. Snapshot the cron status and history schema.
- [x] 120. Publish cron hardening evidence.

## H12 — ACP hardening (121–130)

- [x] 121. Test ACP capability renegotiation.
- [x] 122. Test session load with a missing session id.
- [x] 123. Test prompt submit after session close.
- [x] 124. Test tool-call notification ordering.
- [x] 125. Test permission-request timeout defaults to deny.
- [x] 126. Audit ACP transcripts for credential leakage.
- [x] 127. Test cancel during a streamed update.
- [x] 128. Test client disconnect with an open session.
- [x] 129. Snapshot the ACP error catalog.
- [x] 130. Publish ACP hardening evidence.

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

- [x] 141. Add an H0–H9 evidence rollup.
- [x] 142. Add an H10–H13 evidence rollup.
- [x] 143. List every deferred executable check with its owner.
- [x] 144. Verify the oracle reproduces from a clean clone.
- [x] 145. Add a fixture-inventory audit.
- [x] 146. Add a no-mock audit for verification-owned paths.
- [x] 147. Add a secret scan for all verification fixtures.
- [x] 148. Changelog entry for the verification work (in CHANGELOG 2026-12-06 wave entry).
- [x] 149. Add a static review matrix for all 200 tasks.
- [x] 150. Add a package acceptance matrix for verification.

Acceptance per task: its command and raw result are recorded. Package
acceptance: the oracle is reproducible, fixtures are clean, and every shipped
surface has a real-client or real-job test.

## H15 — Gateway runtime probes (151–160)

- [x] 151. Probe gateway handshake against a fixture server.
- [x] 152. Probe session create/resume against recorded fixtures.
- [x] 153. Probe prompt submit/stream against recorded fixtures.
- [ ] 154. Record approval round-trip latency with date and machine.
- [x] 155. Probe unknown-method handling (-32601) with fixtures.
- [x] 156. Probe reconnect replay ordering with fixtures.
- [x] 157. Record which gateway methods are contract-only versus probed.
- [x] 158. Add a no-mock audit for gateway probe code.
- [x] 159. Add a secret scan for all gateway probe fixtures.
- [x] 160. Publish the gateway probe matrix.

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

- [x] 181. Reconcile the conversion ledger against the current tree.
- [x] 182. Audit every PROVENANCE.md for pin, date, and scope.
- [x] 183. Verify all fixture JSON parses with a committed script.
- [x] 184. Record per-surface fixture counts with dates.
- [x] 185. Document the fixture freshness policy.
- [x] 186. Add a broken-link audit for verification docs.
- [x] 187. Record the oracle runtime on one machine with date.
- [x] 188. Mark stale-ledger rows blocked until re-verified.
- [x] 189. Add a changelog entry for the ledger work.
- [x] 190. Publish the ledger audit rollup.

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

- [x] 301. Re-audit gateway fixtures for credential leakage.
- [x] 302. Re-audit cron fixtures for credential leakage.
- [x] 303. Re-audit ACP fixtures for credential leakage.
- [x] 304. Audit probe scripts for hardcoded secrets.
- [x] 305. Snapshot the second redaction matrix.
- [x] 306. Mark any leaking fixture blocked until re-redacted.
- [x] 307. Add a no-mock audit for redaction tooling.
- [x] 308. Add a secret scan for all re-audited fixtures.
- [x] 309. Record audit machine, date, and pin.
- [x] 310. Publish the second redaction rollup.

## H31 — Compatibility notes wave two (311–320)

- [x] 311. Record client-visible changes since the first notes.
- [x] 312. Record adapter-visible changes with examples.
- [x] 313. Document deprecations with migration paths.
- [x] 314. Snapshot the compatibility table with dates.
- [x] 315. Mark unverified claims blocked, not passed.
- [x] 316. Verify notes match the frozen contracts.
- [x] 317. Add a no-mock audit for notes tooling.
- [x] 318. Add a secret scan for notes fixtures.
- [x] 319. Publish the second compatibility rollup.
- [x] 320. Add a changelog entry for the notes work.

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

## H40 — Oracle wave three (401–410)

- [ ] 401. Re-run the oracle against the newest pin; record pass/fail.
- [ ] 402. Verify new week-one modules have fixtures or documented gaps.
- [ ] 403. Pin the per-module pass counts for the new pin.
- [ ] 404. Verify rerun determinism on the new pin.
- [ ] 405. Record the Python version and env for the new pin.
- [ ] 406. Snapshot the oracle wave-three table.
- [ ] 407. Verify no new fixture contains a secret.
- [ ] 408. Add a no-mock audit for oracle wave-three fixtures.
- [ ] 409. Publish the oracle wave-three evidence with commands.
- [ ] 410. Document oracle wave-three limits and residual risks.

## H41 — Gateway verification two (411–420)

- [ ] 411. Verify session list redacts prompt content.
- [ ] 412. Verify history export preserves event order.
- [ ] 413. Verify reconnect resumes without replaying tool calls.
- [ ] 414. Verify malformed client frames rejected typed.
- [ ] 415. Verify gateway fixtures replay from committed files.
- [ ] 416. Snapshot the gateway-2 verification table.
- [ ] 417. Add a no-mock audit for gateway-2 fixtures.
- [ ] 418. Add a secret scan for gateway-2 fixtures.
- [ ] 419. Publish the gateway-2 evidence with exact commands.
- [ ] 420. Document gateway-2 limits and residual risks.

## H42 — Cron verification two (421–430)

- [ ] 421. Verify cron history survives restarts via fixtures.
- [ ] 422. Verify retry budgets cap attempts in fixture replays.
- [ ] 423. Verify DST spring-forward skips the missing hour.
- [ ] 424. Verify DST fall-back fires once per wall-clock intent.
- [ ] 425. Verify cron fixtures replay from committed files.
- [ ] 426. Snapshot the cron-2 verification table.
- [ ] 427. Add a no-mock audit for cron-2 fixtures.
- [ ] 428. Add a secret scan for cron-2 fixtures.
- [ ] 429. Publish the cron-2 evidence with exact commands.
- [ ] 430. Document cron-2 limits and residual risks.

## H43 — ACP verification two (431–440)

- [ ] 431. Verify ACP sessions isolate state per session id.
- [ ] 432. Verify ACP tool-call results stream in order.
- [ ] 433. Verify ACP permission prompts include the redacted command.
- [ ] 434. Verify ACP fixtures replay from committed files.
- [ ] 435. Verify unknown ACP methods rejected typed.
- [ ] 436. Snapshot the ACP-2 verification table.
- [ ] 437. Add a no-mock audit for ACP-2 fixtures.
- [ ] 438. Add a secret scan for ACP-2 fixtures.
- [ ] 439. Publish the ACP-2 evidence with exact commands.
- [ ] 440. Document ACP-2 limits and residual risks.

## H44 — Sixth verification rollup (441–450)

- [ ] 441. Add an H40–H43 evidence rollup.
- [ ] 442. Reconcile the H35–H39 rollups with H40–H43.
- [ ] 443. List every deferred executable check with its owner.
- [ ] 444. Verify the oracle reproduces from a clean clone.
- [ ] 445. Add a fixture-inventory audit for the wave-three surfaces.
- [ ] 446. Add a no-mock audit for verification-owned paths.
- [ ] 447. Add a secret scan for wave-three fixtures.
- [ ] 448. Add a changelog entry for the wave-three work.
- [ ] 449. Add a static review matrix for tasks 401–450.
- [ ] 450. Add a package acceptance check for wave-three work.

## H45 — Compatibility wave two (451–460)

- [ ] 451. Record client adapter versions against the gateway contract.
- [ ] 452. Verify deprecated fields still parse with warnings.
- [ ] 453. Verify new optional fields ignored by old readers.
- [ ] 454. Publish the skew matrix for two adapter versions.
- [ ] 455. Verify compat fixtures replay from committed files.
- [ ] 456. Snapshot the compat-2 table.
- [ ] 457. Add a no-mock audit for compat-2 fixtures.
- [ ] 458. Add a secret scan for compat-2 fixtures.
- [ ] 459. Publish the compat-2 evidence with exact commands.
- [ ] 460. Document compat-2 limits and residual risks.

## H46 — Gateway verification three (461–470)

- [ ] 461. Verify burst submits queue without dropping.
- [ ] 462. Verify slow consumers apply backpressure.
- [ ] 463. Verify idle sessions expire with a typed event.
- [ ] 464. Verify oversized prompts rejected before dispatch.
- [ ] 465. Verify gateway-3 fixtures replay from committed files.
- [ ] 466. Snapshot the gateway-3 verification table.
- [ ] 467. Add a no-mock audit for gateway-3 fixtures.
- [ ] 468. Add a secret scan for gateway-3 fixtures.
- [ ] 469. Publish the gateway-3 evidence with exact commands.
- [ ] 470. Document gateway-3 limits and residual risks.

## H47 — Cron verification three (471–480)

- [ ] 471. Verify long-interval schedules drift-free over fixtures.
- [ ] 472. Verify sub-minute schedules rejected typed.
- [ ] 473. Verify timezone changes mid-schedule handled.
- [ ] 474. Verify history caps prune oldest first.
- [ ] 475. Verify cron-3 fixtures replay from committed files.
- [ ] 476. Snapshot the cron-3 verification table.
- [ ] 477. Add a no-mock audit for cron-3 fixtures.
- [ ] 478. Add a secret scan for cron-3 fixtures.
- [ ] 479. Publish the cron-3 evidence with exact commands.
- [ ] 480. Document cron-3 limits and residual risks.

## H48 — ACP verification three (481–490)

- [ ] 481. Verify ACP batch prompts keep per-prompt ids.
- [ ] 482. Verify ACP large outputs stream with bounded memory notes.
- [ ] 483. Verify ACP error payloads carry codes and messages.
- [ ] 484. Verify ACP reconnect re-establishes capability flags.
- [ ] 485. Verify ACP-3 fixtures replay from committed files.
- [ ] 486. Snapshot the ACP-3 verification table.
- [ ] 487. Add a no-mock audit for ACP-3 fixtures.
- [ ] 488. Add a secret scan for ACP-3 fixtures.
- [ ] 489. Publish the ACP-3 evidence with exact commands.
- [ ] 490. Document ACP-3 limits and residual risks.

## H49 — Seventh verification rollup (491–500)

- [ ] 491. Add an H45–H48 evidence rollup.
- [ ] 492. Reconcile the H40–H44 rollups with H45–H48.
- [ ] 493. List every deferred executable check with its owner.
- [ ] 494. Verify the oracle reproduces from a clean clone.
- [ ] 495. Add a fixture-inventory audit for the wave-four surfaces.
- [ ] 496. Add a no-mock audit for verification-owned paths.
- [ ] 497. Add a secret scan for wave-four fixtures.
- [ ] 498. Add a changelog entry for the wave-four work.
- [ ] 499. Add a static review matrix for tasks 451–500.
- [ ] 500. Add a package acceptance check for wave-four work.

## H50 — Oracle wave four (501–510)

- [ ] 501. Verify oracle coverage for every week-one module.
- [ ] 502. Pin skipped-module reasons with owner sign-off.
- [ ] 503. Verify fixture byte-identical regeneration on the pin.
- [ ] 504. Verify negative-scan trips on planted secrets.
- [ ] 505. Verify oracle-4 fixtures replay from committed files.
- [ ] 506. Snapshot the oracle-4 table.
- [ ] 507. Verify no oracle-4 fixture contains a secret.
- [ ] 508. Add a no-mock audit for oracle-4 fixtures.
- [ ] 509. Publish the oracle-4 evidence with exact commands.
- [ ] 510. Document oracle-4 limits and residual risks.

## H51 — Gateway verification four (511–520)

- [ ] 511. Verify capability renegotiation after reconnect.
- [ ] 512. Verify concurrent prompts isolated per session.
- [ ] 513. Verify server-initiated requests typed and logged.
- [ ] 514. Verify large history exports paginated.
- [ ] 515. Verify gateway-4 fixtures replay from committed files.
- [ ] 516. Snapshot the gateway-4 verification table.
- [ ] 517. Add a no-mock audit for gateway-4 fixtures.
- [ ] 518. Add a secret scan for gateway-4 fixtures.
- [ ] 519. Publish the gateway-4 evidence with exact commands.
- [ ] 520. Document gateway-4 limits and residual risks.

## H52 — Cron verification four (521–530)

- [ ] 521. Verify once-schedules outside grace marked missed.
- [ ] 522. Verify catch-up ordering oldest first.
- [ ] 523. Verify disabled jobs never fire in replays.
- [ ] 524. Verify schedule edits re-baseline next-fire.
- [ ] 525. Verify cron-4 fixtures replay from committed files.
- [ ] 526. Snapshot the cron-4 verification table.
- [ ] 527. Add a no-mock audit for cron-4 fixtures.
- [ ] 528. Add a secret scan for cron-4 fixtures.
- [ ] 529. Publish the cron-4 evidence with exact commands.
- [ ] 530. Document cron-4 limits and residual risks.

## H53 — ACP verification four (531–540)

- [ ] 531. Verify ACP progress notifications ordered.
- [ ] 532. Verify ACP cancellation races resolve to one outcome.
- [ ] 533. Verify ACP with unknown capabilities degrades typed.
- [ ] 534. Verify ACP multi-session isolation in replays.
- [ ] 535. Verify ACP-4 fixtures replay from committed files.
- [ ] 536. Snapshot the ACP-4 verification table.
- [ ] 537. Add a no-mock audit for ACP-4 fixtures.
- [ ] 538. Add a secret scan for ACP-4 fixtures.
- [ ] 539. Publish the ACP-4 evidence with exact commands.
- [ ] 540. Document ACP-4 limits and residual risks.

## H54 — Eighth verification rollup (541–550)

- [ ] 541. Add an H50–H53 evidence rollup.
- [ ] 542. Reconcile the H45–H49 rollups with H50–H53.
- [ ] 543. List every deferred executable check with its owner.
- [ ] 544. Verify the oracle reproduces from a clean clone.
- [ ] 545. Add a fixture-inventory audit for the wave-five surfaces.
- [ ] 546. Add a no-mock audit for verification-owned paths.
- [ ] 547. Add a secret scan for wave-five fixtures.
- [ ] 548. Add a changelog entry for the wave-five work.
- [ ] 549. Add a static review matrix for tasks 501–550.
- [ ] 550. Add a package acceptance check for wave-five work.

## H55 — Compatibility wave three (551–560)

- [ ] 551. Verify mixed-version sessions negotiate the floor.
- [ ] 552. Verify unknown enum values preserved round-trip.
- [ ] 553. Verify required-field additions versioned.
- [ ] 554. Verify compat-3 fixtures replay from committed files.
- [ ] 555. Publish the skew matrix for three adapter versions.
- [ ] 556. Snapshot the compat-3 table.
- [ ] 557. Add a no-mock audit for compat-3 fixtures.
- [ ] 558. Add a secret scan for compat-3 fixtures.
- [ ] 559. Publish the compat-3 evidence with exact commands.
- [ ] 560. Document compat-3 limits and residual risks.

## H56 — Redaction wave two (561–570)

- [ ] 561. Verify redaction of new token formats in fixtures.
- [ ] 562. Verify redaction preserves JSON validity on all fixtures.
- [ ] 563. Verify redaction of multi-line secrets.
- [ ] 564. Verify redaction allowlist for non-secret lookalikes.
- [ ] 565. Verify redaction-2 fixtures replay from committed files.
- [ ] 566. Snapshot the redaction-2 table.
- [ ] 567. Add a no-mock audit for redaction-2 fixtures.
- [ ] 568. Add a secret scan for redaction-2 fixtures.
- [ ] 569. Publish the redaction-2 evidence with exact commands.
- [ ] 570. Document redaction-2 limits and residual risks.

## H57 — Evidence wave two (571–580)

- [ ] 571. Verify every live-evidence claim links a fixture.
- [ ] 572. Verify blocked claims link the blocking reason.
- [ ] 573. Verify evidence commands run in the documented order.
- [ ] 574. Verify evidence timestamps consistent across runs.
- [ ] 575. Verify evidence-2 covers all owned surfaces.
- [ ] 576. Snapshot the evidence-2 table.
- [ ] 577. Add a no-mock audit for evidence-2 fixtures.
- [ ] 578. Add a secret scan for evidence-2 fixtures.
- [ ] 579. Publish the evidence-2 rollup with exact commands.
- [ ] 580. Document evidence-2 limits and residual risks.

## H58 — Matrix wave two (581–590)

- [ ] 581. Refresh the status matrix to post-wave-five state.
- [ ] 582. Refresh known gaps with newly closed items removed.
- [ ] 583. Verify matrix verdicts match the release checklist.
- [ ] 584. Verify gap severities re-triaged with owners.
- [ ] 585. Verify matrix-2 cites per-surface evidence.
- [ ] 586. Snapshot the matrix-2 table.
- [ ] 587. Add a no-mock audit for matrix-2 sources.
- [ ] 588. Add a secret scan for matrix-2 fixtures.
- [ ] 589. Publish the matrix-2 rollup with exact commands.
- [ ] 590. Document matrix-2 limits and residual risks.

## H59 — Ninth verification rollup (591–600)

- [ ] 591. Add an H55–H58 evidence rollup.
- [ ] 592. Reconcile the H50–H54 rollups with H55–H58.
- [ ] 593. List every deferred executable check with its owner.
- [ ] 594. Verify the oracle reproduces from a clean clone.
- [ ] 595. Add a fixture-inventory audit for the wave-five-b surfaces.
- [ ] 596. Add a no-mock audit for verification-owned paths.
- [ ] 597. Add a secret scan for wave-five-b fixtures.
- [ ] 598. Add a changelog entry for the wave-five-b work.
- [ ] 599. Add a static review matrix for tasks 551–600.
- [ ] 600. Add a package acceptance check for wave-five-b work.

## H60 — Oracle wave five (601–610)

- [ ] 601. Verify oracle skips documented with reasons per module.
- [ ] 602. Verify oracle flake quarantine list current.
- [ ] 603. Verify oracle runtime pinned and recorded.
- [ ] 604. Verify oracle-5 fixtures replay from committed files.
- [ ] 605. Snapshot the oracle-5 table.
- [ ] 606. Verify no oracle-5 fixture contains a secret.
- [ ] 607. Add a no-mock audit for oracle-5 fixtures.
- [ ] 608. Publish the oracle-5 evidence with exact commands.
- [ ] 609. Document oracle-5 limits and residual risks.
- [ ] 610. Add a changelog entry for the oracle-5 edges.

## H61 — Gateway verification five (611–620)

- [ ] 611. Verify gateway with 1k sessions listed paginated.
- [ ] 612. Verify gateway with history compaction bounded.
- [ ] 613. Verify gateway-5 fixtures replay from committed files.
- [ ] 614. Snapshot the gateway-5 verification table.
- [ ] 615. Add a no-mock audit for gateway-5 fixtures.
- [ ] 616. Add a secret scan for gateway-5 fixtures.
- [ ] 617. Publish the gateway-5 evidence with exact commands.
- [ ] 618. Document gateway-5 limits and residual risks.
- [ ] 619. Verify error taxonomy complete for all surfaces.
- [ ] 620. Add a changelog entry for the gateway-5 edges.

## H62 — Cron verification five (621–630)

- [ ] 621. Verify cron with 1k jobs listed paginated.
- [ ] 622. Verify cron with overlapping fires serialized.
- [ ] 623. Verify cron-5 fixtures replay from committed files.
- [ ] 624. Snapshot the cron-5 verification table.
- [ ] 625. Add a no-mock audit for cron-5 fixtures.
- [ ] 626. Add a secret scan for cron-5 fixtures.
- [ ] 627. Publish the cron-5 evidence with exact commands.
- [ ] 628. Document cron-5 limits and residual risks.
- [ ] 629. Verify schedule fuzz rejects malformed inputs typed.
- [ ] 630. Add a changelog entry for the cron-5 edges.

## H63 — ACP verification five (631–640)

- [ ] 631. Verify ACP with 1k sessions isolated.
- [ ] 632. Verify ACP with interleaved prompts ordered per session.
- [ ] 633. Verify ACP-5 fixtures replay from committed files.
- [ ] 634. Snapshot the ACP-5 verification table.
- [ ] 635. Add a no-mock audit for ACP-5 fixtures.
- [ ] 636. Add a secret scan for ACP-5 fixtures.
- [ ] 637. Publish the ACP-5 evidence with exact commands.
- [ ] 638. Document ACP-5 limits and residual risks.
- [ ] 639. Verify method registry complete for all ACP calls.
- [ ] 640. Add a changelog entry for the ACP-5 edges.

## H64 — Tenth verification rollup (641–650)

- [ ] 641. Add an H60–H63 evidence rollup.
- [ ] 642. Reconcile the H55–H59 rollups with H60–H63.
- [ ] 643. List every deferred executable check with its owner.
- [ ] 644. Verify the oracle reproduces from a clean clone.
- [ ] 645. Add a fixture-inventory audit for the wave-six surfaces.
- [ ] 646. Add a no-mock audit for verification-owned paths.
- [ ] 647. Add a secret scan for wave-six fixtures.
- [ ] 648. Add a changelog entry for the wave-six work.
- [ ] 649. Add a static review matrix for tasks 601–650.
- [ ] 650. Add a package acceptance check for wave-six work.

## H65 — Compatibility wave four (651–660)

- [ ] 651. Verify four-version skew matrix published.
- [ ] 652. Verify breaking changes flagged with migration notes.
- [ ] 653. Verify compat-4 fixtures replay from committed files.
- [ ] 654. Snapshot the compat-4 table.
- [ ] 655. Add a no-mock audit for compat-4 fixtures.
- [ ] 656. Add a secret scan for compat-4 fixtures.
- [ ] 657. Publish the compat-4 evidence with exact commands.
- [ ] 658. Document compat-4 limits and residual risks.
- [ ] 659. Verify adapter support table current.
- [ ] 660. Add a changelog entry for the compat-4 edges.

## H66 — Redaction wave three (661–670)

- [ ] 661. Verify redaction benchmarked on the full fixture set.
- [ ] 662. Verify redaction false-positive rate documented.
- [ ] 663. Verify redaction-3 fixtures replay from committed files.
- [ ] 664. Snapshot the redaction-3 table.
- [ ] 665. Add a no-mock audit for redaction-3 fixtures.
- [ ] 666. Add a secret scan for redaction-3 fixtures.
- [ ] 667. Publish the redaction-3 evidence with exact commands.
- [ ] 668. Document redaction-3 limits and residual risks.
- [ ] 669. Verify new secret patterns covered.
- [ ] 670. Add a changelog entry for the redaction-3 edges.

## H67 — Evidence wave three (671–680)

- [ ] 671. Verify evidence index covers every owned path.
- [ ] 672. Verify stale evidence flagged with age.
- [ ] 673. Verify evidence-3 fixtures replay from committed files.
- [ ] 674. Snapshot the evidence-3 table.
- [ ] 675. Add a no-mock audit for evidence-3 fixtures.
- [ ] 676. Add a secret scan for evidence-3 fixtures.
- [ ] 677. Publish the evidence-3 rollup with exact commands.
- [ ] 678. Document evidence-3 limits and residual risks.
- [ ] 679. Verify CI links each evidence claim.
- [ ] 680. Add a changelog entry for the evidence-3 edges.

## H68 — Audit sweep (681–690)

- [ ] 681. Audit all verification error types typed.
- [ ] 682. Audit all fixture provenances recorded.
- [ ] 683. Audit all matrices current with main.
- [ ] 684. Audit all gap severities triaged.
- [ ] 685. Audit all evidence commands reproducible.
- [ ] 686. Snapshot the audit-sweep table.
- [ ] 687. Add a no-mock audit for the audit-sweep itself.
- [ ] 688. Add a secret scan for audit fixtures.
- [ ] 689. Publish the audit-sweep evidence with exact commands.
- [ ] 690. Document audit-sweep limits and residual risks.

## H69 — Lane completion rollup (691–700)

- [ ] 691. Add an H65–H68 evidence rollup.
- [ ] 692. Reconcile all H rollups 1–700.
- [ ] 693. List every deferred executable check with its owner.
- [ ] 694. Verify the oracle reproduces from a clean clone.
- [ ] 695. Add a fixture-inventory audit for all surfaces.
- [ ] 696. Add a no-mock audit for verification-owned paths.
- [ ] 697. Add a secret scan for all verification fixtures.
- [ ] 698. Add a changelog entry for the completion wave.
- [ ] 699. Add a static review matrix for all 700 tasks.
- [ ] 700. Publish the lane completion report for verification.

## H70 — Gateway probe wave 5 (701–710)

- [ ] 701. Probe handshake with rotated tokens against fixtures.
- [ ] 702. Probe session resume after probe restart.
- [ ] 703. Probe prompt cancel mid-stream ordering.
- [ ] 704. Probe large-frame rejection at the 16 MiB cap.
- [ ] 705. Snapshot probe wave-5 outputs with verdicts.
- [ ] 706. Verify no probe invents payloads outside fixtures.
- [ ] 707. Verify no probe touches a live gateway.
- [ ] 708. Add a no-mock audit for probe wave-5 code.
- [ ] 709. Add a secret scan for probe wave-5 fixtures.
- [ ] 710. Publish the probe wave-5 matrix.

## H71 — Cron probe wave 5 (711–720)

- [ ] 711. Record next-fire tables for leap years.
- [ ] 712. Record overlap decisions under skewed clocks.
- [ ] 713. Record catch-up decisions at grace boundaries.
- [ ] 714. Record history rotation with crafted stores.
- [ ] 715. Snapshot cron probe outputs with verdicts.
- [ ] 716. Verify no cron probe fires a real job.
- [ ] 717. Verify no cron probe needs credentials.
- [ ] 718. Add a no-mock audit for cron probe code.
- [ ] 719. Add a secret scan for cron probe fixtures.
- [ ] 720. Publish the cron probe matrix.

## H72 — ACP probe wave 5 (721–730)

- [ ] 721. Probe renegotiation keeps sessions across re-init.
- [ ] 722. Probe permission timeout maps to deny.
- [ ] 723. Probe disconnect with open session ends cleanly.
- [ ] 724. Probe error catalog against live surface responses.
- [ ] 725. Snapshot ACP probe outputs with verdicts.
- [ ] 726. Verify no ACP probe uses a live client.
- [ ] 727. Verify no ACP probe needs credentials.
- [ ] 728. Add a no-mock audit for ACP probe code.
- [ ] 729. Add a secret scan for ACP probe fixtures.
- [ ] 730. Publish the ACP probe matrix.

## H73 — Redaction wave 5 (731–740)

- [ ] 731. Re-audit all fixtures for JWT-shaped blobs.
- [ ] 732. Re-audit all fixtures for cloud-key shapes.
- [ ] 733. Re-audit all fixtures for connection-string creds.
- [ ] 734. Re-audit probes for hardcoded secrets.
- [ ] 735. Snapshot the third redaction matrix.
- [ ] 736. Verify no re-audit modifies frozen fixtures.
- [ ] 737. Verify findings recorded, not silently fixed.
- [ ] 738. Add a no-mock audit for redaction wave-5 tooling.
- [ ] 739. Add a secret scan for redaction wave-5 outputs.
- [ ] 740. Publish the redaction wave-5 rollup.

## H74 — Compat notes wave 5 (741–750)

- [ ] 741. Record client-visible changes since wave four.
- [ ] 742. Record adapter examples from new fixtures.
- [ ] 743. Document new deprecations with migrations.
- [ ] 744. Snapshot the compat table with dates.
- [ ] 745. Mark unverified claims blocked, not passed.
- [ ] 746. Verify notes match frozen contracts.
- [ ] 747. Verify no note claims an unmerged surface.
- [ ] 748. Add a no-mock audit for notes wave-5 tooling.
- [ ] 749. Add a secret scan for notes fixtures.
- [ ] 750. Publish the compat wave-5 rollup.

## H75 — Oracle hardening wave 5 (751–760)

- [ ] 751. Pin the oracle venv python with a check.
- [ ] 752. Snapshot preflight outputs with fixtures.
- [ ] 753. Test preflight on missing pin tree typed.
- [ ] 754. Test preflight on wrong python typed.
- [ ] 755. Document the oracle setup procedure updates.
- [ ] 756. Verify no oracle doc needs network.
- [ ] 757. Verify no oracle doc needs credentials.
- [ ] 758. Add a no-mock audit for oracle wave-5 docs.
- [ ] 759. Add a secret scan for oracle wave-5 fixtures.
- [ ] 760. Publish the oracle wave-5 rollup.

## H76 — Failure-mode matrices wave 5 (761–770)

- [ ] 761. Matrix auth failures per surface.
- [ ] 762. Matrix rate-limit handling per surface.
- [ ] 763. Matrix timeout handling per surface.
- [ ] 764. Matrix cancel handling per surface.
- [ ] 765. Snapshot failure matrices with cites.
- [ ] 766. Verify no matrix claims an unrun case.
- [ ] 767. Verify matrices cite code or fixtures.
- [ ] 768. Add a no-mock audit for failure-matrix tooling.
- [ ] 769. Add a secret scan for failure-matrix fixtures.
- [ ] 770. Publish the failure-mode wave-5 rollup.

## H77 — Deferred-checks wave 5 (771–780)

- [ ] 771. List deferred checks with owners and unblock dates.
- [ ] 772. Reconcile deferred list with merged PRs.
- [ ] 773. Flag checks deferred over 30 days.
- [ ] 774. Assign every deferred check one owner.
- [ ] 775. Snapshot deferred-check ledger.
- [ ] 776. Verify no deferred check claimed as done.
- [ ] 777. Verify no deferred list needs credentials.
- [ ] 778. Add a no-mock audit for deferred tooling.
- [ ] 779. Add a secret scan for deferred fixtures.
- [ ] 780. Publish the deferred wave-5 rollup.

## H78 — Fixture lifecycle wave 5 (781–790)

- [ ] 781. Audit fixture freshness against pin date.
- [ ] 782. Mark stale fixtures with re-capture owner.
- [ ] 783. Verify all fixtures parse with the committed script.
- [ ] 784. Record per-surface fixture counts.
- [ ] 785. Snapshot fixture-lifecycle ledger.
- [ ] 786. Verify no lifecycle step modifies frozen fixtures.
- [ ] 787. Verify no lifecycle step needs credentials.
- [ ] 788. Add a no-mock audit for lifecycle tooling.
- [ ] 789. Add a secret scan for lifecycle outputs.
- [ ] 790. Publish the lifecycle wave-5 rollup.

## H79 — Ledger automation wave 5 (791–800)

- [ ] 791. Spot-check 10 ledger rows against the tree.
- [ ] 792. Record upstream-LOC drift per sampled row.
- [ ] 793. Flag retarget-stale rows with owners.
- [ ] 794. Reconcile header/body/inventory counts.
- [ ] 795. Snapshot ledger spot-check ledger.
- [ ] 796. Verify no ledger edit by hand (generated only).
- [ ] 797. Verify no ledger step needs credentials.
- [ ] 798. Add a no-mock audit for ledger tooling.
- [ ] 799. Add a secret scan for ledger outputs.
- [ ] 800. Publish the ledger wave-5 rollup.

## H80 — Cross-surface wave 5 (801–810)

- [ ] 801. Cross-check gateway/cron/ACP error codes.
- [ ] 802. Cross-check redaction rules per surface.
- [ ] 803. Cross-check no-mock coverage per surface.
- [ ] 804. Cross-check fixture counts per surface.
- [ ] 805. Snapshot cross-surface matrix.
- [ ] 806. Verify no cross claim lacks a cite.
- [ ] 807. Verify no cross step needs credentials.
- [ ] 808. Add a no-mock audit for cross tooling.
- [ ] 809. Add a secret scan for cross outputs.
- [ ] 810. Publish the cross-surface wave-5 rollup.

## H81 — H70–H80 rollup (811–820)

- [ ] 811. Add an H70–H80 evidence rollup.
- [ ] 812. Reconcile H70–H80 with earlier rollups.
- [ ] 813. List every deferred executable check with its owner.
- [ ] 814. Add a no-mock audit for H70–H80 paths.
- [ ] 815. Add a secret scan for H70–H80 fixtures.
- [ ] 816. Verify no H70–H80 doc claims unmerged work.
- [ ] 817. Verify no H70–H80 step ran project code.
- [ ] 818. Add a changelog entry for H70–H80.
- [ ] 819. Add a static review matrix for tasks 701–820.
- [ ] 820. Publish the H70–H80 rollup.

## H82 — Gateway probe wave 6 (821–830)

- [ ] 821. Probe reconnect replay with dropped frames.
- [ ] 822. Probe unknown-method catalog exhaustively.
- [ ] 823. Probe malformed-frame handling per code path.
- [ ] 824. Probe auth failure modes per token state.
- [ ] 825. Snapshot probe wave-6 outputs.
- [ ] 826. Verify no probe invents payloads.
- [ ] 827. Verify no probe touches a live gateway.
- [ ] 828. Add a no-mock audit for probe wave-6 code.
- [ ] 829. Add a secret scan for probe wave-6 fixtures.
- [ ] 830. Publish the probe wave-6 matrix.

## H83 — Cron probe wave 6 (831–840)

- [ ] 831. Record DST transitions for southern hemisphere.
- [ ] 832. Record leap-second handling with a note.
- [ ] 833. Record overlap with forced claim expiry.
- [ ] 834. Record restart with corrupted store typed.
- [ ] 835. Snapshot cron wave-6 outputs.
- [ ] 836. Verify no cron probe fires a real job.
- [ ] 837. Verify no cron probe needs credentials.
- [ ] 838. Add a no-mock audit for cron wave-6 code.
- [ ] 839. Add a secret scan for cron wave-6 fixtures.
- [ ] 840. Publish the cron wave-6 matrix.

## H84 — ACP probe wave 6 (841–850)

- [ ] 841. Probe cancel during permission prompt.
- [ ] 842. Probe double-initialize idempotency.
- [ ] 843. Probe session storm bounded.
- [ ] 844. Probe transcript size caps.
- [ ] 845. Snapshot ACP wave-6 outputs.
- [ ] 846. Verify no ACP probe uses a live client.
- [ ] 847. Verify no ACP probe needs credentials.
- [ ] 848. Add a no-mock audit for ACP wave-6 code.
- [ ] 849. Add a secret scan for ACP wave-6 fixtures.
- [ ] 850. Publish the ACP wave-6 matrix.

## H85 — Redaction wave 6 (851–860)

- [ ] 851. Audit OAuth token shapes in fixtures.
- [ ] 852. Audit PEM blocks in fixtures.
- [ ] 853. Audit connection strings in fixtures.
- [ ] 854. Audit provider-key prefixes in fixtures.
- [ ] 855. Snapshot the fourth redaction matrix.
- [ ] 856. Verify no audit modifies frozen fixtures.
- [ ] 857. Verify findings recorded with severity.
- [ ] 858. Add a no-mock audit for redaction wave-6 tooling.
- [ ] 859. Add a secret scan for redaction wave-6 outputs.
- [ ] 860. Publish the redaction wave-6 rollup.

## H86 — Compat notes wave 6 (861–870)

- [ ] 861. Record adapter changes since wave five.
- [ ] 862. Record new error codes with examples.
- [ ] 863. Update the compat table with dates.
- [ ] 864. Close resolved deviations with cites.
- [ ] 865. Snapshot compat wave-6 notes.
- [ ] 866. Verify notes match frozen contracts.
- [ ] 867. Verify no note claims unmerged work.
- [ ] 868. Add a no-mock audit for notes wave-6 tooling.
- [ ] 869. Add a secret scan for notes wave-6 fixtures.
- [ ] 870. Publish the compat wave-6 rollup.

## H87 — Oracle wave 6 (871–880)

- [ ] 871. Record oracle runtime with machine and date.
- [ ] 872. Record per-file counts with versions.
- [ ] 873. Record rerun byte-identity check.
- [ ] 874. Record negative-scan trip test.
- [ ] 875. Snapshot oracle wave-6 ledger.
- [ ] 876. Verify no oracle row claimed without a run.
- [ ] 877. Verify no oracle step needs credentials.
- [ ] 878. Add a no-mock audit for oracle wave-6 docs.
- [ ] 879. Add a secret scan for oracle wave-6 fixtures.
- [ ] 880. Publish the oracle wave-6 rollup.

## H88 — Failure modes wave 6 (881–890)

- [ ] 881. Matrix payment-error handling per surface.
- [ ] 882. Matrix context-overflow handling per surface.
- [ ] 883. Matrix malformed-input handling per surface.
- [ ] 884. Matrix overload handling per surface.
- [ ] 885. Snapshot failure wave-6 matrices.
- [ ] 886. Verify no matrix claims an unrun case.
- [ ] 887. Verify matrices cite code or fixtures.
- [ ] 888. Add a no-mock audit for failure wave-6 tooling.
- [ ] 889. Add a secret scan for failure wave-6 fixtures.
- [ ] 890. Publish the failure wave-6 rollup.

## H89 — Deferred wave 6 (891–900)

- [ ] 891. Age every deferred check in days.
- [ ] 892. Escalate checks deferred over 60 days.
- [ ] 893. Close checks unblocked by merged PRs.
- [ ] 894. Reassign orphaned checks.
- [ ] 895. Snapshot deferred wave-6 ledger.
- [ ] 896. Verify no deferred check claimed done.
- [ ] 897. Verify no deferred list needs credentials.
- [ ] 898. Add a no-mock audit for deferred wave-6 tooling.
- [ ] 899. Add a secret scan for deferred wave-6 fixtures.
- [ ] 900. Publish the deferred wave-6 rollup.

## H90 — Fixture wave 6 (901–910)

- [ ] 901. Re-parse all fixtures with the committed script.
- [ ] 902. Re-pin SHA-256 for changed fixtures.
- [ ] 903. Flag fixtures missing provenance.
- [ ] 904. Record new fixture counts per surface.
- [ ] 905. Snapshot fixture wave-6 ledger.
- [ ] 906. Verify no step modifies frozen fixtures.
- [ ] 907. Verify no step needs credentials.
- [ ] 908. Add a no-mock audit for fixture wave-6 tooling.
- [ ] 909. Add a secret scan for fixture wave-6 outputs.
- [ ] 910. Publish the fixture wave-6 rollup.

## H91 — Ledger wave 6 (911–920)

- [ ] 911. Spot-check 20 ledger rows against the tree.
- [ ] 912. Record drift per sampled row.
- [ ] 913. Reconcile counts three ways.
- [ ] 914. Flag stale rows with owners.
- [ ] 915. Snapshot ledger wave-6 ledger.
- [ ] 916. Verify no ledger edit by hand.
- [ ] 917. Verify no ledger step needs credentials.
- [ ] 918. Add a no-mock audit for ledger wave-6 tooling.
- [ ] 919. Add a secret scan for ledger wave-6 outputs.
- [ ] 920. Publish the ledger wave-6 rollup.

## H92 — Cross wave 6 (921–930)

- [ ] 921. Cross-check probe coverage per surface.
- [ ] 922. Cross-check audit coverage per surface.
- [ ] 923. Cross-check deferred owners per surface.
- [ ] 924. Cross-check fixture counts per surface.
- [ ] 925. Snapshot cross wave-6 matrix.
- [ ] 926. Verify every cross claim cited.
- [ ] 927. Verify no cross step needs credentials.
- [ ] 928. Add a no-mock audit for cross wave-6 tooling.
- [ ] 929. Add a secret scan for cross wave-6 outputs.
- [ ] 930. Publish the cross wave-6 rollup.

## H93 — H82–H92 rollup (931–940)

- [ ] 931. Add an H82–H92 evidence rollup.
- [ ] 932. Reconcile H82–H92 with the H70–H80 rollup.
- [ ] 933. List every deferred executable check with its owner.
- [ ] 934. Add a no-mock audit for H82–H92 paths.
- [ ] 935. Add a secret scan for H82–H92 fixtures.
- [ ] 936. Verify no H82–H92 doc claims unmerged work.
- [ ] 937. Verify no H82–H92 step ran project code.
- [ ] 938. Add a changelog entry for H82–H92.
- [ ] 939. Add a static review matrix for tasks 821–940.
- [ ] 940. Publish the H82–H92 rollup.

## H94 — Gateway probe wave 7 (941–950)

- [ ] 941. Probe session event replay ordering.
- [ ] 942. Probe turn-segment stamp shapes.
- [ ] 943. Probe local-viewer event payloads.
- [ ] 944. Probe session authority cites.
- [ ] 945. Snapshot probe wave-7 outputs.
- [ ] 946. Verify no probe invents payloads.
- [ ] 947. Verify no probe touches a live gateway.
- [ ] 948. Add a no-mock audit for probe wave-7 code.
- [ ] 949. Add a secret scan for probe wave-7 fixtures.
- [ ] 950. Publish the probe wave-7 matrix.

## H95 — Cron probe wave 7 (951–960)

- [ ] 951. Record retry-ladder behavior with fixtures.
- [ ] 952. Record missed-run burst caps.
- [ ] 953. Record disabled-job gate semantics.
- [ ] 954. Record job fingerprint stability.
- [ ] 955. Snapshot cron wave-7 outputs.
- [ ] 956. Verify no cron probe fires a real job.
- [ ] 957. Verify no cron probe needs credentials.
- [ ] 958. Add a no-mock audit for cron wave-7 code.
- [ ] 959. Add a secret scan for cron wave-7 fixtures.
- [ ] 960. Publish the cron wave-7 matrix.

## H96 — ACP probe wave 7 (961–970)

- [ ] 961. Probe tool-call notification interleaving.
- [ ] 962. Probe permission reply shapes.
- [ ] 963. Probe cancel race windows.
- [ ] 964. Probe load-null contract shape.
- [ ] 965. Snapshot ACP wave-7 outputs.
- [ ] 966. Verify no ACP probe uses a live client.
- [ ] 967. Verify no ACP probe needs credentials.
- [ ] 968. Add a no-mock audit for ACP wave-7 code.
- [ ] 969. Add a secret scan for ACP wave-7 fixtures.
- [ ] 970. Publish the ACP wave-7 matrix.

## H97 — Redaction wave 7 (971–980)

- [ ] 971. Audit session-token shapes in fixtures.
- [ ] 972. Audit refresh-token shapes in fixtures.
- [ ] 973. Audit private-key blocks in fixtures.
- [ ] 974. Audit bearer sequences in probe outputs.
- [ ] 975. Snapshot the fifth redaction matrix.
- [ ] 976. Verify no audit modifies frozen fixtures.
- [ ] 977. Verify findings recorded with severity.
- [ ] 978. Add a no-mock audit for redaction wave-7 tooling.
- [ ] 979. Add a secret scan for redaction wave-7 outputs.
- [ ] 980. Publish the redaction wave-7 rollup.

## H98 — Compat wave 7 (981–990)

- [ ] 981. Record gateway deviations with owner cites.
- [ ] 982. Record ACP deviations with owner cites.
- [ ] 983. Record cron deviations with owner cites.
- [ ] 984. Record closed deviations with merge cites.
- [ ] 985. Snapshot compat wave-7 notes.
- [ ] 986. Verify notes match frozen contracts.
- [ ] 987. Verify no note claims unmerged work.
- [ ] 988. Add a no-mock audit for notes wave-7 tooling.
- [ ] 989. Add a secret scan for notes wave-7 fixtures.
- [ ] 990. Publish the compat wave-7 rollup.

## H99 — Oracle wave 7 (991–1000)

- [ ] 991. Record setup steps for a new machine.
- [ ] 992. Record venv creation commands verbatim.
- [ ] 993. Record pin-tree export steps.
- [ ] 994. Record first-run troubleshooting entries.
- [ ] 995. Snapshot oracle wave-7 docs.
- [ ] 996. Verify no oracle doc needs network.
- [ ] 997. Verify no oracle doc needs credentials.
- [ ] 998. Add a no-mock audit for oracle wave-7 docs.
- [ ] 999. Add a secret scan for oracle wave-7 fixtures.
- [ ] 1000. Publish the oracle wave-7 rollup.

## H100 — Failure wave 7 (1001–1010)

- [ ] 1001. Matrix disconnect handling per surface.
- [ ] 1002. Matrix reconnect handling per surface.
- [ ] 1003. Matrix malformed-frame handling per surface.
- [ ] 1004. Matrix oversized-frame handling per surface.
- [ ] 1005. Snapshot failure wave-7 matrices.
- [ ] 1006. Verify no matrix claims an unrun case.
- [ ] 1007. Verify matrices cite code or fixtures.
- [ ] 1008. Add a no-mock audit for failure wave-7 tooling.
- [ ] 1009. Add a secret scan for failure wave-7 fixtures.
- [ ] 1010. Publish the failure wave-7 rollup.

## H101 — Deferred wave 7 (1011–1020)

- [ ] 1011. Re-age every deferred check.
- [ ] 1012. Close checks unblocked by merged PRs.
- [ ] 1013. Reassign orphaned checks.
- [ ] 1014. Escalate checks over 90 days.
- [ ] 1015. Snapshot deferred wave-7 ledger.
- [ ] 1016. Verify no deferred check claimed done.
- [ ] 1017. Verify no deferred list needs credentials.
- [ ] 1018. Add a no-mock audit for deferred wave-7 tooling.
- [ ] 1019. Add a secret scan for deferred wave-7 fixtures.
- [ ] 1020. Publish the deferred wave-7 rollup.

## H102 — Fixture wave 7 (1021–1030)

- [ ] 1021. Re-parse all fixtures with the committed script.
- [ ] 1022. Re-pin SHAs for changed fixtures.
- [ ] 1023. Flag missing provenance.
- [ ] 1024. Record counts per surface.
- [ ] 1025. Snapshot fixture wave-7 ledger.
- [ ] 1026. Verify no step modifies frozen fixtures.
- [ ] 1027. Verify no step needs credentials.
- [ ] 1028. Add a no-mock audit for fixture wave-7 tooling.
- [ ] 1029. Add a secret scan for fixture wave-7 outputs.
- [ ] 1030. Publish the fixture wave-7 rollup.

## H103 — Ledger wave 7 (1031–1040)

- [ ] 1031. Spot-check 30 ledger rows.
- [ ] 1032. Record drift per row.
- [ ] 1033. Reconcile counts three ways.
- [ ] 1034. Flag stale rows with owners.
- [ ] 1035. Snapshot ledger wave-7 ledger.
- [ ] 1036. Verify no ledger edit by hand.
- [ ] 1037. Verify no ledger step needs credentials.
- [ ] 1038. Add a no-mock audit for ledger wave-7 tooling.
- [ ] 1039. Add a secret scan for ledger wave-7 outputs.
- [ ] 1040. Publish the ledger wave-7 rollup.

## H104 — Cross wave 7 (1041–1050)

- [ ] 1041. Cross-check latency claims per surface.
- [ ] 1042. Cross-check throughput claims per surface.
- [ ] 1043. Cross-check budget claims per surface.
- [ ] 1044. Cross-check gap ownership per surface.
- [ ] 1045. Snapshot cross wave-7 matrix.
- [ ] 1046. Verify every cross claim cited.
- [ ] 1047. Verify no cross step needs credentials.
- [ ] 1048. Add a no-mock audit for cross wave-7 tooling.
- [ ] 1049. Add a secret scan for cross wave-7 outputs.
- [ ] 1050. Publish the cross wave-7 rollup.

## H105 — H94–H104 rollup (1051–1060)

- [ ] 1051. Add an H94–H104 evidence rollup.
- [ ] 1052. Reconcile H94–H104 with earlier rollups.
- [ ] 1053. List every deferred executable check with its owner.
- [ ] 1054. Add a no-mock audit for H94–H104 paths.
- [ ] 1055. Add a secret scan for H94–H104 fixtures.
- [ ] 1056. Verify no doc claims unmerged work.
- [ ] 1057. Verify no step ran project code.
- [ ] 1058. Add a changelog entry for H94–H104.
- [ ] 1059. Add a static review matrix for tasks 941–1060.
- [ ] 1060. Publish the H94–H104 rollup.

## H106 — Gateway probe wave 8 (1061–1070)

- [ ] 1061. Probe capability advertisement shapes.
- [ ] 1062. Probe event replay epoch handling.
- [ ] 1063. Probe turn-segment boundaries.
- [ ] 1064. Probe session authority responses.
- [ ] 1065. Snapshot probe wave-8 outputs.
- [ ] 1066. Verify no probe invents payloads.
- [ ] 1067. Verify no probe touches a live gateway.
- [ ] 1068. Add a no-mock audit for probe wave-8 code.
- [ ] 1069. Add a secret scan for probe wave-8 fixtures.
- [ ] 1070. Publish the probe wave-8 matrix.

## H107 — Cron probe wave 8 (1071–1080)

- [ ] 1071. Record schedule-parse edge tables.
- [ ] 1072. Record grace-window boundary tables.
- [ ] 1073. Record timezone abbreviation tables.
- [ ] 1074. Record execution-history cap tables.
- [ ] 1075. Snapshot cron wave-8 outputs.
- [ ] 1076. Verify no cron probe fires a real job.
- [ ] 1077. Verify no cron probe needs credentials.
- [ ] 1078. Add a no-mock audit for cron wave-8 code.
- [ ] 1079. Add a secret scan for cron wave-8 fixtures.
- [ ] 1080. Publish the cron wave-8 matrix.

## H108 — ACP probe wave 8 (1081–1090)

- [ ] 1081. Probe session history shapes.
- [ ] 1082. Probe approval card choice lists.
- [ ] 1083. Probe clarify round-trip shapes.
- [ ] 1084. Probe unknown-method catalog deltas.
- [ ] 1085. Snapshot ACP wave-8 outputs.
- [ ] 1086. Verify no ACP probe uses a live client.
- [ ] 1087. Verify no ACP probe needs credentials.
- [ ] 1088. Add a no-mock audit for ACP wave-8 code.
- [ ] 1089. Add a secret scan for ACP wave-8 fixtures.
- [ ] 1090. Publish the ACP wave-8 matrix.

## H109 — Redaction wave 8 (1091–1100)

- [ ] 1091. Audit API-key prefixes in fixtures.
- [ ] 1092. Audit cookie shapes in fixtures.
- [ ] 1093. Audit query-credential shapes in fixtures.
- [ ] 1094. Audit temp-path normalizations.
- [ ] 1095. Snapshot the sixth redaction matrix.
- [ ] 1096. Verify no audit modifies frozen fixtures.
- [ ] 1097. Verify findings recorded with severity.
- [ ] 1098. Add a no-mock audit for redaction wave-8 tooling.
- [ ] 1099. Add a secret scan for redaction wave-8 outputs.
- [ ] 1100. Publish the redaction wave-8 rollup.

## H110 — Compat wave 8 (1101–1110)

- [ ] 1101. Record transport changes with cites.
- [ ] 1102. Record error-code changes with cites.
- [ ] 1103. Record fixture changes with cites.
- [ ] 1104. Record closed gaps with merge cites.
- [ ] 1105. Snapshot compat wave-8 notes.
- [ ] 1106. Verify notes match frozen contracts.
- [ ] 1107. Verify no note claims unmerged work.
- [ ] 1108. Add a no-mock audit for notes wave-8 tooling.
- [ ] 1109. Add a secret scan for notes wave-8 fixtures.
- [ ] 1110. Publish the compat wave-8 rollup.

## H111 — Oracle wave 8 (1111–1120)

- [ ] 1111. Record capture commands verbatim.
- [ ] 1112. Record redaction line counts.
- [ ] 1113. Record negative-test trip output.
- [ ] 1114. Record frozen-clock rerun proof.
- [ ] 1115. Snapshot oracle wave-8 docs.
- [ ] 1116. Verify no oracle doc needs network.
- [ ] 1117. Verify no oracle doc needs credentials.
- [ ] 1118. Add a no-mock audit for oracle wave-8 docs.
- [ ] 1119. Add a secret scan for oracle wave-8 fixtures.
- [ ] 1120. Publish the oracle wave-8 rollup.

## H112 — Failure wave 8 (1121–1130)

- [ ] 1121. Matrix disk-full handling per surface.
- [ ] 1122. Matrix corrupt-store handling per surface.
- [ ] 1123. Matrix clock-skew handling per surface.
- [ ] 1124. Matrix schema-drift handling per surface.
- [ ] 1125. Snapshot failure wave-8 matrices.
- [ ] 1126. Verify no matrix claims an unrun case.
- [ ] 1127. Verify matrices cite code or fixtures.
- [ ] 1128. Add a no-mock audit for failure wave-8 tooling.
- [ ] 1129. Add a secret scan for failure wave-8 fixtures.
- [ ] 1130. Publish the failure wave-8 rollup.

## H113 — Deferred wave 8 (1131–1140)

- [ ] 1131. Re-age every deferred check.
- [ ] 1132. Close checks unblocked by merges.
- [ ] 1133. Reassign orphaned checks.
- [ ] 1134. Escalate checks over 120 days.
- [ ] 1135. Snapshot deferred wave-8 ledger.
- [ ] 1136. Verify no deferred check claimed done.
- [ ] 1137. Verify no deferred list needs credentials.
- [ ] 1138. Add a no-mock audit for deferred wave-8 tooling.
- [ ] 1139. Add a secret scan for deferred wave-8 fixtures.
- [ ] 1140. Publish the deferred wave-8 rollup.

## H114 — Fixture wave 8 (1141–1150)

- [ ] 1141. Audit fixture naming conventions.
- [ ] 1142. Audit fixture directory layout.
- [ ] 1143. Audit duplicate fixture payloads.
- [ ] 1144. Audit orphan fixtures with no citer.
- [ ] 1145. Snapshot fixture wave-8 ledger.
- [ ] 1146. Verify no step modifies frozen fixtures.
- [ ] 1147. Verify no step needs credentials.
- [ ] 1148. Add a no-mock audit for fixture wave-8 tooling.
- [ ] 1149. Add a secret scan for fixture wave-8 outputs.
- [ ] 1150. Publish the fixture wave-8 rollup.

## H115 — Ledger wave 8 (1151–1160)

- [ ] 1151. Spot-check 40 ledger rows.
- [ ] 1152. Record drift per row.
- [ ] 1153. Reconcile counts three ways.
- [ ] 1154. Flag stale rows with owners.
- [ ] 1155. Snapshot ledger wave-8 ledger.
- [ ] 1156. Verify no ledger edit by hand.
- [ ] 1157. Verify no ledger step needs credentials.
- [ ] 1158. Add a no-mock audit for ledger wave-8 tooling.
- [ ] 1159. Add a secret scan for ledger wave-8 outputs.
- [ ] 1160. Publish the ledger wave-8 rollup.

## H116 — Cross wave 8 (1161–1170)

- [ ] 1161. Cross-check redaction parity per surface.
- [ ] 1162. Cross-check probe command parity.
- [ ] 1163. Cross-check evidence freshness.
- [ ] 1164. Cross-check owner coverage.
- [ ] 1165. Snapshot cross wave-8 matrix.
- [ ] 1166. Verify every cross claim cited.
- [ ] 1167. Verify no cross step needs credentials.
- [ ] 1168. Add a no-mock audit for cross wave-8 tooling.
- [ ] 1169. Add a secret scan for cross wave-8 outputs.
- [ ] 1170. Publish the cross wave-8 rollup.

## H117 — H106–H116 rollup (1171–1180)

- [ ] 1171. Add an H106–H116 evidence rollup.
- [ ] 1172. Reconcile H106–H116 with earlier rollups.
- [ ] 1173. List every deferred executable check with its owner.
- [ ] 1174. Add a no-mock audit for H106–H116 paths.
- [ ] 1175. Add a secret scan for H106–H116 fixtures.
- [ ] 1176. Verify no doc claims unmerged work.
- [ ] 1177. Verify no step ran project code.
- [ ] 1178. Add a changelog entry for H106–H116.
- [ ] 1179. Add a static review matrix for tasks 1061–1180.
- [ ] 1180. Publish the H106–H116 rollup.

## H118 — Gateway probe wave 9 (1181–1190)

- [ ] 1181. Probe replay ring capacity boundaries.
- [ ] 1182. Probe per-connection seq isolation.
- [ ] 1183. Probe truncation flag semantics.
- [ ] 1184. Probe epoch change semantics.
- [ ] 1185. Snapshot probe wave-9 outputs.
- [ ] 1186. Verify no probe invents payloads.
- [ ] 1187. Verify no probe touches a live gateway.
- [ ] 1188. Add a no-mock audit for probe wave-9 code.
- [ ] 1189. Add a secret scan for probe wave-9 fixtures.
- [ ] 1190. Publish the probe wave-9 matrix.

## H119 — Cron probe wave 9 (1191–1200)

- [ ] 1191. Record fire-claim TTL tables.
- [ ] 1192. Record inflight-allowance tables.
- [ ] 1193. Record lateness-classification tables.
- [ ] 1194. Record catch-up allowance tables.
- [ ] 1195. Snapshot cron wave-9 outputs.
- [ ] 1196. Verify no cron probe fires a real job.
- [ ] 1197. Verify no cron probe needs credentials.
- [ ] 1198. Add a no-mock audit for cron wave-9 code.
- [ ] 1199. Add a secret scan for cron wave-9 fixtures.
- [ ] 1200. Publish the cron wave-9 matrix.

## H120 — ACP probe wave 9 (1201–1210)

- [ ] 1201. Probe model/mode catalog placeholders.
- [ ] 1202. Probe auth-method wire values.
- [ ] 1203. Probe session resume shapes.
- [ ] 1204. Probe transcript export shapes.
- [ ] 1205. Snapshot ACP wave-9 outputs.
- [ ] 1206. Verify no ACP probe uses a live client.
- [ ] 1207. Verify no ACP probe needs credentials.
- [ ] 1208. Add a no-mock audit for ACP wave-9 code.
- [ ] 1209. Add a secret scan for ACP wave-9 fixtures.
- [ ] 1210. Publish the ACP wave-9 matrix.

## H121 — Redaction wave 9 (1211–1220)

- [ ] 1211. Audit home-path normalizations.
- [ ] 1212. Audit username normalizations.
- [ ] 1213. Audit synthetic-id namespaces.
- [ ] 1214. Audit placeholder shapes.
- [ ] 1215. Snapshot the seventh redaction matrix.
- [ ] 1216. Verify no audit modifies frozen fixtures.
- [ ] 1217. Verify findings recorded with severity.
- [ ] 1218. Add a no-mock audit for redaction wave-9 tooling.
- [ ] 1219. Add a secret scan for redaction wave-9 outputs.
- [ ] 1220. Publish the redaction wave-9 rollup.

## H122 — Compat wave 9 (1221–1230)

- [ ] 1221. Record per-surface wire-real tables.
- [ ] 1222. Record adapter rule tables.
- [ ] 1223. Record migration paths for deprecations.
- [ ] 1224. Record test doubles boundaries.
- [ ] 1225. Snapshot compat wave-9 notes.
- [ ] 1226. Verify notes match frozen contracts.
- [ ] 1227. Verify no note claims unmerged work.
- [ ] 1228. Add a no-mock audit for notes wave-9 tooling.
- [ ] 1229. Add a secret scan for notes wave-9 fixtures.
- [ ] 1230. Publish the compat wave-9 rollup.

## H123 — Oracle wave 9 (1231–1240)

- [ ] 1231. Record per-module capture commands.
- [ ] 1232. Record redaction invocation commands.
- [ ] 1233. Record scan invocation commands.
- [ ] 1234. Record preflight failure commands.
- [ ] 1235. Snapshot oracle wave-9 docs.
- [ ] 1236. Verify no oracle doc needs network.
- [ ] 1237. Verify no oracle doc needs credentials.
- [ ] 1238. Add a no-mock audit for oracle wave-9 docs.
- [ ] 1239. Add a secret scan for oracle wave-9 fixtures.
- [ ] 1240. Publish the oracle wave-9 rollup.

## H124 — Failure wave 9 (1241–1250)

- [ ] 1241. Matrix success-path shapes per surface.
- [ ] 1242. Matrix empty-result shapes per surface.
- [ ] 1243. Matrix cancel-before-start per surface.
- [ ] 1244. Matrix double-submit per surface.
- [ ] 1245. Snapshot failure wave-9 matrices.
- [ ] 1246. Verify no matrix claims an unrun case.
- [ ] 1247. Verify matrices cite code or fixtures.
- [ ] 1248. Add a no-mock audit for failure wave-9 tooling.
- [ ] 1249. Add a secret scan for failure wave-9 fixtures.
- [ ] 1250. Publish the failure wave-9 rollup.

## H125 — Deferred wave 9 (1251–1260)

- [ ] 1251. Re-age every deferred check.
- [ ] 1252. Close checks unblocked by merges.
- [ ] 1253. Reassign orphaned checks.
- [ ] 1254. Escalate checks over 150 days.
- [ ] 1255. Snapshot deferred wave-9 ledger.
- [ ] 1256. Verify no deferred check claimed done.
- [ ] 1257. Verify no deferred list needs credentials.
- [ ] 1258. Add a no-mock audit for deferred wave-9 tooling.
- [ ] 1259. Add a secret scan for deferred wave-9 fixtures.
- [ ] 1260. Publish the deferred wave-9 rollup.

## H126 — Fixture wave 9 (1261–1270)

- [ ] 1261. Audit new-surface fixture coverage.
- [ ] 1262. Audit fixture size growth.
- [ ] 1263. Audit parse times recorded.
- [ ] 1264. Audit provenance completeness.
- [ ] 1265. Snapshot fixture wave-9 ledger.
- [ ] 1266. Verify no step modifies frozen fixtures.
- [ ] 1267. Verify no step needs credentials.
- [ ] 1268. Add a no-mock audit for fixture wave-9 tooling.
- [ ] 1269. Add a secret scan for fixture wave-9 outputs.
- [ ] 1270. Publish the fixture wave-9 rollup.

## H127 — Ledger wave 9 (1271–1280)

- [ ] 1271. Spot-check 50 ledger rows.
- [ ] 1272. Record drift per row.
- [ ] 1273. Reconcile counts three ways.
- [ ] 1274. Flag stale rows with owners.
- [ ] 1275. Snapshot ledger wave-9 ledger.
- [ ] 1276. Verify no ledger edit by hand.
- [ ] 1277. Verify no ledger step needs credentials.
- [ ] 1278. Add a no-mock audit for ledger wave-9 tooling.
- [ ] 1279. Add a secret scan for ledger wave-9 outputs.
- [ ] 1280. Publish the ledger wave-9 rollup.

## H128 — Cross wave 9 (1281–1290)

- [ ] 1281. Cross-check probe determinism.
- [ ] 1282. Cross-check matrix freshness.
- [ ] 1283. Cross-check rollup completeness.
- [ ] 1284. Cross-check changelog coverage.
- [ ] 1285. Snapshot cross wave-9 matrix.
- [ ] 1286. Verify every cross claim cited.
- [ ] 1287. Verify no cross step needs credentials.
- [ ] 1288. Add a no-mock audit for cross wave-9 tooling.
- [ ] 1289. Add a secret scan for cross wave-9 outputs.
- [ ] 1290. Publish the cross wave-9 rollup.

## H129 — H118–H128 rollup (1291–1300)

- [ ] 1291. Add an H118–H128 evidence rollup.
- [ ] 1292. Reconcile H118–H128 with earlier rollups.
- [ ] 1293. List every deferred executable check with its owner.
- [ ] 1294. Add a no-mock audit for H118–H128 paths.
- [ ] 1295. Add a secret scan for H118–H128 fixtures.
- [ ] 1296. Verify no doc claims unmerged work.
- [ ] 1297. Verify no step ran project code.
- [ ] 1298. Add a changelog entry for H118–H128.
- [ ] 1299. Add a static review matrix for tasks 1181–1300.
- [ ] 1300. Publish the H118–H128 rollup.

## H130 — Gateway probe wave 10 (1301–1310)

- [ ] 1301. Probe ping/pong liveness shapes.
- [ ] 1302. Probe capability negotiation deltas.
- [ ] 1303. Probe session list pagination.
- [ ] 1304. Probe history window bounds.
- [ ] 1305. Snapshot probe wave-10 outputs.
- [ ] 1306. Verify no probe invents payloads.
- [ ] 1307. Verify no probe touches a live gateway.
- [ ] 1308. Add a no-mock audit for probe wave-10 code.
- [ ] 1309. Add a secret scan for probe wave-10 fixtures.
- [ ] 1310. Publish the probe wave-10 matrix.

## H131 — Cron probe wave 10 (1311–1320)

- [ ] 1311. Record timezone database version.
- [ ] 1312. Record DST rule tables.
- [ ] 1313. Record schedule fuzz samples.
- [ ] 1314. Record next-fire spot tables.
- [ ] 1315. Snapshot cron wave-10 outputs.
- [ ] 1316. Verify no cron probe fires a real job.
- [ ] 1317. Verify no cron probe needs credentials.
- [ ] 1318. Add a no-mock audit for cron wave-10 code.
- [ ] 1319. Add a secret scan for cron wave-10 fixtures.
- [ ] 1320. Publish the cron wave-10 matrix.

## H132 — ACP probe wave 10 (1321–1330)

- [ ] 1321. Probe initialize param shapes.
- [ ] 1322. Probe new-session param shapes.
- [ ] 1323. Probe prompt param shapes.
- [ ] 1324. Probe cancel param shapes.
- [ ] 1325. Snapshot ACP wave-10 outputs.
- [ ] 1326. Verify no ACP probe uses a live client.
- [ ] 1327. Verify no ACP probe needs credentials.
- [ ] 1328. Add a no-mock audit for ACP wave-10 code.
- [ ] 1329. Add a secret scan for ACP wave-10 fixtures.
- [ ] 1330. Publish the ACP wave-10 matrix.

## H133 — Redaction wave 10 (1331–1340)

- [ ] 1331. Audit token shapes in probe outputs.
- [ ] 1332. Audit key shapes in evidence files.
- [ ] 1333. Audit secret shapes in rollups.
- [ ] 1334. Audit redaction of new surfaces.
- [ ] 1335. Snapshot the eighth redaction matrix.
- [ ] 1336. Verify no audit modifies frozen fixtures.
- [ ] 1337. Verify findings recorded with severity.
- [ ] 1338. Add a no-mock audit for redaction wave-10 tooling.
- [ ] 1339. Add a secret scan for redaction wave-10 outputs.
- [ ] 1340. Publish the redaction wave-10 rollup.

## H134 — Compat wave 10 (1341–1350)

- [ ] 1341. Record probe-surface changes.
- [ ] 1342. Record matrix-surface changes.
- [ ] 1343. Record audit-surface changes.
- [ ] 1344. Record rollup-surface changes.
- [ ] 1345. Snapshot compat wave-10 notes.
- [ ] 1346. Verify notes match frozen contracts.
- [ ] 1347. Verify no note claims unmerged work.
- [ ] 1348. Add a no-mock audit for notes wave-10 tooling.
- [ ] 1349. Add a secret scan for notes wave-10 fixtures.
- [ ] 1350. Publish the compat wave-10 rollup.

## H135 — Oracle wave 10 (1351–1360)

- [ ] 1351. Record per-surface capture matrices.
- [ ] 1352. Record per-surface redaction counts.
- [ ] 1353. Record per-surface scan results.
- [ ] 1354. Record per-surface preflight results.
- [ ] 1355. Snapshot oracle wave-10 docs.
- [ ] 1356. Verify no oracle doc needs network.
- [ ] 1357. Verify no oracle doc needs credentials.
- [ ] 1358. Add a no-mock audit for oracle wave-10 docs.
- [ ] 1359. Add a secret scan for oracle wave-10 fixtures.
- [ ] 1360. Publish the oracle wave-10 rollup.

## H136 — Failure wave 10 (1361–1370)

- [ ] 1361. Matrix provider-error mapping per surface.
- [ ] 1362. Matrix transport-error mapping per surface.
- [ ] 1363. Matrix approval-denial mapping per surface.
- [ ] 1364. Matrix budget-exhaustion mapping per surface.
- [ ] 1365. Snapshot failure wave-10 matrices.
- [ ] 1366. Verify no matrix claims an unrun case.
- [ ] 1367. Verify matrices cite code or fixtures.
- [ ] 1368. Add a no-mock audit for failure wave-10 tooling.
- [ ] 1369. Add a secret scan for failure wave-10 fixtures.
- [ ] 1370. Publish the failure wave-10 rollup.

## H137 — Deferred wave 10 (1371–1380)

- [ ] 1371. Re-age every deferred check.
- [ ] 1372. Close checks unblocked by merges.
- [ ] 1373. Reassign orphaned checks.
- [ ] 1374. Escalate checks over 180 days.
- [ ] 1375. Snapshot deferred wave-10 ledger.
- [ ] 1376. Verify no deferred check claimed done.
- [ ] 1377. Verify no deferred list needs credentials.
- [ ] 1378. Add a no-mock audit for deferred wave-10 tooling.
- [ ] 1379. Add a secret scan for deferred wave-10 fixtures.
- [ ] 1380. Publish the deferred wave-10 rollup.

## H138 — Fixture wave 10 (1381–1390)

- [ ] 1381. Audit fixture growth trends.
- [ ] 1382. Audit fixture duplication trends.
- [ ] 1383. Audit provenance gaps.
- [ ] 1384. Audit parse performance.
- [ ] 1385. Snapshot fixture wave-10 ledger.
- [ ] 1386. Verify no step modifies frozen fixtures.
- [ ] 1387. Verify no step needs credentials.
- [ ] 1388. Add a no-mock audit for fixture wave-10 tooling.
- [ ] 1389. Add a secret scan for fixture wave-10 outputs.
- [ ] 1390. Publish the fixture wave-10 rollup.

## H139 — Ledger wave 10 (1391–1400)

- [ ] 1391. Spot-check 60 ledger rows.
- [ ] 1392. Record drift per row.
- [ ] 1393. Reconcile counts three ways.
- [ ] 1394. Flag stale rows with owners.
- [ ] 1395. Snapshot ledger wave-10 ledger.
- [ ] 1396. Verify no ledger edit by hand.
- [ ] 1397. Verify no ledger step needs credentials.
- [ ] 1398. Add a no-mock audit for ledger wave-10 tooling.
- [ ] 1399. Add a secret scan for ledger wave-10 outputs.
- [ ] 1400. Publish the ledger wave-10 rollup.

## H140 — Cross wave 10 (1401–1410)

- [ ] 1401. Cross-check wave-10 rollup coverage.
- [ ] 1402. Cross-check deferred aging accuracy.
- [ ] 1403. Cross-check fixture SHA currency.
- [ ] 1404. Cross-check ledger spot coverage.
- [ ] 1405. Snapshot cross wave-10 matrix.
- [ ] 1406. Verify every cross claim cited.
- [ ] 1407. Verify no cross step needs credentials.
- [ ] 1408. Add a no-mock audit for cross wave-10 tooling.
- [ ] 1409. Add a secret scan for cross wave-10 outputs.
- [ ] 1410. Publish the cross wave-10 rollup.

## H141 — H130–H140 rollup (1411–1420)

- [ ] 1411. Add an H130–H140 evidence rollup.
- [ ] 1412. Reconcile H130–H140 with earlier rollups.
- [ ] 1413. List every deferred executable check with its owner.
- [ ] 1414. Add a no-mock audit for H130–H140 paths.
- [ ] 1415. Add a secret scan for H130–H140 fixtures.
- [ ] 1416. Verify no doc claims unmerged work.
- [ ] 1417. Verify no step ran project code.
- [ ] 1418. Add a changelog entry for H130–H140.
- [ ] 1419. Add a static review matrix for tasks 1301–1420.
- [ ] 1420. Publish the H130–H140 rollup.

## H142 — Gateway probe wave 11 (1421–1430)

- [ ] 1421. Probe shutdown ordering.
- [ ] 1422. Probe concurrent sessions isolation.
- [ ] 1423. Probe slow-consumer backpressure.
- [ ] 1424. Probe oversized-payload rejection.
- [ ] 1425. Snapshot probe wave-11 outputs.
- [ ] 1426. Verify no probe invents payloads.
- [ ] 1427. Verify no probe touches a live gateway.
- [ ] 1428. Add a no-mock audit for probe wave-11 code.
- [ ] 1429. Add a secret scan for probe wave-11 fixtures.
- [ ] 1430. Publish the probe wave-11 matrix.

## H143 — Cron probe wave 11 (1431–1440)

- [ ] 1431. Record execution-history pruning.
- [ ] 1432. Record run-output retention.
- [ ] 1433. Record failure-retry ladders.
- [ ] 1434. Record timezone edge tables.
- [ ] 1435. Snapshot cron wave-11 outputs.
- [ ] 1436. Verify no cron probe fires a real job.
- [ ] 1437. Verify no cron probe needs credentials.
- [ ] 1438. Add a no-mock audit for cron wave-11 code.
- [ ] 1439. Add a secret scan for cron wave-11 fixtures.
- [ ] 1440. Publish the cron wave-11 matrix.

## H144 — ACP probe wave 11 (1441–1450)

- [ ] 1441. Probe multi-turn session shapes.
- [ ] 1442. Probe interleaved tool-call streams.
- [ ] 1443. Probe cancel-then-reprompt shapes.
- [ ] 1444. Probe error-envelope shapes.
- [ ] 1445. Snapshot ACP wave-11 outputs.
- [ ] 1446. Verify no ACP probe uses a live client.
- [ ] 1447. Verify no ACP probe needs credentials.
- [ ] 1448. Add a no-mock audit for ACP wave-11 code.
- [ ] 1449. Add a secret scan for ACP wave-11 fixtures.
- [ ] 1450. Publish the ACP wave-11 matrix.

## H145 — Redaction wave 11 (1451–1460)

- [ ] 1451. Audit new probe outputs for secrets.
- [ ] 1452. Audit new matrices for secrets.
- [ ] 1453. Audit new rollups for secrets.
- [ ] 1454. Audit new notes for secrets.
- [ ] 1455. Snapshot the ninth redaction matrix.
- [ ] 1456. Verify no audit modifies frozen fixtures.
- [ ] 1457. Verify findings recorded with severity.
- [ ] 1458. Add a no-mock audit for redaction wave-11 tooling.
- [ ] 1459. Add a secret scan for redaction wave-11 outputs.
- [ ] 1460. Publish the redaction wave-11 rollup.

## H146 — Compat wave 11 (1461–1470)

- [ ] 1461. Record probe command changes.
- [ ] 1462. Record matrix schema changes.
- [ ] 1463. Record evidence path changes.
- [ ] 1464. Record owner reassignments.
- [ ] 1465. Snapshot compat wave-11 notes.
- [ ] 1466. Verify notes match frozen contracts.
- [ ] 1467. Verify no note claims unmerged work.
- [ ] 1468. Add a no-mock audit for notes wave-11 tooling.
- [ ] 1469. Add a secret scan for notes wave-11 fixtures.
- [ ] 1470. Publish the compat wave-11 rollup.

## H147 — Oracle wave 11 (1471–1480)

- [ ] 1471. Record clean-clone reproduction steps.
- [ ] 1472. Record gate re-run evidence.
- [ ] 1473. Record flake triage entries.
- [ ] 1474. Record version-pin updates.
- [ ] 1475. Snapshot oracle wave-11 docs.
- [ ] 1476. Verify no oracle doc needs network.
- [ ] 1477. Verify no oracle doc needs credentials.
- [ ] 1478. Add a no-mock audit for oracle wave-11 docs.
- [ ] 1479. Add a secret scan for oracle wave-11 fixtures.
- [ ] 1480. Publish the oracle wave-11 rollup.

## H148 — Failure wave 11 (1481–1490)

- [ ] 1481. Matrix startup-failure handling per surface.
- [ ] 1482. Matrix shutdown-failure handling per surface.
- [ ] 1483. Matrix config-error handling per surface.
- [ ] 1484. Matrix dependency-missing handling per surface.
- [ ] 1485. Snapshot failure wave-11 matrices.
- [ ] 1486. Verify no matrix claims an unrun case.
- [ ] 1487. Verify matrices cite code or fixtures.
- [ ] 1488. Add a no-mock audit for failure wave-11 tooling.
- [ ] 1489. Add a secret scan for failure wave-11 fixtures.
- [ ] 1490. Publish the failure wave-11 rollup.

## H149 — Deferred wave 11 (1491–1500)

- [ ] 1491. Re-age every deferred check.
- [ ] 1492. Close checks unblocked by merges.
- [ ] 1493. Reassign orphaned checks.
- [ ] 1494. Escalate checks over 210 days.
- [ ] 1495. Snapshot deferred wave-11 ledger.
- [ ] 1496. Verify no deferred check claimed done.
- [ ] 1497. Verify no deferred list needs credentials.
- [ ] 1498. Add a no-mock audit for deferred wave-11 tooling.
- [ ] 1499. Add a secret scan for deferred wave-11 fixtures.
- [ ] 1500. Publish the deferred wave-11 rollup.

## H150 — Fixture wave 11 (1501–1510)

- [ ] 1501. Audit wave-11 fixture coverage deltas.
- [ ] 1502. Audit wave-11 parse performance.
- [ ] 1503. Audit wave-11 provenance deltas.
- [ ] 1504. Audit wave-11 size deltas.
- [ ] 1505. Snapshot fixture wave-11 ledger.
- [ ] 1506. Verify no step modifies frozen fixtures.
- [ ] 1507. Verify no step needs credentials.
- [ ] 1508. Add a no-mock audit for fixture wave-11 tooling.
- [ ] 1509. Add a secret scan for fixture wave-11 outputs.
- [ ] 1510. Publish the fixture wave-11 rollup.

## H151 — Ledger wave 11 (1511–1520)

- [ ] 1511. Spot-check 70 ledger rows.
- [ ] 1512. Record drift per row.
- [ ] 1513. Reconcile counts three ways.
- [ ] 1514. Flag stale rows with owners.
- [ ] 1515. Snapshot ledger wave-11 ledger.
- [ ] 1516. Verify no ledger edit by hand.
- [ ] 1517. Verify no ledger step needs credentials.
- [ ] 1518. Add a no-mock audit for ledger wave-11 tooling.
- [ ] 1519. Add a secret scan for ledger wave-11 outputs.
- [ ] 1520. Publish the ledger wave-11 rollup.

## H152 — Cross wave 11 (1521–1530)

- [ ] 1521. Cross-check wave-11 rollup coverage.
- [ ] 1522. Cross-check deferred aging accuracy.
- [ ] 1523. Cross-check fixture currency.
- [ ] 1524. Cross-check ledger spot coverage.
- [ ] 1525. Snapshot cross wave-11 matrix.
- [ ] 1526. Verify every cross claim cited.
- [ ] 1527. Verify no cross step needs credentials.
- [ ] 1528. Add a no-mock audit for cross wave-11 tooling.
- [ ] 1529. Add a secret scan for cross wave-11 outputs.
- [ ] 1530. Publish the cross wave-11 rollup.

## H153 — H142–H152 rollup (1531–1540)

- [ ] 1531. Add an H142–H152 evidence rollup.
- [ ] 1532. Reconcile H142–H152 with earlier rollups.
- [ ] 1533. List every deferred executable check with its owner.
- [ ] 1534. Add a no-mock audit for H142–H152 paths.
- [ ] 1535. Add a secret scan for H142–H152 fixtures.
- [ ] 1536. Verify no doc claims unmerged work.
- [ ] 1537. Verify no step ran project code.
- [ ] 1538. Add a changelog entry for H142–H152.
- [ ] 1539. Add a static review matrix for tasks 1421–1540.
- [ ] 1540. Publish the H142–H152 rollup.

## H154 — Gateway probe wave 12 (1541–1550)

- [ ] 1541. Probe session-close semantics.
- [ ] 1542. Probe duplicate-submit handling.
- [ ] 1543. Probe oversized-history handling.
- [ ] 1544. Probe idle-timeout handling.
- [ ] 1545. Snapshot probe wave-12 outputs.
- [ ] 1546. Verify no probe invents payloads.
- [ ] 1547. Verify no probe touches a live gateway.
- [ ] 1548. Add a no-mock audit for probe wave-12 code.
- [ ] 1549. Add a secret scan for probe wave-12 fixtures.
- [ ] 1550. Publish the probe wave-12 matrix.

## H155 — Cron probe wave 12 (1551–1560)

- [ ] 1551. Record store-compaction behavior.
- [ ] 1552. Record store-migration behavior.
- [ ] 1553. Record concurrent-scheduler behavior.
- [ ] 1554. Record clock-jump behavior.
- [ ] 1555. Snapshot cron wave-12 outputs.
- [ ] 1556. Verify no cron probe fires a real job.
- [ ] 1557. Verify no cron probe needs credentials.
- [ ] 1558. Add a no-mock audit for cron wave-12 code.
- [ ] 1559. Add a secret scan for cron wave-12 fixtures.
- [ ] 1560. Publish the cron wave-12 matrix.

## H156 — ACP probe wave 12 (1561–1570)

- [ ] 1561. Probe long-session stability.
- [ ] 1562. Probe rapid prompt sequences.
- [ ] 1563. Probe large-payload handling.
- [ ] 1564. Probe mixed-version negotiation.
- [ ] 1565. Snapshot ACP wave-12 outputs.
- [ ] 1566. Verify no ACP probe uses a live client.
- [ ] 1567. Verify no ACP probe needs credentials.
- [ ] 1568. Add a no-mock audit for ACP wave-12 code.
- [ ] 1569. Add a secret scan for ACP wave-12 fixtures.
- [ ] 1570. Publish the ACP wave-12 matrix.

## H157 — Redaction wave 12 (1571–1580)

- [ ] 1571. Final sweep all fixtures for secret shapes.
- [ ] 1572. Final sweep all probes for secrets.
- [ ] 1573. Final sweep all rollups for secrets.
- [ ] 1574. Final sweep all notes for secrets.
- [ ] 1575. Snapshot the tenth redaction matrix.
- [ ] 1576. Verify no audit modifies frozen fixtures.
- [ ] 1577. Verify findings recorded with severity.
- [ ] 1578. Add a no-mock audit for redaction wave-12 tooling.
- [ ] 1579. Add a secret scan for redaction wave-12 outputs.
- [ ] 1580. Publish the redaction wave-12 rollup.

## H158 — Compat wave 12 (1581–1590)

- [ ] 1581. Final per-surface wire-real tables.
- [ ] 1582. Final adapter rule tables.
- [ ] 1583. Final deviation closure tables.
- [ ] 1584. Final migration path tables.
- [ ] 1585. Snapshot compat wave-12 notes.
- [ ] 1586. Verify notes match frozen contracts.
- [ ] 1587. Verify no note claims unmerged work.
- [ ] 1588. Add a no-mock audit for notes wave-12 tooling.
- [ ] 1589. Add a secret scan for notes wave-12 fixtures.
- [ ] 1590. Publish the compat wave-12 rollup.

## H159 — Oracle wave 12 (1591–1600)

- [ ] 1591. Final capture command reference.
- [ ] 1592. Final redaction command reference.
- [ ] 1593. Final scan command reference.
- [ ] 1594. Final preflight command reference.
- [ ] 1595. Snapshot oracle wave-12 docs.
- [ ] 1596. Verify no oracle doc needs network.
- [ ] 1597. Verify no oracle doc needs credentials.
- [ ] 1598. Add a no-mock audit for oracle wave-12 docs.
- [ ] 1599. Add a secret scan for oracle wave-12 fixtures.
- [ ] 1600. Publish the oracle wave-12 rollup.

## H160 — Failure wave 12 (1601–1610)

- [ ] 1601. Final per-surface failure matrices.
- [ ] 1602. Final uncovered-case list with owners.
- [ ] 1603. Final cite-coverage audit.
- [ ] 1604. Final gap-closure proposals.
- [ ] 1605. Snapshot failure wave-12 matrices.
- [ ] 1606. Verify no matrix claims an unrun case.
- [ ] 1607. Verify matrices cite code or fixtures.
- [ ] 1608. Add a no-mock audit for failure wave-12 tooling.
- [ ] 1609. Add a secret scan for failure wave-12 fixtures.
- [ ] 1610. Publish the failure wave-12 rollup.

## H161 — Deferred wave 12 (1611–1620)

- [ ] 1611. Final deferred aging ledger.
- [ ] 1612. Final escalation list.
- [ ] 1613. Final orphan reassignment.
- [ ] 1614. Final closure list with merge cites.
- [ ] 1615. Snapshot deferred wave-12 ledger.
- [ ] 1616. Verify no deferred check claimed done.
- [ ] 1617. Verify no deferred list needs credentials.
- [ ] 1618. Add a no-mock audit for deferred wave-12 tooling.
- [ ] 1619. Add a secret scan for deferred wave-12 fixtures.
- [ ] 1620. Publish the deferred wave-12 rollup.

## H162 — Fixture wave 12 (1621–1630)

- [ ] 1621. Final fixture inventory with SHAs.
- [ ] 1622. Final provenance completeness audit.
- [ ] 1623. Final orphan-fixture disposition.
- [ ] 1624. Final size-growth report.
- [ ] 1625. Snapshot fixture wave-12 ledger.
- [ ] 1626. Verify no step modifies frozen fixtures.
- [ ] 1627. Verify no step needs credentials.
- [ ] 1628. Add a no-mock audit for fixture wave-12 tooling.
- [ ] 1629. Add a secret scan for fixture wave-12 outputs.
- [ ] 1630. Publish the fixture wave-12 rollup.

## H163 — Ledger wave 12 (1631–1640)

- [ ] 1631. Final 100-row spot check.
- [ ] 1632. Final drift report per row.
- [ ] 1633. Final three-way count reconcile.
- [ ] 1634. Final stale-row owner list.
- [ ] 1635. Snapshot ledger wave-12 ledger.
- [ ] 1636. Verify no ledger edit by hand.
- [ ] 1637. Verify no ledger step needs credentials.
- [ ] 1638. Add a no-mock audit for ledger wave-12 tooling.
- [ ] 1639. Add a secret scan for ledger wave-12 outputs.
- [ ] 1640. Publish the ledger wave-12 rollup.

## H164 — Cross wave 12 (1641–1650)

- [ ] 1641. Final cross-surface coverage matrix.
- [ ] 1642. Final cite-completeness audit.
- [ ] 1643. Final owner-coverage audit.
- [ ] 1644. Final freshness audit.
- [ ] 1645. Snapshot cross wave-12 matrix.
- [ ] 1646. Verify every cross claim cited.
- [ ] 1647. Verify no cross step needs credentials.
- [ ] 1648. Add a no-mock audit for cross wave-12 tooling.
- [ ] 1649. Add a secret scan for cross wave-12 outputs.
- [ ] 1650. Publish the cross wave-12 rollup.

## H165 — H154–H164 rollup (1651–1660)

- [ ] 1651. Add an H154–H164 evidence rollup.
- [ ] 1652. Reconcile H154–H164 with earlier rollups.
- [ ] 1653. List every deferred executable check with its owner.
- [ ] 1654. Add a no-mock audit for H154–H164 paths.
- [ ] 1655. Add a secret scan for H154–H164 fixtures.
- [ ] 1656. Verify no doc claims unmerged work.
- [ ] 1657. Verify no step ran project code.
- [ ] 1658. Add a changelog entry for H154–H164.
- [ ] 1659. Add a static review matrix for tasks 1541–1660.
- [ ] 1660. Publish the H154–H164 rollup.

## H166 — Probe deep wave 13 (1661–1670)

- [ ] 1661. Probe every gateway method at least once.
- [ ] 1662. Probe every cron fixture path at least once.
- [ ] 1663. Probe every ACP method at least once.
- [ ] 1664. Probe every error code at least once.
- [ ] 1665. Snapshot deep-probe coverage matrix.
- [ ] 1666. Verify no probe invents payloads.
- [ ] 1667. Verify no probe needs credentials.
- [ ] 1668. Add a no-mock audit for deep-probe code.
- [ ] 1669. Add a secret scan for deep-probe fixtures.
- [ ] 1670. Publish the deep-probe matrix.

## H167 — Matrix deep wave 13 (1671–1680)

- [ ] 1671. Matrix every method per transport.
- [ ] 1672. Matrix every error per surface.
- [ ] 1673. Matrix every cap per surface.
- [ ] 1674. Matrix every timeout per surface.
- [ ] 1675. Snapshot deep-matrix set.
- [ ] 1676. Verify no matrix claims an unrun case.
- [ ] 1677. Verify matrices cite code or fixtures.
- [ ] 1678. Add a no-mock audit for deep-matrix tooling.
- [ ] 1679. Add a secret scan for deep-matrix fixtures.
- [ ] 1680. Publish the deep-matrix set.

## H168 — Audit deep wave 13 (1681–1690)

- [ ] 1681. Audit all evidence files for secrets.
- [ ] 1682. Audit all probe scripts for secrets.
- [ ] 1683. Audit all matrices for secrets.
- [ ] 1684. Audit all rollups for secrets.
- [ ] 1685. Snapshot deep-audit matrix.
- [ ] 1686. Verify no audit modifies frozen files.
- [ ] 1687. Verify findings recorded with severity.
- [ ] 1688. Add a no-mock audit for deep-audit tooling.
- [ ] 1689. Add a secret scan for deep-audit outputs.
- [ ] 1690. Publish the deep-audit rollup.

## H169 — Notes deep wave 13 (1691–1700)

- [ ] 1691. Notes for every merged probe PR.
- [ ] 1692. Notes for every merged matrix PR.
- [ ] 1693. Notes for every merged audit PR.
- [ ] 1694. Notes for every merged rollup PR.
- [ ] 1695. Snapshot deep-notes set.
- [ ] 1696. Verify notes match frozen contracts.
- [ ] 1697. Verify no note claims unmerged work.
- [ ] 1698. Add a no-mock audit for deep-notes tooling.
- [ ] 1699. Add a secret scan for deep-notes fixtures.
- [ ] 1700. Publish the deep-notes set.

## H170 — Oracle deep wave 13 (1701–1710)

- [ ] 1701. Capture matrix per module with commands.
- [ ] 1702. Redaction counts per module.
- [ ] 1703. Scan results per module.
- [ ] 1704. Preflight results per python version.
- [ ] 1705. Snapshot deep-oracle docs.
- [ ] 1706. Verify no oracle doc needs network.
- [ ] 1707. Verify no oracle doc needs credentials.
- [ ] 1708. Add a no-mock audit for deep-oracle docs.
- [ ] 1709. Add a secret scan for deep-oracle fixtures.
- [ ] 1710. Publish the deep-oracle set.

## H171 — Rollup wave 13A (1711–1720)

- [ ] 1711. Add an H166–H170 evidence rollup.
- [ ] 1712. Reconcile H166–H170 with earlier rollups.
- [ ] 1713. List every deferred executable check with its owner.
- [ ] 1714. Add a no-mock audit for wave-13A paths.
- [ ] 1715. Add a secret scan for wave-13A fixtures.
- [ ] 1716. Verify no doc claims unmerged work.
- [ ] 1717. Verify no step ran project code.
- [ ] 1718. Add a changelog entry for wave-13A.
- [ ] 1719. Add a static review matrix for tasks 1661–1720.
- [ ] 1720. Publish the wave-13A rollup.

## H172 — Probe final wave 13 (1721–1730)

- [ ] 1721. Final probe command reference.
- [ ] 1722. Final probe output catalog.
- [ ] 1723. Final probe coverage gaps with owners.
- [ ] 1724. Final probe maintenance notes.
- [ ] 1725. Snapshot final-probe reference.
- [ ] 1726. Verify no reference needs credentials.
- [ ] 1727. Verify references cite merged work.
- [ ] 1728. Add a no-mock audit for final-probe docs.
- [ ] 1729. Add a secret scan for final-probe fixtures.
- [ ] 1730. Publish the final-probe reference.

## H173 — Matrix final wave 13 (1731–1740)

- [ ] 1731. Final matrix catalog with cites.
- [ ] 1732. Final matrix gap list with owners.
- [ ] 1733. Final matrix freshness ledger.
- [ ] 1734. Final matrix maintenance notes.
- [ ] 1735. Snapshot final-matrix catalog.
- [ ] 1736. Verify no matrix claims an unrun case.
- [ ] 1737. Verify matrices cite code or fixtures.
- [ ] 1738. Add a no-mock audit for final-matrix tooling.
- [ ] 1739. Add a secret scan for final-matrix fixtures.
- [ ] 1740. Publish the final-matrix catalog.

## H174 — Audit final wave 13 (1741–1750)

- [ ] 1741. Final secret-scan catalog.
- [ ] 1742. Final no-mock catalog.
- [ ] 1743. Final findings disposition.
- [ ] 1744. Final audit maintenance notes.
- [ ] 1745. Snapshot final-audit catalog.
- [ ] 1746. Verify no audit modifies frozen files.
- [ ] 1747. Verify findings recorded with severity.
- [ ] 1748. Add a no-mock audit for final-audit tooling.
- [ ] 1749. Add a secret scan for final-audit outputs.
- [ ] 1750. Publish the final-audit catalog.

## H175 — Notes final wave 13 (1751–1760)

- [ ] 1751. Final compat notes catalog.
- [ ] 1752. Final deviation closure status.
- [ ] 1753. Final migration path index.
- [ ] 1754. Final notes maintenance notes.
- [ ] 1755. Snapshot final-notes catalog.
- [ ] 1756. Verify notes match frozen contracts.
- [ ] 1757. Verify no note claims unmerged work.
- [ ] 1758. Add a no-mock audit for final-notes tooling.
- [ ] 1759. Add a secret scan for final-notes fixtures.
- [ ] 1760. Publish the final-notes catalog.

## H176 — Oracle final wave 13 (1761–1770)

- [ ] 1761. Final oracle command reference.
- [ ] 1762. Final per-module evidence index.
- [ ] 1763. Final rerun instructions.
- [ ] 1764. Final troubleshooting index.
- [ ] 1765. Snapshot final-oracle reference.
- [ ] 1766. Verify no oracle doc needs network.
- [ ] 1767. Verify no oracle doc needs credentials.
- [ ] 1768. Add a no-mock audit for final-oracle docs.
- [ ] 1769. Add a secret scan for final-oracle fixtures.
- [ ] 1770. Publish the final-oracle reference.

## H177 — Rollup wave 13B (1771–1780)

- [ ] 1771. Add an H172–H176 evidence rollup.
- [ ] 1772. Reconcile H172–H176 with the wave-13A rollup.
- [ ] 1773. List every deferred executable check with its owner.
- [ ] 1774. Add a no-mock audit for wave-13B paths.
- [ ] 1775. Add a secret scan for wave-13B fixtures.
- [ ] 1776. Verify no doc claims unmerged work.
- [ ] 1777. Verify no step ran project code.
- [ ] 1778. Add a changelog entry for wave-13B.
- [ ] 1779. Add a static review matrix for tasks 1721–1780.
- [ ] 1780. Publish the wave-13B rollup.

## H178 — Lane evidence final (1781–1790)

- [ ] 1781. Final evidence index for all H boxes.
- [ ] 1782. Final deferred-check master list.
- [ ] 1783. Final fixture master inventory.
- [ ] 1784. Final changelog coverage audit.
- [ ] 1785. Snapshot lane-final index.
- [ ] 1786. Verify every index entry cited.
- [ ] 1787. Verify no index entry needs credentials.
- [ ] 1788. Add a no-mock audit for lane-final paths.
- [ ] 1789. Add a secret scan for lane-final fixtures.
- [ ] 1790. Publish the lane-final index.

## H179 — Lane matrix final (1791–1800)

- [ ] 1791. Final pass/blocked matrix all surfaces.
- [ ] 1792. Final known-gaps with owners.
- [ ] 1793. Final failure-mode compendium.
- [ ] 1794. Final compat compendium.
- [ ] 1795. Snapshot lane-final matrices.
- [ ] 1796. Verify no matrix claims an unrun case.
- [ ] 1797. Verify matrices cite code or fixtures.
- [ ] 1798. Add a no-mock audit for lane-final tooling.
- [ ] 1799. Add a secret scan for lane-final fixtures.
- [ ] 1800. Publish the lane-final matrices.

## H180 — Evidence deep wave 14 (1801–1810)

- [ ] 1801. Evidence for every merged probe PR.
- [ ] 1802. Evidence for every merged matrix PR.
- [ ] 1803. Evidence for every merged audit PR.
- [ ] 1804. Evidence for every merged notes PR.
- [ ] 1805. Snapshot evidence-deep index.
- [ ] 1806. Verify every entry cited.
- [ ] 1807. Verify no entry needs credentials.
- [ ] 1808. Add a no-mock audit for evidence-deep paths.
- [ ] 1809. Add a secret scan for evidence-deep fixtures.
- [ ] 1810. Publish the evidence-deep index.

## H181 — Gap deep wave 14 (1811–1820)

- [ ] 1811. Age every known gap in days.
- [ ] 1812. Owner for every gap.
- [ ] 1813. Closure criteria per gap.
- [ ] 1814. Stale-gap escalation list.
- [ ] 1815. Snapshot gap-deep ledger.
- [ ] 1816. Verify no gap claimed closed without cite.
- [ ] 1817. Verify no gap needs credentials.
- [ ] 1818. Add a no-mock audit for gap-deep tooling.
- [ ] 1819. Add a secret scan for gap-deep outputs.
- [ ] 1820. Publish the gap-deep ledger.

## H182 — Fixture deep wave 14 (1821–1830)

- [ ] 1821. Per-fixture consumer list.
- [ ] 1822. Per-fixture freshness date.
- [ ] 1823. Per-fixture SHA ledger.
- [ ] 1824. Orphan-fixture verdicts.
- [ ] 1825. Snapshot fixture-deep ledger.
- [ ] 1826. Verify no step modifies frozen fixtures.
- [ ] 1827. Verify no step needs credentials.
- [ ] 1828. Add a no-mock audit for fixture-deep tooling.
- [ ] 1829. Add a secret scan for fixture-deep outputs.
- [ ] 1830. Publish the fixture-deep ledger.

## H183 — Ledger deep wave 14 (1831–1840)

- [ ] 1831. Per-row evidence links.
- [ ] 1832. Per-row drift notes.
- [ ] 1833. Partial-row promotion criteria.
- [ ] 1834. Missing-row claim checklist.
- [ ] 1835. Snapshot ledger-deep ledger.
- [ ] 1836. Verify no ledger edit by hand.
- [ ] 1837. Verify no ledger step needs credentials.
- [ ] 1838. Add a no-mock audit for ledger-deep tooling.
- [ ] 1839. Add a secret scan for ledger-deep outputs.
- [ ] 1840. Publish the ledger-deep ledger.

## H184 — Rollup wave 14A (1841–1850)

- [ ] 1841. Add an H180–H183 evidence rollup.
- [ ] 1842. Reconcile H180–H183 with earlier rollups.
- [ ] 1843. List every deferred executable check with its owner.
- [ ] 1844. Add a no-mock audit for wave-14A paths.
- [ ] 1845. Add a secret scan for wave-14A fixtures.
- [ ] 1846. Verify no doc claims unmerged work.
- [ ] 1847. Verify no step ran project code.
- [ ] 1848. Add a changelog entry for wave-14A.
- [ ] 1849. Add a static review matrix for tasks 1801–1850.
- [ ] 1850. Publish the wave-14A rollup.

## H185 — Probe coverage final (1851–1860)

- [ ] 1851. Coverage of every gateway fixture.
- [ ] 1852. Coverage of every cron fixture.
- [ ] 1853. Coverage of every ACP fixture.
- [ ] 1854. Coverage of every oracle fixture.
- [ ] 1855. Snapshot final coverage matrix.
- [ ] 1856. Verify no probe invents payloads.
- [ ] 1857. Verify no probe needs credentials.
- [ ] 1858. Add a no-mock audit for final-coverage code.
- [ ] 1859. Add a secret scan for final-coverage fixtures.
- [ ] 1860. Publish the final coverage matrix.

## H186 — Matrix coverage final (1861–1870)

- [ ] 1861. Coverage of every error code.
- [ ] 1862. Coverage of every cap.
- [ ] 1863. Coverage of every timeout.
- [ ] 1864. Coverage of every budget.
- [ ] 1865. Snapshot final matrix coverage.
- [ ] 1866. Verify no matrix claims an unrun case.
- [ ] 1867. Verify matrices cite code or fixtures.
- [ ] 1868. Add a no-mock audit for final-matrix tooling.
- [ ] 1869. Add a secret scan for final-matrix fixtures.
- [ ] 1870. Publish the final matrix coverage.

## H187 — Audit coverage final (1871–1880)

- [ ] 1871. Coverage of every evidence file.
- [ ] 1872. Coverage of every probe script.
- [ ] 1873. Coverage of every rollup.
- [ ] 1874. Coverage of every note.
- [ ] 1875. Snapshot final audit coverage.
- [ ] 1876. Verify no audit modifies frozen files.
- [ ] 1877. Verify findings recorded with severity.
- [ ] 1878. Add a no-mock audit for final-audit tooling.
- [ ] 1879. Add a secret scan for final-audit outputs.
- [ ] 1880. Publish the final audit coverage.

## H188 — Notes coverage final (1881–1890)

- [ ] 1881. Coverage of every merged Hermes PR.
- [ ] 1882. Coverage of every deviation.
- [ ] 1883. Coverage of every migration path.
- [ ] 1884. Coverage of every adapter rule.
- [ ] 1885. Snapshot final notes coverage.
- [ ] 1886. Verify notes match frozen contracts.
- [ ] 1887. Verify no note claims unmerged work.
- [ ] 1888. Add a no-mock audit for final-notes tooling.
- [ ] 1889. Add a secret scan for final-notes fixtures.
- [ ] 1890. Publish the final notes coverage.

## H189 — Oracle coverage final (1891–1900)

- [ ] 1891. Coverage of every oracle module.
- [ ] 1892. Coverage of every capture command.
- [ ] 1893. Coverage of every redaction rule.
- [ ] 1894. Coverage of every scan rule.
- [ ] 1895. Snapshot final oracle coverage.
- [ ] 1896. Verify no oracle doc needs network.
- [ ] 1897. Verify no oracle doc needs credentials.
- [ ] 1898. Add a no-mock audit for final-oracle docs.
- [ ] 1899. Add a secret scan for final-oracle fixtures.
- [ ] 1900. Publish the final oracle coverage.

## H190 — Rollup wave 14B (1901–1910)

- [ ] 1901. Add an H185–H189 evidence rollup.
- [ ] 1902. Reconcile H185–H189 with the wave-14A rollup.
- [ ] 1903. List every deferred executable check with its owner.
- [ ] 1904. Add a no-mock audit for wave-14B paths.
- [ ] 1905. Add a secret scan for wave-14B fixtures.
- [ ] 1906. Verify no doc claims unmerged work.
- [ ] 1907. Verify no step ran project code.
- [ ] 1908. Add a changelog entry for wave-14B.
- [ ] 1909. Add a static review matrix for tasks 1851–1910.
- [ ] 1910. Publish the wave-14B rollup.

## H191 — Evidence master (1911–1920)

- [ ] 1911. Master index of all verification evidence.
- [ ] 1912. Master deferred-check list with owners.
- [ ] 1913. Master fixture inventory with SHAs.
- [ ] 1914. Master changelog coverage audit.
- [ ] 1915. Snapshot evidence master.
- [ ] 1916. Verify every entry cited.
- [ ] 1917. Verify no entry needs credentials.
- [ ] 1918. Add a no-mock audit for evidence-master paths.
- [ ] 1919. Add a secret scan for evidence-master fixtures.
- [ ] 1920. Publish the evidence master.

## H192 — Matrix master (1921–1930)

- [ ] 1921. Master pass/blocked matrix all surfaces.
- [ ] 1922. Master known-gaps with owners.
- [ ] 1923. Master failure-mode compendium.
- [ ] 1924. Master compat compendium.
- [ ] 1925. Snapshot matrix master.
- [ ] 1926. Verify no matrix claims an unrun case.
- [ ] 1927. Verify matrices cite code or fixtures.
- [ ] 1928. Add a no-mock audit for matrix-master tooling.
- [ ] 1929. Add a secret scan for matrix-master fixtures.
- [ ] 1930. Publish the matrix master.

## H193 — Audit master (1931–1940)

- [ ] 1931. Master redaction matrix all waves.
- [ ] 1932. Master no-mock coverage.
- [ ] 1933. Master secret-scan coverage.
- [ ] 1934. Master findings disposition.
- [ ] 1935. Snapshot audit master.
- [ ] 1936. Verify no audit modifies frozen files.
- [ ] 1937. Verify findings recorded with severity.
- [ ] 1938. Add a no-mock audit for audit-master tooling.
- [ ] 1939. Add a secret scan for audit-master outputs.
- [ ] 1940. Publish the audit master.

## H194 — Notes master (1941–1950)

- [ ] 1941. Master compat notes all waves.
- [ ] 1942. Master deviation closure status.
- [ ] 1943. Master migration path index.
- [ ] 1944. Master adapter rule index.
- [ ] 1945. Snapshot notes master.
- [ ] 1946. Verify notes match frozen contracts.
- [ ] 1947. Verify no note claims unmerged work.
- [ ] 1948. Add a no-mock audit for notes-master tooling.
- [ ] 1949. Add a secret scan for notes-master fixtures.
- [ ] 1950. Publish the notes master.

## H195 — Oracle master (1951–1960)

- [ ] 1951. Master oracle command reference.
- [ ] 1952. Master per-module evidence index.
- [ ] 1953. Master rerun instructions.
- [ ] 1954. Master troubleshooting index.
- [ ] 1955. Snapshot oracle master.
- [ ] 1956. Verify no oracle doc needs network.
- [ ] 1957. Verify no oracle doc needs credentials.
- [ ] 1958. Add a no-mock audit for oracle-master docs.
- [ ] 1959. Add a secret scan for oracle-master fixtures.
- [ ] 1960. Publish the oracle master.

## H196 — Rollup master (1961–1970)

- [ ] 1961. Master rollup of all H rollups.
- [ ] 1962. Reconcile all wave rollups 1–2000 scope.
- [ ] 1963. Final deferred executable check list.
- [ ] 1964. Final no-mock audit for the lane.
- [ ] 1965. Final secret scan for the lane.
- [ ] 1966. Verify no doc claims unmerged work.
- [ ] 1967. Verify no step ran project code.
- [ ] 1968. Add a changelog entry for the master rollup.
- [ ] 1969. Add a static review matrix for tasks 1911–1970.
- [ ] 1970. Publish the rollup master.

## H197 — Lane evidence final (1971–1980)

- [ ] 1971. Final evidence index for all H boxes.
- [ ] 1972. Final deferred-check master with owners.
- [ ] 1973. Final fixture master inventory.
- [ ] 1974. Final changelog coverage audit.
- [ ] 1975. Snapshot lane-final index.
- [ ] 1976. Verify every index entry cited.
- [ ] 1977. Verify no index entry needs credentials.
- [ ] 1978. Add a no-mock audit for lane-final paths.
- [ ] 1979. Add a secret scan for lane-final fixtures.
- [ ] 1980. Publish the lane-final index.

## H198 — Lane matrix final (1981–1990)

- [ ] 1981. Final pass/blocked matrix all surfaces.
- [ ] 1982. Final known-gaps with owners.
- [ ] 1983. Final failure-mode compendium.
- [ ] 1984. Final compat compendium.
- [ ] 1985. Snapshot lane-final matrices.
- [ ] 1986. Verify no matrix claims an unrun case.
- [ ] 1987. Verify matrices cite code or fixtures.
- [ ] 1988. Add a no-mock audit for lane-final tooling.
- [ ] 1989. Add a secret scan for lane-final fixtures.
- [ ] 1990. Publish the lane-final matrices.

## H199 — Wave-12 completion (1991–2000)

- [ ] 1991. Add a final H70–H198 evidence rollup.
- [ ] 1992. Reconcile all H rollups 1–2000 (wave scope).
- [ ] 1993. List every deferred executable check with its owner.
- [ ] 1994. Verify the oracle reproduces from a clean clone.
- [ ] 1995. Add a fixture-inventory audit for all surfaces.
- [ ] 1996. Add a no-mock audit for verification-owned paths.
- [ ] 1997. Add a secret scan for all verification fixtures.
- [ ] 1998. Add a changelog entry for the 2000-box wave.
- [ ] 1999. Add a static review matrix for tasks 1–2000.
- [ ] 2000. Publish the wave completion report for verification.

## H200 — Gateway probe wave 13 (2001–2010)

- [ ] 2001. Probe gateway handshake against fixture server; record exact command.
- [ ] 2002. Probe gateway session attach/detach; record replay output.
- [ ] 2003. Probe gateway streaming chunks; record sequence numbers.
- [ ] 2004. Probe gateway replay ring bounds at 512 frames.
- [ ] 2005. Probe gateway auth accept/reject paths (no live secrets).
- [ ] 2006. Record gateway probe failures with exact error text.
- [ ] 2007. Redact every H200 fixture before commit; scan.
- [ ] 2008. Compare probe output vs `verification/gateway-contract.md`.
- [ ] 2009. Snapshot the H200 probe matrix.
- [ ] 2010. Add a static review matrix for tasks 2001–2010.

## H201 — Cron probe wave 13 (2011–2020)

- [ ] 2011. Probe cron schedule parsing against fixtures; record output.
- [ ] 2012. Probe cron catch-up semantics; record decision table.
- [ ] 2013. Probe cron auth-compare paths; record matrix.
- [ ] 2014. Probe cron failure modes; record exact messages.
- [ ] 2015. Probe cron run-history shape vs contract.
- [ ] 2016. Record cron probe gaps with owner and blocker.
- [ ] 2017. Redact every H201 fixture before commit; scan.
- [ ] 2018. Compare probe output vs `verification/cron-contract.md`.
- [ ] 2019. Snapshot the H201 probe matrix.
- [ ] 2020. Add a static review matrix for tasks 2011–2020.

## H202 — ACP probe wave 13 (2021–2030)

- [ ] 2021. Probe ACP method surface vs frozen contract.
- [ ] 2022. Probe ACP load/prompt/cancel/disconnect edges on fixtures.
- [ ] 2023. Probe ACP renegotiation path; record outcome.
- [ ] 2024. Probe ACP timeout-deny; record evidence.
- [ ] 2025. Probe ACP transcript audit shape.
- [ ] 2026. Record ACP probe gaps with owner and blocker.
- [ ] 2027. Redact every H202 fixture before commit; scan.
- [ ] 2028. Compare probe output vs ACP contract docs.
- [ ] 2029. Snapshot the H202 probe matrix.
- [ ] 2030. Add a static review matrix for tasks 2021–2030.

## H203 — Oracle harness wave 13 (2031–2040)

- [ ] 2031. Map the oracle preflight checks to docs.
- [ ] 2032. Verify the oracle setup doc matches xtask behavior.
- [ ] 2033. Record oracle Python version + pin in the rollup.
- [ ] 2034. Probe prompt capture on one fixture; record command.
- [ ] 2035. Probe provider capture on one fixture; record command.
- [ ] 2036. Probe tool capture on one fixture; record command.
- [ ] 2037. Redact every H203 capture before commit; scan.
- [ ] 2038. Record deferred oracle runs with named blockers.
- [ ] 2039. Snapshot the H203 harness matrix.
- [ ] 2040. Add a static review matrix for tasks 2031–2040.

## H204 — Redaction audit wave 13 (2041–2050)

- [ ] 2041. Re-audit gateway fixtures for credential leakage.
- [ ] 2042. Re-audit cron fixtures for credential leakage.
- [ ] 2043. Re-audit ACP fixtures for credential leakage.
- [ ] 2044. Re-audit oracle captures for secret leakage.
- [ ] 2045. Re-audit H200–H203 fixtures for leakage.
- [ ] 2046. Verify scanner covers all new fixture dirs.
- [ ] 2047. Verify no key material in test or fixture names.
- [ ] 2048. Verify `.env` content absent from every fixture.
- [ ] 2049. Snapshot the H204 redaction checklist.
- [ ] 2050. Add a static review matrix for tasks 2041–2050.

## H205 — Compat-notes wave 13 (2051–2060)

- [ ] 2051. Record gateway wire deviations found in H200 probes.
- [ ] 2052. Record cron wire deviations found in H201 probes.
- [ ] 2053. Record ACP wire deviations found in H202 probes.
- [ ] 2054. Add adapter examples for each deviation fixed.
- [ ] 2055. Verify every deviation cites contract section.
- [ ] 2056. Verify no deviation is presented as resolved without a fix.
- [ ] 2057. Cross-link deviations to the gateway lane reconcile items.
- [ ] 2058. Date-stamp the wave-13 compat notes with main commit.
- [ ] 2059. Snapshot the H205 compat index.
- [ ] 2060. Add a static review matrix for tasks 2051–2060.

## H206 — Failure-mode matrices 13 (2061–2070)

- [ ] 2061. Build the gateway per-surface failure table from H200.
- [ ] 2062. Build the cron per-surface failure table from H201.
- [ ] 2063. Build the ACP per-surface failure table from H202.
- [ ] 2064. Snapshot gateway failure fixtures with exact messages.
- [ ] 2065. Snapshot cron failure fixtures with exact messages.
- [ ] 2066. Snapshot ACP failure fixtures with exact messages.
- [ ] 2067. Verify every failure row cites a probe or a named blocker.
- [ ] 2068. Redact every H206 fixture before commit; scan.
- [ ] 2069. Snapshot the H206 failure index.
- [ ] 2070. Add a static review matrix for tasks 2061–2070.

## H207 — Cross-surface compare 13 (2071–2080)

- [ ] 2071. Compare auth handling across gateway/cron/ACP fixtures.
- [ ] 2072. Compare redaction handling across surfaces.
- [ ] 2073. Compare shutdown/disconnect across surfaces.
- [ ] 2074. Compare error taxonomy across surfaces.
- [ ] 2075. Record divergences with owning surface.
- [ ] 2076. Verify comparisons cite fixture paths.
- [ ] 2077. Redact every H207 fixture before commit; scan.
- [ ] 2078. Propose reconciliations; Hermes implements, Buffy approves.
- [ ] 2079. Snapshot the H207 compare matrix.
- [ ] 2080. Add a static review matrix for tasks 2071–2080.

## H208 — Fixture inventory 13 (2081–2090)

- [ ] 2081. Inventory all H200–H207 fixtures with SHA-256.
- [ ] 2082. Verify every fixture parses (JSON/YAML as applicable).
- [ ] 2083. Verify PROVENANCE lists every new fixture source.
- [ ] 2084. Remove orphan fixtures with no citing doc.
- [ ] 2085. Verify fixture parse gate covers new dirs.
- [ ] 2086. Record fixture TODOs (missing schemas, latency notes).
- [ ] 2087. Verify no fixture duplicates an older one.
- [ ] 2088. Redact-sweep the inventory before commit.
- [ ] 2089. Snapshot the H208 inventory index.
- [ ] 2090. Add a static review matrix for tasks 2081–2090.

## H209 — Live-evidence queue 13 (2091–2100)

- [ ] 2091. Queue the one-shot turn evidence (blocked: no runtime).
- [ ] 2092. Queue the permission-flow evidence (blocked: no server flow).
- [ ] 2093. Queue the session-evidence run (blocked: no write path).
- [ ] 2094. Queue the latency-measurement run (blocked: no targets).
- [ ] 2095. Queue the live ACP session (blocked: no live client).
- [ ] 2096. Verify each queued item names its blocker honestly.
- [ ] 2097. Verify nothing counted as evidence without a run.
- [ ] 2098. Date-stamp the queue with the main commit.
- [ ] 2099. Snapshot the H209 live queue.
- [ ] 2100. Add a static review matrix for tasks 2091–2100.

## H210 — Gateway probe wave 14 (2101–2110)

- [ ] 2101. Probe reconnect replay vs fixture client; record output.
- [ ] 2102. Probe real-client attach shape (fixture-only).
- [ ] 2103. Probe binary-level frame boundaries on fixtures.
- [ ] 2104. Probe `latest_seq` semantics on replay fixtures.
- [ ] 2105. Probe id-format edges on replay fixtures.
- [ ] 2106. Record byte-cap deviations found.
- [ ] 2107. Redact every H210 fixture before commit; scan.
- [ ] 2108. Compare output vs gateway contract §45.
- [ ] 2109. Snapshot the H210 probe matrix.
- [ ] 2110. Add a static review matrix for tasks 2101–2110.

## H211 — Cron probe wave 14 (2111–2120)

- [ ] 2111. Probe schedule jitter handling on fixtures.
- [ ] 2112. Probe missed-run backfill policy; record table.
- [ ] 2113. Probe overlapping-run policy; record outcome.
- [ ] 2114. Probe timezone-edge schedules on fixtures.
- [ ] 2115. Probe run-history pruning shape.
- [ ] 2116. Record cron probe gaps with blockers.
- [ ] 2117. Redact every H211 fixture before commit; scan.
- [ ] 2118. Compare output vs cron contract.
- [ ] 2119. Snapshot the H211 probe matrix.
- [ ] 2120. Add a static review matrix for tasks 2111–2120.

## H212 — ACP probe wave 14 (2121–2130)

- [ ] 2121. Probe ACP capability negotiation on fixtures.
- [ ] 2122. Probe ACP mid-session re-auth shape.
- [ ] 2123. Probe ACP large-payload chunking on fixtures.
- [ ] 2124. Probe ACP error-code taxonomy on fixtures.
- [ ] 2125. Probe ACP session-export shape.
- [ ] 2126. Record ACP probe gaps with blockers.
- [ ] 2127. Redact every H212 fixture before commit; scan.
- [ ] 2128. Compare output vs ACP contract.
- [ ] 2129. Snapshot the H212 probe matrix.
- [ ] 2130. Add a static review matrix for tasks 2121–2130.

## H213 — Oracle harness wave 14 (2131–2140)

- [ ] 2131. Extend the preflight map for new module surfaces.
- [ ] 2132. Verify setup doc covers venv creation.
- [ ] 2133. Verify setup doc covers pin checkout.
- [ ] 2134. Capture one prompt fixture; record exact command.
- [ ] 2135. Capture one provider fixture; record exact command.
- [ ] 2136. Capture one tool fixture; record exact command.
- [ ] 2137. Redact every H213 capture before commit; scan.
- [ ] 2138. Record deferred captures with blockers.
- [ ] 2139. Snapshot the H213 harness matrix.
- [ ] 2140. Add a static review matrix for tasks 2131–2140.

## H214 — Redaction audit wave 14 (2141–2150)

- [ ] 2141. Re-audit H210–H213 fixtures for leakage.
- [ ] 2142. Audit gateway server-core fixtures for leakage.
- [ ] 2143. Audit cron server-core fixtures for leakage.
- [ ] 2144. Audit ACP server-core fixtures for leakage.
- [ ] 2145. Verify scanner patterns cover new token formats.
- [ ] 2146. Verify no session tokens in replay fixtures.
- [ ] 2147. Verify no bearer tokens in ACP fixtures.
- [ ] 2148. Verify no API keys in oracle captures.
- [ ] 2149. Snapshot the H214 redaction checklist.
- [ ] 2150. Add a static review matrix for tasks 2141–2150.

## H215 — Compat-notes wave 14 (2151–2160)

- [ ] 2151. Record wave-14 gateway deviations with contract cites.
- [ ] 2152. Record wave-14 cron deviations with contract cites.
- [ ] 2153. Record wave-14 ACP deviations with contract cites.
- [ ] 2154. Update adapter examples for fixed deviations.
- [ ] 2155. Verify fixed deviations cite the fixing PR.
- [ ] 2156. Verify open deviations have owning lanes.
- [ ] 2157. Reconcile wave-13 vs wave-14 deviation lists.
- [ ] 2158. Date-stamp wave-14 notes with main commit.
- [ ] 2159. Snapshot the H215 compat index.
- [ ] 2160. Add a static review matrix for tasks 2151–2160.

## H216 — Failure-mode matrices 14 (2161–2170)

- [ ] 2161. Extend the gateway failure table with H210 rows.
- [ ] 2162. Extend the cron failure table with H211 rows.
- [ ] 2163. Extend the ACP failure table with H212 rows.
- [ ] 2164. Snapshot new failure fixtures with exact messages.
- [ ] 2165. Verify every row cites a probe or blocker.
- [ ] 2166. Verify no invented failure text (fixtures only).
- [ ] 2167. Cross-link failures to compat deviations.
- [ ] 2168. Redact every H216 fixture before commit; scan.
- [ ] 2169. Snapshot the H216 failure index.
- [ ] 2170. Add a static review matrix for tasks 2161–2170.

## H217 — Cross-surface compare 14 (2171–2180)

- [ ] 2171. Compare retry semantics across surfaces.
- [ ] 2172. Compare cancellation semantics across surfaces.
- [ ] 2173. Compare budget-cap semantics across surfaces.
- [ ] 2174. Compare redaction depth across surfaces.
- [ ] 2175. Record divergences with owning surface.
- [ ] 2176. Verify comparisons cite fixture paths.
- [ ] 2177. Redact every H217 fixture before commit; scan.
- [ ] 2178. Propose reconciliations with evidence links.
- [ ] 2179. Snapshot the H217 compare matrix.
- [ ] 2180. Add a static review matrix for tasks 2171–2180.

## H218 — Rollup wave 13–14 (2181–2190)

- [ ] 2181. Roll up H200–H209 evidence into one index.
- [ ] 2182. Roll up H210–H217 evidence into one index.
- [ ] 2183. Reconcile H200–H217 rollups with H70–H199.
- [ ] 2184. List deferred executable checks with owners.
- [ ] 2185. Verify no box counted without evidence or blocker.
- [ ] 2186. Verify rollup cites merge commits for merged PRs.
- [ ] 2187. Verify open PRs cited as open, not merged.
- [ ] 2188. Date-stamp the rollup with the main commit.
- [ ] 2189. Snapshot the H218 rollup index.
- [ ] 2190. Add a static review matrix for tasks 2181–2190.

## H219 — Ledger + docs wave 14 (2191–2200)

- [ ] 2191. Verify ledger regeneration steps still documented.
- [ ] 2192. Verify provenance covers H200–H218 fixtures.
- [ ] 2193. Audit verification link health (report only).
- [ ] 2194. Verify oracle runtime docs match xtask behavior.
- [ ] 2195. Verify no verification doc claims a run that never ran.
- [ ] 2196. Verify changelog drafts exist for shipped surfaces only.
- [ ] 2197. Verify release checklist matches current gates.
- [ ] 2198. Redact-sweep verification docs before commit.
- [ ] 2199. Snapshot the H219 docs index.
- [ ] 2200. Add a static review matrix for tasks 2191–2200.

## H220 — Gateway probe wave 15 (2201–2210)

- [ ] 2201. Probe session-limit enforcement on fixtures.
- [ ] 2202. Probe auth-scope edges on fixtures.
- [ ] 2203. Probe replay-window truncation on fixtures.
- [ ] 2204. Probe concurrent-session isolation on fixtures.
- [ ] 2205. Probe malformed-handshake rejection on fixtures.
- [ ] 2206. Record deviations vs gateway contract.
- [ ] 2207. Redact every H220 fixture before commit; scan.
- [ ] 2208. Compare output vs gateway contract.
- [ ] 2209. Snapshot the H220 probe matrix.
- [ ] 2210. Add a static review matrix for tasks 2201–2210.

## H221 — Cron/ACP probe wave 15 (2211–2220)

- [ ] 2211. Probe cron daylight-saving edges on fixtures.
- [ ] 2212. Probe cron leap-second note (no behavior claim).
- [ ] 2213. Probe ACP unicode payload round-trip on fixtures.
- [ ] 2214. Probe ACP empty-payload handling on fixtures.
- [ ] 2215. Probe cron/ACP error-message redaction.
- [ ] 2216. Record probe gaps with blockers.
- [ ] 2217. Redact every H221 fixture before commit; scan.
- [ ] 2218. Compare output vs cron/ACP contracts.
- [ ] 2219. Snapshot the H221 probe matrix.
- [ ] 2220. Add a static review matrix for tasks 2211–2220.

## H222 — Harness + redaction wave 15 (2221–2230)

- [ ] 2221. Extend preflight map for gateway/cron/ACP surfaces.
- [ ] 2222. Capture regression fixtures for fixed deviations.
- [ ] 2223. Re-audit H220–H221 fixtures for leakage.
- [ ] 2224. Verify scanner covers replay/auth fixtures.
- [ ] 2225. Record deferred captures with blockers.
- [ ] 2226. Verify setup doc covers all three surfaces.
- [ ] 2227. Redact every H222 capture before commit; scan.
- [ ] 2228. Compare captures vs contracts.
- [ ] 2229. Snapshot the H222 harness matrix.
- [ ] 2230. Add a static review matrix for tasks 2221–2230.

## H223 — Compat + failures wave 15 (2231–2240)

- [ ] 2231. Record wave-15 deviations with contract cites.
- [ ] 2232. Extend failure tables with wave-15 rows.
- [ ] 2233. Snapshot new failure fixtures with exact messages.
- [ ] 2234. Cross-link failures to deviations.
- [ ] 2235. Update adapter examples for fixes.
- [ ] 2236. Verify every row cites a probe or blocker.
- [ ] 2237. Redact every H223 fixture before commit; scan.
- [ ] 2238. Reconcile wave-13/14/15 deviation lists.
- [ ] 2239. Snapshot the H223 index.
- [ ] 2240. Add a static review matrix for tasks 2231–2240.

## H224 — Compare + inventory wave 15 (2241–2250)

- [ ] 2241. Compare timeout semantics across surfaces.
- [ ] 2242. Compare payload-cap semantics across surfaces.
- [ ] 2243. Inventory H220–H223 fixtures with SHA-256.
- [ ] 2244. Verify new fixtures parse.
- [ ] 2245. Verify PROVENANCE lists new sources.
- [ ] 2246. Record divergences with owning surface.
- [ ] 2247. Redact every H224 fixture before commit; scan.
- [ ] 2248. Date-stamp the inventory with main commit.
- [ ] 2249. Snapshot the H224 index.
- [ ] 2250. Add a static review matrix for tasks 2241–2250.

## H225 — Gateway probe wave 16 (2251–2260)

- [ ] 2251. Probe frame-fragmentation edges on fixtures.
- [ ] 2252. Probe keepalive/timeout edges on fixtures.
- [ ] 2253. Probe backpressure behavior notes (no live claim).
- [ ] 2254. Probe oversized-frame rejection on fixtures.
- [ ] 2255. Probe unknown-opcode handling on fixtures.
- [ ] 2256. Record deviations vs gateway contract.
- [ ] 2257. Redact every H225 fixture before commit; scan.
- [ ] 2258. Compare output vs gateway contract.
- [ ] 2259. Snapshot the H225 probe matrix.
- [ ] 2260. Add a static review matrix for tasks 2251–2260.

## H226 — Cron/ACP probe wave 16 (2261–2270)

- [ ] 2261. Probe cron month-end edges on fixtures.
- [ ] 2262. Probe cron February-29 edge on fixtures.
- [ ] 2263. Probe ACP 10MB payload cap on fixtures.
- [ ] 2264. Probe ACP 100-chunk session on fixtures.
- [ ] 2265. Probe cron/ACP log-redaction edges.
- [ ] 2266. Record probe gaps with blockers.
- [ ] 2267. Redact every H226 fixture before commit; scan.
- [ ] 2268. Compare output vs cron/ACP contracts.
- [ ] 2269. Snapshot the H226 probe matrix.
- [ ] 2270. Add a static review matrix for tasks 2261–2270.

## H227 — Harness + redaction wave 16 (2271–2280)

- [ ] 2271. Extend preflight map for fragmentation/cap surfaces.
- [ ] 2272. Capture regression fixtures for wave-15 fixes.
- [ ] 2273. Re-audit H225–H226 fixtures for leakage.
- [ ] 2274. Verify scanner covers large-payload fixtures.
- [ ] 2275. Record deferred captures with blockers.
- [ ] 2276. Verify setup doc version matches xtask.
- [ ] 2277. Redact every H227 capture before commit; scan.
- [ ] 2278. Compare captures vs contracts.
- [ ] 2279. Snapshot the H227 harness matrix.
- [ ] 2280. Add a static review matrix for tasks 2271–2280.

## H228 — Compat + failures wave 16 (2281–2290)

- [ ] 2281. Record wave-16 deviations with contract cites.
- [ ] 2282. Extend failure tables with wave-16 rows.
- [ ] 2283. Snapshot new failure fixtures with exact messages.
- [ ] 2284. Cross-link failures to deviations.
- [ ] 2285. Update adapter examples for fixes.
- [ ] 2286. Verify every row cites a probe or blocker.
- [ ] 2287. Redact every H228 fixture before commit; scan.
- [ ] 2288. Reconcile deviation lists across waves 13–16.
- [ ] 2289. Snapshot the H228 index.
- [ ] 2290. Add a static review matrix for tasks 2281–2290.

## H229 — Compare + inventory wave 16 (2291–2300)

- [ ] 2291. Compare fragmentation handling across surfaces.
- [ ] 2292. Compare large-payload handling across surfaces.
- [ ] 2293. Inventory H225–H228 fixtures with SHA-256.
- [ ] 2294. Verify new fixtures parse.
- [ ] 2295. Verify PROVENANCE lists new sources.
- [ ] 2296. Record divergences with owning surface.
- [ ] 2297. Redact every H229 fixture before commit; scan.
- [ ] 2298. Date-stamp the inventory with main commit.
- [ ] 2299. Snapshot the H229 index.
- [ ] 2300. Add a static review matrix for tasks 2291–2300.

## H230 — Gateway probe wave 17 (2301–2310)

- [ ] 2301. Probe auth-token expiry mid-session (fixture-only).
- [ ] 2302. Probe session-migration note (no live claim).
- [ ] 2303. Probe multi-tenant isolation notes (no live claim).
- [ ] 2304. Probe rate-limit headers on fixtures.
- [ ] 2305. Probe quota-exceeded shape on fixtures.
- [ ] 2306. Record deviations vs gateway contract.
- [ ] 2307. Redact every H230 fixture before commit; scan.
- [ ] 2308. Compare output vs gateway contract.
- [ ] 2309. Snapshot the H230 probe matrix.
- [ ] 2310. Add a static review matrix for tasks 2301–2310.

## H231 — Cron/ACP probe wave 17 (2311–2320)

- [ ] 2311. Probe cron DST fold/skip on fixtures.
- [ ] 2312. Probe cron TZ-database version note.
- [ ] 2313. Probe ACP compression negotiation on fixtures.
- [ ] 2314. Probe ACP idempotency-key shape on fixtures.
- [ ] 2315. Probe cron/ACP audit-log shapes.
- [ ] 2316. Record probe gaps with blockers.
- [ ] 2317. Redact every H231 fixture before commit; scan.
- [ ] 2318. Compare output vs cron/ACP contracts.
- [ ] 2319. Snapshot the H231 probe matrix.
- [ ] 2320. Add a static review matrix for tasks 2311–2320.

## H232 — Harness + redaction wave 17 (2321–2330)

- [ ] 2321. Extend preflight map for auth/quota surfaces.
- [ ] 2322. Capture regression fixtures for wave-16 fixes.
- [ ] 2323. Re-audit H230–H231 fixtures for leakage.
- [ ] 2324. Verify scanner covers auth-shaped fixtures.
- [ ] 2325. Record deferred captures with blockers.
- [ ] 2326. Verify redaction of token-shaped values.
- [ ] 2327. Redact every H232 capture before commit; scan.
- [ ] 2328. Compare captures vs contracts.
- [ ] 2329. Snapshot the H232 harness matrix.
- [ ] 2330. Add a static review matrix for tasks 2321–2330.

## H233 — Compat + failures wave 17 (2331–2340)

- [ ] 2331. Record wave-17 deviations with contract cites.
- [ ] 2332. Extend failure tables with wave-17 rows.
- [ ] 2333. Snapshot new failure fixtures with exact messages.
- [ ] 2334. Cross-link failures to deviations.
- [ ] 2335. Update adapter examples for fixes.
- [ ] 2336. Verify every row cites a probe or blocker.
- [ ] 2337. Redact every H233 fixture before commit; scan.
- [ ] 2338. Reconcile deviation lists across waves 13–17.
- [ ] 2339. Snapshot the H233 index.
- [ ] 2340. Add a static review matrix for tasks 2331–2340.

## H234 — Compare + inventory wave 17 (2341–2350)

- [ ] 2341. Compare auth-expiry handling across surfaces.
- [ ] 2342. Compare quota handling across surfaces.
- [ ] 2343. Inventory H230–H233 fixtures with SHA-256.
- [ ] 2344. Verify new fixtures parse.
- [ ] 2345. Verify PROVENANCE lists new sources.
- [ ] 2346. Record divergences with owning surface.
- [ ] 2347. Redact every H234 fixture before commit; scan.
- [ ] 2348. Date-stamp the inventory with main commit.
- [ ] 2349. Snapshot the H234 index.
- [ ] 2350. Add a static review matrix for tasks 2341–2350.

## H235 — Gateway probe wave 18 (2351–2360)

- [ ] 2351. Probe shutdown-drain behavior notes (no live claim).
- [ ] 2352. Probe config-reload behavior notes (no live claim).
- [ ] 2353. Probe log-rotation behavior notes (no live claim).
- [ ] 2354. Probe metrics-shape notes (no values invented).
- [ ] 2355. Probe health-check shape on fixtures.
- [ ] 2356. Record deviations vs gateway contract.
- [ ] 2357. Redact every H235 fixture before commit; scan.
- [ ] 2358. Compare output vs gateway contract.
- [ ] 2359. Snapshot the H235 probe matrix.
- [ ] 2360. Add a static review matrix for tasks 2351–2360.

## H236 — Cron/ACP probe wave 18 (2361–2370)

- [ ] 2361. Probe cron backfill-limit edges on fixtures.
- [ ] 2362. Probe cron history-export shape on fixtures.
- [ ] 2363. Probe ACP batch-request shape on fixtures.
- [ ] 2364. Probe ACP batch-response shape on fixtures.
- [ ] 2365. Probe cron/ACP pagination shapes.
- [ ] 2366. Record probe gaps with blockers.
- [ ] 2367. Redact every H236 fixture before commit; scan.
- [ ] 2368. Compare output vs cron/ACP contracts.
- [ ] 2369. Snapshot the H236 probe matrix.
- [ ] 2370. Add a static review matrix for tasks 2361–2370.

## H237 — Harness + redaction wave 18 (2371–2380)

- [ ] 2371. Extend preflight map for ops surfaces.
- [ ] 2372. Capture regression fixtures for wave-17 fixes.
- [ ] 2373. Re-audit H235–H236 fixtures for leakage.
- [ ] 2374. Verify scanner covers ops-shaped fixtures.
- [ ] 2375. Record deferred captures with blockers.
- [ ] 2376. Verify metrics notes invent no values.
- [ ] 2377. Redact every H237 capture before commit; scan.
- [ ] 2378. Compare captures vs contracts.
- [ ] 2379. Snapshot the H237 harness matrix.
- [ ] 2380. Add a static review matrix for tasks 2371–2380.

## H238 — Compat + failures wave 18 (2381–2390)

- [ ] 2381. Record wave-18 deviations with contract cites.
- [ ] 2382. Extend failure tables with wave-18 rows.
- [ ] 2383. Snapshot new failure fixtures with exact messages.
- [ ] 2384. Cross-link failures to deviations.
- [ ] 2385. Update adapter examples for fixes.
- [ ] 2386. Verify every row cites a probe or blocker.
- [ ] 2387. Redact every H238 fixture before commit; scan.
- [ ] 2388. Reconcile deviation lists across waves 13–18.
- [ ] 2389. Snapshot the H238 index.
- [ ] 2390. Add a static review matrix for tasks 2381–2390.

## H239 — Compare + inventory wave 18 (2391–2400)

- [ ] 2391. Compare ops-surface notes across surfaces.
- [ ] 2392. Compare batch shapes across surfaces.
- [ ] 2393. Inventory H235–H238 fixtures with SHA-256.
- [ ] 2394. Verify new fixtures parse.
- [ ] 2395. Verify PROVENANCE lists new sources.
- [ ] 2396. Record divergences with owning surface.
- [ ] 2397. Redact every H239 fixture before commit; scan.
- [ ] 2398. Date-stamp the inventory with main commit.
- [ ] 2399. Snapshot the H239 index.
- [ ] 2400. Add a static review matrix for tasks 2391–2400.

## H240 — Rollup waves 15–18 (2401–2410)

- [ ] 2401. Roll up H220–H229 evidence into one index.
- [ ] 2402. Roll up H230–H239 evidence into one index.
- [ ] 2403. Reconcile H220–H239 rollups with H70–H219.
- [ ] 2404. List deferred executable checks with owners.
- [ ] 2405. Verify no box counted without evidence or blocker.
- [ ] 2406. Verify rollup cites merge commits for merged PRs.
- [ ] 2407. Verify open PRs cited as open, not merged.
- [ ] 2408. Date-stamp the rollup with the main commit.
- [ ] 2409. Snapshot the H240 rollup index.
- [ ] 2410. Add a static review matrix for tasks 2401–2410.

## H241 — Ledger + docs wave 19 (2411–2420)

- [ ] 2411. Verify ledger regeneration steps still documented.
- [ ] 2412. Verify provenance covers H220–H240 fixtures.
- [ ] 2413. Audit verification link health (report only).
- [ ] 2414. Verify oracle runtime docs match xtask behavior.
- [ ] 2415. Verify no verification doc claims an unrun run.
- [ ] 2416. Verify changelog drafts exist for shipped surfaces only.
- [ ] 2417. Verify release checklist matches current gates.
- [ ] 2418. Redact-sweep verification docs before commit.
- [ ] 2419. Snapshot the H241 docs index.
- [ ] 2420. Add a static review matrix for tasks 2411–2420.

## H242 — Final probe sweep (2421–2430)

- [ ] 2421. Sweep gateway surfaces for unprobed edges.
- [ ] 2422. Sweep cron surfaces for unprobed edges.
- [ ] 2423. Sweep ACP surfaces for unprobed edges.
- [ ] 2424. File new probes or named blockers for each gap.
- [ ] 2425. Verify every surface has a probe or a blocker.
- [ ] 2426. Verify no production Rust written in probe work.
- [ ] 2427. Redact every H242 fixture before commit; scan.
- [ ] 2428. Compare sweep output vs all three contracts.
- [ ] 2429. Snapshot the H242 sweep index.
- [ ] 2430. Add a static review matrix for tasks 2421–2430.

## H243 — Final audit sweep (2431–2440)

- [ ] 2431. Full redaction re-audit for H200–H242 fixtures.
- [ ] 2432. Full no-mock audit for verification-owned paths.
- [ ] 2433. Verify scanner covers every fixture dir.
- [ ] 2434. Verify PROVENANCE complete for waves 13–19.
- [ ] 2435. Verify no verification claim lacks a file path.
- [ ] 2436. Verify status matrix covers all verdicts.
- [ ] 2437. Verify known-gaps covers all BLOCKED rows.
- [ ] 2438. Verify link health across verification docs.
- [ ] 2439. Snapshot the H243 audit index.
- [ ] 2440. Add a static review matrix for tasks 2431–2440.

## H244 — Pre-final reconcile (2441–2450)

- [ ] 2441. Reconcile all H rollups 2001–2440.
- [ ] 2442. Verify numbering sequential 1..2500 with no gaps.
- [ ] 2443. Verify open boxes map to open PRs or named blockers.
- [ ] 2444. Verify verification-only rule held (no production Rust).
- [ ] 2445. List every deferred executable check with its owner.
- [ ] 2446. Publish the pre-final index for verification.
- [ ] 2447. Verify decision tables mutually consistent.
- [ ] 2448. Date-stamp the reconcile with the main commit.
- [ ] 2449. Snapshot the H244 checklist.
- [ ] 2450. Add a static review matrix for tasks 2441–2450.

## H245 — Evidence rollup 19 (2451–2460)

- [ ] 2451. Roll up hardening-15/16/17/18 evidence per surface.
- [ ] 2452. Verify every 2001–2450 box cites evidence or blocker.
- [ ] 2453. Verify no 2001–2450 box duplicates an older box.
- [ ] 2454. Verify failure fixtures carry exact messages.
- [ ] 2455. Verify redaction checklists pass the scanner.
- [ ] 2456. Verify compat notes cite contract sections.
- [ ] 2457. Roll up inventory waves 15–18.
- [ ] 2458. Roll up compare waves 15–18.
- [ ] 2459. Snapshot the H245 rollup index.
- [ ] 2460. Add a static review matrix for tasks 2451–2460.

## H246 — H246 closeout A (2461–2470)

- [ ] 2461. Reconcile H checkbox ticks against merged PRs.
- [ ] 2462. Verify no box ticked by an unmerged PR.
- [ ] 2463. Verify no merged box left unticked past one session.
- [ ] 2464. Verify H200–H246 headers state correct ranges.
- [ ] 2465. Verify TASK-INDEX Hermes row reads 2500.
- [ ] 2466. Verify ASSIGNMENTS Hermes ranges cover 1–2500.
- [ ] 2467. Verify docs-gate Hermes count reads 2500.
- [ ] 2468. Verify open Hermes boxes have owners or blockers.
- [ ] 2469. Snapshot the H246 closeout index.
- [ ] 2470. Add a static review matrix for tasks 2461–2470.

## H247 — H247 closeout B (2471–2480)

- [ ] 2471. Verify no Hermes task waits on another active lane.
- [ ] 2472. Verify Hermes paths stay verification-owned.
- [ ] 2473. Verify O2/Hermes evidence handoff documented.
- [ ] 2474. Verify Buffy merge-log covers Hermes merges in order.
- [ ] 2475. Verify CHANGELOG covers Hermes waves in order.
- [ ] 2476. Close resolved Hermes blocker rows with clearing PR.
- [ ] 2477. Carry open Hermes blockers with named owners.
- [ ] 2478. Add a changelog entry for the Hermes 2500-box wave.
- [ ] 2479. Snapshot the H247 evidence map.
- [ ] 2480. Add a static review matrix for tasks 2471–2480.

## H248 — H248 closeout C (2481–2490)

- [ ] 2481. Verify probe matrices cover all gateway surfaces.
- [ ] 2482. Verify probe matrices cover all cron surfaces.
- [ ] 2483. Verify probe matrices cover all ACP surfaces.
- [ ] 2484. Verify failure tables cover all probed surfaces.
- [ ] 2485. Verify compat notes cover all deviations.
- [ ] 2486. Verify inventories cover all wave-13–19 fixtures.
- [ ] 2487. Verify redaction audits covered new fixtures.
- [ ] 2488. Verify no-mock audits covered new paths.
- [ ] 2489. Snapshot the H248 coverage index.
- [ ] 2490. Add a static review matrix for tasks 2481–2490.

## H249 — Lane 2500 completion (2491–2500)

- [ ] 2491. Add a final H200–H248 evidence rollup.
- [ ] 2492. Reconcile all H rollups 1–2500.
- [ ] 2493. List every deferred executable check with its owner.
- [ ] 2494. Verify the oracle reproduces from a clean clone.
- [ ] 2495. Add a fixture-inventory audit for all surfaces.
- [ ] 2496. Add a no-mock audit for verification-owned paths.
- [ ] 2497. Add a secret scan for all verification fixtures.
- [ ] 2498. Add a changelog entry for the 2500-task lane.
- [ ] 2499. Add a static review matrix for all 2500 tasks.
- [ ] 2500. Publish the lane completion report for verification.
