# OpenCode-1 — 2000 tasks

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

- [ ] 251. Test two concurrent sessions with isolated output.
- [ ] 252. Test session resize with a redraw cap.
- [ ] 253. Test rapid output bursts with backpressure and a typed error.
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
- [x] 353. Test large environment blocks with a cap.
- [x] 354. Test working-directory restore after session end.
- [x] 355. Snapshot the capability matrix with fixtures.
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
- [x] 462. Test read of size-zero pseudo files with a safe summary.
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
- [x] 472. Test write of empty content creates an empty file.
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
- [x] 482. Test edit replacing the entire file content.
- [x] 483. Test edit with regex-special characters treated literally.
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

- [x] 501. Test literal search with leading-dash patterns.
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
- [x] 523. Test guard allowlists with overlapping roots merged.
- [x] 524. Pin the denial precedence table: escape over secret over device.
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

## O1BN — Terminal argv wave 5 (751–760)

- [ ] 751. Test argv with 100+ arguments preserves order exactly.
- [ ] 752. Test argv with empty-string arguments passes them through.
- [ ] 753. Test argv with newline bytes in one argument stays one argument.
- [ ] 754. Test argv with invalid-UTF8 bytes passes through losslessly.
- [ ] 755. Snapshot argv edge fixtures with byte counts.
- [ ] 756. Verify no argv test shells out or spawns a shell.
- [ ] 757. Verify no argv test uses a live service.
- [ ] 758. Add a no-mock audit for argv edge code.
- [ ] 759. Add a secret scan for argv edge fixtures.
- [ ] 760. Document argv limits and residual risks.

## O1BO — Terminal cwd wave 5 (761–770)

- [ ] 761. Test cwd at the workspace root resolves without escape.
- [ ] 762. Test cwd with trailing slash normalizes before spawn.
- [ ] 763. Test cwd with dot segments resolves canonically.
- [ ] 764. Test cwd deleted between resolve and spawn returns a typed error.
- [ ] 765. Snapshot cwd edge fixtures with resolved paths.
- [ ] 766. Verify no cwd test changes the process working directory.
- [ ] 767. Verify no cwd test uses a live service.
- [ ] 768. Add a no-mock audit for cwd edge code.
- [ ] 769. Add a secret scan for cwd edge fixtures.
- [ ] 770. Document cwd limits and residual risks.

## O1BP — Terminal env wave 5 (771–780)

- [ ] 771. Test env block at exactly the cap passes; one byte over rejects.
- [ ] 772. Test duplicate env keys resolve to first-wins deterministically.
- [ ] 773. Test env values with newlines pass through without splitting.
- [ ] 774. Test secret-named keys stay stripped even when allowlisted by prefix.
- [ ] 775. Snapshot env edge fixtures with redacted values.
- [ ] 776. Verify no env test leaks the parent process environment.
- [ ] 777. Verify no env test uses a live service.
- [ ] 778. Add a no-mock audit for env edge code.
- [ ] 779. Add a secret scan for env edge fixtures.
- [ ] 780. Document env limits and residual risks.

## O1BQ — Terminal timeout wave 5 (781–790)

- [ ] 781. Test zero timeout rejects with a typed error before spawn.
- [ ] 782. Test timeout firing mid-write kills the group and reports truncation.
- [ ] 783. Test timeout with no output still reports byte counts.
- [ ] 784. Test back-to-back timeouts leave no orphaned processes.
- [ ] 785. Snapshot timeout edge fixtures with timings.
- [ ] 786. Verify no timeout test sleeps longer than its declared bound.
- [ ] 787. Verify no timeout test uses a live service.
- [ ] 788. Add a no-mock audit for timeout edge code.
- [ ] 789. Add a secret scan for timeout edge fixtures.
- [ ] 790. Document timeout limits and residual risks.

## O1BR — Terminal output wave 5 (791–800)

- [ ] 791. Test stdout cap truncation keeps the head and flags truncated.
- [ ] 792. Test stderr cap truncation is independent of stdout.
- [ ] 793. Test interleaved streams keep per-stream byte counts exact.
- [ ] 794. Test output exactly at the cap is not flagged truncated.
- [ ] 795. Snapshot output-cap edge fixtures with counts.
- [ ] 796. Verify no output test writes outside temp dirs.
- [ ] 797. Verify no output test uses a live service.
- [ ] 798. Add a no-mock audit for output-cap code.
- [ ] 799. Add a secret scan for output-cap fixtures.
- [ ] 800. Document output-cap limits and residual risks.

## O1BS — Read wave 5 (801–810)

- [ ] 801. Test read of a file that grows between size check and read.
- [ ] 802. Test read of a file replaced by a directory mid-read.
- [ ] 803. Test read with line range past EOF returns empty with counts.
- [ ] 804. Test read of UTF-16 content reports binary with a reason.
- [ ] 805. Snapshot read-race fixtures with outcomes.
- [ ] 806. Verify no read test follows symlinks outside the sandbox.
- [ ] 807. Verify no read test uses a live service.
- [ ] 808. Add a no-mock audit for read edge code.
- [ ] 809. Add a secret scan for read edge fixtures.
- [ ] 810. Document read limits and residual risks.

## O1BT — Write wave 5 (811–820)

- [ ] 811. Test write to a read-only file returns a typed error.
- [ ] 812. Test write to a full disk reports a typed error without panic.
- [ ] 813. Test write with concurrent reader never shows a torn file.
- [ ] 814. Test write of 0 bytes to an existing file truncates atomically.
- [ ] 815. Snapshot write-failure fixtures with error shapes.
- [ ] 816. Verify no write test escapes the sandbox root.
- [ ] 817. Verify no write test uses a live service.
- [ ] 818. Add a no-mock audit for write edge code.
- [ ] 819. Add a secret scan for write edge fixtures.
- [ ] 820. Document write limits and residual risks.

## O1BU — Edit wave 5 (821–830)

- [ ] 821. Test edit with match spanning CRLF/LF mixed endings.
- [ ] 822. Test edit with overlapping matches replaces leftmost-first.
- [ ] 823. Test edit with match at EOF without trailing newline.
- [ ] 824. Test edit preserving file mode bits after replace.
- [ ] 825. Snapshot edit edge fixtures with before/after bytes.
- [ ] 826. Verify no edit test touches files outside temp dirs.
- [ ] 827. Verify no edit test uses a live service.
- [ ] 828. Add a no-mock audit for edit edge code.
- [ ] 829. Add a secret scan for edit edge fixtures.
- [ ] 830. Document edit limits and residual risks.

## O1BV — Search names wave 5 (831–840)

- [ ] 831. Test name search with case-insensitive filesystem semantics.
- [ ] 832. Test name search with hidden directories excluded by default.
- [ ] 833. Test name search hitting the per-dir cap reports truncation.
- [ ] 834. Test name search with invalid-UTF8 filenames does not panic.
- [ ] 835. Snapshot name-search fixtures with result counts.
- [ ] 836. Verify no name-search test escapes the sandbox root.
- [ ] 837. Verify no name-search test uses a live service.
- [ ] 838. Add a no-mock audit for name-search code.
- [ ] 839. Add a secret scan for name-search fixtures.
- [ ] 840. Document name-search limits and residual risks.

## O1BW — Search contents wave 5 (841–850)

- [ ] 841. Test content search with matches across 10k-line files.
- [ ] 842. Test content search with binary skip reporting skipped files.
- [ ] 843. Test content search with context lines counted exactly.
- [ ] 844. Test content search cancellation stops promptly with partial results.
- [ ] 845. Snapshot content-search fixtures with match counts.
- [ ] 846. Verify no content-search test escapes the sandbox root.
- [ ] 847. Verify no content-search test uses a live service.
- [ ] 848. Add a no-mock audit for content-search code.
- [ ] 849. Add a secret scan for content-search fixtures.
- [ ] 850. Document content-search limits and residual risks.

## O1BX — Todo wave 5 (851–860)

- [ ] 851. Test todo import with duplicate ids rejects atomically.
- [ ] 852. Test todo with 10k items persists and reloads in order.
- [ ] 853. Test todo priority reorder is stable for equal priorities.
- [ ] 854. Test todo state transitions reject unknown states.
- [ ] 855. Snapshot todo edge fixtures with state tables.
- [ ] 856. Verify no todo test shares state across test cases.
- [ ] 857. Verify no todo test uses a live service.
- [ ] 858. Add a no-mock audit for todo edge code.
- [ ] 859. Add a secret scan for todo edge fixtures.
- [ ] 860. Document todo limits and residual risks.

## O1BY — Guards wave 5 (861–870)

- [ ] 861. Test guard with path containing `..` after normalization.
- [ ] 862. Test guard with symlink chains longer than the follow limit.
- [ ] 863. Test guard with device nodes on macOS and Linux.
- [ ] 864. Test guard with case-variant secret filenames.
- [ ] 865. Snapshot guard edge fixtures with verdicts.
- [ ] 866. Verify no guard test depends on machine-specific devices.
- [ ] 867. Verify no guard test uses a live service.
- [ ] 868. Add a no-mock audit for guard edge code.
- [ ] 869. Add a secret scan for guard edge fixtures.
- [ ] 870. Document guard limits and residual risks.

## O1BZ — Wave-5 rollup A (871–880)

- [ ] 871. Add an O1BN–O1BY evidence rollup.
- [ ] 872. Reconcile O1BN–O1BY with the O1A–O1BM rollups.
- [ ] 873. List every deferred executable check with its owner.
- [ ] 874. Add a no-mock audit for wave-5 code.
- [ ] 875. Add a secret scan for wave-5 fixtures.
- [ ] 876. Verify no wave-5 file imports registry or MCP code.
- [ ] 877. Verify no wave-5 test uses a live service.
- [ ] 878. Add a changelog entry for wave-5 edges.
- [ ] 879. Add a static review matrix for tasks 751–880.
- [ ] 880. Publish the wave-5 rollup for local tools.

## O1DA — Terminal signals wave 6 (881–890)

- [ ] 881. Test SIGTERM to the child reports a typed signal exit.
- [ ] 882. Test child ignoring SIGTERM still dies on timeout kill.
- [ ] 883. Test signal exit preserves partial output with truncation flags.
- [ ] 884. Test rapid spawn-kill cycles leave no zombies.
- [ ] 885. Snapshot signal edge fixtures with exit shapes.
- [ ] 886. Verify no signal test targets non-child processes.
- [ ] 887. Verify no signal test uses a live service.
- [ ] 888. Add a no-mock audit for signal edge code.
- [ ] 889. Add a secret scan for signal edge fixtures.
- [ ] 890. Document signal limits and residual risks.

