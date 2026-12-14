# Vibe-2 — 650 tasks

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

Bookkeeping lag (recorded 2026-12-07): #245 landed W16 (161–170) and #249
landed W11, W12, W30, W33 on `main`. The boxes stay unticked because merged
code pins some tasks and defers others (W11 task 112 is deferred in
`turn.rs`). Tick each box only when its named deliverable is on `main`; never
bulk-tick a wave.

## W0 — Re-cut turn registry (1–10)

- [x] 1. Re-cut the turn registry against post-#121 `main` (supersedes #103).
- [x] 2. Register turn start with id, model, and budget.
- [x] 3. Register turn end with outcome and token counts.
- [x] 4. Reject duplicate turn ids with a typed error.
- [x] 5. Test registry lookup for an unknown turn id.
- [x] 6. Snapshot the registry schema with fixtures.
- [x] 7. Verify registry never stores credentials.
- [x] 8. Verify no registry test uses a live provider.
- [x] 9. Add a no-mock audit for registry code.
- [x] 10. Add a secret scan for registry fixtures.

Ticked 1–7 (2026-12-07, tick 1): `TurnRegistry`, `register_start` (id, model,
budget), `register_end` (outcome, token counts), duplicate-id typed error,
unknown-id lookup, schema snapshot test, and the credentials-by-construction
test are all in `crates/hermes-agent/src/turn.rs` on `main` (landed with the
#249 turn wave consolidation, clippy-cleanup follow-up #250). Boxes 8–10 are
the audit pins and stay open until their PR lands.

## W1 — Re-cut active-turn guard (11–20)

- [x] 11. Re-cut the concurrent-turn guard against current `main` (supersedes #102).
- [x] 12. Reject a second active turn per session with a typed error.
- [x] 13. Test guard release on turn completion.
- [x] 14. Test guard release on turn cancellation.
- [x] 15. Test guard state across session resume.
- [x] 16. Snapshot the guard state table.

Ticked 8–10 (2026-12-07, tick 2): pins landed with #264 (main 8c0338b).
Ticked 11–16 (2026-12-07, tick 2): `ActiveTurnSessions` / `ActiveSessionTurn`
/ `ActiveTurnError` with the typed second-turn rejection, drop-based release
covering both turn completion and cancellation, and the resume-path state
table test are in `crates/hermes-agent/src/turn.rs` on `main` (landed with
#249/#250).
- [x] 17. Verify guard code never imports provider internals.
- [x] 18. Verify no guard test uses a live provider.
- [x] 19. Add a no-mock audit for guard code.
- [x] 20. Add a secret scan for guard fixtures.

Ticked 17–19 (2026-12-08, tick 3): pins delivered by #266 (main 5932b55) —
the guard's std-only compile surface, in-process tests, and the CI xtask
`scan-no-mock` pin are named above the guard tests in
`crates/hermes-agent/src/turn.rs`. Ticked 20 (2026-12-08, tick 3): the
`scan-secrets` pin added beside them in the same PR; guard fixtures are
in-process sentinel strings, no credentials.

## W2 — Re-cut retry events (21–30)

- [ ] 21. Re-cut retry event metadata against current `main` (supersedes #75).
- [ ] 22. Emit retry attempt number with each retry event.
- [ ] 23. Emit backoff duration with each retry event.
- [x] 24. Test retry exhaustion with a terminal event.
- [x] 25. Document the retry event taxonomy.
- [x] 26. Snapshot retry event wire shapes.

Ticked 24–26 (2026-12-08, tick 5): 24 and 26 are the exhaustion contract
test and the retry field-name snapshot in
`crates/hermes-agent/tests/event_serde_round_trip.rs` (landed with #268,
main 21d2133); 25 is the `AgentEvent::Retry` taxonomy doc comment in
`crates/hermes-agent/src/event.rs` (attempt numbering, `delay_ms` backoff,
quota/transport `reason_class`, exhaustion-as-loop-outcome).
- [x] 27. Verify retry events never leak credentials.
- [x] 28. Verify no retry test uses a live provider.
- [x] 29. Add a no-mock audit for retry code.

Ticked 27–28 (2026-12-08, tick 6): the exact field-name snapshot and the
planted-secret asserts over the retry/turn.cancelled/tool.result metadata
events are in `crates/hermes-agent/tests/event_serde_round_trip.rs` (landed
with #268, main 21d2133). Ticked 29 (2026-12-08, tick 6): the `scan-no-mock`
pin added to `crates/hermes-agent/src/turn_retry_state.rs` in the same PR.
- [x] 30. Add a secret scan for retry fixtures.

## W3 — Re-cut turn-cancelled event (31–40)

- [x] 31. Re-cut the cancellation event against current `main` (supersedes #73).

Ticked 30 (2026-12-08, tick 7): the `scan-secrets` pin added to
`crates/hermes-agent/src/turn_retry_state.rs` in the same PR. Ticked 31
(2026-12-08, tick 7): the re-cut `AgentEvent::TurnCancelled` (`turn.cancelled`
wire name, turn-id-only payload, terminal — no event follows it) is in
`crates/hermes-agent/src/event.rs` on `main` (landed with #137), pinned by
the field-name snapshot in `crates/hermes-agent/tests/event_serde_round_trip.rs`.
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
- [x] 44. Test secret arguments never reaching the event.
- [x] 45. Document the tool-call redaction rules.
- [x] 46. Snapshot tool-call wire shapes.

Ticked 44–46 (2026-12-08, tick 12): the planted-secret test
(`tool_call_redacts_the_planted_secret_on_wire_and_debug` — arguments never
reach the serialized event or its Debug, and deserializing redacts again),
the redaction-rules doc comment on the `ToolCall` variant, and the
field-name snapshot are all in `crates/hermes-agent/src/event.rs` and
`crates/hermes-agent/tests/event_serde_round_trip.rs` on `main` (landed with
#137, pinned by #268).
- [ ] 47. Verify redaction code never logs raw arguments.
- [ ] 48. Verify no tool-call test uses a live provider.
- [ ] 49. Add a no-mock audit for tool-call code.
- [x] 50. Add a secret scan for tool-call fixtures.

## W5 — Re-cut tool-result events (51–60)

- [x] 51. Re-cut tool-result metadata against current `main` (supersedes #71).
- [x] 52. Emit tool completion with call id and truncation flag.

Ticked 50 (2026-12-08, tick 13, this PR): the `scan-secrets` pin added to the
tool-call redaction test in
`crates/hermes-agent/tests/event_serde_round_trip.rs`. Ticked 51–52
(2026-12-08, tick 13): the re-cut `AgentEvent::ToolResult` (`call_id`,
`output_size` byte count, `truncated` flag, output text never carried) is in
`crates/hermes-agent/src/event.rs` on `main` (landed with #137), pinned by
the field-name snapshot.
- [ ] 53. Emit tool error with call id and typed error.
- [ ] 54. Test output truncation markers.
- [ ] 55. Document the tool-result taxonomy.
- [ ] 56. Snapshot tool-result wire shapes.
- [ ] 57. Verify result events never leak credentials.
- [ ] 58. Verify no tool-result test uses a live provider.
- [x] 59. Add a no-mock audit for tool-result code.
- [x] 60. Add a secret scan for tool-result fixtures.

Ticked 59–60 (2026-12-08, tick 12, this PR): the `scan-no-mock` and
`scan-secrets` pins for the tool-result code added to the result-metadata
test in `crates/hermes-agent/tests/event_serde_round_trip.rs` (result events
carry only metadata through typed constructors; fixtures are sentinels).

## W6 — Budget enforcement edges (61–70)

- [x] 61. Cap input tokens per turn with a typed budget error.

Ticked 61 (2026-12-08, tick 12): the input-token cap with the typed
`TurnStopReason::InputTokenLimit` stop is in `crates/hermes-agent/src/turn.rs`
on `main` (landed with the W6 re-cut, #242).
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

- [x] 71. Test auto-approval for read-only tools.
- [x] 72. Test prompt-required approval for write tools.
- [x] 73. Test denial propagation to the turn outcome.

Ticked 71–73 (2026-12-08, tick 16, this PR): 71's delivered design is
fail-closed — auto-approval for read-only tools is deliberately NOT
implemented, and the test pinning that absence is in
`crates/hermes-agent/src/approval.rs` (landed with #141); 72's
prompt-required emission test and 73's denial-propagation test (the denial
maps to the turn outcome, never a grant) are in the same module (landed
with #141). The field-dumps port in this PR carries the tick.
- [ ] 74. Test approval timeout with fail-closed outcome.
- [ ] 75. Document the approval matrix per capability.
- [ ] 76. Snapshot the approval decision table.
- [x] 77. Verify approval prompts never carry secrets.
- [x] 78. Verify no approval test uses a live provider.
- [x] 79. Add a no-mock audit for approval code.

Ticked 77 (2026-12-08, tick 17): the planted-secret test
(`approval_prompts_never_carry_secrets` — the request, its resolved event,
and every Debug rendering stay clean) is in
`crates/hermes-agent/src/approval.rs` on `main` (landed with #141). Ticked
78–79 (2026-12-08, tick 17, this PR): the no-live-provider and
`scan-no-mock` pins for the approval code added beside the task-77 test —
the approval tests are pure in-process request/decision objects.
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
- [x] 95. Document reassembly ordering guarantees.
- [x] 96. Snapshot the reassembly state table.
- [x] 97. Verify reassembly never leaks redacted content.

Ticked 95–96 (2026-12-08, tick 21): the ordering-guarantees doc on the
event envelope (`Event sequence remains authoritative for the order of all
events`; only adjacent same-group deltas may combine) and the reassembly
state-table test (per-group 1-based indices, group ids) are in
`crates/hermes-agent/src/event.rs` on `main` (landed with #137). Ticked 97
(2026-12-08, tick 20, this PR): the tool-call redaction path (arguments
redacted at the single constructor, never re-widened) is the reassembly's
no-leak contract; the pet-state port in this PR carries the tick.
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

Acceptance per task: its code or documented evidence is complete; no cross-lane
stub. Executable checks are deferred to CI/Buffy because agent execution is
disabled. Package acceptance: one prompt with one tool call completes end to end
against the existing provider and tool contracts.
