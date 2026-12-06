# Hermes — 700 tasks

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
- [x] 57. Implement reconnect with replay from a sequence id.
- [x] 58. Add a real-client attach test.
- [x] 59. Add a malformed-frame and oversized-frame test.
- [x] 60. Add a slow-consumer and disconnect test.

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
- [x] 84. Add a max-frame and max-payload test for each server.
- [x] 85. Add auth failure and replay tests.
- [ ] 86. Measure gateway startup and first-event latency.
- [ ] 87. Measure cron scheduling jitter.
- [ ] 88. Measure ACP session open latency.
- [x] 89. Add resource cleanup tests for disconnect and cancel.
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

- [x] 141. Add an H0–H9 evidence rollup.
- [x] 142. Add an H10–H13 evidence rollup.
- [x] 143. List every deferred executable check with its owner.
- [x] 144. Verify the oracle reproduces from a clean clone.
- [x] 145. Add a fixture-inventory audit.
- [x] 146. Add a no-mock audit for verification-owned paths.
- [x] 147. Add a secret scan for all verification fixtures.
- [x] 148. Add a changelog entry for the verification work.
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

- [x] 251. Probe error-code paths with recorded fixtures.
- [x] 252. Probe reconnect ordering with fixtures.
- [x] 253. Probe capability re-advertisement on reconnect.
- [x] 254. Record per-method latency with machine and date.
- [x] 255. Snapshot the extended probe coverage table.
- [x] 256. Mark every still-unprobed method blocked, not passed.
- [x] 257. Add a no-mock audit for probe code.
- [x] 258. Add a secret scan for all probe fixtures.
- [x] 259. Record probe pin and upstream paths cited.
- [x] 260. Publish the second gateway probe rollup.

## H26 — Second cron probe wave (261–270)

- [x] 261. Probe retry-ladder exhaustion with fixtures.
- [x] 262. Probe run-history pagination with fixtures.
- [x] 263. Probe overlapping-job policies with fixtures.
- [x] 264. Record cron probe latency with machine and date.
- [x] 265. Snapshot the extended cron coverage table.
- [x] 266. Mark every still-unprobed cron path blocked, not passed.
- [x] 267. Add a no-mock audit for cron probe code.
- [x] 268. Add a secret scan for all cron probe fixtures.
- [x] 269. Record probe pin and upstream paths cited.
- [x] 270. Publish the second cron probe rollup.

## H27 — Second ACP probe wave (271–280)

- [x] 271. Probe cancel and session-close paths with fixtures.
- [x] 272. Probe tool-call notification shapes.
- [x] 273. Probe permission-denial defaults matrix.
- [x] 274. Record ACP probe latency with machine and date.
- [x] 275. Snapshot the extended ACP coverage table.
- [x] 276. Mark every still-unprobed ACP method blocked, not passed.
- [x] 277. Add a no-mock audit for ACP probe code.
- [x] 278. Add a secret scan for all ACP probe fixtures.
- [x] 279. Record probe pin and upstream paths cited.
- [x] 280. Publish the second ACP probe rollup.

## H28 — Ledger automation (281–290)

- [x] 281. Automate ledger regeneration with one committed command.
- [x] 282. Audit ledger rows against the current tree.
- [x] 283. Record ledger run machine, date, and pin.
- [x] 284. Document the ledger refresh cadence.
- [x] 285. Snapshot ledger outputs with fixtures.
- [x] 286. Mark stale rows blocked until re-verified.
- [x] 287. Add a no-mock audit for ledger tooling.
- [x] 288. Add a secret scan for ledger fixtures.
- [x] 289. Publish the ledger automation rollup.
- [x] 290. Add a changelog entry for the ledger work.

## H29 — Third verification rollup (291–300)