## O1DB — Terminal stdin wave 6 (891–900)

- [ ] 891. Test explicit stdin bytes reach the child unchanged.
- [ ] 892. Test closed stdin is observed as EOF by the child.
- [ ] 893. Test large stdin streams without deadlock.
- [ ] 894. Test stdin with invalid-UTF8 bytes passes through.
- [ ] 895. Snapshot stdin edge fixtures with byte counts.
- [ ] 896. Verify no stdin test blocks the harness indefinitely.
- [ ] 897. Verify no stdin test uses a live service.
- [ ] 898. Add a no-mock audit for stdin edge code.
- [ ] 899. Add a secret scan for stdin edge fixtures.
- [ ] 900. Document stdin limits and residual risks.

## O1DC — Terminal exit codes wave 6 (901–910)

- [ ] 901. Test exit code 127 maps to a typed spawn-failure.
- [ ] 902. Test negative exit codes map to typed signal exits.
- [ ] 903. Test exit code with output at cap still reports counts.
- [ ] 904. Test success exit with stderr output is still success.
- [ ] 905. Snapshot exit-code fixtures with mappings.
- [ ] 906. Verify no exit test depends on platform shell codes.
- [ ] 907. Verify no exit test uses a live service.
- [ ] 908. Add a no-mock audit for exit-code edge code.
- [ ] 909. Add a secret scan for exit-code fixtures.
- [ ] 910. Document exit-code limits and residual risks.

## O1DD — Read encoding wave 6 (911–920)

- [ ] 911. Test read of BOM-prefixed UTF-8 strips the BOM with a note.
- [ ] 912. Test read of UTF-16LE reports binary with encoding reason.
- [ ] 913. Test read of lone-surrogate bytes reports binary safely.
- [ ] 914. Test read of empty file returns empty with zero counts.
- [ ] 915. Snapshot encoding fixtures with verdicts.
- [ ] 916. Verify no encoding test reads outside temp dirs.
- [ ] 917. Verify no encoding test uses a live service.
- [ ] 918. Add a no-mock audit for encoding edge code.
- [ ] 919. Add a secret scan for encoding fixtures.
- [ ] 920. Document encoding limits and residual risks.

## O1DE — Read ranges wave 6 (921–930)

- [ ] 921. Test read with start line past EOF returns typed empty.
- [ ] 922. Test read with negative line numbers rejects typed.
- [ ] 923. Test read with huge ranges caps with truncation flags.
- [ ] 924. Test read ranges are 1-based and documented in errors.
- [ ] 925. Snapshot range fixtures with returned slices.
- [ ] 926. Verify no range test reads outside temp dirs.
- [ ] 927. Verify no range test uses a live service.
- [ ] 928. Add a no-mock audit for range edge code.
- [ ] 929. Add a secret scan for range fixtures.
- [ ] 930. Document range limits and residual risks.

## O1DF — Write journal wave 6 (931–940)

- [ ] 931. Test journal replay after kill -9 restores the file.
- [ ] 932. Test journal with checksum mismatch refuses replay typed.
- [ ] 933. Test journal truncation keeps the newest N entries.
- [ ] 934. Test journal on read-only dir returns a typed error.
- [ ] 935. Snapshot journal fixtures with entry sequences.
- [ ] 936. Verify no journal test escapes the sandbox root.
- [ ] 937. Verify no journal test uses a live service.
- [ ] 938. Add a no-mock audit for journal edge code.
- [ ] 939. Add a secret scan for journal fixtures.
- [ ] 940. Document journal limits and residual risks.

## O1DG — Edit multiline wave 6 (941–950)

- [ ] 941. Test edit replacing a 1000-line block exactly once.
- [ ] 942. Test edit with match appearing twice rejects as ambiguous.
- [ ] 943. Test edit with trailing-whitespace differences rejects typed.
- [ ] 944. Test edit normalizing no line endings implicitly.
- [ ] 945. Snapshot multiline fixtures with diffs.
- [ ] 946. Verify no multiline test touches files outside temp dirs.
- [ ] 947. Verify no multiline test uses a live service.
- [ ] 948. Add a no-mock audit for multiline edge code.
- [ ] 949. Add a secret scan for multiline fixtures.
- [ ] 950. Document multiline limits and residual risks.

## O1DH — Search filters wave 6 (951–960)

- [ ] 951. Test include globs with brace expansion match correctly.
- [ ] 952. Test exclude globs override includes deterministically.
- [ ] 953. Test empty filter sets match everything with a note.
- [ ] 954. Test invalid glob syntax returns a typed error.
- [ ] 955. Snapshot filter fixtures with match sets.
- [ ] 956. Verify no filter test escapes the sandbox root.
- [ ] 957. Verify no filter test uses a live service.
- [ ] 958. Add a no-mock audit for filter edge code.
- [ ] 959. Add a secret scan for filter fixtures.
- [ ] 960. Document filter limits and residual risks.

## O1DI — Search caps wave 6 (961–970)

- [ ] 961. Test per-file match cap truncates with exact overflow counts.
- [ ] 962. Test total-result cap stops the walk promptly.
- [ ] 963. Test cap of zero rejects with a typed error.
- [ ] 964. Test uncapped search on a deep tree still terminates.
- [ ] 965. Snapshot cap fixtures with truncation flags.
- [ ] 966. Verify no cap test creates unbounded fixtures.
- [ ] 967. Verify no cap test uses a live service.
- [ ] 968. Add a no-mock audit for cap edge code.
- [ ] 969. Add a secret scan for cap fixtures.
- [ ] 970. Document cap limits and residual risks.

## O1DJ — Todo persistence wave 6 (971–980)

- [ ] 971. Test todo survives process restart from the same store.
- [ ] 972. Test todo with corrupted store file returns typed error.
- [ ] 973. Test concurrent session stores stay isolated.
- [ ] 974. Test todo export/import round-trips byte-identically.
- [ ] 975. Snapshot persistence fixtures with store bytes.
- [ ] 976. Verify no persistence test shares temp stores.
- [ ] 977. Verify no persistence test uses a live service.
- [ ] 978. Add a no-mock audit for persistence code.
- [ ] 979. Add a secret scan for persistence fixtures.
- [ ] 980. Document persistence limits and residual risks.

## O1DK — Guard symlinks wave 6 (981–990)

- [ ] 981. Test symlink to parent dir is denied before traversal.
- [ ] 982. Test symlink to sibling sandbox file resolves allowed.
- [ ] 983. Test dangling symlink returns a typed error.
- [ ] 984. Test symlink swap between check and use is re-checked.
- [ ] 985. Snapshot symlink fixtures with verdicts.
- [ ] 986. Verify no symlink test touches real system paths.
- [ ] 987. Verify no symlink test uses a live service.
- [ ] 988. Add a no-mock audit for symlink guard code.
- [ ] 989. Add a secret scan for symlink fixtures.
- [ ] 990. Document symlink limits and residual risks.

## O1DL — Guard devices wave 6 (991–1000)

- [ ] 991. Test /dev/null read is denied or capped by policy.
- [ ] 992. Test /dev/zero read never hangs the harness.
- [ ] 993. Test fifo open without writer times out typed.
- [ ] 994. Test socket files are denied with a typed verdict.
- [ ] 995. Snapshot device fixtures with verdicts.
- [ ] 996. Verify no device test hangs longer than its bound.
- [ ] 997. Verify no device test uses a live service.
- [ ] 998. Add a no-mock audit for device guard code.
- [ ] 999. Add a secret scan for device fixtures.
- [ ] 1000. Document device limits and residual risks.

## O1DM — Guard secrets wave 6 (1001–1010)

- [ ] 1001. Test .env file variants (.env.local, .envrc) are denied.
- [ ] 1002. Test key files (id_rsa, id_ed25519) are denied.
- [ ] 1003. Test cloud credential files are denied.
- [ ] 1004. Test secret match is case-insensitive on all platforms.
- [ ] 1005. Snapshot secret fixtures with verdicts.
- [ ] 1006. Verify no secret test writes real credential shapes.
- [ ] 1007. Verify no secret test uses a live service.
- [ ] 1008. Add a no-mock audit for secret guard code.
- [ ] 1009. Add a secret scan for secret guard fixtures.
- [ ] 1010. Document secret-guard limits and residual risks.

## O1DN — Approval metadata wave 6 (1011–1020)

- [ ] 1011. Test destructive tool calls carry approval metadata.
- [ ] 1012. Test approval timeout defaults to deny with a record.
- [ ] 1013. Test approval denial blocks the call without side effects.
- [ ] 1014. Test approval audit log redacts secret paths.
- [ ] 1015. Snapshot approval fixtures with decisions.
- [ ] 1016. Verify no approval test auto-allows.
- [ ] 1017. Verify no approval test uses a live service.
- [ ] 1018. Add a no-mock audit for approval metadata code.
- [ ] 1019. Add a secret scan for approval fixtures.
- [ ] 1020. Document approval limits and residual risks.

## O1DO — Error taxonomy wave 6 (1021–1030)

- [ ] 1021. Snapshot every local-tool error variant with triggers.
- [ ] 1022. Test error messages never include secret values.
- [ ] 1023. Test error codes are stable across runs.
- [ ] 1024. Test unknown errors map to a typed fallback.
- [ ] 1025. Snapshot error-taxonomy fixtures.
- [ ] 1026. Verify no taxonomy test asserts on absolute paths.
- [ ] 1027. Verify no taxonomy test uses a live service.
- [ ] 1028. Add a no-mock audit for error taxonomy code.
- [ ] 1029. Add a secret scan for error fixtures.
- [ ] 1030. Document error-taxonomy limits.

## O1DP — Unicode paths wave 6 (1031–1040)

- [ ] 1031. Test NFC vs NFD filenames resolve per platform policy.
- [ ] 1032. Test emoji filenames round-trip through all tools.
- [ ] 1033. Test RTL filenames display without corruption.
- [ ] 1034. Test overlong names reject with a typed error.
- [ ] 1035. Snapshot unicode fixtures with byte forms.
- [ ] 1036. Verify no unicode test assumes one normalization.
- [ ] 1037. Verify no unicode test uses a live service.
- [ ] 1038. Add a no-mock audit for unicode path code.
- [ ] 1039. Add a secret scan for unicode fixtures.
- [ ] 1040. Document unicode limits and residual risks.

## O1DQ — Perf bounds wave 6 (1041–1050)

