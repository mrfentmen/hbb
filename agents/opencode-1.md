# OpenCode-1 — 750 tasks

Owner: OpenCode-1. Branch prefix: `agent/opencode-1/`.
Read [`RULES.md`](../RULES.md), [`ASSIGNMENTS.md`](ASSIGNMENTS.md), [`SPEC.md`](../SPEC.md),
and [`research/option-b/week-one.md`](../research/option-b/week-one.md) first.

Owned paths: `crates/hermes-tools/src/terminal.rs`, `read.rs`, `write.rs`,
`edit.rs`, `search.rs`, `todo.rs`, `guard.rs`; local tool tests.

> **Execution disabled:** Do not run `cargo`, tests, scripts, binaries, package
> managers, or project code (RULES §0.1). Write code and tests, then open a PR;
> CI or Buffy runs verification. Any task step that says “run” is deferred.

## Independence rule

Implement against `ToolHandler`, `ToolResult`, and `ToolRegistry` already on
`main`. Do not wait for the new `Tool` trait or the loop. Test doubles live in
tests only. No shell strings, no path escape, no unbounded output.

OpenCode-2 owns `lib.rs`, `registry.rs`, `schema.rs`, `mcp.rs`, `web.rs`,
`browser.rs`, `skill.rs`, and `hermes-toolsets`. Do not edit those paths.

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

## O10 — Terminal argv (1–10)

- [ ] 1. Execute argv directly; never pass model text through a shell.
- [ ] 2. Resolve cwd inside the workspace or an approved backend.
- [ ] 3. Reject a cwd outside the sandbox.
- [ ] 4. Apply an environment allowlist; do not inherit secrets.
- [ ] 5. Pass stdin only when explicitly requested.
- [ ] 6. Enforce a wall-clock timeout.
- [ ] 7. Kill the whole process group on timeout.
- [ ] 8. Cap stdout and stderr independently.
- [ ] 9. Report byte counts and truncation flags.
- [ ] 10. Return typed errors for spawn, timeout, signal, and non-zero exit.

## O11 — Terminal hardening (11–20)

- [ ] 11. Handle a missing executable without a panic.
- [ ] 12. Handle a non-executable file with a typed error.
- [ ] 13. Handle a command that ignores SIGTERM; escalate to SIGKILL.
- [ ] 14. Handle a child that closes stdout early.
- [ ] 15. Handle interleaved stdout and stderr without deadlock.
- [ ] 16. Handle very large output without unbounded memory.
- [ ] 17. Strip ANSI escapes from model-facing output.
- [ ] 18. Sanitize control characters in output.
- [ ] 19. Redact secret-looking values before returning output.
- [ ] 20. Add tests for every failure path above.

## O12 — Read (21–30)

- [ ] 21. Read text files with line numbers.
- [ ] 22. Support an inclusive start/end line range.
- [ ] 23. Reject a range that exceeds the file.
- [ ] 24. Reject a range that exceeds the output cap.
- [ ] 25. Detect binary files and return a safe summary.
- [ ] 26. Detect invalid UTF-8 and return a safe summary.
- [ ] 27. Cap total bytes read and report truncation.
- [ ] 28. Preserve trailing newline behavior exactly.
- [ ] 29. Reject device files, FIFOs, and sockets.
- [ ] 30. Add tests for empty, one-line, and huge files.

## O13 — Write and edit (31–40)

- [ ] 31. Write atomically with temp file, fsync, and rename.
- [ ] 32. Preserve file mode on replace.
- [ ] 33. Create parents only within the workspace.
- [ ] 34. Refuse to write outside the workspace.
- [ ] 35. Refuse to overwrite a directory.
- [ ] 36. Implement exact-match edit with one replacement.
- [ ] 37. Reject a missing match with a typed error.
- [ ] 38. Reject an ambiguous match with a typed error.
- [ ] 39. Re-read before write and detect concurrent changes.
- [ ] 40. Add tests for atomicity, mode, conflicts, and ambiguity.

## O14 — Search names (41–50)

- [ ] 41. Search file names with a glob pattern.
- [ ] 42. Respect workspace-relative paths.
- [ ] 43. Skip ignored directories.
- [ ] 44. Skip binary files.
- [ ] 45. Cap the number of results.
- [ ] 46. Return deterministic ordering.
- [ ] 47. Reject a glob outside the workspace.
- [ ] 48. Handle symlinks without following escapes.
- [ ] 49. Report truncation when the cap is hit.
- [ ] 50. Add tests for nested, empty, and ignored directories.

## O15 — Search contents (51–60)

- [ ] 51. Search contents with a literal pattern.
- [ ] 52. Search contents with a regex pattern.
- [ ] 53. Return file, line number, and matched line.
- [ ] 54. Cap matches per file and total matches.
- [ ] 55. Skip binary and secret-store files.
- [ ] 56. Skip files above a size cap.
- [ ] 57. Handle invalid UTF-8 files safely.
- [ ] 58. Handle regex compile errors with a typed error.
- [ ] 59. Redact secret-looking matches in output.
- [ ] 60. Add tests for regex, caps, binary, and secret skips.

## O16 — Todo (61–70)

- [ ] 61. Create a session-scoped todo list.
- [ ] 62. Add a todo with a stable id.
- [ ] 63. Update content and status.
- [ ] 64. Complete and delete a todo.
- [ ] 65. List with stable ordering.
- [ ] 66. Reject an unknown id.
- [ ] 67. Reject duplicate ids.
- [ ] 68. Persist across a session reload.
- [ ] 69. Enforce a maximum item count.
- [ ] 70. Add tests for create, update, list, reload, and delete.

## O17 — Guards (71–80)

- [ ] 71. Block `..` traversal after canonicalization.
- [ ] 72. Block symlink escape.
- [ ] 73. Block hard-link escape where detectable.
- [ ] 74. Block device files.
- [ ] 75. Block FIFOs and sockets.
- [ ] 76. Block secret-store paths and `.env` files.
- [ ] 77. Block writes to the Hermes home credential files.
- [ ] 78. Add a configurable allowlist for extra roots.
- [ ] 79. Fail closed on canonicalization errors.
- [ ] 80. Add tests for every denial above.

## O18 — Approval metadata (81–90)

