# Codex — 300 tasks — SUPERSEDED (not a lane)

**Status: SUPERSEDED, not unfinished work.** These 300 seed boxes were re-cut
as the W0–W249 ledger in [`vibe-2.md`](vibe-2.md) (2500 boxes). They are already
counted once, in the W ledger. Adopting them here again would double-count 300
loop tasks and give two owners the same `loop*`/`turn*`/`event*`/`approval*`
paths, which is exactly the cross-lane blocker this roster avoids. Boxes here
stay unticked for history; the work continues in `vibe-2.md` (W0–W82 =
OpenCode-1, W83–W165 = OpenCode-2, W166–W249 = Vibe-1). Codex's six conflicted
PRs (#69, #71, #73, #75, #102, #103) stay open for the maintainer to close or
for Vibe-2 to re-cut.

Former owner: Codex. Former branch prefix: `agent/codex/`.
Read [`RULES.md`](../RULES.md), [`ASSIGNMENTS.md`](ASSIGNMENTS.md), [`SPEC.md`](../SPEC.md),
and [`research/option-b/week-one.md`](../research/option-b/week-one.md) first.

Owned paths: `crates/hermes-agent/src/loop*`, `turn*`, `event*`, `approval*`,
`dispatch*`, and the loop tests.

> **Execution disabled:** Do not run `cargo`, tests, scripts, binaries, package
> managers, or project code (RULES §0.1). Write code and tests, then open a PR;
> CI or Buffy runs verification. Any task step that says “run” is deferred.

## Independence rule

Every task below must compile against crates already on `main`:
`hermes-config`, `hermes-providers` (`Provider`, `ChatRequest`, `ChatEvent`),
`hermes-agent` prompt (`PromptInput`), `hermes-state`, and the existing
`hermes-tools` `ToolHandler`/`ToolRegistry`. Use test doubles only inside
`tests/` or `#[cfg(test)]`. Do not wait for another lane's unmerged branch.

No provider transport, prompt builder, tool implementation, or CLI code.

## C0 — Event contract depth (1–10)

- [ ] 1. Add a typed event id and monotonically increasing sequence per turn.
- [ ] 2. Add `message.delta` coalescing metadata without changing event order.
- [ ] 3. Add a `tool.call` event carrying call id, name, and redacted arguments.
- [ ] 4. Add a `tool.result` event carrying output size and truncation flag.
- [ ] 5. Add a `turn.start` and `turn.end` event pair.
- [ ] 6. Add a `turn.cancelled` event distinct from `error`.
- [ ] 7. Add a `retry` event with attempt, delay, and reason class.
- [ ] 8. Add a `usage` event validation test for missing and zero counts.
- [ ] 9. Add serde round-trip tests for every event variant.
- [ ] 10. Document the stable wire names in `event.rs` module docs.

## C1 — Turn lifecycle (11–20)

- [ ] 11. Implement `TurnState::new` with a generated id and running outcome.
- [ ] 12. Add a turn input struct carrying prompt, attachments, and budget.
- [ ] 13. Add a turn phase enum: queued, prompting, streaming, tools, done.
- [ ] 14. Reject a second active turn on the same session.
- [ ] 15. Add a turn registry keyed by `TurnId` with explicit remove.
- [ ] 16. Add turn state transitions with invalid-transition tests.
- [ ] 17. Add a terminal outcome for provider transport failure.
- [ ] 18. Add a terminal outcome for tool failure versus denial.
- [ ] 19. Add a snapshot method for diagnostics without secrets.
- [ ] 20. Add lifecycle tests for success, failure, cancel, and unknown.

## C2 — Provider turn (21–30)

- [ ] 21. Build a `ChatRequest` from prompt, history, and tool schemas.
- [ ] 22. Call `Provider::request` and map typed errors to `AgentEvent::Error`.
- [ ] 23. Consume `ChatEvent::TextDelta` and emit `message.delta`.
- [ ] 24. Consume `ChatEvent::ReasoningDelta` and emit `reasoning.delta`.
- [ ] 25. Consume `ChatEvent::Usage` and emit `usage`.
- [ ] 26. Consume finish reasons and emit `message.complete`.
- [ ] 27. Handle an empty stream as a typed error, never empty success.
- [ ] 28. Handle provider cancellation without emitting completion.
- [ ] 29. Add a test provider double that streams a scripted sequence.
- [ ] 30. Add a test for interleaved text and reasoning deltas.

## C3 — Tool dispatch (31–40)

- [ ] 31. Define a dispatch seam over the existing `ToolHandler` trait.
- [ ] 32. Parse one tool call from the provider response.
- [ ] 33. Validate arguments before dispatch and return a typed error.
- [ ] 34. Dispatch through `ToolRegistry` and capture `ToolResult`.
- [ ] 35. Append the tool result message with correct role and call id.
- [ ] 36. Continue the turn after a successful tool result.
- [ ] 37. Stop the turn after a denied tool call.
- [ ] 38. Stop the turn after a tool transport error.
- [ ] 39. Support multiple sequential tool calls with stable ordering.
- [ ] 40. Add dispatch tests with a temp-directory tool handler.

## C4 — Budgets and limits (41–50)

- [ ] 41. Enforce a maximum turn count with `TurnStopReason::TurnLimit`.
- [ ] 42. Enforce a maximum tool-call count with a typed stop reason.
- [ ] 43. Enforce a token budget from reported usage.
- [ ] 44. Enforce a wall-clock timeout without a busy wait.
- [ ] 45. Detect repeated identical tool calls and stop with a reason.
- [ ] 46. Return a typed budget error, never a fabricated final answer.
- [ ] 47. Add deterministic clock injection for timeout tests.
- [ ] 48. Add tests for each limit at the boundary and one past it.
- [ ] 49. Emit `status` before a budget stop.
- [ ] 50. Document precedence when several limits trip together.

## C5 — Approval contract (51–60)

- [ ] 51. Define `ApprovalRequest` with call id, tool, risk, and redacted args.
- [ ] 52. Define `ApprovalDecision`: allow-once, allow-session, allow-always, deny.
- [ ] 53. Default to deny on timeout.
- [ ] 54. Default to deny on EOF.
- [ ] 55. Default to deny on empty input.
- [ ] 56. Default to deny on dismissal.
- [ ] 57. Emit an approval-requested event with no secret values.
- [ ] 58. Emit an approval-resolved event with the chosen decision.
- [ ] 59. Add fail-closed tests for all five denial paths.
- [ ] 60. Add allow-once and allow-session state tests.

## C6 — Interrupt and cancel (61–70)

- [ ] 61. Add a cancellation token owned by the turn.
- [ ] 62. Cancel an in-flight provider request.
- [ ] 63. Cancel a running tool handler.
- [ ] 64. Mark an ambiguous turn `Unknown`; never silently resend.
- [ ] 65. Preserve partial assistant text with an interrupted outcome.
- [ ] 66. Emit `turn.cancelled` exactly once.
- [ ] 67. Reject a stale event from a cancelled turn.
- [ ] 68. Add a cancel-during-stream test.
- [ ] 69. Add a cancel-during-tool test.
- [ ] 70. Add a cancel-after-complete no-op test.

## C7 — Persistence (71–80)

- [ ] 71. Persist the user message before the provider call.
- [ ] 72. Persist assistant deltas as one final assistant message.
- [ ] 73. Persist tool-call and tool-result messages with call ids.
- [ ] 74. Persist usage and terminal outcome atomically.
- [ ] 75. Skip persistence for a turn that never started.
- [ ] 76. Add a persistence seam over the existing state crate.
- [ ] 77. Add a disposable-DB test for one complete turn.
- [ ] 78. Add a resume test that reconstructs turn history.
- [ ] 79. Refuse to persist into a newer schema.
- [ ] 80. Add a redaction test for persisted tool arguments.

## C8 — Test harness and hardening (81–90)

- [ ] 81. Add a scripted provider double with chunk boundaries.
- [ ] 82. Add a tool handler double that records calls.
- [ ] 83. Add a deterministic event collector for assertions.
- [ ] 84. Add a fuzz-style test for malformed provider chunks.
- [ ] 85. Add a test for duplicate tool-call ids.
- [ ] 86. Add a test for out-of-order tool results.
- [ ] 87. Add a test for a provider that returns no finish reason.
- [ ] 88. Add a test for a tool that panics; contain it.
- [ ] 89. Add a test for a dropped event receiver.
- [ ] 90. Run the loop suite serially and in parallel; record both.

## C9 — Evidence and docs (91–100)

- [ ] 91. Document the turn lifecycle with a state diagram.
- [ ] 92. Document the event wire contract and versioning rule.
- [ ] 93. Document approval defaults and risk levels.
- [ ] 94. Publish loop evidence with exact commands and results.
- [ ] 95. Record known gaps without marking them passed.
- [ ] 96. Add a no-`todo!()` audit note for loop modules.
- [ ] 97. Add a secret-redaction audit for event payloads.
- [ ] 98. Add a compatibility note for the CLI event consumer.
- [ ] 99. Add a changelog entry for the loop contract.
- [ ] 100. Re-run workspace fmt, clippy, and tests; record output.

## C10 — Event and streaming edges (101–110)

- [ ] 101. Add a typed event-sequence validator rejecting duplicate or decreasing ids.
- [ ] 102. Add redaction tests for event payloads containing API-key-shaped values.
- [ ] 103. Add a coalescing boundary test for empty and single-chunk deltas.
- [ ] 104. Add an event serialization test for unknown future fields.
- [ ] 105. Add a `turn.end` invariant test: exactly one terminal event.
- [ ] 106. Add a dropped-subscriber test that does not block the turn.
- [ ] 107. Add a slow-consumer backpressure test with bounded memory.
- [ ] 108. Add a test for interleaved tool events from two calls.
- [ ] 109. Document event ordering guarantees in `event.rs`.
- [ ] 110. Add a compile-time exhaustiveness test for every event variant.

## C11 — Dispatch edges (111–120)

- [ ] 111. Add typed argument-validation errors with field paths.
- [ ] 112. Reject duplicate tool-call ids with a typed error.
- [ ] 113. Reject out-of-order tool results without corrupting history.
- [ ] 114. Preserve the call id on an unknown-tool error.
- [ ] 115. Cap a tool result before persistence and mark truncation.
- [ ] 116. Add a tool-timeout outcome distinct from execution failure.
- [ ] 117. Add sequential calls with per-call approval.
- [ ] 118. Add a test for a multimodal tool result.
- [ ] 119. Contain a panicking tool handler and return a typed error.
- [ ] 120. Document dispatch ordering and ownership.

## C12 — Approval and interrupt (121–130)

- [ ] 121. Add an approval-request idempotency test.
- [ ] 122. Expire allow-session scope at turn end.
- [ ] 123. Add a deny-after-allow-once test.
- [ ] 124. Cancel a turn while approval is pending.
- [ ] 125. Treat EOF during approval as deny.
- [ ] 126. Reject a late tool result from a cancelled turn.
- [ ] 127. Add an interrupt snapshot with no secrets.
- [ ] 128. Assert no completion event follows cancellation.
- [ ] 129. Add an approval audit record with redacted arguments.
- [ ] 130. Document the fail-closed approval matrix.

## C13 — Persistence and replay (131–140)

- [ ] 131. Assert message ordering after reload.
- [ ] 132. Add a partial-turn persistence recovery test.
- [ ] 133. Replay tool-call/result pairing from a fixture.
- [ ] 134. Refuse writes against a newer schema.
- [ ] 135. Redact usage metadata before persistence.
- [ ] 136. Reject duplicate message ids on resume.
- [ ] 137. Handle an atomic append failure without partial rows.
- [ ] 138. Reject a session-id mismatch.
- [ ] 139. Add a replay fixture with interleaved reasoning.
- [ ] 140. Document persistence boundaries and failure modes.

## C14 — Diagnostics and docs (141–150)

- [ ] 141. Add a turn diagnostics struct with no message bodies.
- [ ] 142. Add event counters by variant.
- [ ] 143. Add a diagnostics snapshot test.
- [ ] 144. Add an embedding example for the loop.
- [ ] 145. Reject an empty prompt with a typed error.
- [ ] 146. Reject a prompt over the configured cap.
- [ ] 147. Add provider-error mapping tests.
- [ ] 148. Document why executable verification is deferred.
- [ ] 149. Add a changelog entry for the loop edge cases.
- [ ] 150. Add a static review checklist for loop PRs.

## C15 — Cancel and interrupt edges (151–160)

- [ ] 151. Cancel a turn blocked on provider stream open.
- [ ] 152. Cancel a turn blocked on tool execution.
- [ ] 153. Cancel twice and assert a single cancelled event.
- [ ] 154. Drop the client while a turn runs; mark completion unknown.
- [ ] 155. Assert no tool result is applied after cancellation.
- [ ] 156. Assert no usage event is fabricated after cancellation.
- [ ] 157. Test interrupt during approval-denied finalization.
- [ ] 158. Test interrupt during budget-exceeded finalization.
- [ ] 159. Snapshot the cancel path with redacted payloads.
- [ ] 160. Document cancel semantics and unknown-completion rules.

## C16 — Multi-tool orchestration edges (161–170)

- [ ] 161. Run three sequential tool calls in one turn.
- [ ] 162. Stop the sequence on the first tool error.
- [ ] 163. Cap parallel tool calls and queue the remainder.
- [ ] 164. Reject a tool call that arrives after finalize.
- [ ] 165. Pair every tool result with its call id in order.
- [ ] 166. Redact every tool argument in every event.
- [ ] 167. Test a tool call with an empty argument object.
- [ ] 168. Test a tool result that exceeds the output cap.
- [ ] 169. Snapshot a three-call turn with redacted arguments.
- [ ] 170. Document multi-tool ordering and failure rules.

## C17 — Budget, timeout, and retry edges (171–180)

- [ ] 171. Enforce the per-turn tool-call budget.
- [ ] 172. Enforce the per-turn token budget with a typed error.
- [ ] 173. Time out a provider stream and mark the turn unknown.
- [ ] 174. Time out a tool call and continue within budget.
- [ ] 175. Retry a transport error exactly once by default.
- [ ] 176. Never retry an auth or approval-denied failure.
- [ ] 177. Back off retries without blocking the event bus.
- [ ] 178. Test budget exhaustion mid-tool-sequence.
- [ ] 179. Snapshot budget and retry events with no secrets.
- [ ] 180. Document budget, timeout, and retry policy.

## C18 — Event schema documentation (181–190)

- [ ] 181. Publish the `AgentEvent` variant catalog.
- [ ] 182. Document required and optional fields per variant.
- [ ] 183. Document redaction rules per variant.
- [ ] 184. Add a schema snapshot test for every variant.
- [ ] 185. Reject an unknown event variant with a typed error.
- [ ] 186. Test event ordering guarantees per turn.
- [ ] 187. Test that subscribers never observe a torn event.
- [ ] 188. Document the `usage` event aggregation rules.
- [ ] 189. Document the `error` event taxonomy.
- [ ] 190. Publish the event compatibility policy.

## C19 — Loop evidence rollup (191–200)

- [ ] 191. Add a C0–C14 evidence rollup.
- [ ] 192. Add a C15–C18 evidence rollup.
- [ ] 193. List every deferred executable check with its owner.
- [ ] 194. Add a no-mock audit for loop, event, and dispatch code.
- [ ] 195. Add a secret scan for loop fixtures and snapshots.
- [ ] 196. Verify no loop file imports tool or CLI code.
- [ ] 197. Verify no loop test uses a live provider.
- [ ] 198. Add a changelog entry for the loop edge cases.
- [ ] 199. Add a static review matrix for all 250 tasks.
- [ ] 200. Add a package acceptance matrix for the loop.

Acceptance per task: its code or documented evidence is complete; no cross-lane
stub. Executable checks are deferred to CI/Buffy because agent execution is
disabled. Package acceptance: one prompt with one tool call completes end to end
against the existing provider and tool contracts.

## C20 — Turn budget accounting (201–210)

- [ ] 201. Cap input tokens per turn with a typed budget error.
- [ ] 202. Cap output tokens per turn with a typed budget error.
- [ ] 203. Emit a budget event when a turn crosses 80% of cap.
- [ ] 204. Test budget reset between turns in one session.
- [ ] 205. Test budget carryover rules for resumed sessions.
- [ ] 206. Document which budget fields are advisory versus enforced.
- [ ] 207. Reject a negative or zero budget with a typed error.
- [ ] 208. Snapshot the budget decision table.
- [ ] 209. Verify budget code never reads provider credentials.
- [ ] 210. Add a no-mock audit for the budget paths.

## C21 — Dispatch routing edges (211–220)

- [ ] 211. Route unknown tool names to a typed not-found error.
- [ ] 212. Route alias collisions to a deterministic winner with evidence.
- [ ] 213. Test dispatch with an empty registry.
- [ ] 214. Test dispatch timeout with a typed error.
- [ ] 215. Test concurrent dispatch to two tools in one turn.
- [ ] 216. Document dispatch ordering guarantees.
- [ ] 217. Reject dispatch recursion beyond a fixed depth.
- [ ] 218. Snapshot the dispatch routing table.
- [ ] 219. Verify dispatch errors never leak tool arguments.
- [ ] 220. Add a secret scan for dispatch fixtures.

## C22 — Approval policy edges (221–230)

- [ ] 221. Test auto-approval for read-only tools.
- [ ] 222. Test prompt-required approval for write tools.
- [ ] 223. Test denial propagation to the turn outcome.
- [ ] 224. Test approval timeout with a fail-closed outcome.
- [ ] 225. Document the approval matrix per capability.
- [ ] 226. Test that redacted fields never reach the approval prompt.
- [ ] 227. Snapshot the approval decision table.
- [ ] 228. Verify approval state resets between turns.
- [ ] 229. Reject an unknown approval choice with a typed error.
- [ ] 230. Add a no-mock audit for the approval paths.

## C23 — Loop cancellation and interrupt (231–240)

- [ ] 231. Test user interrupt mid-stream with a typed outcome.
- [ ] 232. Test cancel before the first event with no partial state.
- [ ] 233. Test double-cancel with an idempotent outcome.
- [ ] 234. Document which loop state survives an interrupt.
- [ ] 235. Test interrupt during tool execution with cleanup.
- [ ] 236. Verify no event is emitted after cancellation.
- [ ] 237. Snapshot the cancellation state machine.
- [ ] 238. Verify cancellation never leaks redacted content.
- [ ] 239. Add a secret scan for cancellation fixtures.
- [ ] 240. Document cancellation limits and residual risks.

## C24 — Second rollup (241–250)

- [ ] 241. Add a C20–C23 evidence rollup.
- [ ] 242. Reconcile the C0–C19 rollups with C20–C23.
- [ ] 243. List every deferred executable check with its owner.
- [ ] 244. Add a no-mock audit for all loop, turn, and dispatch code.
- [ ] 245. Add a secret scan for all loop fixtures and snapshots.
- [ ] 246. Verify no loop file imports provider, tool, or CLI code.
- [ ] 247. Verify no loop test uses a live provider.
- [ ] 248. Add a changelog entry for the C20–C23 edges.
- [ ] 249. Add a static review matrix for all 300 tasks.
- [ ] 250. Add a package acceptance matrix for the loop.

## C25 — Stream reassembly edges (251–260)

- [ ] 251. Test split tool-call fragments reassembling in order.
- [ ] 252. Test interleaved text and tool-call deltas.
- [ ] 253. Test empty delta frames with no state change.
- [ ] 254. Test stream abort mid-tool-call with a typed outcome.
- [ ] 255. Document reassembly ordering guarantees.
- [ ] 256. Test duplicate delta delivery with idempotent merge.
- [ ] 257. Snapshot the reassembly state table.
- [ ] 258. Verify reassembly never leaks redacted content.
- [ ] 259. Add a no-mock audit for reassembly code.
- [ ] 260. Add a secret scan for reassembly fixtures.

## C26 — Provider fallback edges (261–270)

- [ ] 261. Test primary provider failure with fallback routing.
- [ ] 262. Test all providers failing with a typed error.
- [ ] 263. Test fallback preserving turn identity.
- [ ] 264. Document fallback ordering rules.
- [ ] 265. Test fallback loop guard with a fixed cap.
- [ ] 266. Snapshot the fallback decision table.
- [ ] 267. Verify fallback never retries with leaked credentials.
- [ ] 268. Verify no fallback test uses a live provider.
- [ ] 269. Add a no-mock audit for fallback code.
- [ ] 270. Add a secret scan for fallback fixtures.

## C27 — Turn snapshot edges (271–280)

- [ ] 271. Test snapshot capture mid-turn with redaction applied.
- [ ] 272. Test snapshot restore resuming the same turn id.
- [ ] 273. Test snapshot of a turn with pending tool calls.
- [ ] 274. Document which turn fields snapshots exclude.
- [ ] 275. Test snapshot size cap with a typed error.
- [ ] 276. Snapshot the snapshot schema with fixtures.
- [ ] 277. Verify snapshots never contain provider credentials.
- [ ] 278. Verify no snapshot test uses a live provider.
- [ ] 279. Add a no-mock audit for snapshot code.
- [ ] 280. Add a secret scan for snapshot fixtures.

## C28 — Lifecycle outcome edges (281–290)

- [ ] 281. Test every turn lifecycle outcome has a distinct wire name.
- [ ] 282. Test outcome transitions with an allowed-matrix check.
- [ ] 283. Test terminal outcomes emitting no further events.
- [ ] 284. Document the outcome taxonomy with examples.
- [ ] 285. Test outcome serialization round-trip per variant.
- [ ] 286. Snapshot the outcome transition table.
- [ ] 287. Verify outcome code never imports provider internals.
- [ ] 288. Verify no outcome test uses a live provider.
- [ ] 289. Add a no-mock audit for outcome code.
- [ ] 290. Add a secret scan for outcome fixtures.

## C29 — Third rollup (291–300)

- [ ] 291. Add a C25–C28 evidence rollup.
- [ ] 292. Reconcile the C0–C24 rollups with C25–C28.
- [ ] 293. List every deferred executable check with its owner.
- [ ] 294. Add a no-mock audit for all loop, turn, and dispatch code.
- [ ] 295. Add a secret scan for all loop fixtures and snapshots.
- [ ] 296. Verify no loop file imports provider, tool, or CLI code.
- [ ] 297. Verify no loop test uses a live provider.
- [ ] 298. Add a changelog entry for the C25–C28 edges.
- [ ] 299. Add a static review matrix for all 300 tasks.
- [ ] 300. Add a package acceptance matrix for the loop.