- [ ] 1041. Test 100k-file tree search completes within budget.
- [ ] 1042. Test 100MB file read caps without loading all bytes.
- [ ] 1043. Test todo with 50k items stays responsive.
- [ ] 1044. Test guard checks add bounded overhead per call.
- [ ] 1045. Snapshot perf fixtures with machine and date.
- [ ] 1046. Verify no perf test asserts wall-clock on shared CI.
- [ ] 1047. Verify no perf test uses a live service.
- [ ] 1048. Add a no-mock audit for perf bound code.
- [ ] 1049. Add a secret scan for perf fixtures.
- [ ] 1050. Document perf limits and residual risks.

## O1DR — Terminal matrix wave 6 (1051–1060)

- [ ] 1051. Snapshot the terminal capability matrix with fixtures.
- [ ] 1052. Test classify covers sh, bash, dash, python3, git, ssh.
- [ ] 1053. Test unknown binaries classify conservatively.
- [ ] 1054. Test matrix changes fail the snapshot loudly.
- [ ] 1055. Snapshot matrix fixtures with versions.
- [ ] 1056. Verify no matrix test shells out.
- [ ] 1057. Verify no matrix test uses a live service.
- [ ] 1058. Add a no-mock audit for matrix code.
- [ ] 1059. Add a secret scan for matrix fixtures.
- [ ] 1060. Document matrix limits and residual risks.

## O1DS — Read-ahead wave 6 (1061–1070)

- [ ] 1061. Test cache hit returns identical bytes.
- [ ] 1062. Test cache invalidates on mtime change.
- [ ] 1063. Test cache evicts oldest under memory cap.
- [ ] 1064. Test cache bypass flag always reads fresh.
- [ ] 1065. Snapshot cache fixtures with hit flags.
- [ ] 1066. Verify no cache test leaks temp files.
- [ ] 1067. Verify no cache test uses a live service.
- [ ] 1068. Add a no-mock audit for cache code.
- [ ] 1069. Add a secret scan for cache fixtures.
- [ ] 1070. Document cache limits and residual risks.

## O1DT — Search scores wave 6 (1071–1080)

- [ ] 1071. Test result ranking is deterministic for ties.
- [ ] 1072. Test exact-name matches rank above fuzzy matches.
- [ ] 1073. Test ranking ignores unreadable files gracefully.
- [ ] 1074. Test ranking with caps reports truncation.
- [ ] 1075. Snapshot ranking fixtures with orders.
- [ ] 1076. Verify no ranking test depends on filesystem order.
- [ ] 1077. Verify no ranking test uses a live service.
- [ ] 1078. Add a no-mock audit for ranking code.
- [ ] 1079. Add a secret scan for ranking fixtures.
- [ ] 1080. Document ranking limits and residual risks.

## O1DU — Todo states wave 6 (1081–1090)

- [ ] 1081. Test all state transitions accept or reject typed.
- [ ] 1082. Test terminal states reject further transitions.
- [ ] 1083. Test state table renders all states.
- [ ] 1084. Test bulk state changes are atomic.
- [ ] 1085. Snapshot state fixtures with tables.
- [ ] 1086. Verify no state test shares stores.
- [ ] 1087. Verify no state test uses a live service.
- [ ] 1088. Add a no-mock audit for state code.
- [ ] 1089. Add a secret scan for state fixtures.
- [ ] 1090. Document state limits and residual risks.

## O1DV — Guard composition wave 6 (1091–1100)

- [ ] 1091. Test nested guard chains deny on first failure.
- [ ] 1092. Test guard order is deterministic and documented.
- [ ] 1093. Test composed denial messages name the failing guard.
- [ ] 1094. Test allow paths compose without re-check gaps.
- [ ] 1095. Snapshot composition fixtures with verdict chains.
- [ ] 1096. Verify no composition test uses real system paths.
- [ ] 1097. Verify no composition test uses a live service.
- [ ] 1098. Add a no-mock audit for composition code.
- [ ] 1099. Add a secret scan for composition fixtures.
- [ ] 1100. Document composition limits and residual risks.

## O1DW — Wave-6 rollup A (1101–1110)

- [ ] 1101. Add an O1DA–O1DV evidence rollup.
- [ ] 1102. Reconcile O1DA–O1DV with earlier wave rollups.
- [ ] 1103. List every deferred executable check with its owner.
- [ ] 1104. Add a no-mock audit for wave-6A code.
- [ ] 1105. Add a secret scan for wave-6A fixtures.
- [ ] 1106. Verify no wave-6A file imports registry or MCP code.
- [ ] 1107. Verify no wave-6A test uses a live service.
- [ ] 1108. Add a changelog entry for wave-6A edges.
- [ ] 1109. Add a static review matrix for tasks 881–1110.
- [ ] 1110. Publish the wave-6A rollup for local tools.

## O1DX — Terminal cgroups wave 6 (1111–1120)

- [ ] 1111. Test memory cap kills runaway children typed.
- [ ] 1112. Test CPU cap throttles without deadlock.
- [ ] 1113. Test caps compose with timeouts correctly.
- [ ] 1114. Test uncapped spawn warns once in debug output.
- [ ] 1115. Snapshot cgroup fixtures with limit shapes.
- [ ] 1116. Verify no cgroup test alters system settings.
- [ ] 1117. Verify no cgroup test uses a live service.
- [ ] 1118. Add a no-mock audit for cgroup code.
- [ ] 1119. Add a secret scan for cgroup fixtures.
- [ ] 1120. Document cgroup limits and residual risks.

## O1DY — Read locks wave 6 (1121–1130)

- [ ] 1121. Test read under shared lock never blocks writers past bound.
- [ ] 1122. Test read of locked-exclusive file retries then errors typed.
- [ ] 1123. Test lock release on read error.
- [ ] 1124. Test lock ordering avoids deadlock with writes.
- [ ] 1125. Snapshot lock fixtures with outcomes.
- [ ] 1126. Verify no lock test deadlocks past its timeout.
- [ ] 1127. Verify no lock test uses a live service.
- [ ] 1128. Add a no-mock audit for lock code.
- [ ] 1129. Add a secret scan for lock fixtures.
- [ ] 1130. Document lock limits and residual risks.

## O1DZ — Wave-6 rollup B (1131–1140)

- [ ] 1131. Add an O1DX–O1DY evidence rollup.
- [ ] 1132. Reconcile O1DX–O1DY with the wave-6A rollup.
- [ ] 1133. List every deferred executable check with its owner.
- [ ] 1134. Add a no-mock audit for wave-6B code.
- [ ] 1135. Add a secret scan for wave-6B fixtures.
- [ ] 1136. Verify no wave-6B file imports registry or MCP code.
- [ ] 1137. Verify no wave-6B test uses a live service.
- [ ] 1138. Add a changelog entry for wave-6B edges.
- [ ] 1139. Add a static review matrix for tasks 1111–1140.
- [ ] 1140. Publish the wave-6B rollup for local tools.

## O1EA — Terminal argv wave 7 (1141–1150)

- [ ] 1141. Test argv with NUL bytes rejects typed before spawn.
- [ ] 1142. Test argv with 1MB single argument passes or caps typed.
- [ ] 1143. Test argv with lone dashes passes literally.
- [ ] 1144. Test argv count above platform max rejects typed.
- [ ] 1145. Snapshot argv wave-7 fixtures with sizes.
- [ ] 1146. Verify no argv test shells out.
- [ ] 1147. Verify no argv test uses a live service.
- [ ] 1148. Add a no-mock audit for argv wave-7 code.
- [ ] 1149. Add a secret scan for argv wave-7 fixtures.
- [ ] 1150. Document argv wave-7 limits.

## O1EB — Terminal cwd wave 7 (1151–1160)

- [ ] 1151. Test cwd as symlink to sandbox dir resolves inside.
- [ ] 1152. Test cwd with unicode segments resolves canonically.
- [ ] 1153. Test cwd permission-denied returns typed error.
- [ ] 1154. Test nested extra roots merge with cwd correctly.
- [ ] 1155. Snapshot cwd wave-7 fixtures.
- [ ] 1156. Verify no cwd test changes process state.
- [ ] 1157. Verify no cwd test uses a live service.
- [ ] 1158. Add a no-mock audit for cwd wave-7 code.
- [ ] 1159. Add a secret scan for cwd wave-7 fixtures.
- [ ] 1160. Document cwd wave-7 limits.

## O1EC — Terminal env wave 7 (1161–1170)

- [ ] 1161. Test empty env value passes explicitly.
- [ ] 1162. Test env with `=` in value passes whole.
- [ ] 1163. Test PATH override confined to approved backends.
- [ ] 1164. Test HOME override does not leak real home.
- [ ] 1165. Snapshot env wave-7 fixtures redacted.
- [ ] 1166. Verify no env test inherits secrets.
- [ ] 1167. Verify no env test uses a live service.
- [ ] 1168. Add a no-mock audit for env wave-7 code.
- [ ] 1169. Add a secret scan for env wave-7 fixtures.
- [ ] 1170. Document env wave-7 limits.

## O1ED — Terminal timeout wave 7 (1171–1180)

- [ ] 1171. Test sub-second timeouts fire accurately.
- [ ] 1172. Test timeout with streaming output preserves partial frames.
- [ ] 1173. Test disabled timeout requires explicit opt-in flag.
- [ ] 1174. Test timeout error names the elapsed budget.
- [ ] 1175. Snapshot timeout wave-7 fixtures.
- [ ] 1176. Verify no timeout test exceeds its bound.
- [ ] 1177. Verify no timeout test uses a live service.
- [ ] 1178. Add a no-mock audit for timeout wave-7 code.
- [ ] 1179. Add a secret scan for timeout wave-7 fixtures.
- [ ] 1180. Document timeout wave-7 limits.

## O1EE — Terminal output wave 7 (1181–1190)

- [ ] 1181. Test binary output is flagged with encoding reason.
- [ ] 1182. Test mixed text/binary streams split verdicts per stream.
- [ ] 1183. Test output hash recorded for truncated streams.
- [ ] 1184. Test zero-byte output reports zero counts.
- [ ] 1185. Snapshot output wave-7 fixtures.
- [ ] 1186. Verify no output test writes outside temp dirs.
- [ ] 1187. Verify no output test uses a live service.
- [ ] 1188. Add a no-mock audit for output wave-7 code.
- [ ] 1189. Add a secret scan for output wave-7 fixtures.
- [ ] 1190. Document output wave-7 limits.

## O1EF — Read wave 7 (1191–1200)

- [ ] 1191. Test read with offset beyond 4GB file caps typed.
- [ ] 1192. Test read of proc-style size-zero files uses safe summary.
- [ ] 1193. Test read retries on transient IO errors bounded.
- [ ] 1194. Test read concurrency from 16 threads stays consistent.
- [ ] 1195. Snapshot read wave-7 fixtures.
- [ ] 1196. Verify no read test escapes sandbox.
- [ ] 1197. Verify no read test uses a live service.
- [ ] 1198. Add a no-mock audit for read wave-7 code.
- [ ] 1199. Add a secret scan for read wave-7 fixtures.
- [ ] 1200. Document read wave-7 limits.