- [ ] 81. Attach a redacted command to terminal approval metadata.
- [ ] 82. Attach read/write paths and risk to file approval metadata.
- [ ] 83. Attach search scope and caps.
- [ ] 84. Attach todo counts, not contents.
- [ ] 85. Classify risk as read, write, network, or destructive.
- [ ] 86. Provide allow-once, allow-session, and deny choices.
- [ ] 87. Never auto-allow a destructive action.
- [ ] 88. Redact environment values from metadata.
- [ ] 89. Add metadata serialization tests.
- [ ] 90. Document the approval contract for the loop.

## O19 — Evidence (91–100)

- [ ] 91. Run local tool tests serially and in parallel; record both.
- [ ] 92. Add a temp-directory sandbox fixture helper.
- [ ] 93. Add a fuzz test for terminal input and file paths.
- [ ] 94. Add a redaction test for tool outputs.
- [ ] 95. Add a no-mock audit for owned files.
- [ ] 96. Publish evidence with exact commands and results.
- [ ] 97. Record known gaps without promoting partial work.
- [ ] 98. Add a changelog entry for local tools.
- [ ] 99. Re-run workspace fmt and clippy for owned files.
- [ ] 100. Verify the tool registry dispatches every owned tool.

## O1A — Terminal process tree (101–110)

- [ ] 101. Add an argv test with spaces and shell metacharacters; no shell parsing.
- [ ] 102. Canonicalize cwd before spawn and reject an escaped path.
- [ ] 103. Test the environment allowlist does not inherit secrets.
- [ ] 104. Test process-group kill on timeout with a grandchild.
- [ ] 105. Escalate a SIGTERM-resistant child to SIGKILL.
- [ ] 106. Test interleaved stdout/stderr without deadlock.
- [ ] 107. Test a child that closes stdin early.
- [ ] 108. Test non-zero exit metadata without treating it as spawn failure.
- [ ] 109. Test signal exit metadata.
- [ ] 110. Document the terminal failure taxonomy.

## O1B — Read, write, and edit edges (111–120)

- [ ] 111. Add inclusive line-range boundary tests.
- [ ] 112. Preserve CRLF and trailing-newline behavior.
- [ ] 113. Return a safe summary for invalid UTF-8.
- [ ] 114. Detect binary content before formatting it.
- [ ] 115. Clean up the temp file after a failed atomic write.
- [ ] 116. Preserve a symlink when writing its target.
- [ ] 117. Preserve file mode across a replace.
- [ ] 118. Reject an ambiguous exact-match edit.
- [ ] 119. Reject an edit when the file changed since read.
- [ ] 120. Document write/edit invariants.

## O1C — Search and todo edges (121–130)

- [ ] 121. Test glob metacharacters without escaping the workspace.
- [ ] 122. Skip ignored directories deterministically.
- [ ] 123. Reject a symlink that escapes the search root.
- [ ] 124. Test result caps and stable ordering.
- [ ] 125. Return a typed error for an invalid content regex.
- [ ] 126. Redact secret-looking matches from output.
- [ ] 127. Reject duplicate todo ids.
- [ ] 128. Reload a todo list across a session.
- [ ] 129. Enforce the maximum todo count.
- [ ] 130. Document search and todo caps.

## O1D — Guards and approval (131–140)

- [ ] 131. Test traversal after canonicalization.
- [ ] 132. Deny a symlink escape.
- [ ] 133. Deny devices, FIFOs, and sockets.
- [ ] 134. Deny secret-store and `.env` paths.
- [ ] 135. Test an explicit extra-root allowlist.
- [ ] 136. Fail closed when canonicalization errors.
- [ ] 137. Redact approval metadata environment values.
- [ ] 138. Classify destructive risk without auto-allow.
- [ ] 139. Test no-auto-allow for every destructive tool.
- [ ] 140. Document the guard matrix.

## O1E — Evidence and docs (141–150)

- [ ] 141. Add a temp-directory sandbox fixture helper.
- [ ] 142. Add a fuzz-style path-input test.
- [ ] 143. Add a tool-output redaction test.
- [ ] 144. Add a no-mock audit for owned files.
- [ ] 145. Add a package evidence template.
- [ ] 146. List known gaps without promoting partial work.
- [ ] 147. Add a changelog entry for local-tool edges.
- [ ] 148. Add a static review checklist for local-tool PRs.
- [ ] 149. Add registry dispatch coverage for every owned tool.
- [ ] 150. Add a package acceptance matrix.

## O1F — Terminal lifecycle (151–160)

- [ ] 151. Add a test for a child that forks a daemon; timeout kills the whole process group.
- [ ] 152. Add a test that escalation to SIGKILL happens once and leaves no zombie.
- [ ] 153. Add a test that the child is reaped after timeout and cancellation.
- [ ] 154. Add a test for environment key casing and duplicate override order.
- [ ] 155. Add a test for a deleted cwd before spawn with a typed failure.
- [ ] 156. Add a test for a missing argv[0] executable.
- [ ] 157. Reject NUL bytes in argv with a typed error.
- [ ] 158. Add an exact-boundary test for the stdout/stderr output cap.
- [ ] 159. Add a large interleaved stdout/stderr test with bounded memory.
- [ ] 160. Document the terminal cleanup and failure matrix.

## O1G — Filesystem edge cases (161–170)

- [ ] 161. Add empty-file and read-at-EOF tests.
- [ ] 162. Reject a line range whose start is after its end.
- [ ] 163. Cap a single huge line without a newline.
- [ ] 164. Deny creating a file in a missing parent directory.
- [ ] 165. Return a typed error for write permission denial.
- [ ] 166. Preserve a missing trailing newline across edit.
- [ ] 167. Reject an edit with multiple identical matches.
- [ ] 168. Edit only the selected occurrence when a unique anchor is supplied.
- [ ] 169. Add a symlink-swap test between guard check and write.
- [ ] 170. Document filesystem atomicity limits and rollback behavior.

## O1H — Search and indexing (171–180)

- [ ] 171. Add a hidden-file policy test for search.
- [ ] 172. Test symlinked directories that stay under the root.
- [ ] 173. Summarize binary-file skips without leaking content.
- [ ] 174. Add regex-anchoring coverage.
- [ ] 175. Handle invalid UTF-8 lines without dropping the whole result.
- [ ] 176. Test per-file and global match caps together.
- [ ] 177. Document and test case sensitivity defaults.
- [ ] 178. Deduplicate identical results while preserving order.
- [ ] 179. Reject a glob that escapes the workspace through `..`.
- [ ] 180. Document the search-output contract.

## O1I — Todo and session state (181–190)