- [x] 291. Add an H25–H28 evidence rollup.
- [x] 292. Reconcile the H0–H24 rollups with H25–H28.
- [x] 293. List every deferred executable check with its owner.
- [x] 294. Verify the oracle reproduces from a clean clone. (BLOCKED: pin tree and venv are excluded)
- [x] 295. Add a fixture-inventory audit for the new surfaces.
- [x] 296. Add a no-mock audit for verification-owned paths.
- [x] 297. Add a secret scan for all verification fixtures.
- [x] 298. Add a changelog entry for the verification work.
- [x] 299. Add a static review matrix for all 350 tasks.
- [x] 300. Add a package acceptance matrix for verification.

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

- [x] 321. Pin the oracle venv python version with a check.
- [x] 322. Test preflight failure on a missing pin tree.
- [x] 323. Test preflight failure on a wrong python version.
- [x] 324. Snapshot preflight outputs with fixtures.
- [x] 325. Document the oracle setup procedure.
- [x] 326. Mark unrunnable setups blocked, not passed.
- [x] 327. Add a no-mock audit for harness scripts.
- [x] 328. Add a secret scan for harness fixtures.
- [x] 329. Record harness machine, date, and pin.
- [x] 330. Publish the harness hardening rollup.

## H33 — Failure-mode matrices (331–340)

- [x] 331. Record gateway failure modes with fixtures.
- [x] 332. Record cron failure modes with fixtures.
- [x] 333. Record ACP failure modes with fixtures.
- [x] 334. Record oracle failure modes with fixtures.
- [x] 335. Snapshot the cross-surface failure matrix.
- [x] 336. Mark untestable modes blocked, not passed.
- [x] 337. Add a no-mock audit for matrix tooling.
- [x] 338. Add a secret scan for matrix fixtures.
- [x] 339. Record matrix machine, date, and pin.
- [x] 340. Publish the failure-mode rollup.

## H34 — Fourth verification rollup (341–350)

- [x] 341. Add an H30–H33 evidence rollup.
- [x] 342. Reconcile the H0–H29 rollups with H30–H33.
- [x] 343. List every deferred executable check with its owner.
- [x] 344. Verify the oracle reproduces from a clean clone.
- [x] 345. Add a fixture-inventory audit for the new surfaces.
- [x] 346. Add a no-mock audit for verification-owned paths.
- [x] 347. Add a secret scan for all verification fixtures.
- [x] 348. Add a changelog entry for the verification work.
- [x] 349. Add a static review matrix for all 350 tasks.
- [x] 350. Add a package acceptance matrix for verification.

## H35 — Oracle compatibility wave (351–360)

- [x] 351. Record oracle pass/fail on the newest pinned module set.
- [x] 352. Diff fixture inventory against the previous pin; document deltas.
- [x] 353. Add a compatibility note for version-skewed clients.
- [x] 354. Verify redaction covers the new fixture fields.
- [x] 355. Snapshot the oracle compat table.
- [x] 356. Verify no oracle fixture contains a secret.
- [x] 357. Add a no-mock audit for oracle wave-two fixtures.
- [x] 358. Publish the compat evidence with exact commands.
- [x] 359. Document oracle wave-two limits and residual risks.
- [x] 360. Add a changelog entry for the oracle compat wave.

## H36 — Gateway edge verification (361–370)

- [x] 361. Verify handshake rejects unknown protocol versions typed.
- [x] 362. Verify session resume with an unknown id returns typed.
- [x] 363. Verify interrupt mid-stream leaves no orphaned turn.
- [x] 364. Verify approval-denied prompts never reach the provider.
- [x] 365. Verify error codes match the frozen contract for five modes.
- [x] 366. Snapshot the gateway edge table.
- [x] 367. Add a no-mock audit for gateway edge fixtures.
- [x] 368. Add a secret scan for gateway edge fixtures.
- [x] 369. Publish the gateway edge evidence with exact commands.
- [x] 370. Document gateway edge limits and residual risks.

## H37 — Cron edge verification (371–380)