## O1EG — Write wave 7 (1201–1210)

- [ ] 1201. Test write with fsync failure surfaces typed error.
- [ ] 1202. Test write to symlink-to-file follows sandbox policy.
- [ ] 1203. Test write backpressure on slow disks bounds memory.
- [ ] 1204. Test write of identical content still replaces atomically.
- [ ] 1205. Snapshot write wave-7 fixtures.
- [ ] 1206. Verify no write test escapes sandbox.
- [ ] 1207. Verify no write test uses a live service.
- [ ] 1208. Add a no-mock audit for write wave-7 code.
- [ ] 1209. Add a secret scan for write wave-7 fixtures.
- [ ] 1210. Document write wave-7 limits.

## O1EH — Edit wave 7 (1211–1220)

- [ ] 1211. Test edit with regex metacharacters in file, literal match.
- [ ] 1212. Test edit anchored at file start and end.
- [ ] 1213. Test edit case-sensitive by default with a note.
- [ ] 1214. Test edit on 100MB file completes within budget.
- [ ] 1215. Snapshot edit wave-7 fixtures.
- [ ] 1216. Verify no edit test touches outside temp dirs.
- [ ] 1217. Verify no edit test uses a live service.
- [ ] 1218. Add a no-mock audit for edit wave-7 code.
- [ ] 1219. Add a secret scan for edit wave-7 fixtures.
- [ ] 1220. Document edit wave-7 limits.

## O1EI — Search names wave 7 (1221–1230)

- [ ] 1221. Test name search depth limit stops descent typed.
- [ ] 1222. Test name search with symlink loops terminates.
- [ ] 1223. Test name search ignore files respected.
- [ ] 1224. Test name search returns stable order across runs.
- [ ] 1225. Snapshot name wave-7 fixtures.
- [ ] 1226. Verify no name test escapes sandbox.
- [ ] 1227. Verify no name test uses a live service.
- [ ] 1228. Add a no-mock audit for name wave-7 code.
- [ ] 1229. Add a secret scan for name wave-7 fixtures.
- [ ] 1230. Document name wave-7 limits.

## O1EJ — Search contents wave 7 (1231–1240)

- [ ] 1231. Test content search with overlapping matches counts both.
- [ ] 1232. Test content search with lookahead patterns literal-only.
- [ ] 1233. Test content search skips device files fast.
- [ ] 1234. Test content search with max-columns truncates lines typed.
- [ ] 1235. Snapshot content wave-7 fixtures.
- [ ] 1236. Verify no content test escapes sandbox.
- [ ] 1237. Verify no content test uses a live service.
- [ ] 1238. Add a no-mock audit for content wave-7 code.
- [ ] 1239. Add a secret scan for content wave-7 fixtures.
- [ ] 1240. Document content wave-7 limits.

## O1EK — Todo wave 7 (1241–1250)

- [ ] 1241. Test todo search by substring across titles.
- [ ] 1242. Test todo filter by state lists exactly.
- [ ] 1243. Test todo delete removes without reordering others.
- [ ] 1244. Test todo ids stay stable across edits.
- [ ] 1245. Snapshot todo wave-7 fixtures.
- [ ] 1246. Verify no todo test shares state.
- [ ] 1247. Verify no todo test uses a live service.
- [ ] 1248. Add a no-mock audit for todo wave-7 code.
- [ ] 1249. Add a secret scan for todo wave-7 fixtures.
- [ ] 1250. Document todo wave-7 limits.

## O1EL — Guards wave 7 (1251–1260)

- [ ] 1251. Test guard with Windows-style separators on unix policy.
- [ ] 1252. Test guard with double-encoded traversal denied.
- [ ] 1253. Test guard with null-byte path rejects typed.
- [ ] 1254. Test guard audit log redacts secret segments.
- [ ] 1255. Snapshot guard wave-7 fixtures.
- [ ] 1256. Verify no guard test uses real system paths.
- [ ] 1257. Verify no guard test uses a live service.
- [ ] 1258. Add a no-mock audit for guard wave-7 code.
- [ ] 1259. Add a secret scan for guard wave-7 fixtures.
- [ ] 1260. Document guard wave-7 limits.

## O1EM — Wave-7 rollup A (1261–1270)

- [ ] 1261. Add an O1EA–O1EL evidence rollup.
- [ ] 1262. Reconcile O1EA–O1EL with earlier wave rollups.
- [ ] 1263. List every deferred executable check with its owner.
- [ ] 1264. Add a no-mock audit for wave-7A code.
- [ ] 1265. Add a secret scan for wave-7A fixtures.
- [ ] 1266. Verify no wave-7A file imports registry or MCP code.
- [ ] 1267. Verify no wave-7A test uses a live service.
- [ ] 1268. Add a changelog entry for wave-7A edges.
- [ ] 1269. Add a static review matrix for tasks 1141–1270.
- [ ] 1270. Publish the wave-7A rollup for local tools.

## O1EN — Terminal pty wave 7 (1271–1280)

- [ ] 1271. Test non-TTY stdout never emits control codes.
- [ ] 1272. Test piped stderr stays plain text.
- [ ] 1273. Test exit code propagation through pipes.
- [ ] 1274. Test terminal width does not affect output bytes.
- [ ] 1275. Snapshot pty wave-7 fixtures.
- [ ] 1276. Verify no pty test allocates a real terminal.
- [ ] 1277. Verify no pty test uses a live service.
- [ ] 1278. Add a no-mock audit for pty wave-7 code.
- [ ] 1279. Add a secret scan for pty wave-7 fixtures.
- [ ] 1280. Document pty wave-7 limits.

## O1EO — Read cache wave 7 (1281–1290)

- [ ] 1281. Test cache respects per-file size caps.
- [ ] 1282. Test cache with 10k entries evicts correctly.
- [ ] 1283. Test cache stats report hits and misses.
- [ ] 1284. Test cache disable flag reads through always.
- [ ] 1285. Snapshot cache wave-7 fixtures.
- [ ] 1286. Verify no cache test leaks temp files.
- [ ] 1287. Verify no cache test uses a live service.
- [ ] 1288. Add a no-mock audit for cache wave-7 code.
- [ ] 1289. Add a secret scan for cache wave-7 fixtures.
- [ ] 1290. Document cache wave-7 limits.

## O1EP — Edit preview wave 7 (1291–1300)

- [ ] 1291. Test dry-run reports match counts without writing.
- [ ] 1292. Test dry-run with no match reports zero.
- [ ] 1293. Test dry-run output redacts secret paths.
- [ ] 1294. Test dry-run with ambiguous match lists candidates.
- [ ] 1295. Snapshot preview fixtures.
- [ ] 1296. Verify no preview test writes files.
- [ ] 1297. Verify no preview test uses a live service.
- [ ] 1298. Add a no-mock audit for preview code.
- [ ] 1299. Add a secret scan for preview fixtures.
- [ ] 1300. Document preview limits.

## O1EQ — Search ignore wave 7 (1301–1310)

- [ ] 1301. Test .gitignore rules respected by default.
- [ ] 1302. Test explicit opt-in searches ignored files.
- [ ] 1303. Test nested ignore files compose correctly.
- [ ] 1304. Test binary detection independent of ignore rules.
- [ ] 1305. Snapshot ignore fixtures.
- [ ] 1306. Verify no ignore test escapes sandbox.
- [ ] 1307. Verify no ignore test uses a live service.
- [ ] 1308. Add a no-mock audit for ignore code.
- [ ] 1309. Add a secret scan for ignore fixtures.
- [ ] 1310. Document ignore limits.

## O1ER — Todo import wave 7 (1311–1320)

- [ ] 1311. Test import rejects malformed JSON typed.
- [ ] 1312. Test import with unknown fields ignores or rejects documented.
- [ ] 1313. Test import preserves creation order.
- [ ] 1314. Test import-then-export round-trips.
- [ ] 1315. Snapshot import fixtures.
- [ ] 1316. Verify no import test shares state.
- [ ] 1317. Verify no import test uses a live service.
- [ ] 1318. Add a no-mock audit for import code.
- [ ] 1319. Add a secret scan for import fixtures.
- [ ] 1320. Document import limits.

## O1ES — Guard precedence wave 7 (1321–1330)

- [ ] 1321. Test device beats allowlist with a fixture row.
- [ ] 1322. Test traversal beats existence checks.
- [ ] 1323. Test secret beats readability checks.
- [ ] 1324. Test full precedence chain in one table.
- [ ] 1325. Snapshot precedence fixtures.
- [ ] 1326. Verify no precedence test uses real paths.
- [ ] 1327. Verify no precedence test uses a live service.
- [ ] 1328. Add a no-mock audit for precedence code.
- [ ] 1329. Add a secret scan for precedence fixtures.
- [ ] 1330. Document precedence limits.

## O1ET — Wave-7 rollup B (1331–1340)

- [ ] 1331. Add an O1EN–O1ES evidence rollup.
- [ ] 1332. Reconcile O1EN–O1ES with the wave-7A rollup.
- [ ] 1333. List every deferred executable check with its owner.
- [ ] 1334. Add a no-mock audit for wave-7B code.
- [ ] 1335. Add a secret scan for wave-7B fixtures.
- [ ] 1336. Verify no wave-7B file imports registry or MCP code.
- [ ] 1337. Verify no wave-7B test uses a live service.
- [ ] 1338. Add a changelog entry for wave-7B edges.
- [ ] 1339. Add a static review matrix for tasks 1271–1340.
- [ ] 1340. Publish the wave-7B rollup for local tools.

## O1EU — Terminal locales wave 8 (1341–1350)

- [ ] 1341. Test non-UTF8 locale output handled losslessly.
- [ ] 1342. Test LC_ALL override confined to child.
- [ ] 1343. Test locale errors surface typed.
- [ ] 1344. Test wide-char output counted in bytes.
- [ ] 1345. Snapshot locale fixtures.
- [ ] 1346. Verify no locale test mutates process env.
- [ ] 1347. Verify no locale test uses a live service.
- [ ] 1348. Add a no-mock audit for locale code.
- [ ] 1349. Add a secret scan for locale fixtures.
- [ ] 1350. Document locale limits.

## O1EV — Read streams wave 8 (1351–1360)