- [ ] 181. Preserve todo order across reload.
- [ ] 182. Test every todo status transition.
- [ ] 183. Treat a missing todo file as an empty list, not an error.
- [ ] 184. Return a typed error for corrupt todo JSON.
- [ ] 185. Write todos atomically and leave no torn file.
- [ ] 186. Test concurrent writers with last-writer-wins semantics.
- [ ] 187. Enforce the todo text cap.
- [ ] 188. Test session isolation for todo files.
- [ ] 189. Redact todo approval metadata.
- [ ] 190. Document the todo format version.

## O1J — Guards and evidence (191–200)

- [ ] 191. Reject Windows drive-letter paths on Unix.
- [ ] 192. Reject UNC paths.
- [ ] 193. Reject NUL and control characters in paths.
- [ ] 194. Deny a hardlink to a secret file.
- [ ] 195. Detect and reject symlink loops.
- [ ] 196. Test the root path itself as a valid boundary.
- [ ] 197. Reject allowlisted-root prefix confusion.
- [ ] 198. Add a no-mock audit checklist for local tools.
- [ ] 199. Add an O1A–O1I evidence rollup.
- [ ] 200. Add a static review matrix for the first 200 tasks.

## O1K — Terminal deep edges (201–210)

- [ ] 201. Reject a command with an empty argv vector.
- [ ] 202. Reject NUL bytes in argv entries.
- [ ] 203. Cap environment block size independently of output.
- [ ] 204. Test timeout with partial output already produced.
- [ ] 205. Test kill escalation on ignore-SIGTERM children.
- [ ] 206. Redact proxy credentials from spawn errors.
- [ ] 207. Test working-directory deletion mid-run.
- [ ] 208. Test max-output truncation mid-line.
- [ ] 209. Assert exit-code mapping for signal deaths.
- [ ] 210. Document terminal limits and error taxonomy.

## O1L — Filesystem deep edges (211–220)

- [ ] 211. Reject a write that would replace a symlink with a file.
- [ ] 212. Reject edits across hardlinked inodes.
- [ ] 213. Test atomic write under disk-full conditions.
- [ ] 214. Test read of a file that shrinks mid-read.
- [ ] 215. Test write with a read-only parent directory.
- [ ] 216. Reject paths with trailing slashes on files.
- [ ] 217. Handle case-insensitive filesystem collisions.
- [ ] 218. Test very long paths near OS limits.
- [ ] 219. Redact absolute home paths from file errors.
- [ ] 220. Document filesystem limits and error taxonomy.

## O1M — Search and todo deep edges (221–230)

- [ ] 221. Test search cancellation mid-walk.
- [ ] 222. Test permission-denied directories without aborting.
- [ ] 223. Cap results per directory as well as globally.
- [ ] 224. Test todo persistence with a full disk.
- [ ] 225. Reject todo ids with path separators.
- [ ] 226. Test status transitions from every state.
- [ ] 227. Redact todo content from approval metadata.
- [ ] 228. Test interleaved session writes to one todo file.
- [ ] 229. Snapshot the todo schema version.
- [ ] 230. Document search and todo limits.

## O1N — Guard deep edges (231–240)

- [ ] 231. Reject device nodes behind a symlink.
- [ ] 232. Reject FIFOs behind a symlink.
- [ ] 233. Reject sockets behind a symlink.
- [ ] 234. Test TOCTOU re-validation after canonicalization.
- [ ] 235. Reject case-variant spellings of secret paths.
- [ ] 236. Reject URL-encoded traversal sequences.
- [ ] 237. Reject double-encoded traversal sequences.
- [ ] 238. Test guard behavior on permission-denied stat.
- [ ] 239. Snapshot the guard decision table.
- [ ] 240. Document guard limits and residual risks.

## O1O — Rollup and release (241–250)

- [ ] 241. Add an O1A–O1J evidence rollup.
- [ ] 242. Add an O1K–O1N evidence rollup.
- [ ] 243. List every deferred executable check with its owner.
- [ ] 244. Add a no-mock audit for all local-tool code.
- [ ] 245. Add a secret scan for all local-tool fixtures.
- [ ] 246. Verify no local-tool file imports registry or MCP code.
- [ ] 247. Verify no local-tool test uses a live service.
- [ ] 248. Add a changelog entry for the local-tool edges.
- [ ] 249. Add a static review matrix for all 300 tasks.
- [ ] 250. Add a package acceptance matrix for local tools.

Acceptance per task: its code and test are complete. Executable checks are
deferred to CI/Buffy because agent execution is disabled. Package acceptance: no
shell string, no path escape, no unbounded output, and every denial is tested.

## O1P — Terminal multiplex edges (251–260)

- [x] 251. Test two concurrent sessions with isolated output.
- [x] 252. Test session resize with a redraw cap.
- [x] 253. Test rapid output bursts with backpressure and a typed error.
- [ ] 254. Reject control sequences that rewrite earlier lines.
- [ ] 255. Test terminal cleanup on session kill.
- [ ] 256. Snapshot the multiplex state table.
- [ ] 257. Verify multiplex code never imports registry or MCP code.
- [ ] 258. Add a no-mock audit for multiplex code.
- [ ] 259. Add a secret scan for multiplex fixtures.
- [x] 260. Document multiplex limits and residual risks.

## O1Q — Read/write consistency edges (261–270)

- [ ] 261. Test read-after-write visibility in one session.
- [x] 262. Test concurrent writes to one file with a typed conflict.
- [ ] 263. Test read of a file deleted mid-read.
- [ ] 264. Test write with disk-full with a typed error.
- [ ] 265. Test large-file read with streaming caps.
- [ ] 266. Reject reads outside the session root after symlink chase.
- [ ] 267. Snapshot the consistency decision table.
- [ ] 268. Verify no read/write file imports registry or MCP code.
- [ ] 269. Add a no-mock audit for read/write code.
- [ ] 270. Add a secret scan for read/write fixtures.

## O1R — Edit conflict edges (271–280)

- [ ] 271. Test two edits to overlapping ranges with a typed conflict.
- [ ] 272. Test edit against a file changed on disk since read.
- [ ] 273. Test empty edit with a no-op outcome.
- [ ] 274. Test edit that only changes line endings.
- [ ] 275. Test edit with invalid UTF-8 with a typed error.
- [ ] 276. Snapshot the edit conflict table.
- [ ] 277. Verify no edit file imports registry or MCP code.
- [ ] 278. Add a no-mock audit for edit code.
- [ ] 279. Add a secret scan for edit fixtures.
- [x] 280. Document edit limits and residual risks.