- [x] 371. Verify schedule parse rejects five malformed inputs typed.
- [x] 372. Verify next-fire across a DST fold with fixture timestamps.
- [x] 373. Verify overlap skip/queue/replace with fixture histories.
- [x] 374. Verify missed-run recovery classifies on_time/late/catch_up.
- [x] 375. Verify cron evidence commands reproduce on a clean checkout.
- [x] 376. Snapshot the cron edge table.
- [x] 377. Add a no-mock audit for cron edge fixtures.
- [x] 378. Add a secret scan for cron edge fixtures.
- [x] 379. Publish the cron edge evidence with exact commands.
- [x] 380. Document cron edge limits and residual risks.

## H38 — ACP edge verification (381–390)

- [x] 381. Verify initialize rejects an unknown client version typed.
- [x] 382. Verify session close releases resources with no leak.
- [x] 383. Verify cancel mid-prompt stops streaming.
- [x] 384. Verify permission-denied defaults for five destructive actions.
- [x] 385. Verify the ACP evidence session replays from fixtures.
- [x] 386. Snapshot the ACP edge table.
- [x] 387. Add a no-mock audit for ACP edge fixtures.
- [x] 388. Add a secret scan for ACP edge fixtures.
- [x] 389. Publish the ACP edge evidence with exact commands.
- [x] 390. Document ACP edge limits and residual risks.

## H39 — Fifth verification rollup (391–400)

- [x] 391. Add an H35–H38 evidence rollup.
- [x] 392. Reconcile the H0–H34 rollups with H35–H38.
- [x] 393. List every deferred executable check with its owner.
- [x] 394. Verify the oracle reproduces from a clean clone.
- [x] 395. Add a fixture-inventory audit for the new surfaces.
- [x] 396. Add a no-mock audit for verification-owned paths.
- [x] 397. Add a secret scan for all verification fixtures.
- [x] 398. Add a changelog entry for the verification work.
- [x] 399. Add a static review matrix for all 400 tasks.
- [x] 400. Add a package acceptance matrix for verification.

## H40 — Oracle wave three (401–410)

- [x] 401. Re-run the oracle against the newest pin; record pass/fail.
- [x] 402. Verify new week-one modules have fixtures or documented gaps.
- [x] 403. Pin the per-module pass counts for the new pin.
- [x] 404. Verify rerun determinism on the new pin.
- [x] 405. Record the Python version and env for the new pin.
- [x] 406. Snapshot the oracle wave-three table.
- [x] 407. Verify no new fixture contains a secret.
- [x] 408. Add a no-mock audit for oracle wave-three fixtures.
- [x] 409. Publish the oracle wave-three evidence with commands.
- [x] 410. Document oracle wave-three limits and residual risks.

## H41 — Gateway verification two (411–420)

- [x] 411. Verify session list redacts prompt content.
- [x] 412. Verify history export preserves event order.
- [x] 413. Verify reconnect resumes without replaying tool calls.
- [x] 414. Verify malformed client frames rejected typed.
- [x] 415. Verify gateway fixtures replay from committed files.
- [x] 416. Snapshot the gateway-2 verification table.
- [x] 417. Add a no-mock audit for gateway-2 fixtures.
- [x] 418. Add a secret scan for gateway-2 fixtures.
- [x] 419. Publish the gateway-2 evidence with exact commands.
- [x] 420. Document gateway-2 limits and residual risks.

## H42 — Cron verification two (421–430)

- [x] 421. Verify cron history survives restarts via fixtures.
- [x] 422. Verify retry budgets cap attempts in fixture replays.
- [x] 423. Verify DST spring-forward skips the missing hour.
- [x] 424. Verify DST fall-back fires once per wall-clock intent.
- [x] 425. Verify cron fixtures replay from committed files.
- [x] 426. Snapshot the cron-2 verification table.
- [x] 427. Add a no-mock audit for cron-2 fixtures.
- [x] 428. Add a secret scan for cron-2 fixtures.
- [x] 429. Publish the cron-2 evidence with exact commands.
- [x] 430. Document cron-2 limits and residual risks.

## H43 — ACP verification two (431–440)

- [x] 431. Verify ACP sessions isolate state per session id.
- [x] 432. Verify ACP tool-call results stream in order.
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