- [ ] 1351. Test streaming read yields chunks in order.
- [ ] 1352. Test stream cancellation stops promptly.
- [ ] 1353. Test stream errors mid-way report typed.
- [ ] 1354. Test empty stream completes immediately.
- [ ] 1355. Snapshot stream fixtures.
- [ ] 1356. Verify no stream test escapes sandbox.
- [ ] 1357. Verify no stream test uses a live service.
- [ ] 1358. Add a no-mock audit for stream code.
- [ ] 1359. Add a secret scan for stream fixtures.
- [ ] 1360. Document stream limits.

## O1EW — Write modes wave 8 (1361–1370)

- [ ] 1361. Test write preserves executable bits per policy.
- [ ] 1362. Test write to new file applies umask policy.
- [ ] 1363. Test mode change without content is a no-op.
- [ ] 1364. Test mode errors surface typed.
- [ ] 1365. Snapshot mode fixtures.
- [ ] 1366. Verify no mode test escapes sandbox.
- [ ] 1367. Verify no mode test uses a live service.
- [ ] 1368. Add a no-mock audit for mode code.
- [ ] 1369. Add a secret scan for mode fixtures.
- [ ] 1370. Document mode limits.

## O1EX — Edit anchors wave 8 (1371–1380)

- [ ] 1371. Test edit with start-anchor matches only at offset zero.
- [ ] 1372. Test edit with end-anchor matches only at EOF.
- [ ] 1373. Test anchors compose with literal matching.
- [ ] 1374. Test anchor mismatch rejects with candidates.
- [ ] 1375. Snapshot anchor fixtures.
- [ ] 1376. Verify no anchor test writes outside temp.
- [ ] 1377. Verify no anchor test uses a live service.
- [ ] 1378. Add a no-mock audit for anchor code.
- [ ] 1379. Add a secret scan for anchor fixtures.
- [ ] 1380. Document anchor limits.

## O1EY — Search ranking wave 8 (1381–1390)

- [ ] 1381. Test recency tiebreak is deterministic with frozen clock.
- [ ] 1382. Test path-depth tiebreak documented.
- [ ] 1383. Test ranking stable under concurrent writes.
- [ ] 1384. Test ranking with all-unreadable tree returns typed empty.
- [ ] 1385. Snapshot ranking wave-8 fixtures.
- [ ] 1386. Verify no ranking test depends on wall clock.
- [ ] 1387. Verify no ranking test uses a live service.
- [ ] 1388. Add a no-mock audit for ranking wave-8 code.
- [ ] 1389. Add a secret scan for ranking wave-8 fixtures.
- [ ] 1390. Document ranking wave-8 limits.

## O1EZ — Wave-8 rollup A (1391–1400)

- [ ] 1391. Add an O1EU–O1EY evidence rollup.
- [ ] 1392. Reconcile O1EU–O1EY with earlier wave rollups.
- [ ] 1393. List every deferred executable check with its owner.
- [ ] 1394. Add a no-mock audit for wave-8A code.
- [ ] 1395. Add a secret scan for wave-8A fixtures.
- [ ] 1396. Verify no wave-8A file imports registry or MCP code.
- [ ] 1397. Verify no wave-8A test uses a live service.
- [ ] 1398. Add a changelog entry for wave-8A edges.
- [ ] 1399. Add a static review matrix for tasks 1341–1400.
- [ ] 1400. Publish the wave-8A rollup for local tools.

## O1FA — Terminal affinity wave 8 (1401–1410)

- [ ] 1401. Test CPU affinity hints do not break spawn.
- [ ] 1402. Test nice-level hints confined to child.
- [ ] 1403. Test affinity errors degrade typed without failing spawn.
- [ ] 1404. Test default spawn carries no affinity hints.
- [ ] 1405. Snapshot affinity fixtures.
- [ ] 1406. Verify no affinity test alters system settings.
- [ ] 1407. Verify no affinity test uses a live service.
- [ ] 1408. Add a no-mock audit for affinity code.
- [ ] 1409. Add a secret scan for affinity fixtures.
- [ ] 1410. Document affinity limits.

## O1FB — Read sparse wave 8 (1411–1420)

- [ ] 1411. Test sparse files read logical bytes correctly.
- [ ] 1412. Test hole extents reported without reading zeros.
- [ ] 1413. Test sparse + cap interaction truncates typed.
- [ ] 1414. Test non-sparse files unaffected by sparse path.
- [ ] 1415. Snapshot sparse fixtures.
- [ ] 1416. Verify no sparse test escapes sandbox.
- [ ] 1417. Verify no sparse test uses a live service.
- [ ] 1418. Add a no-mock audit for sparse code.
- [ ] 1419. Add a secret scan for sparse fixtures.
- [ ] 1420. Document sparse limits.

## O1FC — Write sparse wave 8 (1421–1430)

- [ ] 1421. Test write preserves sparseness where supported.
- [ ] 1422. Test punch-hole operations degrade typed if unsupported.
- [ ] 1423. Test sparse round-trip byte-identical.
- [ ] 1424. Test sparse errors surface typed.
- [ ] 1425. Snapshot sparse-write fixtures.
- [ ] 1426. Verify no sparse test escapes sandbox.
- [ ] 1427. Verify no sparse test uses a live service.
- [ ] 1428. Add a no-mock audit for sparse-write code.
- [ ] 1429. Add a secret scan for sparse-write fixtures.
- [ ] 1430. Document sparse-write limits.

## O1FD — Edit case wave 8 (1431–1440)

- [ ] 1431. Test case-insensitive match flag documented and gated.
- [ ] 1432. Test case fold is ASCII-only with a note.
- [ ] 1433. Test mixed-case mismatch rejects with candidates.
- [ ] 1434. Test case flag never changes written bytes implicitly.
- [ ] 1435. Snapshot case fixtures.
- [ ] 1436. Verify no case test writes outside temp.
- [ ] 1437. Verify no case test uses a live service.
- [ ] 1438. Add a no-mock audit for case code.
- [ ] 1439. Add a secret scan for case fixtures.
- [ ] 1440. Document case limits.

## O1FE — Search dedup wave 8 (1441–1450)

- [ ] 1441. Test hardlinked files reported once with a note.
- [ ] 1442. Test bind-mounted duplicates deduped by device+inode.
- [ ] 1443. Test dedup toggle documented.
- [ ] 1444. Test dedup with caps keeps counts exact.
- [ ] 1445. Snapshot dedup fixtures.
- [ ] 1446. Verify no dedup test escapes sandbox.
- [ ] 1447. Verify no dedup test uses a live service.
- [ ] 1448. Add a no-mock audit for dedup code.
- [ ] 1449. Add a secret scan for dedup fixtures.
- [ ] 1450. Document dedup limits.

## O1FF — Todo tags wave 8 (1451–1460)

- [ ] 1451. Test tag add/remove/list round-trips.
- [ ] 1452. Test tag filter intersects states correctly.
- [ ] 1453. Test tag names reject path separators typed.
- [ ] 1454. Test untagged filter lists exactly.
- [ ] 1455. Snapshot tag fixtures.
- [ ] 1456. Verify no tag test shares state.
- [ ] 1457. Verify no tag test uses a live service.
- [ ] 1458. Add a no-mock audit for tag code.
- [ ] 1459. Add a secret scan for tag fixtures.
- [ ] 1460. Document tag limits.

## O1FG — Guard audit wave 8 (1461–1470)

- [ ] 1461. Test every denial emits an audit record.
- [ ] 1462. Test audit records redact secret segments.
- [ ] 1463. Test audit log rotation caps size.
- [ ] 1464. Test allow decisions log at debug only.
- [ ] 1465. Snapshot audit fixtures.
- [ ] 1466. Verify no audit test writes real credentials.
- [ ] 1467. Verify no audit test uses a live service.
- [ ] 1468. Add a no-mock audit for guard-audit code.
- [ ] 1469. Add a secret scan for guard-audit fixtures.
- [ ] 1470. Document guard-audit limits.

## O1FH — Wave-8 rollup B (1471–1480)

- [ ] 1471. Add an O1FA–O1FG evidence rollup.
- [ ] 1472. Reconcile O1FA–O1FG with the wave-8A rollup.
- [ ] 1473. List every deferred executable check with its owner.
- [ ] 1474. Add a no-mock audit for wave-8B code.
- [ ] 1475. Add a secret scan for wave-8B fixtures.
- [ ] 1476. Verify no wave-8B file imports registry or MCP code.
- [ ] 1477. Verify no wave-8B test uses a live service.
- [ ] 1478. Add a changelog entry for wave-8B edges.
- [ ] 1479. Add a static review matrix for tasks 1401–1480.
- [ ] 1480. Publish the wave-8B rollup for local tools.

## O1FI — Terminal retries wave 9 (1481–1490)

- [ ] 1481. Test spawn retry on transient fork failure bounded.
- [ ] 1482. Test retry gives up typed after N attempts.
- [ ] 1483. Test no retry on deterministic errors.
- [ ] 1484. Test retry delays do not exceed budget.
- [ ] 1485. Snapshot retry fixtures.
- [ ] 1486. Verify no retry test forks unboundedly.
- [ ] 1487. Verify no retry test uses a live service.
- [ ] 1488. Add a no-mock audit for retry code.
- [ ] 1489. Add a secret scan for retry fixtures.
- [ ] 1490. Document retry limits.

## O1FJ — Read checksums wave 9 (1491–1500)

- [ ] 1491. Test read returns BLAKE2b digest with content.
- [ ] 1492. Test digest stable across cache hits.
- [ ] 1493. Test digest mismatch on concurrent write flagged.
- [ ] 1494. Test digest opt-out flag documented.
- [ ] 1495. Snapshot checksum fixtures.
- [ ] 1496. Verify no checksum test escapes sandbox.
- [ ] 1497. Verify no checksum test uses a live service.
- [ ] 1498. Add a no-mock audit for checksum code.
- [ ] 1499. Add a secret scan for checksum fixtures.
- [ ] 1500. Document checksum limits.

## O1FK — Write backup wave 9 (1501–1510)

- [ ] 1501. Test backup created before overwrite per policy.
- [ ] 1502. Test backup rotation keeps N generations.
- [ ] 1503. Test backup of secret files stays inside sandbox.
- [ ] 1504. Test backup restore round-trips.
- [ ] 1505. Snapshot backup fixtures.
- [ ] 1506. Verify no backup test escapes sandbox.
- [ ] 1507. Verify no backup test uses a live service.
- [ ] 1508. Add a no-mock audit for backup code.
- [ ] 1509. Add a secret scan for backup fixtures.
- [ ] 1510. Document backup limits.

## O1FL — Edit history wave 9 (1511–1520)