## O1S — Search and todo scale edges (281–290)

- [x] 281. Test search over 10k files with a time cap.
- [x] 282. Test search with binary files skipped and counted.
- [ ] 283. Test todo list with 1k items with a cap.
- [x] 284. Test todo reorder with stable ids.
- [x] 285. Snapshot search ranking rules with fixtures.
- [ ] 286. Verify no search/todo file imports registry or MCP code.
- [ ] 287. Verify no search test touches the network.
- [ ] 288. Add a no-mock audit for search/todo code.
- [ ] 289. Add a secret scan for search/todo fixtures.
- [x] 290. Document search/todo limits and residual risks.

## O1T — Second rollup (291–300)

- [ ] 291. Add an O1P–O1S evidence rollup.
- [ ] 292. Reconcile the O1A–O1O rollups with O1P–O1S.
- [ ] 293. List every deferred executable check with its owner.
- [ ] 294. Add a no-mock audit for all local-tool code.
- [ ] 295. Add a secret scan for all local-tool fixtures.
- [ ] 296. Verify no local-tool file imports registry or MCP code.
- [ ] 297. Verify no local-tool test uses a live service.
- [ ] 298. Add a changelog entry for the O1P–O1S edges.
- [ ] 299. Add a static review matrix for all 350 tasks.
- [ ] 300. Add a package acceptance matrix for local tools.

## O1U — Todo workflow edges (301–310)

- [x] 301. Test todo add/complete/reopen round-trip.
- [x] 302. Test todo priority reorder with stable ids.
- [x] 303. Test todo bulk import with a cap and typed error.
- [x] 304. Test todo persistence across sessions.
- [x] 305. Snapshot the todo state table.
- [ ] 306. Verify no todo file imports registry or MCP code.
- [ ] 307. Verify no todo test uses a live service.
- [ ] 308. Add a no-mock audit for todo code.
- [ ] 309. Add a secret scan for todo fixtures.
- [x] 310. Document todo limits and residual risks.

## O1V — Guard composition (311–320)

- [x] 311. Test stacked guards with first-deny-wins semantics.
- [x] 312. Test guard bypass attempts via nested symlinks.
- [x] 313. Test guard decisions logged without secret content.
- [x] 314. Snapshot the composed guard table.
- [ ] 315. Verify guard composition never imports registry or MCP code.
- [ ] 316. Verify no guard test uses a live service.
- [ ] 317. Add a no-mock audit for guard composition code.
- [ ] 318. Add a secret scan for guard fixtures.
- [ ] 319. Test guard fail-closed on internal error.
- [x] 320. Document composition limits and residual risks.

## O1W — Terminal recording (321–330)

- [ ] 321. Test session transcript capture with caps.
- [ ] 322. Test transcript redaction of secrets.
- [ ] 323. Test transcript replay determinism.
- [ ] 324. Snapshot the transcript schema.
- [ ] 325. Verify recording never imports registry or MCP code.
- [ ] 326. Verify no recording test uses a live service.
- [ ] 327. Add a no-mock audit for recording code.
- [ ] 328. Add a secret scan for recording fixtures.
- [ ] 329. Test transcript truncation markers.
- [ ] 330. Document recording limits and residual risks.

## O1X — Search index edges (331–340)

- [ ] 331. Test index rebuild after file changes.
- [ ] 332. Test index with renamed files.
- [ ] 333. Test index size cap with a typed error.
- [ ] 334. Snapshot the index format with fixtures.
- [ ] 335. Verify no index file imports registry or MCP code.
- [ ] 336. Verify no index test touches the network.
- [ ] 337. Add a no-mock audit for index code.
- [ ] 338. Add a secret scan for index fixtures.
- [ ] 339. Test index corruption recovery.
- [ ] 340. Document index limits and residual risks.

## O1Y — Third rollup (341–350)

- [ ] 341. Add an O1U–O1X evidence rollup.
- [ ] 342. Reconcile the O1A–O1T rollups with O1U–O1X.
- [ ] 343. List every deferred executable check with its owner.
- [ ] 344. Add a no-mock audit for all local-tool code.
- [ ] 345. Add a secret scan for all local-tool fixtures.
- [ ] 346. Verify no local-tool file imports registry or MCP code.
- [ ] 347. Verify no local-tool test uses a live service.
- [ ] 348. Add a changelog entry for the O1U–O1X edges.
- [ ] 349. Add a static review matrix for all 400 tasks.
- [ ] 350. Add a package acceptance matrix for local tools.

## O1Z — Terminal capability edges (351–360)

- [ ] 351. Test detection of missing shell features with a typed error.
- [ ] 352. Test fallback when a preferred shell is absent.
- [ ] 353. Test large environment blocks with a cap.
- [ ] 354. Test working-directory restore after session end.
- [ ] 355. Snapshot the capability matrix with fixtures.
- [ ] 356. Verify no capability file imports registry or MCP code.
- [ ] 357. Verify no capability test uses a live service.
- [ ] 358. Add a no-mock audit for capability code.
- [ ] 359. Add a secret scan for capability fixtures.
- [ ] 360. Document capability limits and residual risks.

## O1AA — Read-ahead cache edges (361–370)

- [ ] 361. Test cache hit with a fresh read.
- [ ] 362. Test cache invalidation on file write.
- [ ] 363. Test cache cap with eviction accounting.
- [ ] 364. Test cache bypass flag per call.
- [ ] 365. Snapshot the cache policy with fixtures.
- [ ] 366. Verify no cache file imports registry or MCP code.
- [ ] 367. Verify no cache test uses a live service.
- [ ] 368. Add a no-mock audit for cache code.
- [ ] 369. Add a secret scan for cache fixtures.
- [ ] 370. Document cache limits and residual risks.

## O1AB — Write journal edges (371–380)

- [ ] 371. Test journal replay after a crash with fixtures.
- [ ] 372. Test journal truncation with a cap.
- [ ] 373. Test journal checksum mismatch with a typed error.
- [ ] 374. Snapshot the journal format with fixtures.
- [ ] 375. Verify no journal file imports registry or MCP code.
- [ ] 376. Verify no journal test uses a live service.
- [ ] 377. Add a no-mock audit for journal code.
- [ ] 378. Add a secret scan for journal fixtures.
- [ ] 379. Test journal redaction of secret content.
- [ ] 380. Document journal limits and residual risks.