- [ ] 1511. Test undo restores pre-edit bytes.
- [ ] 1512. Test redo depth bounded and documented.
- [ ] 1513. Test history cleared on file replace outside tool.
- [ ] 1514. Test history never stores secret values.
- [ ] 1515. Snapshot history fixtures.
- [ ] 1516. Verify no history test writes outside temp.
- [ ] 1517. Verify no history test uses a live service.
- [ ] 1518. Add a no-mock audit for history code.
- [ ] 1519. Add a secret scan for history fixtures.
- [ ] 1520. Document history limits.

## O1FM — Search context wave 9 (1521–1530)

- [ ] 1521. Test before/after context counts exact.
- [ ] 1522. Test context overlapping matches merge correctly.
- [ ] 1523. Test context with binary skip notes skipped files.
- [ ] 1524. Test context at file edges clamps typed.
- [ ] 1525. Snapshot context fixtures.
- [ ] 1526. Verify no context test escapes sandbox.
- [ ] 1527. Verify no context test uses a live service.
- [ ] 1528. Add a no-mock audit for context code.
- [ ] 1529. Add a secret scan for context fixtures.
- [ ] 1530. Document context limits.

## O1FN — Todo due wave 9 (1531–1540)

- [ ] 1531. Test due dates parse RFC3339 only.
- [ ] 1532. Test overdue filter lists exactly.
- [ ] 1533. Test invalid dates reject typed.
- [ ] 1534. Test due display uses frozen clock in tests.
- [ ] 1535. Snapshot due fixtures.
- [ ] 1536. Verify no due test depends on wall clock.
- [ ] 1537. Verify no due test uses a live service.
- [ ] 1538. Add a no-mock audit for due code.
- [ ] 1539. Add a secret scan for due fixtures.
- [ ] 1540. Document due limits.

## O1FO — Guard roots wave 9 (1541–1550)

- [ ] 1541. Test extra roots merge with overlaps resolved.
- [ ] 1542. Test root removal denies immediately.
- [ ] 1543. Test root list snapshot stable across calls.
- [ ] 1544. Test empty roots reject everything typed.
- [ ] 1545. Snapshot roots fixtures.
- [ ] 1546. Verify no roots test uses real paths.
- [ ] 1547. Verify no roots test uses a live service.
- [ ] 1548. Add a no-mock audit for roots code.
- [ ] 1549. Add a secret scan for roots fixtures.
- [ ] 1550. Document roots limits.

## O1FP — Wave-9 rollup A (1551–1560)

- [ ] 1551. Add an O1FI–O1FO evidence rollup.
- [ ] 1552. Reconcile O1FI–O1FO with earlier wave rollups.
- [ ] 1553. List every deferred executable check with its owner.
- [ ] 1554. Add a no-mock audit for wave-9A code.
- [ ] 1555. Add a secret scan for wave-9A fixtures.
- [ ] 1556. Verify no wave-9A file imports registry or MCP code.
- [ ] 1557. Verify no wave-9A test uses a live service.
- [ ] 1558. Add a changelog entry for wave-9A edges.
- [ ] 1559. Add a static review matrix for tasks 1481–1560.
- [ ] 1560. Publish the wave-9A rollup for local tools.

## O1FQ — Terminal detach wave 9 (1561–1570)

- [ ] 1561. Test detached spawn survives parent timeout typed.
- [ ] 1562. Test detached output still capped.
- [ ] 1563. Test detach requires explicit flag.
- [ ] 1564. Test detached errors surface on next poll.
- [ ] 1565. Snapshot detach fixtures.
- [ ] 1566. Verify no detach test orphans processes.
- [ ] 1567. Verify no detach test uses a live service.
- [ ] 1568. Add a no-mock audit for detach code.
- [ ] 1569. Add a secret scan for detach fixtures.
- [ ] 1570. Document detach limits.

## O1FR — Read watch wave 9 (1571–1580)

- [ ] 1571. Test file watch fires on modify.
- [ ] 1572. Test watch coalesces rapid writes.
- [ ] 1573. Test watch cancel stops events.
- [ ] 1574. Test watch on deleted file errors typed.
- [ ] 1575. Snapshot watch fixtures.
- [ ] 1576. Verify no watch test exceeds its bound.
- [ ] 1577. Verify no watch test uses a live service.
- [ ] 1578. Add a no-mock audit for watch code.
- [ ] 1579. Add a secret scan for watch fixtures.
- [ ] 1580. Document watch limits.

## O1FS — Write quota wave 9 (1581–1590)

- [ ] 1581. Test per-call byte quota enforced typed.
- [ ] 1582. Test quota exhaustion reports written counts.
- [ ] 1583. Test quota zero rejects typed.
- [ ] 1584. Test quota with journal composes correctly.
- [ ] 1585. Snapshot quota fixtures.
- [ ] 1586. Verify no quota test escapes sandbox.
- [ ] 1587. Verify no quota test uses a live service.
- [ ] 1588. Add a no-mock audit for quota code.
- [ ] 1589. Add a secret scan for quota fixtures.
- [ ] 1590. Document quota limits.

## O1FT — Edit tabs wave 9 (1591–1600)

- [ ] 1591. Test tab/space mismatch rejects with a visible diff.
- [ ] 1592. Test tab width never affects matching.
- [ ] 1593. Test mixed-indent mismatch lists candidates.
- [ ] 1594. Test tab-preserving replace keeps bytes.
- [ ] 1595. Snapshot tab fixtures.
- [ ] 1596. Verify no tab test writes outside temp.
- [ ] 1597. Verify no tab test uses a live service.
- [ ] 1598. Add a no-mock audit for tab code.
- [ ] 1599. Add a secret scan for tab fixtures.
- [ ] 1600. Document tab limits.

## O1FU — Search replace preview wave 9 (1601–1610)

- [ ] 1601. Test replace preview lists files without writing.
- [ ] 1602. Test preview counts exact per file.
- [ ] 1603. Test preview with no matches reports zero.
- [ ] 1604. Test preview redacts secret paths.
- [ ] 1605. Snapshot replace-preview fixtures.
- [ ] 1606. Verify no preview test writes files.
- [ ] 1607. Verify no preview test uses a live service.
- [ ] 1608. Add a no-mock audit for replace-preview code.
- [ ] 1609. Add a secret scan for replace-preview fixtures.
- [ ] 1610. Document replace-preview limits.

## O1FV — Todo archive wave 9 (1611–1620)

- [ ] 1611. Test archive moves done items out of active list.
- [ ] 1612. Test archived items restorable by id.
- [ ] 1613. Test archive survives store reload.
- [ ] 1614. Test archive cap evicts oldest with a note.
- [ ] 1615. Snapshot archive fixtures.
- [ ] 1616. Verify no archive test shares state.
- [ ] 1617. Verify no archive test uses a live service.
- [ ] 1618. Add a no-mock audit for archive code.
- [ ] 1619. Add a secret scan for archive fixtures.
- [ ] 1620. Document archive limits.

## O1FW — Guard time wave 9 (1621–1630)

- [ ] 1621. Test time-boxed approvals expire typed.
- [ ] 1622. Test frozen clock makes expiry deterministic.
- [ ] 1623. Test expiry defaults to deny.
- [ ] 1624. Test expiry audit records the deadline.
- [ ] 1625. Snapshot time fixtures.
- [ ] 1626. Verify no time test depends on wall clock.
- [ ] 1627. Verify no time test uses a live service.
- [ ] 1628. Add a no-mock audit for time code.
- [ ] 1629. Add a secret scan for time fixtures.
- [ ] 1630. Document time limits.

## O1FX — Wave-9 rollup B (1631–1640)

- [ ] 1631. Add an O1FQ–O1FW evidence rollup.
- [ ] 1632. Reconcile O1FQ–O1FW with the wave-9A rollup.
- [ ] 1633. List every deferred executable check with its owner.
- [ ] 1634. Add a no-mock audit for wave-9B code.
- [ ] 1635. Add a secret scan for wave-9B fixtures.
- [ ] 1636. Verify no wave-9B file imports registry or MCP code.
- [ ] 1637. Verify no wave-9B test uses a live service.
- [ ] 1638. Add a changelog entry for wave-9B edges.
- [ ] 1639. Add a static review matrix for tasks 1561–1640.
- [ ] 1640. Publish the wave-9B rollup for local tools.

## O1FY — Terminal log wave 10 (1641–1650)

- [ ] 1641. Test spawn audit logs argv without secrets.
- [ ] 1642. Test log redacts env values by default.
- [ ] 1643. Test log rotation caps spawn records.
- [ ] 1644. Test log readback filters by session.
- [ ] 1645. Snapshot spawn-log fixtures.
- [ ] 1646. Verify no spawn-log test writes real secrets.
- [ ] 1647. Verify no spawn-log test uses a live service.
- [ ] 1648. Add a no-mock audit for spawn-log code.
- [ ] 1649. Add a secret scan for spawn-log fixtures.
- [ ] 1650. Document spawn-log limits.

## O1FZ — Wave-10 rollup A (1651–1660)

- [ ] 1651. Add an O1FY evidence rollup.
- [ ] 1652. Reconcile O1FY with earlier wave rollups.
- [ ] 1653. List every deferred executable check with its owner.
- [ ] 1654. Add a no-mock audit for wave-10A code.
- [ ] 1655. Add a secret scan for wave-10A fixtures.
- [ ] 1656. Verify no wave-10A file imports registry or MCP code.
- [ ] 1657. Verify no wave-10A test uses a live service.
- [ ] 1658. Add a changelog entry for wave-10A edges.
- [ ] 1659. Add a static review matrix for tasks 1641–1660.
- [ ] 1660. Publish the wave-10A rollup for local tools.

## O1GA — Terminal batch wave 10 (1661–1670)

- [ ] 1661. Test batch spawn runs N children with one budget.
- [ ] 1662. Test batch failure isolates per-child errors.
- [ ] 1663. Test batch output aggregates with per-child caps.
- [ ] 1664. Test batch cancel stops all children.
- [ ] 1665. Snapshot batch fixtures.
- [ ] 1666. Verify no batch test orphans processes.
- [ ] 1667. Verify no batch test uses a live service.
- [ ] 1668. Add a no-mock audit for batch code.
- [ ] 1669. Add a secret scan for batch fixtures.
- [ ] 1670. Document batch limits.

## O1GB — Read mmap wave 10 (1671–1680)

- [ ] 1671. Test mmap read of large files stays bounded.
- [ ] 1672. Test mmap fallback to streaming when unsupported.
- [ ] 1673. Test mmap with concurrent truncation errors typed.
- [ ] 1674. Test mmap read byte-identical to stream read.
- [ ] 1675. Snapshot mmap fixtures.
- [ ] 1676. Verify no mmap test escapes sandbox.
- [ ] 1677. Verify no mmap test uses a live service.
- [ ] 1678. Add a no-mock audit for mmap code.
- [ ] 1679. Add a secret scan for mmap fixtures.
- [ ] 1680. Document mmap limits.

## O1GC — Write atomic wave 10 (1681–1690)

- [ ] 1681. Test crash between temp write and rename keeps original.
- [ ] 1682. Test rename across devices falls back typed.
- [ ] 1683. Test permissions preserved across atomic replace.
- [ ] 1684. Test concurrent atomic writes serialize safely.
- [ ] 1685. Snapshot atomic fixtures.
- [ ] 1686. Verify no atomic test escapes sandbox.
- [ ] 1687. Verify no atomic test uses a live service.
- [ ] 1688. Add a no-mock audit for atomic code.
- [ ] 1689. Add a secret scan for atomic fixtures.
- [ ] 1690. Document atomic limits.

## O1GD — Edit unicode wave 10 (1691–1700)

- [ ] 1691. Test edit with emoji in match replaces exactly.
- [ ] 1692. Test edit with combining chars matches canonically.
- [ ] 1693. Test edit never splits a codepoint.
- [ ] 1694. Test edit with RTL text preserves order.
- [ ] 1695. Snapshot unicode-edit fixtures.
- [ ] 1696. Verify no unicode test writes outside temp.
- [ ] 1697. Verify no unicode test uses a live service.
- [ ] 1698. Add a no-mock audit for unicode-edit code.
- [ ] 1699. Add a secret scan for unicode-edit fixtures.
- [ ] 1700. Document unicode-edit limits.

## O1GE — Search stem wave 10 (1701–1710)

- [ ] 1701. Test stemming toggle documented and off by default.
- [ ] 1702. Test stemmed matches flagged distinctly.
- [ ] 1703. Test stemming ASCII-only with a note.
- [ ] 1704. Test stemming with caps keeps counts exact.
- [ ] 1705. Snapshot stem fixtures.
- [ ] 1706. Verify no stem test escapes sandbox.
- [ ] 1707. Verify no stem test uses a live service.
- [ ] 1708. Add a no-mock audit for stem code.
- [ ] 1709. Add a secret scan for stem fixtures.
- [ ] 1710. Document stem limits.

## O1GF — Todo remind wave 10 (1711–1720)

- [ ] 1711. Test reminder text never includes secret values.
- [ ] 1712. Test reminder scheduling uses frozen clock.
- [ ] 1713. Test reminder cancel removes silently.
- [ ] 1714. Test reminder list filters by session.
- [ ] 1715. Snapshot reminder fixtures.
- [ ] 1716. Verify no reminder test depends on wall clock.
- [ ] 1717. Verify no reminder test uses a live service.
- [ ] 1718. Add a no-mock audit for reminder code.
- [ ] 1719. Add a secret scan for reminder fixtures.
- [ ] 1720. Document reminder limits.

## O1GG — Guard net wave 10 (1721–1730)

- [ ] 1721. Test /proc paths denied by default.
- [ ] 1722. Test /sys paths denied by default.
- [ ] 1723. Test network mounts flagged with a note.
- [ ] 1724. Test guard bypass flag requires explicit opt-in.
- [ ] 1725. Snapshot net-guard fixtures.
- [ ] 1726. Verify no net test touches real mounts.
- [ ] 1727. Verify no net test uses a live service.
- [ ] 1728. Add a no-mock audit for net-guard code.
- [ ] 1729. Add a secret scan for net-guard fixtures.
- [ ] 1730. Document net-guard limits.

## O1GH — Wave-10 rollup B (1731–1740)

- [ ] 1731. Add an O1GA–O1GG evidence rollup.
- [ ] 1732. Reconcile O1GA–O1GG with the wave-10A rollup.
- [ ] 1733. List every deferred executable check with its owner.
- [ ] 1734. Add a no-mock audit for wave-10B code.
- [ ] 1735. Add a secret scan for wave-10B fixtures.
- [ ] 1736. Verify no wave-10B file imports registry or MCP code.
- [ ] 1737. Verify no wave-10B test uses a live service.
- [ ] 1738. Add a changelog entry for wave-10B edges.
- [ ] 1739. Add a static review matrix for tasks 1661–1740.
- [ ] 1740. Publish the wave-10B rollup for local tools.

## O1GI — Terminal wrap wave 11 (1741–1750)

- [ ] 1741. Test wrapper scripts resolve via PATH policy.
- [ ] 1742. Test wrapper with args forwards exactly.
- [ ] 1743. Test missing wrapper errors typed.
- [ ] 1744. Test wrapper recursion depth capped typed.
- [ ] 1745. Snapshot wrapper fixtures.
- [ ] 1746. Verify no wrapper test shells out.
- [ ] 1747. Verify no wrapper test uses a live service.
- [ ] 1748. Add a no-mock audit for wrapper code.
- [ ] 1749. Add a secret scan for wrapper fixtures.
- [ ] 1750. Document wrapper limits.

## O1GJ — Read tail wave 11 (1751–1760)

- [ ] 1751. Test tail-N-lines reads exactly N.
- [ ] 1752. Test tail with growing file follows bound.
- [ ] 1753. Test tail with binary file reports typed.
- [ ] 1754. Test tail of empty file returns empty.
- [ ] 1755. Snapshot tail fixtures.
- [ ] 1756. Verify no tail test escapes sandbox.
- [ ] 1757. Verify no tail test uses a live service.
- [ ] 1758. Add a no-mock audit for tail code.
- [ ] 1759. Add a secret scan for tail fixtures.
- [ ] 1760. Document tail limits.

## O1GK — Write tee wave 11 (1761–1770)

- [ ] 1761. Test tee writes file and returns bytes.
- [ ] 1762. Test tee with cap truncates both outputs.
- [ ] 1763. Test tee errors surface per-target.
- [ ] 1764. Test tee to secret path denied.
- [ ] 1765. Snapshot tee fixtures.
- [ ] 1766. Verify no tee test escapes sandbox.
- [ ] 1767. Verify no tee test uses a live service.
- [ ] 1768. Add a no-mock audit for tee code.
- [ ] 1769. Add a secret scan for tee fixtures.
- [ ] 1770. Document tee limits.

## O1GL — Edit patch wave 11 (1771–1780)

- [ ] 1771. Test unified-diff input applies exactly.
- [ ] 1772. Test fuzz on diff context rejects typed.
- [ ] 1773. Test patch with wrong line numbers rejects.
- [ ] 1774. Test patch preview lists hunks.
- [ ] 1775. Snapshot patch fixtures.
- [ ] 1776. Verify no patch test writes outside temp.
- [ ] 1777. Verify no patch test uses a live service.
- [ ] 1778. Add a no-mock audit for patch code.
- [ ] 1779. Add a secret scan for patch fixtures.
- [ ] 1780. Document patch limits.

## O1GM — Search head wave 11 (1781–1790)

- [ ] 1781. Test head-N-matches stops early with counts.
- [ ] 1782. Test head with file order stable.
- [ ] 1783. Test head zero rejects typed.
- [ ] 1784. Test head with caps composes.
- [ ] 1785. Snapshot head fixtures.
- [ ] 1786. Verify no head test escapes sandbox.
- [ ] 1787. Verify no head test uses a live service.
- [ ] 1788. Add a no-mock audit for head code.
- [ ] 1789. Add a secret scan for head fixtures.
- [ ] 1790. Document head limits.

## O1GN — Todo export wave 11 (1791–1800)

- [ ] 1791. Test export JSON schema versioned.
- [ ] 1792. Test export redacts secret values.
- [ ] 1793. Test export with empty list valid.
- [ ] 1794. Test export stable key order.
- [ ] 1795. Snapshot export fixtures.
- [ ] 1796. Verify no export test shares state.
- [ ] 1797. Verify no export test uses a live service.
- [ ] 1798. Add a no-mock audit for export code.
- [ ] 1799. Add a secret scan for export fixtures.
- [ ] 1800. Document export limits.

## O1GO — Guard xattr wave 11 (1801–1810)

- [ ] 1801. Test xattr read failures degrade typed.
- [ ] 1802. Test quarantine bits flagged with a note.
- [ ] 1803. Test xattr never blocks on unsupported fs.
- [ ] 1804. Test xattr errors never leak paths with secrets.
- [ ] 1805. Snapshot xattr fixtures.
- [ ] 1806. Verify no xattr test needs root.
- [ ] 1807. Verify no xattr test uses a live service.
- [ ] 1808. Add a no-mock audit for xattr code.
- [ ] 1809. Add a secret scan for xattr fixtures.
- [ ] 1810. Document xattr limits.

## O1GP — Wave-11 rollup A (1811–1820)

- [ ] 1811. Add an O1GI–O1GO evidence rollup.
- [ ] 1812. Reconcile O1GI–O1GO with earlier wave rollups.
- [ ] 1813. List every deferred executable check with its owner.
- [ ] 1814. Add a no-mock audit for wave-11A code.
- [ ] 1815. Add a secret scan for wave-11A fixtures.
- [ ] 1816. Verify no wave-11A file imports registry or MCP code.
- [ ] 1817. Verify no wave-11A test uses a live service.
- [ ] 1818. Add a changelog entry for wave-11A edges.
- [ ] 1819. Add a static review matrix for tasks 1741–1820.
- [ ] 1820. Publish the wave-11A rollup for local tools.

## O1GQ — Terminal sandbox wave 11 (1821–1830)

- [ ] 1821. Test sandbox profile denies network spawn.
- [ ] 1822. Test sandbox profile denies parent-dir reads.
- [ ] 1823. Test sandbox escape attempts logged typed.
- [ ] 1824. Test sandbox profile versioned and pinned.
- [ ] 1825. Snapshot sandbox fixtures.
- [ ] 1826. Verify no sandbox test weakens the host.
- [ ] 1827. Verify no sandbox test uses a live service.
- [ ] 1828. Add a no-mock audit for sandbox code.
- [ ] 1829. Add a secret scan for sandbox fixtures.
- [ ] 1830. Document sandbox limits.

## O1GR — Read dir wave 11 (1831–1840)

- [ ] 1831. Test directory read returns typed IsADirectory.
- [ ] 1832. Test dir listing caps entries with truncation.
- [ ] 1833. Test dir listing hides secret files per policy.
- [ ] 1834. Test dir listing order stable.
- [ ] 1835. Snapshot dir fixtures.
- [ ] 1836. Verify no dir test escapes sandbox.
- [ ] 1837. Verify no dir test uses a live service.
- [ ] 1838. Add a no-mock audit for dir code.
- [ ] 1839. Add a secret scan for dir fixtures.
- [ ] 1840. Document dir limits.