## O1AC — Search filter edges (381–390)

- [ ] 381. Test include/exclude glob filters.
- [ ] 382. Test filter interaction with symlink guards.
- [ ] 383. Test empty-result reporting with counts.
- [ ] 384. Snapshot the filter rules with fixtures.
- [ ] 385. Verify no filter file imports registry or MCP code.
- [ ] 386. Verify no filter test touches the network.
- [ ] 387. Add a no-mock audit for filter code.
- [ ] 388. Add a secret scan for filter fixtures.
- [ ] 389. Test filter cap with a typed error.
- [ ] 390. Document filter limits and residual risks.

## O1AD — Fourth rollup (391–400)

- [ ] 391. Add an O1Z–O1AC evidence rollup.
- [ ] 392. Reconcile the O1A–O1Y rollups with O1Z–O1AC.
- [ ] 393. List every deferred executable check with its owner.
- [ ] 394. Add a no-mock audit for all local-tool code.
- [ ] 395. Add a secret scan for all local-tool fixtures.
- [ ] 396. Verify no local-tool file imports registry or MCP code.
- [ ] 397. Verify no local-tool test uses a live service.
- [ ] 398. Add a changelog entry for the O1Z–O1AC edges.
- [ ] 399. Add a static review matrix for all 400 tasks.
- [ ] 400. Add a package acceptance matrix for local tools.

## O1AE — Terminal wave two (401–410)

- [ ] 401. Reject NUL bytes in argv with a typed error before spawn.
- [ ] 402. Re-validate cwd after canonicalization at spawn time.
- [ ] 403. Snapshot the spawn environment allowlist with redacted values.
- [ ] 404. Test timeout kill signals the whole process group first.
- [ ] 405. Test escalation to SIGKILL leaves no zombie process.
- [ ] 406. Verify the child is reaped after timeout and cancellation.
- [ ] 407. Cap stdin bytes and report truncation.
- [ ] 408. Add a no-mock audit for terminal wave-two code.
- [ ] 409. Add a secret scan for terminal wave-two fixtures.
- [ ] 410. Document terminal wave-two limits and residual risks.

## O1AF — Read/write wave two (411–420)

- [ ] 411. Test read of a file replaced by a directory mid-read.
- [ ] 412. Test write under disk-full with a typed error and no torn file.
- [ ] 413. Reject edits that span hardlinked inodes.
- [ ] 414. Test concurrent edits to one file with conflict detection.
- [ ] 415. Cap read-ahead buffers and report truncation.
- [ ] 416. Snapshot the read/write wave-two table.
- [ ] 417. Verify no read/write file imports registry or MCP code.
- [ ] 418. Add a no-mock audit for read/write wave-two code.
- [ ] 419. Add a secret scan for read/write wave-two fixtures.
- [ ] 420. Document read/write wave-two limits and residual risks.

## O1AG — Search wave two (421–430)

- [ ] 421. Test regex with adversarial input finishes in bounded time.
- [ ] 422. Test search over unreadable files with counted skips.
- [ ] 423. Test search cancellation mid-walk with a typed outcome.
- [ ] 424. Cap per-file match context lines and report truncation.
- [ ] 425. Test binary detection on mixed-content files.
- [ ] 426. Snapshot the search wave-two table.
- [ ] 427. Verify no search file imports registry or MCP code.
- [ ] 428. Add a no-mock audit for search wave-two code.
- [ ] 429. Add a secret scan for search wave-two fixtures.
- [ ] 430. Document search wave-two limits and residual risks.

## O1AH — Todo/guard wave two (431–440)

- [ ] 431. Test todo import with duplicate ids rejected all-or-nothing.
- [ ] 432. Test todo reorder with an out-of-range index clamped.
- [ ] 433. Test guard decision caching invalidated on symlink change.
- [ ] 434. Test guard against case-variant secret filenames.
- [ ] 435. Test guard error text never echoes file contents.
- [ ] 436. Snapshot the todo/guard wave-two table.
- [ ] 437. Verify no todo/guard file imports registry or MCP code.
- [ ] 438. Add a no-mock audit for todo/guard wave-two code.
- [ ] 439. Add a secret scan for todo/guard wave-two fixtures.
- [ ] 440. Document todo/guard wave-two limits and residual risks.

## O1AI — Fifth rollup (441–450)

- [ ] 441. Add an O1AE–O1AH evidence rollup.
- [ ] 442. Reconcile the O1A–O1AD rollups with O1AE–O1AH.
- [ ] 443. List every deferred executable check with its owner.
- [ ] 444. Add a no-mock audit for all local-tool wave-two code.
- [ ] 445. Add a secret scan for all local-tool wave-two fixtures.
- [ ] 446. Verify no local-tool file imports registry or MCP code.
- [ ] 447. Verify no local-tool test uses a live service.
- [ ] 448. Add a changelog entry for the O1AE–O1AH edges.
- [ ] 449. Add a static review matrix for all 450 tasks.
- [ ] 450. Add a package acceptance matrix for local tools.

## O1AJ — Terminal hardening 3 (451–460)

- [ ] 451. Test spawn with empty argv rejected typed before exec.
- [ ] 452. Test cwd deleted between check and spawn with a typed error.
- [ ] 453. Test the env allowlist drops unlisted keys and logs the count.
- [ ] 454. Test stdin close mid-write reports truncated bytes.
- [ ] 455. Test cancel signals the whole process group first.
- [ ] 456. Snapshot the terminal-3 decision table.
- [ ] 457. Verify no terminal file imports registry or MCP code.
- [ ] 458. Add a no-mock audit for terminal-3 code.
- [ ] 459. Add a secret scan for terminal-3 fixtures.
- [ ] 460. Document terminal-3 limits and residual risks.

## O1AK — Read hardening 3 (461–470)

- [ ] 461. Test read with a max line count cap and truncation marker.
- [ ] 462. Test read of size-zero pseudo files with a safe summary.
- [ ] 463. Test a range starting past EOF with a typed error.
- [ ] 464. Test read with concurrent truncation mid-read.
- [ ] 465. Test trailing-newline variants preserved byte-exact.
- [ ] 466. Snapshot the read-3 decision table.
- [ ] 467. Verify no read file imports registry or MCP code.
- [ ] 468. Add a no-mock audit for read-3 code.
- [ ] 469. Add a secret scan for read-3 fixtures.
- [ ] 470. Document read-3 limits and residual risks.