## O1GS — Write link wave 11 (1841–1850)

- [ ] 1841. Test write through symlink confined to sandbox.
- [ ] 1842. Test hardlink creation respects policy.
- [ ] 1843. Test link attacks denied typed.
- [ ] 1844. Test link audit records resolved targets.
- [ ] 1845. Snapshot link fixtures.
- [ ] 1846. Verify no link test escapes sandbox.
- [ ] 1847. Verify no link test uses a live service.
- [ ] 1848. Add a no-mock audit for link code.
- [ ] 1849. Add a secret scan for link fixtures.
- [ ] 1850. Document link limits.

## O1GT — Edit merge wave 11 (1851–1860)

- [ ] 1851. Test three-way merge conflicts reject typed.
- [ ] 1852. Test clean merge applies with a record.
- [ ] 1853. Test merge markers never written implicitly.
- [ ] 1854. Test merge preview lists conflicts.
- [ ] 1855. Snapshot merge fixtures.
- [ ] 1856. Verify no merge test writes outside temp.
- [ ] 1857. Verify no merge test uses a live service.
- [ ] 1858. Add a no-mock audit for merge code.
- [ ] 1859. Add a secret scan for merge fixtures.
- [ ] 1860. Document merge limits.

## O1GU — Search count wave 11 (1861–1870)

- [ ] 1861. Test count-only mode returns exact totals.
- [ ] 1862. Test count with caps reports overflow.
- [ ] 1863. Test count of binary files excluded with a note.
- [ ] 1864. Test count stable across repeated runs.
- [ ] 1865. Snapshot count fixtures.
- [ ] 1866. Verify no count test escapes sandbox.
- [ ] 1867. Verify no count test uses a live service.
- [ ] 1868. Add a no-mock audit for count code.
- [ ] 1869. Add a secret scan for count fixtures.
- [ ] 1870. Document count limits.

## O1GV — Todo search wave 11 (1871–1880)

- [ ] 1871. Test full-text search over titles and notes.
- [ ] 1872. Test search with state filter composes.
- [ ] 1873. Test search ranking deterministic.
- [ ] 1874. Test search with no index returns typed empty.
- [ ] 1875. Snapshot todo-search fixtures.
- [ ] 1876. Verify no todo-search test shares state.
- [ ] 1877. Verify no todo-search test uses a live service.
- [ ] 1878. Add a no-mock audit for todo-search code.
- [ ] 1879. Add a secret scan for todo-search fixtures.
- [ ] 1880. Document todo-search limits.

## O1GW — Guard policy wave 11 (1881–1890)

- [ ] 1881. Test policy file version pinned and validated.
- [ ] 1882. Test unknown policy keys reject typed.
- [ ] 1883. Test policy reload applies without restart.
- [ ] 1884. Test default-deny when policy missing.
- [ ] 1885. Snapshot policy fixtures.
- [ ] 1886. Verify no policy test uses real system paths.
- [ ] 1887. Verify no policy test uses a live service.
- [ ] 1888. Add a no-mock audit for policy code.
- [ ] 1889. Add a secret scan for policy fixtures.
- [ ] 1890. Document policy limits.

## O1GX — Wave-11 rollup B (1891–1900)

- [ ] 1891. Add an O1GQ–O1GW evidence rollup.
- [ ] 1892. Reconcile O1GQ–O1GW with the wave-11A rollup.
- [ ] 1893. List every deferred executable check with its owner.
- [ ] 1894. Add a no-mock audit for wave-11B code.
- [ ] 1895. Add a secret scan for wave-11B fixtures.
- [ ] 1896. Verify no wave-11B file imports registry or MCP code.
- [ ] 1897. Verify no wave-11B test uses a live service.
- [ ] 1898. Add a changelog entry for wave-11B edges.
- [ ] 1899. Add a static review matrix for tasks 1821–1900.
- [ ] 1900. Publish the wave-11B rollup for local tools.

## O1GY — Terminal final wave 12 (1901–1910)

- [ ] 1901. Test max-arg-length boundary passes or rejects typed.
- [ ] 1902. Test max-env-length boundary passes or rejects typed.
- [ ] 1903. Test combined argv+env budget enforced.
- [ ] 1904. Test all terminal errors carry stable codes.
- [ ] 1905. Snapshot final terminal fixtures.
- [ ] 1906. Verify no final test shells out.
- [ ] 1907. Verify no final test uses a live service.
- [ ] 1908. Add a no-mock audit for final terminal code.
- [ ] 1909. Add a secret scan for final terminal fixtures.
- [ ] 1910. Document final terminal limits.

## O1GZ — Lane 2000 completion rollup (1911–1920)

- [ ] 1911. Add an O1GY evidence rollup.
- [ ] 1912. Reconcile all wave rollups 1–2000.
- [ ] 1913. List every deferred executable check with its owner.
- [ ] 1914. Add a no-mock audit for all local-tool code.
- [ ] 1915. Add a secret scan for all local-tool fixtures.
- [ ] 1916. Verify no local-tool file imports registry or MCP code.
- [ ] 1917. Verify no local-tool test uses a live service.
- [ ] 1918. Add a changelog entry for the 2000-task lane.
- [ ] 1919. Add a static review matrix for tasks 1901–1920.
- [ ] 1920. Publish the wave-12 rollup for local tools.

## O1HA — Cross-tool wave 12 (1921–1930)

- [ ] 1921. Test read-then-edit round-trip preserves bytes.
- [ ] 1922. Test search-then-read composes within caps.
- [ ] 1923. Test terminal-then-todo handoff carries counts.
- [ ] 1924. Test guard denials surface uniformly across tools.
- [ ] 1925. Snapshot cross-tool fixtures.
- [ ] 1926. Verify no cross-tool test escapes sandbox.
- [ ] 1927. Verify no cross-tool test uses a live service.
- [ ] 1928. Add a no-mock audit for cross-tool code.
- [ ] 1929. Add a secret scan for cross-tool fixtures.
- [ ] 1930. Document cross-tool limits.

## O1HB — Fuzz wave 12 (1931–1940)

- [ ] 1931. Test random argv bytes never panic the harness.
- [ ] 1932. Test random paths resolve or reject typed.
- [ ] 1933. Test random search patterns stay literal-only.
- [ ] 1934. Test fuzzer corpus checked in with seeds.
- [ ] 1935. Snapshot fuzz fixtures.
- [ ] 1936. Verify no fuzz test exceeds its time bound.
- [ ] 1937. Verify no fuzz test uses a live service.
- [ ] 1938. Add a no-mock audit for fuzz code.
- [ ] 1939. Add a secret scan for fuzz fixtures.
- [ ] 1940. Document fuzz limits.

## O1HC — Docs wave 12 (1941–1950)

- [ ] 1941. Test every error code has a docs entry.
- [ ] 1942. Test docs examples parse as valid fixtures.
- [ ] 1943. Test broken-link audit covers new docs.
- [ ] 1944. Test task counts reconcile with lane file.
- [ ] 1945. Snapshot docs fixtures.
- [ ] 1946. Verify no docs test needs network.
- [ ] 1947. Verify no docs test uses a live service.
- [ ] 1948. Add a no-mock audit for docs code.
- [ ] 1949. Add a secret scan for docs fixtures.
- [ ] 1950. Document docs limits.

## O1HD — Compat wave 12 (1951–1960)

- [ ] 1951. Test behavior parity with upstream oracle cases.
- [ ] 1952. Test divergences recorded with reasons.
- [ ] 1953. Test platform differences noted per OS.
- [ ] 1954. Test version skew handled typed.
- [ ] 1955. Snapshot compat fixtures.
- [ ] 1956. Verify no compat test needs live upstream.
- [ ] 1957. Verify no compat test uses a live service.
- [ ] 1958. Add a no-mock audit for compat code.
- [ ] 1959. Add a secret scan for compat fixtures.
- [ ] 1960. Document compat limits.

## O1HE — Perf wave 12 (1961–1970)

- [ ] 1961. Test cold-start overhead within budget.
- [ ] 1962. Test memory ceiling under worst-case caps.
- [ ] 1963. Test contention from parallel tools bounded.
- [ ] 1964. Test perf numbers recorded with machine and date.
- [ ] 1965. Snapshot perf wave-12 fixtures.
- [ ] 1966. Verify no perf test asserts wall-clock on CI.
- [ ] 1967. Verify no perf test uses a live service.
- [ ] 1968. Add a no-mock audit for perf wave-12 code.
- [ ] 1969. Add a secret scan for perf wave-12 fixtures.
- [ ] 1970. Document perf wave-12 limits.

## O1HF — Hardening wave 12 (1971–1980)

- [ ] 1971. Test TOCTOU re-checks on every mutating path.
- [ ] 1972. Test canonicalization before every verdict.
- [ ] 1973. Test error paths release all locks.
- [ ] 1974. Test audit records survive rotation.
- [ ] 1975. Snapshot hardening fixtures.
- [ ] 1976. Verify no hardening test uses real paths.
- [ ] 1977. Verify no hardening test uses a live service.
- [ ] 1978. Add a no-mock audit for hardening code.
- [ ] 1979. Add a secret scan for hardening fixtures.
- [ ] 1980. Document hardening limits.

## O1HG — Wave-12 rollup C (1981–1990)

- [ ] 1981. Add an O1HA–O1HF evidence rollup.
- [ ] 1982. Reconcile O1HA–O1HF with earlier wave rollups.
- [ ] 1983. List every deferred executable check with its owner.
- [ ] 1984. Add a no-mock audit for wave-12C code.
- [ ] 1985. Add a secret scan for wave-12C fixtures.
- [ ] 1986. Verify no wave-12C file imports registry or MCP code.
- [ ] 1987. Verify no wave-12C test uses a live service.
- [ ] 1988. Add a changelog entry for wave-12C edges.
- [ ] 1989. Add a static review matrix for tasks 1921–1990.
- [ ] 1990. Publish the wave-12C rollup for local tools.

## O1HH — Lane 2000 completion (1991–2000)

- [ ] 1991. Add a final O1BN–O1HG evidence rollup.
- [ ] 1992. Reconcile all O1 rollups 1–2000.
- [ ] 1993. List every deferred executable check with its owner.
- [ ] 1994. Add a no-mock audit for the full lane.
- [ ] 1995. Add a secret scan for the full lane.
- [ ] 1996. Verify no local-tool file imports registry or MCP code.
- [ ] 1997. Verify no local-tool test uses a live service.
- [ ] 1998. Add a changelog entry for the 2000-task lane.
- [ ] 1999. Add a static review matrix for all 2000 tasks.
- [ ] 2000. Publish the lane completion report for local tools.