## O1AL — Write hardening 3 (471–480)

- [ ] 471. Test write with a read-only parent dir and typed error.
- [ ] 472. Test write of empty content creates an empty file.
- [ ] 473. Test write with an overlong filename and typed error.
- [ ] 474. Test rename fallback when a cross-device move is detected.
- [ ] 475. Test write retries on transient fsync failure with a cap.
- [ ] 476. Snapshot the write-3 decision table.
- [ ] 477. Verify no write file imports registry or MCP code.
- [ ] 478. Add a no-mock audit for write-3 code.
- [ ] 479. Add a secret scan for write-3 fixtures.
- [ ] 480. Document write-3 limits and residual risks.

## O1AM — Edit hardening 3 (481–490)

- [ ] 481. Test edit with mixed line endings normalized once.
- [ ] 482. Test edit replacing the entire file content.
- [ ] 483. Test edit with regex-special characters treated literally.
- [ ] 484. Test edit dry-run reporting match counts only.
- [ ] 485. Test edit on a read-only file with a typed error.
- [ ] 486. Snapshot the edit-3 decision table.
- [ ] 487. Verify no edit file imports registry or MCP code.
- [ ] 488. Add a no-mock audit for edit-3 code.
- [ ] 489. Add a secret scan for edit-3 fixtures.
- [ ] 490. Document edit-3 limits and residual risks.

## O1AN — Sixth rollup (491–500)

- [ ] 491. Add an O1AJ–O1AM evidence rollup.
- [ ] 492. Reconcile the O1AE–O1AI rollups with O1AJ–O1AM.
- [ ] 493. List every deferred executable check with its owner.
- [ ] 494. Add a no-mock audit for terminal/read/write/edit-3 code.
- [ ] 495. Add a secret scan for wave-three fixtures.
- [ ] 496. Verify no wave-three file imports registry or MCP code.
- [ ] 497. Verify no wave-three test uses a live service.
- [ ] 498. Add a changelog entry for the wave-three edges.
- [ ] 499. Add a static review matrix for tasks 451–500.
- [ ] 500. Add a package acceptance check for wave-three work.

## O1AO — Search hardening 3 (501–510)

- [ ] 501. Test literal search with leading-dash patterns.
- [ ] 502. Test search with a max depth cap and counted skips.
- [ ] 503. Test search excluding hidden directories by default.
- [ ] 504. Test permission-denied dirs counted, not failed.
- [ ] 505. Test case-insensitive mode with documented folding.
- [ ] 506. Snapshot the search-3 decision table.
- [ ] 507. Verify no search file imports registry or MCP code.
- [ ] 508. Add a no-mock audit for search-3 code.
- [ ] 509. Add a secret scan for search-3 fixtures.
- [ ] 510. Document search-3 limits and residual risks.

## O1AP — Todo hardening 3 (511–520)

- [ ] 511. Test todo text with unicode preserved exactly.
- [ ] 512. Test todo list export with stable ordering.
- [ ] 513. Test todo delete of an unknown id with a typed error.
- [ ] 514. Test todo update with empty text rejected typed.
- [ ] 515. Test the todo cap boundary at exactly max items.
- [ ] 516. Snapshot the todo-3 decision table.
- [ ] 517. Verify no todo file imports registry or MCP code.
- [ ] 518. Add a no-mock audit for todo-3 code.
- [ ] 519. Add a secret scan for todo-3 fixtures.
- [ ] 520. Document todo-3 limits and residual risks.

## O1AQ — Guard hardening 3 (521–530)

- [ ] 521. Test guard with unicode-confusable path segments.
- [ ] 522. Test guard with overlong paths rejected typed.
- [ ] 523. Test guard allowlists with overlapping roots merged.
- [ ] 524. Pin the denial precedence table: escape over secret over device.
- [ ] 525. Test guard against racing symlink swaps.
- [ ] 526. Snapshot the guard-3 decision table.
- [ ] 527. Verify no guard file imports registry or MCP code.
- [ ] 528. Add a no-mock audit for guard-3 code.
- [ ] 529. Add a secret scan for guard-3 fixtures.
- [ ] 530. Document guard-3 limits and residual risks.

## O1AR — Approval hardening 3 (531–540)

- [ ] 531. Test approval metadata redacts nested secret fields.
- [ ] 532. Test destructive classification for recursive deletes.
- [ ] 533. Test network classification for fetch-capable tools.
- [ ] 534. Test allow-session expiry after session end.
- [ ] 535. Test deny precedence over stale allow rules.
- [ ] 536. Snapshot the approval-3 decision table.
- [ ] 537. Verify no approval file imports registry or MCP code.
- [ ] 538. Add a no-mock audit for approval-3 code.
- [ ] 539. Add a secret scan for approval-3 fixtures.
- [ ] 540. Document approval-3 limits and residual risks.

## O1AS — Seventh rollup (541–550)

- [ ] 541. Add an O1AO–O1AR evidence rollup.
- [ ] 542. Reconcile the O1AJ–O1AN rollups with O1AO–O1AR.
- [ ] 543. List every deferred executable check with its owner.
- [ ] 544. Add a no-mock audit for search/todo/guard/approval-3 code.
- [ ] 545. Add a secret scan for wave-three-b fixtures.
- [ ] 546. Verify no wave-three-b file imports registry or MCP code.
- [ ] 547. Verify no wave-three-b test uses a live service.
- [ ] 548. Add a changelog entry for the wave-three-b edges.
- [ ] 549. Add a static review matrix for tasks 501–550.
- [ ] 550. Add a package acceptance check for wave-three-b work.

## O1AT — Terminal hardening 4 (551–560)

- [ ] 551. Test argv with embedded newlines rejected typed.
- [ ] 552. Test cwd with trailing slash normalized once.
- [ ] 553. Test env values with secrets redacted in error paths.
- [ ] 554. Test timeout of zero rejected typed before spawn.
- [ ] 555. Test output cap of zero yields empty with truncation set.
- [ ] 556. Snapshot the terminal-4 decision table.
- [ ] 557. Verify no terminal file imports registry or MCP code.
- [ ] 558. Add a no-mock audit for terminal-4 code.
- [ ] 559. Add a secret scan for terminal-4 fixtures.
- [ ] 560. Document terminal-4 limits and residual risks.

## O1AU — Read hardening 4 (561–570)

- [ ] 561. Test read with BOM stripped once and reported.
- [ ] 562. Test read of a file that grows mid-read capped.
- [ ] 563. Test line numbers stable across capped reads.
- [ ] 564. Test read with negative offsets rejected typed.
- [ ] 565. Test concurrent reads of one file consistent.
- [ ] 566. Snapshot the read-4 decision table.
- [ ] 567. Verify no read file imports registry or MCP code.
- [ ] 568. Add a no-mock audit for read-4 code.
- [ ] 569. Add a secret scan for read-4 fixtures.
- [ ] 570. Document read-4 limits and residual risks.

## O1AV — Write hardening 4 (571–580)

- [ ] 571. Test write with fsync errors surfaced typed.
- [ ] 572. Test write mode preserved on replace across umasks.
- [ ] 573. Test write with advisory locking on contention.
- [ ] 574. Test write to a symlink re-validated after resolution.
- [ ] 575. Test partial writes rolled back on failure.
- [ ] 576. Snapshot the write-4 decision table.
- [ ] 577. Verify no write file imports registry or MCP code.
- [ ] 578. Add a no-mock audit for write-4 code.
- [ ] 579. Add a secret scan for write-4 fixtures.
- [ ] 580. Document write-4 limits and residual risks.

## O1AW — Edit hardening 4 (581–590)

- [ ] 581. Test edit with overlapping matches rejected ambiguous.
- [ ] 582. Test edit preserving file ownership on replace.
- [ ] 583. Test edit with a match at EOF without trailing newline.
- [ ] 584. Test edit undo restores the exact prior bytes.
- [ ] 585. Test edit with a binary match rejected typed.
- [ ] 586. Snapshot the edit-4 decision table.
- [ ] 587. Verify no edit file imports registry or MCP code.
- [ ] 588. Add a no-mock audit for edit-4 code.
- [ ] 589. Add a secret scan for edit-4 fixtures.
- [ ] 590. Document edit-4 limits and residual risks.

## O1AX — Eighth rollup (591–600)

- [ ] 591. Add an O1AT–O1AW evidence rollup.
- [ ] 592. Reconcile the O1AJ–O1AS rollups with O1AT–O1AW.
- [ ] 593. List every deferred executable check with its owner.
- [ ] 594. Add a no-mock audit for terminal/read/write/edit-4 code.
- [ ] 595. Add a secret scan for wave-four fixtures.
- [ ] 596. Verify no wave-four file imports registry or MCP code.
- [ ] 597. Verify no wave-four test uses a live service.
- [ ] 598. Add a changelog entry for the wave-four edges.
- [ ] 599. Add a static review matrix for tasks 551–600.
- [ ] 600. Add a package acceptance check for wave-four work.

## O1AY — Search hardening 4 (601–610)

- [ ] 601. Test search with include and exclude globs combined.
- [ ] 602. Test search result streaming with bounded memory.
- [ ] 603. Test search with a start-path file as well as dir.
- [ ] 604. Test search cancellation latency under a cap.
- [ ] 605. Test search with symlink loops detected and skipped.
- [ ] 606. Snapshot the search-4 decision table.
- [ ] 607. Verify no search file imports registry or MCP code.
- [ ] 608. Add a no-mock audit for search-4 code.
- [ ] 609. Add a secret scan for search-4 fixtures.
- [ ] 610. Document search-4 limits and residual risks.

## O1AZ — Todo hardening 4 (611–620)

- [ ] 611. Test todo search by prefix with stable order.
- [ ] 612. Test todo timestamps monotonic across reload.
- [ ] 613. Test todo with concurrent complete calls idempotent.
- [ ] 614. Test todo archive and restore round-trip.
- [ ] 615. Test todo import with mixed valid and invalid rejected all.
- [ ] 616. Snapshot the todo-4 decision table.
- [ ] 617. Verify no todo file imports registry or MCP code.
- [ ] 618. Add a no-mock audit for todo-4 code.
- [ ] 619. Add a secret scan for todo-4 fixtures.
- [ ] 620. Document todo-4 limits and residual risks.

## O1BA — Guard hardening 4 (621–630)

- [ ] 621. Test guard with mount-point escapes rejected.
- [ ] 622. Test guard with Windows-style separators on unix rejected.
- [ ] 623. Test guard config reload without restart.
- [ ] 624. Test guard with unreadable parent dirs fail closed.
- [ ] 625. Test guard audit entries include the rule id.
- [ ] 626. Snapshot the guard-4 decision table.
- [ ] 627. Verify no guard file imports registry or MCP code.
- [ ] 628. Add a no-mock audit for guard-4 code.
- [ ] 629. Add a secret scan for guard-4 fixtures.
- [ ] 630. Document guard-4 limits and residual risks.

## O1BB — Approval hardening 4 (631–640)

- [ ] 631. Test approval with expired sessions denied.
- [ ] 632. Test approval delegation chains resolved without loops.
- [ ] 633. Test approval for multi-file edits lists each path.
- [ ] 634. Test approval revocation mid-session enforced.
- [ ] 635. Test approval-4 fixtures replay without services.
- [ ] 636. Snapshot the approval-4 decision table.
- [ ] 637. Verify no approval file imports registry or MCP code.
- [ ] 638. Add a no-mock audit for approval-4 code.
- [ ] 639. Add a secret scan for approval-4 fixtures.
- [ ] 640. Document approval-4 limits and residual risks.

## O1BC — Ninth rollup (641–650)

- [ ] 641. Add an O1AY–O1BB evidence rollup.
- [ ] 642. Reconcile the O1AT–O1AX rollups with O1AY–O1BB.
- [ ] 643. List every deferred executable check with its owner.
- [ ] 644. Add a no-mock audit for search/todo/guard/approval-4 code.
- [ ] 645. Add a secret scan for wave-four-b fixtures.
- [ ] 646. Verify no wave-four-b file imports registry or MCP code.
- [ ] 647. Verify no wave-four-b test uses a live service.
- [ ] 648. Add a changelog entry for the wave-four-b edges.
- [ ] 649. Add a static review matrix for tasks 601–650.
- [ ] 650. Add a package acceptance check for wave-four-b work.

## O1BD — Search hardening 5 (651–660)

- [ ] 651. Test search with content hashes for change detection.
- [ ] 652. Test search index invalidation on file change.
- [ ] 653. Test search with stemming disabled by default.
- [ ] 654. Test search ranking ties broken deterministically.
- [ ] 655. Test search-5 fixtures replay without services.
- [ ] 656. Snapshot the search-5 decision table.
- [ ] 657. Verify no search file imports registry or MCP code.
- [ ] 658. Add a no-mock audit for search-5 code.
- [ ] 659. Add a secret scan for search-5 fixtures.
- [ ] 660. Document search-5 limits and residual risks.

## O1BE — Todo hardening 5 (661–670)

- [ ] 661. Test todo with priorities rebalanced on insert.
- [ ] 662. Test todo with overdue flags computed, not stored.
- [ ] 663. Test todo bulk complete with partial failure typed.
- [ ] 664. Test todo with attachments rejected typed.
- [ ] 665. Test todo-5 fixtures replay without services.
- [ ] 666. Snapshot the todo-5 decision table.
- [ ] 667. Verify no todo file imports registry or MCP code.
- [ ] 668. Add a no-mock audit for todo-5 code.
- [ ] 669. Add a secret scan for todo-5 fixtures.
- [ ] 670. Document todo-5 limits and residual risks.

## O1BF — Guard hardening 5 (671–680)

- [ ] 671. Test guard with policy versioning enforced.
- [ ] 672. Test guard with dry-run evaluation mode.
- [ ] 673. Test guard with per-tool policy overrides.
- [ ] 674. Test guard with deny-message localization keys.
- [ ] 675. Test guard-5 fixtures replay without services.
- [ ] 676. Snapshot the guard-5 decision table.
- [ ] 677. Verify no guard file imports registry or MCP code.
- [ ] 678. Add a no-mock audit for guard-5 code.
- [ ] 679. Add a secret scan for guard-5 fixtures.
- [ ] 680. Document guard-5 limits and residual risks.

## O1BG — Approval hardening 5 (681–690)

- [ ] 681. Test approval with risk scores attached.
- [ ] 682. Test approval with auto-allow lists versioned.
- [ ] 683. Test approval with break-glass override audited.
- [ ] 684. Test approval with multi-party sign-off.
- [ ] 685. Test approval-5 fixtures replay without services.
- [ ] 686. Snapshot the approval-5 decision table.
- [ ] 687. Verify no approval file imports registry or MCP code.
- [ ] 688. Add a no-mock audit for approval-5 code.
- [ ] 689. Add a secret scan for approval-5 fixtures.
- [ ] 690. Document approval-5 limits and residual risks.

## O1BH — Tenth rollup (691–700)

- [ ] 691. Add an O1BD–O1BG evidence rollup.
- [ ] 692. Reconcile the O1AY–O1BC rollups with O1BD–O1BG.
- [ ] 693. List every deferred executable check with its owner.
- [ ] 694. Add a no-mock audit for search/todo/guard/approval-5 code.
- [ ] 695. Add a secret scan for wave-five fixtures.
- [ ] 696. Verify no wave-five file imports registry or MCP code.
- [ ] 697. Verify no wave-five test uses a live service.
- [ ] 698. Add a changelog entry for the wave-five edges.
- [ ] 699. Add a static review matrix for tasks 651–700.
- [ ] 700. Add a package acceptance check for wave-five work.

## O1BI — Terminal hardening 5 (701–710)

- [ ] 701. Test pty resize mid-stream with redraw caps.
- [ ] 702. Test terminal with locale env pinned.
- [ ] 703. Test terminal with controlling-tty denial.
- [ ] 704. Test terminal-5 fixtures replay without services.
- [ ] 705. Snapshot the terminal-5 decision table.
- [ ] 706. Verify no terminal file imports registry or MCP code.
- [ ] 707. Add a no-mock audit for terminal-5 code.
- [ ] 708. Add a secret scan for terminal-5 fixtures.
- [ ] 709. Document terminal-5 limits and residual risks.
- [ ] 710. Add a changelog entry for the terminal-5 edges.

## O1BJ — Read/write hardening 5 (711–720)

- [ ] 711. Test read/write with advisory lock contention typed.
- [ ] 712. Test write with quota exceeded surfaced typed.
- [ ] 713. Test read of sparse files with hole accounting.
- [ ] 714. Test read/write-5 fixtures replay without services.
- [ ] 715. Snapshot the read/write-5 decision table.
- [ ] 716. Verify no read/write file imports registry or MCP code.
- [ ] 717. Add a no-mock audit for read/write-5 code.
- [ ] 718. Add a secret scan for read/write-5 fixtures.
- [ ] 719. Document read/write-5 limits and residual risks.
- [ ] 720. Add a changelog entry for the read/write-5 edges.

## O1BK — Composition hardening 2 (721–730)

- [ ] 721. Test terminal plus guard composed: denied spawns never run.
- [ ] 722. Test search plus read composed: capped matches with content.
- [ ] 723. Test todo plus approval composed: counts, never contents.
- [ ] 724. Test composition-2 fixtures replay without services.
- [ ] 725. Snapshot the composition-2 decision table.
- [ ] 726. Verify no composition file imports registry or MCP code.
- [ ] 727. Add a no-mock audit for composition-2 code.
- [ ] 728. Add a secret scan for composition-2 fixtures.
- [ ] 729. Document composition-2 limits and residual risks.
- [ ] 730. Add a changelog entry for the composition-2 edges.

## O1BL — Audit sweep (731–740)

- [ ] 731. Audit all local-tool error types for typed completeness.
- [ ] 732. Audit all truncation paths report counts.
- [ ] 733. Audit all redaction paths cover nested values.
- [ ] 734. Audit all cap constants documented in one table.
- [ ] 735. Audit all fixtures for secret leakage.
- [ ] 736. Snapshot the audit-sweep table.
- [ ] 737. Verify no audit target imports registry or MCP code.
- [ ] 738. Add a no-mock audit for the audit-sweep itself.
- [ ] 739. Publish the audit-sweep evidence with exact commands.
- [ ] 740. Document audit-sweep limits and residual risks.

## O1BM — Lane completion rollup (741–750)

- [ ] 741. Add an O1BH–O1BL evidence rollup.
- [ ] 742. Reconcile all O1 rollups 1–750.
- [ ] 743. List every deferred executable check with its owner.
- [ ] 744. Add a no-mock audit for all local-tool code.
- [ ] 745. Add a secret scan for all local-tool fixtures.
- [ ] 746. Verify no local-tool file imports registry or MCP code.
- [ ] 747. Verify no local-tool test uses a live service.
- [ ] 748. Add a changelog entry for the completion wave.
- [ ] 749. Add a static review matrix for all 750 tasks.
- [ ] 750. Publish the lane completion report for local tools.
