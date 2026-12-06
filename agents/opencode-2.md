# OpenCode-2 — 700 tasks

Owner: OpenCode-2. Branch prefix: `agent/opencode-2/`.
Read [`RULES.md`](../RULES.md), [`ASSIGNMENTS.md`](ASSIGNMENTS.md), [`SPEC.md`](../SPEC.md),
and [`research/option-b/week-one.md`](../research/option-b/week-one.md) first.

Owned paths: `crates/hermes-tools/src/lib.rs`, `registry.rs`, `schema.rs`,
`mcp.rs`, `web.rs`, `browser.rs`, `skill.rs`; `crates/hermes-toolsets/**`;
registry/MCP tests.

> **Execution disabled:** Do not run `cargo`, tests, scripts, binaries, package
> managers, or project code (RULES §0.1). Write code and tests, then open a PR;
> CI or Buffy runs verification. Any task step that says “run” is deferred.

## Independence rule

Define the tool contract and registry in this lane. Adapt the existing
`ToolHandler` implementations through a local adapter; do not require
OpenCode-1 or Codex to change their crates. No invented tool names, no fake MCP
server, no hidden enablement.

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

## O20 — Tool contract (1–10)

- [ ] 1. Define `Tool` with name, description, schema, and execute.
- [ ] 2. Define `ToolCall` with call id, name, and arguments.
- [ ] 3. Define `ToolResult` with text, data, and truncation metadata.
- [ ] 4. Define `ToolError` with invalid-args, denied, not-found, and transport.
- [ ] 5. Define approval metadata on the tool trait.
- [ ] 6. Define a tool capability enum: read, write, network, destructive.
- [ ] 7. Add an adapter from `ToolHandler` to `Tool`.
- [ ] 8. Add a compile-time test that the adapter covers every handler.
- [ ] 9. Document why both traits exist during migration.
- [ ] 10. Add a no-mock assertion for the production adapter.

## O21 — Registry (11–20)

- [ ] 11. Build a registry keyed by stable tool name.
- [ ] 12. Reject duplicate names at registration.
- [ ] 13. Reject unknown names with a typed error.
- [ ] 14. Resolve aliases deterministically.
- [ ] 15. List tools in stable order.
- [ ] 16. Filter tools by enabled set.
- [ ] 17. Reject an empty tool name.
- [ ] 18. Reject a name over the provider limit.
- [ ] 19. Return schema snapshots without internal handles.
- [ ] 20. Add registry tests for duplicate, alias, and unknown names.

## O22 — JSON schema (21–30)

- [ ] 21. Emit object schemas with stable property ordering.
- [ ] 22. Mark required fields and defaults correctly.
- [ ] 23. Validate a call against the schema before execution.
- [ ] 24. Reject missing required fields with a typed error.
- [ ] 25. Reject wrong types with a typed error.
- [ ] 26. Reject additional properties where the schema forbids them.
- [ ] 27. Support nested objects and arrays.
- [ ] 28. Support enum values.
- [ ] 29. Add schema snapshot tests for every M1 tool.
- [ ] 30. Add a malformed-schema rejection test.

## O23 — Toolsets (31–40)

- [ ] 31. Define a toolset as a named set of tool ids.
- [ ] 32. Ship the M1 toolset distribution.
- [ ] 33. Enable and disable a tool per session.
- [ ] 34. Reject a toolset referencing an unknown tool.
- [ ] 35. Reject an empty toolset.
- [ ] 36. Load toolset descriptions from real data.
- [ ] 37. Ensure the model only sees enabled tools.
- [ ] 38. Add a no-silent-fallback test.
- [ ] 39. Add enable/disable/reload tests.
- [ ] 40. Document the M1 toolset versus the parity target.

## O24 — MCP stdio (41–50)

- [ ] 41. Freeze the MCP client contract: server, transport, tool, call.
- [ ] 42. Launch a stdio server with argv, not a shell.
- [ ] 43. Perform initialize and capability negotiation.
- [ ] 44. List tools and map names into the registry.
- [ ] 45. Call a tool and decode text and structured results.
- [ ] 46. Map MCP errors into `ToolError` without string matching.
- [ ] 47. Enforce a call timeout.
- [ ] 48. Kill the server process group on shutdown.
- [ ] 49. Add a Rust stdio fixture server and tests.
- [ ] 50. Add a server-crash and restart test.

## O25 — MCP HTTP (51–60)

- [ ] 51. Implement the Streamable HTTP transport.
- [ ] 52. Send the required headers and session id.
- [ ] 53. Parse SSE frames and JSON responses.
- [ ] 54. Handle a redirect and a non-2xx response.
- [ ] 55. Enforce connect and read timeouts.
- [ ] 56. Enforce a response size cap.
- [ ] 57. Map HTTP errors into `ToolError`.
- [ ] 58. Add a Rust HTTP fixture server and tests.
- [ ] 59. Add a malformed-frame test.
- [ ] 60. Add a reconnect/session-expiry test.

## O26 — Skills (61–70)

- [ ] 61. Define the skill tool schema.
- [ ] 62. Implement a read-only skill loader.
- [ ] 63. Enforce skill root containment.
- [ ] 64. Reject traversal and symlink escape.
- [ ] 65. Parse skill frontmatter with a size cap.
- [ ] 66. Reject malformed frontmatter with a typed error.
- [ ] 67. List skills deterministically.
- [ ] 68. Redact secret-looking lines from skill bodies.
- [ ] 69. Add loader tests with a temp skill tree.
- [ ] 70. Document the skill contract.

## O27 — Later tool surfaces (71–80)

- [ ] 71. Define the web fetch schema; implement with a real HTTP client.
- [ ] 72. Define the web search schema; require a real backend.
- [ ] 73. Define the browser schema; do not fake a browser.
- [ ] 74. Define the delegation schema; require a real loop.
- [ ] 75. Hide every later tool until its backend exists.
- [ ] 76. Add a feature gate for each later tool.
- [ ] 77. Add a test that hidden tools are absent from schemas.
- [ ] 78. Add a permission entry for network tools.
- [ ] 79. Add a failure test for an unavailable backend.
- [ ] 80. Document why each tool is hidden or enabled.

## O28 — Output and permissions (81–90)

- [ ] 81. Define tool-output rendering for CLI and TUI.
- [ ] 82. Render text, structured JSON, and errors distinctly.
- [ ] 83. Cap rendered output and report truncation.
- [ ] 84. Strip control characters and ANSI escapes.
- [ ] 85. Publish the permission matrix for every tool.
- [ ] 86. Mark read, write, network, and destructive risk.
- [ ] 87. Require approval for write and destructive tools.
- [ ] 88. Add a permission-matrix consistency test.
- [ ] 89. Add a redaction test for rendered output.
- [ ] 90. Document the rendering contract.

## O29 — Evidence (91–100)

- [ ] 91. Add a Rust MCP fixture server with no Python.
- [ ] 92. Add registry and schema tests to CI.
- [ ] 93. Add MCP stdio and HTTP tests to CI.
- [ ] 94. Add a no-mock audit for owned files.
- [ ] 95. Add a secret scan for MCP fixtures.
- [ ] 96. Publish registry/toolset evidence with exact commands.
- [ ] 97. Record known gaps without promoting partial work.
- [ ] 98. Add a changelog entry for the tool contract.
- [ ] 99. Re-run workspace fmt and clippy for owned files.
- [ ] 100. Verify the loop can list and call every enabled tool.

## O2A — Contract and schema edges (101–110)

- [x] 101. Validate nested arrays with a typed field path.
- [x] 102. Validate enum and default values.
- [x] 103. Reject additional properties where forbidden.
- [ ] 104. Reject a malformed schema before registration.
- [ ] 105. Add a compile-time adapter coverage test.
- [x] 106. Assert stable schema property ordering.
- [ ] 107. Document approval metadata on the tool contract.
- [ ] 108. Add a capability-to-approval matrix test.
- [ ] 109. Assert production registration never selects a fixture.
- [ ] 110. Document the `ToolHandler`-to-`Tool` migration seam.

## O2B — Registry and toolsets (111–120)

- [ ] 111. Reject duplicate registrations with a typed error.
- [ ] 112. Reject alias collisions deterministically.
- [ ] 113. Reject empty and over-limit tool names.
- [ ] 114. Filter definitions by the enabled set.
- [ ] 115. Reject a toolset with an unknown tool.
- [ ] 116. Reject an empty toolset.
- [ ] 117. Enable and disable a tool per session.
- [ ] 118. Reload a toolset without leaking disabled tools.
- [ ] 119. Assert stable listing order.
- [ ] 120. Document the toolset distribution.

## O2C — MCP hardening (121–130)

- [ ] 121. Reject an unsupported initialize protocol version.
- [ ] 122. Reject a malformed stdio frame without hanging.
- [ ] 123. Return a typed error when a stdio server crashes.
- [ ] 124. Kill the stdio process group on shutdown.
- [ ] 125. Map a non-2xx HTTP response to a typed error.
- [ ] 126. Handle HTTP session expiry without stale tools.
- [ ] 127. Test redirect policy and cross-origin safety.
- [ ] 128. Enforce an HTTP response size cap.
- [ ] 129. Reject MCP tool-name collisions.
- [ ] 130. Document MCP transport boundaries.

## O2D — Later tools (131–140)

- [x] 131. Test web-fetch redirect and origin policy.
- [ ] 132. Cap web-fetch response size.
- [ ] 133. Keep the browser schema-only until a real backend exists.
- [ ] 134. Hide web-search when no backend is configured.
- [ ] 135. Keep delegation schema-only until the loop is real.
- [x] 136. Assert hidden tools are absent from schemas.
- [ ] 137. Require network approval for every network tool.
- [ ] 138. Test skill-root containment and symlink denial.
- [ ] 139. Cap skill frontmatter size.
- [ ] 140. Document each hidden-tool rationale.

## O2E — Evidence and docs (141–150)

- [ ] 141. Add a no-Python audit for MCP fixtures.
- [ ] 142. Add registry/schema tests to the CI target list.
- [ ] 143. Add MCP stdio/HTTP tests to the CI target list.
- [ ] 144. Add a secret scan for fixtures.
- [ ] 145. Add a no-mock audit for owned files.
- [ ] 146. Add a package evidence template.
- [ ] 147. Add a changelog entry for tool edges.
- [ ] 148. Add a static review checklist for tool PRs.
- [ ] 149. Document the toolset matrix.
- [ ] 150. Add a package acceptance matrix.

## O2F — Contract validation (151–160)

- [x] 151. Reject unsupported schema keywords with a typed error.
- [x] 152. Reject `$ref` schemas rather than silently accepting them.
- [x] 153. Test integer minimum and maximum bounds.
- [x] 154. Test string length and pattern constraints.
- [ ] 155. Test array item validation at nested depths.
- [ ] 156. Test object required-field validation.
- [x] 157. Distinguish null from missing fields.
- [x] 158. Never apply schema defaults during validation.
- [ ] 159. Test nested `additionalProperties` rejection.
- [ ] 160. Publish the supported-schema matrix.

## O2G — Registry lifecycle (161–170)

- [ ] 161. Test duplicate canonical names and alias collisions separately.
- [x] 162. Normalize case and surrounding whitespace consistently.
- [ ] 163. Replace an existing registration in place.
- [ ] 164. Preserve listing order after replacement.
- [ ] 165. Define and test removal of a registered tool.
- [x] 166. List an empty registry without error.
- [ ] 167. Map factory failure to a typed error.
- [ ] 168. Contain a panicking factory without poisoning the registry.
- [ ] 169. Test concurrent read-only registry access.
- [x] 170. Document the registry lifecycle contract.

## O2H — Toolsets (171–180)

- [ ] 171. Reject duplicate toolset members.
- [ ] 172. Keep unknown members as explicit blocked entries.
- [ ] 173. Reject an empty distribution.
- [ ] 174. Test per-session enablement overrides.
- [ ] 175. Disable a tool after enabling it.
- [ ] 176. Preserve stable tool ordering in snapshots.
- [ ] 177. Ensure a toolset snapshot cannot mutate the registry.
- [ ] 178. Reserve internal tool names against collisions.
- [ ] 179. Test a toolset that references a disabled tool.
- [ ] 180. Document the toolset composition rules.

## O2I — MCP transport limits (181–190)

- [x] 181. Test stdio newline framing with partial writes.
- [x] 182. Reject a partial frame at EOF.
- [x] 183. Enforce the maximum frame size before allocation.
- [x] 184. Reject a response id that does not match the request.
- [x] 185. Handle notifications without a pending response.
- [x] 186. Map an MCP error response to a typed error.
- [x] 187. Test HTTP SSE reconnect after a dropped stream.
- [ ] 188. Redact Authorization headers from transport errors.
- [ ] 189. Shut down while a request is pending without hanging.
- [ ] 190. Document MCP request, frame, and shutdown limits.

## O2J — Later tools and evidence (191–200)

- [ ] 191. Reject a web-fetch response with an unsupported content type.
- [x] 192. Cap web-fetch redirect loops.
- [ ] 193. Keep the browser tool schema-only when no backend exists.
- [ ] 194. Test the web-search result shape without a live provider.
- [ ] 195. Keep delegation unavailable until the loop is real.
- [ ] 196. Reject skill paths that traverse outside the skill root.
- [ ] 197. Return a typed error for malformed skill frontmatter.
- [x] 198. Add a no-mock audit for all later-tool schemas.
- [ ] 199. Add an O2A–O2I evidence rollup.
- [ ] 200. Add a static review matrix for the first 200 tasks.

## O2K — Registry deep edges (201–210)

- [ ] 201. Reject duplicate tool registration with a typed error.
- [ ] 202. Reject a tool name that collides with an internal name.
- [ ] 203. Test registry snapshots under concurrent registration.
- [ ] 204. Test deregistration while a call is in flight.
- [ ] 205. Reject a handler that blocks the registry lock.
- [ ] 206. Cap registry size with a typed capacity error.
- [ ] 207. Snapshot the registry state for golden tests.
- [ ] 208. Test enable/disable flips mid-turn.
- [ ] 209. Redact tool schemas from registry errors.
- [ ] 210. Document registry limits and error taxonomy.

## O2L — Schema deep edges (211–220)

- [ ] 211. Reject schemas with unknown top-level keywords.
- [x] 212. Reject recursive schemas beyond the depth cap.
- [x] 213. Cap schema size before validation.
- [x] 214. Test union and optional field handling.
- [ ] 215. Test additional-properties policies.
- [x] 216. Reject a schema that allows arbitrary code.
- [ ] 217. Snapshot validation errors for golden tests.
- [x] 218. Test schema caching with eviction.
- [ ] 219. Redact example secrets from schema errors.
- [ ] 220. Document schema limits and error taxonomy.

## O2M — Toolset deep edges (221–230)

- [ ] 221. Test nested toolset composition.
- [ ] 222. Reject circular toolset references.
- [ ] 223. Test per-session overrides of shared toolsets.
- [ ] 224. Snapshot effective tool lists per session.
- [ ] 225. Test toolset updates while calls are in flight.
- [x] 226. Reject a toolset that enables zero tools silently.
- [ ] 227. Test allowlist and denylist precedence.
- [ ] 228. Audit toolset change logs for secret leakage.
- [ ] 229. Snapshot the toolset schema version.
- [ ] 230. Document toolset composition limits.

## O2N — MCP deep edges (231–240)

- [ ] 231. Test stdio server crash mid-request.
- [x] 232. Test HTTP server 5xx with retry caps.
- [ ] 233. Reject an MCP server that ignores shutdown.
- [x] 234. Test capability renegotiation on reconnect.
- [ ] 235. Cap pending MCP requests with a typed error.
- [ ] 236. Test interleaved responses from two servers.
- [ ] 237. Redact all transport headers from stored evidence.
- [ ] 238. Test fixture parity for stdio and HTTP paths.
- [ ] 239. Snapshot the MCP capability matrix.
- [ ] 240. Document MCP limits and failure modes.

## O2O — Rollup and release (241–250)

- [ ] 241. Add an O2A–O2J evidence rollup.
- [ ] 242. Add an O2K–O2N evidence rollup.
- [ ] 243. List every deferred executable check with its owner.
- [ ] 244. Add a no-mock audit for registry, schema, and MCP code.
- [ ] 245. Add a secret scan for all registry fixtures.
- [ ] 246. Verify no later-tool schema claims a live backend.
- [ ] 247. Verify no registry test uses a live server.
- [ ] 248. Add a changelog entry for the registry edges.
- [ ] 249. Add a static review matrix for all 300 tasks.
- [ ] 250. Add a package acceptance matrix for registry and MCP.

Acceptance per task: its code and evidence are complete. Executable checks are
deferred to CI/Buffy because agent execution is disabled. Package acceptance:
the tool contract, registry, toolsets, and MCP tests pass; no fake server or
hidden tool.

## O2P — Registry versioning (251–260)

- [ ] 251. Test registry load with two schema versions side by side.
- [ ] 252. Reject a registry entry with an unknown schema version.
- [ ] 253. Test registry migration with a before/after snapshot.
- [ ] 254. Test duplicate tool names across versions with a typed error.
- [ ] 255. Snapshot the version compatibility matrix.
- [ ] 256. Verify no registry file imports local-tool internals.
- [ ] 257. Verify no registry test uses a live server.
- [ ] 258. Add a no-mock audit for registry versioning code.
- [ ] 259. Add a secret scan for registry fixtures.
- [ ] 260. Document versioning limits and residual risks.

## O2Q — Toolset composition (261–270)

- [ ] 261. Test toolset union with overlapping tools.
- [x] 262. Test toolset subtraction with a typed error on missing.
- [x] 263. Test empty toolset with a typed error.
- [x] 264. Test toolset with 1k tools with a cap.
- [ ] 265. Snapshot the composition rules with fixtures.
- [ ] 266. Verify no toolset file imports local-tool internals.
- [ ] 267. Verify no toolset test uses a live service.
- [ ] 268. Add a no-mock audit for toolset code.
- [ ] 269. Add a secret scan for toolset fixtures.
- [ ] 270. Document composition limits and residual risks.

## O2R — MCP auth edges (271–280)

- [ ] 271. Test MCP server with expired credentials and a typed error.
- [ ] 272. Test MCP server that rotates credentials mid-session.
- [ ] 273. Redact all auth headers from stored MCP evidence.
- [ ] 274. Reject an MCP server that skips auth with a typed error.
- [ ] 275. Test auth retry with a fixed cap and backoff.
- [ ] 276. Snapshot the MCP auth decision table.
- [ ] 277. Verify no MCP file imports local-tool internals.
- [ ] 278. Add a no-mock audit for MCP auth code.
- [ ] 279. Add a secret scan for MCP auth fixtures.
- [ ] 280. Document MCP auth limits and residual risks.

## O2S — Schema evolution (281–290)

- [ ] 281. Test additive schema change with old clients pinned.
- [ ] 282. Reject a breaking schema change with a typed error.
- [ ] 283. Snapshot schema diffs between versions.
- [ ] 284. Test unknown-field tolerance with strict-mode opt-in.
- [ ] 285. Document the schema compatibility policy.
- [ ] 286. Verify no schema file imports local-tool internals.
- [ ] 287. Verify no schema test uses a live server.
- [ ] 288. Add a no-mock audit for schema code.
- [ ] 289. Add a secret scan for schema fixtures.
- [ ] 290. Publish the schema evolution matrix.

## O2T — Second rollup (291–300)

- [ ] 291. Add an O2P–O2S evidence rollup.
- [ ] 292. Reconcile the O2A–O2O rollups with O2P–O2S.
- [ ] 293. List every deferred executable check with its owner.
- [ ] 294. Add a no-mock audit for registry, schema, and MCP code.
- [ ] 295. Add a secret scan for all registry fixtures.
- [ ] 296. Verify no later-tool schema claims a live backend.
- [ ] 297. Verify no registry test uses a live server.
- [ ] 298. Add a changelog entry for the O2P–O2S edges.
- [ ] 299. Add a static review matrix for all 350 tasks.
- [ ] 300. Add a package acceptance matrix for registry and MCP.

## O2U — Registry sharding (301–310)

- [ ] 301. Test registry split across two files with union load.
- [ ] 302. Test duplicate tool across shards with a typed error.
- [ ] 303. Test shard unload with pending references.
- [ ] 304. Snapshot the sharding rules with fixtures.
- [ ] 305. Verify no sharding file imports local-tool internals.
- [ ] 306. Verify no sharding test uses a live server.
- [ ] 307. Add a no-mock audit for sharding code.
- [ ] 308. Add a secret scan for sharding fixtures.
- [ ] 309. Test shard reload without dropping registrations.
- [ ] 310. Document sharding limits and residual risks.

## O2V — Toolset signing (311–320)

- [ ] 311. Test toolset signature verification with fixtures.
- [ ] 312. Reject a toolset with a bad signature and a typed error.
- [ ] 313. Test signature rotation with overlapping validity.
- [ ] 314. Snapshot the signing rules with fixtures.
- [ ] 315. Verify no signing file imports local-tool internals.
- [ ] 316. Verify no signing test uses a live service.
- [ ] 317. Add a no-mock audit for signing code.
- [ ] 318. Add a secret scan for signing fixtures.
- [ ] 319. Test unsigned toolset with an explicit opt-in flag.
- [ ] 320. Document signing limits and residual risks.

## O2W — MCP session pinning (321–330)

- [ ] 321. Test pinning one server per session.
- [ ] 322. Test server replacement mid-session with migration.
- [ ] 323. Test pinning conflict with a typed error.
- [ ] 324. Snapshot the pinning table with fixtures.
- [ ] 325. Verify no pinning file imports local-tool internals.
- [ ] 326. Verify no pinning test uses a live server.
- [ ] 327. Add a no-mock audit for pinning code.
- [ ] 328. Add a secret scan for pinning fixtures.
- [ ] 329. Redact server credentials from pinning evidence.
- [ ] 330. Document pinning limits and residual risks.

## O2X — Schema deprecation (331–340)

- [ ] 331. Test deprecated field warnings with counts.
- [ ] 332. Test removal of a deprecated field after grace.
- [ ] 333. Snapshot the deprecation schedule.
- [ ] 334. Test client pinning to a deprecated version.
- [ ] 335. Verify no deprecation file imports local-tool internals.
- [ ] 336. Verify no deprecation test uses a live server.
- [ ] 337. Add a no-mock audit for deprecation code.
- [ ] 338. Add a secret scan for deprecation fixtures.
- [ ] 339. Document the deprecation policy.
- [ ] 340. Publish the deprecation matrix.

## O2Y — Third rollup (341–350)

- [ ] 341. Add an O2U–O2X evidence rollup.
- [ ] 342. Reconcile the O2A–O2T rollups with O2U–O2X.
- [ ] 343. List every deferred executable check with its owner.
- [ ] 344. Add a no-mock audit for registry, schema, and MCP code.
- [ ] 345. Add a secret scan for all registry fixtures.
- [ ] 346. Verify no later-tool schema claims a live backend.
- [ ] 347. Verify no registry test uses a live server.
- [ ] 348. Add a changelog entry for the O2U–O2X edges.
- [ ] 349. Add a static review matrix for all 350 tasks.
- [ ] 350. Add a package acceptance matrix for registry and MCP.

## O2Z — Registry wave two (351–360)

- [ ] 351. Test duplicate names across toolsets fenced per session.
- [ ] 352. Test enable/disable round-trip preserves tool order.
- [ ] 353. Test registry snapshot and restore with drift detection.
- [ ] 354. Cap registry size and reject overflow with a typed error.
- [ ] 355. Test concurrent enable calls with last-writer-wins semantics.
- [ ] 356. Snapshot the registry wave-two table.
- [ ] 357. Verify registry wave-two code has no fake backend.
- [ ] 358. Add a no-mock audit for registry wave-two code.
- [ ] 359. Add a secret scan for registry wave-two fixtures.
- [ ] 360. Document registry wave-two limits and residual risks.

## O2AA — Schema wave two (361–370)

- [ ] 361. Test nested union schemas to the depth cap.
- [ ] 362. Test combined pattern, length, and range constraints.
- [ ] 363. Test validation never mutates the input value.
- [ ] 364. Test error paths name the failing field.
- [ ] 365. Cap schema error message length.
- [ ] 366. Snapshot the schema wave-two table.
- [ ] 367. Verify schema wave-two tests use no live service.
- [ ] 368. Add a no-mock audit for schema wave-two code.
- [ ] 369. Add a secret scan for schema wave-two fixtures.
- [ ] 370. Document schema wave-two limits and residual risks.

## O2AB — MCP wave two (371–380)

- [ ] 371. Test MCP reconnect with bounded backoff and a cap.
- [ ] 372. Test MCP timeout with a typed error and no hang.
- [ ] 373. Test MCP malformed envelopes with a typed error.
- [ ] 374. Test MCP large results with bounded memory.
- [ ] 375. Test MCP server exit mid-call with a typed error.
- [ ] 376. Snapshot the MCP wave-two table.
- [ ] 377. Verify MCP wave-two tests use fixture servers only.
- [ ] 378. Add a no-mock audit for MCP wave-two code.
- [ ] 379. Add a secret scan for MCP wave-two fixtures.
- [ ] 380. Document MCP wave-two limits and residual risks.

## O2AC — Later-tool wave two (381–390)

- [ ] 381. Test web-fetch redirect loops capped and reported.
- [ ] 382. Test browser actions with invalid selectors typed.
- [ ] 383. Test skill load with a missing manifest typed.
- [ ] 384. Test delegation depth cap enforced.
- [ ] 385. Test later-tool schemas stay inert data with no code execution.
- [ ] 386. Snapshot the later-tools wave-two table.
- [ ] 387. Verify no later-tool claims a live backend.
- [ ] 388. Add a no-mock audit for later-tool wave-two code.
- [ ] 389. Add a secret scan for later-tool wave-two fixtures.
- [ ] 390. Document later-tool wave-two limits and residual risks.

## O2AD — Fourth rollup (391–400)

- [ ] 391. Add an O2Z–O2AC evidence rollup.
- [ ] 392. Reconcile the O2A–O2Y rollups with O2Z–O2AC.
- [ ] 393. List every deferred executable check with its owner.
- [ ] 394. Add a no-mock audit for registry, schema, and MCP wave-two code.
- [ ] 395. Add a secret scan for all registry wave-two fixtures.
- [ ] 396. Verify no later-tool schema claims a live backend.
- [ ] 397. Verify no registry test uses a live server.
- [ ] 398. Add a changelog entry for the O2Z–O2AC edges.
- [ ] 399. Add a static review matrix for all 400 tasks.
- [ ] 400. Add a package acceptance matrix for registry and MCP.

## O2AE — Registry hardening 3 (401–410)

- [ ] 401. Test registry re-register with a changed schema versioned.
- [ ] 402. Test registry lookup latency with 1k tools under a cap.
- [ ] 403. Test registry with tool names at the length cap.
- [ ] 404. Test enable-all then disable-one leaves the rest live.
- [ ] 405. Test registry persists enablement across reload.
- [ ] 406. Snapshot the registry-3 decision table.
- [ ] 407. Verify registry-3 code has no fake backend.
- [ ] 408. Add a no-mock audit for registry-3 code.
- [ ] 409. Add a secret scan for registry-3 fixtures.
- [ ] 410. Document registry-3 limits and residual risks.

## O2AF — Schema hardening 3 (411–420)

- [ ] 411. Test schema with deeply nested objects to the depth cap.
- [ ] 412. Test schema with allof composition flattened correctly.
- [ ] 413. Test schema with conflicting constraints rejected typed.
- [ ] 414. Test schema error includes the full JSON path.
- [ ] 415. Test schema with empty enum rejected typed.
- [ ] 416. Snapshot the schema-3 decision table.
- [ ] 417. Verify schema-3 tests use no live service.
- [ ] 418. Add a no-mock audit for schema-3 code.
- [ ] 419. Add a secret scan for schema-3 fixtures.
- [ ] 420. Document schema-3 limits and residual risks.

## O2AG — MCP hardening 3 (421–430)

- [ ] 421. Test MCP initialize with missing capabilities tolerated.
- [ ] 422. Test MCP tools-changed notification refreshes the list.
- [ ] 423. Test MCP concurrent calls multiplexed by id.
- [ ] 424. Test MCP call with a cancelled context typed.
- [ ] 425. Test MCP stdio server crash surfaces a typed error.
- [ ] 426. Snapshot the MCP-3 decision table.
- [ ] 427. Verify MCP-3 tests use fixture servers only.
- [ ] 428. Add a no-mock audit for MCP-3 code.
- [ ] 429. Add a secret scan for MCP-3 fixtures.
- [ ] 430. Document MCP-3 limits and residual risks.

## O2AH — Later-tool hardening 3 (431–440)

- [ ] 431. Test web-fetch with auth headers redacted in logs.
- [ ] 432. Test web-fetch with a HEAD fallback when GET is blocked.
- [ ] 433. Test browser snapshot redacts password fields.
- [ ] 434. Test skill with an oversized manifest rejected typed.
- [ ] 435. Test delegation cycle detection with a typed error.
- [ ] 436. Snapshot the later-tools-3 decision table.
- [ ] 437. Verify no later-tool claims a live backend.
- [ ] 438. Add a no-mock audit for later-tool-3 code.
- [ ] 439. Add a secret scan for later-tool-3 fixtures.
- [ ] 440. Document later-tool-3 limits and residual risks.

## O2AI — Fifth rollup (441–450)

- [ ] 441. Add an O2AE–O2AH evidence rollup.
- [ ] 442. Reconcile the O2Z–O2AD rollups with O2AE–O2AH.
- [ ] 443. List every deferred executable check with its owner.
- [ ] 444. Add a no-mock audit for registry/schema/MCP wave-three code.
- [ ] 445. Add a secret scan for wave-three fixtures.
- [ ] 446. Verify no later-tool schema claims a live backend.
- [ ] 447. Verify no registry test uses a live server.
- [ ] 448. Add a changelog entry for the wave-three edges.
- [ ] 449. Add a static review matrix for tasks 401–450.
- [ ] 450. Add a package acceptance check for wave-three work.

## O2AJ — Registry hardening 4 (451–460)

- [ ] 451. Test toolset shadowing prefers the session-local tool.
- [ ] 452. Test registry iteration order deterministic across runs.
- [ ] 453. Test unregister then re-register resets enablement.
- [ ] 454. Test registry with unicode tool names handled.
- [ ] 455. Test describe output redacts schema examples with secrets.
- [ ] 456. Snapshot the registry-4 decision table.
- [ ] 457. Verify registry-4 code has no fake backend.
- [ ] 458. Add a no-mock audit for registry-4 code.
- [ ] 459. Add a secret scan for registry-4 fixtures.
- [ ] 460. Document registry-4 limits and residual risks.

## O2AK — Schema hardening 4 (461–470)

- [ ] 461. Test schema with date-time formats validated.
- [ ] 462. Test schema with exclusive minimum/maximum edges.
- [ ] 463. Test schema with dependent-required fields.
- [ ] 464. Test schema with propertyNames constraints.
- [ ] 465. Test schema error for wrong-type arrays names the index.
- [ ] 466. Snapshot the schema-4 decision table.
- [ ] 467. Verify schema-4 tests use no live service.
- [ ] 468. Add a no-mock audit for schema-4 code.
- [ ] 469. Add a secret scan for schema-4 fixtures.
- [ ] 470. Document schema-4 limits and residual risks.

## O2AL — MCP hardening 4 (471–480)

- [ ] 471. Test MCP roots capability negotiated or skipped typed.
- [ ] 472. Test MCP sampling requests rejected by default.
- [ ] 473. Test MCP progress tokens forwarded without blocking.
- [ ] 474. Test MCP elicitation requests fail closed typed.
- [ ] 475. Test MCP batch calls each matched by id independently.
- [ ] 476. Snapshot the MCP-4 decision table.
- [ ] 477. Verify MCP-4 tests use fixture servers only.
- [ ] 478. Add a no-mock audit for MCP-4 code.
- [ ] 479. Add a secret scan for MCP-4 fixtures.
- [ ] 480. Document MCP-4 limits and residual risks.

## O2AM — Toolsets hardening 2 (481–490)

- [ ] 481. Test toolset activation order affects dispatch precedence.
- [ ] 482. Test toolset with overlapping names fenced per session.
- [ ] 483. Test toolset deactivation mid-turn fails closed.
- [ ] 484. Test toolset listing shows only enabled tools.
- [ ] 485. Test toolset import of a duplicate set rejected typed.
- [ ] 486. Snapshot the toolsets-2 decision table.
- [ ] 487. Verify toolsets-2 code has no fake backend.
- [ ] 488. Add a no-mock audit for toolsets-2 code.
- [ ] 489. Add a secret scan for toolsets-2 fixtures.
- [ ] 490. Document toolsets-2 limits and residual risks.

## O2AN — Sixth rollup (491–500)

- [ ] 491. Add an O2AJ–O2AM evidence rollup.
- [ ] 492. Reconcile the O2AE–O2AI rollups with O2AJ–O2AM.
- [ ] 493. List every deferred executable check with its owner.
- [ ] 494. Add a no-mock audit for registry/schema/MCP wave-four code.
- [ ] 495. Add a secret scan for wave-four fixtures.
- [ ] 496. Verify no later-tool schema claims a live backend.
- [ ] 497. Verify no registry test uses a live server.
- [ ] 498. Add a changelog entry for the wave-four edges.
- [ ] 499. Add a static review matrix for tasks 451–500.
- [ ] 500. Add a package acceptance check for wave-four work.

## O2AO — Web hardening 2 (501–510)

- [ ] 501. Test web-fetch content-type sniffing with a cap.
- [ ] 502. Test web-fetch charset fallback to UTF-8 lossy.
- [ ] 503. Test web-fetch with compressed bodies decoded bounded.
- [ ] 504. Test web-fetch link extraction skips scripts.
- [ ] 505. Test web-fetch-2 fixtures replay without network.
- [ ] 506. Snapshot the web-2 decision table.
- [ ] 507. Verify no web code claims a live backend.
- [ ] 508. Add a no-mock audit for web-2 code.
- [ ] 509. Add a secret scan for web-2 fixtures.
- [ ] 510. Document web-2 limits and residual risks.

## O2AP — Browser hardening 2 (511–520)

- [ ] 511. Test browser navigation with blocked hosts typed.
- [ ] 512. Test browser snapshot redacts input values.
- [ ] 513. Test browser click with detached nodes typed.
- [ ] 514. Test browser with dialog auto-dismissal logged.
- [ ] 515. Test browser-2 fixtures replay without a browser.
- [ ] 516. Snapshot the browser-2 decision table.
- [ ] 517. Verify no browser code claims a live backend.
- [ ] 518. Add a no-mock audit for browser-2 code.
- [ ] 519. Add a secret scan for browser-2 fixtures.
- [ ] 520. Document browser-2 limits and residual risks.

## O2AQ — Skill hardening 2 (521–530)

- [ ] 521. Test skill with circular imports rejected typed.
- [ ] 522. Test skill version pinning enforced.
- [ ] 523. Test skill with missing entrypoint rejected typed.
- [ ] 524. Test skill sandbox denies network by default.
- [ ] 525. Test skill-2 fixtures replay without services.
- [ ] 526. Snapshot the skill-2 decision table.
- [ ] 527. Verify no skill code claims a live backend.
- [ ] 528. Add a no-mock audit for skill-2 code.
- [ ] 529. Add a secret scan for skill-2 fixtures.
- [ ] 530. Document skill-2 limits and residual risks.

## O2AR — Delegation hardening 2 (531–540)

- [ ] 531. Test delegation depth reported in metadata.
- [ ] 532. Test delegation with denied subtasks fail closed.
- [ ] 533. Test delegation output schemas validated.
- [ ] 534. Test delegation with timeout cascading typed.
- [ ] 535. Test delegation-2 fixtures replay without services.
- [ ] 536. Snapshot the delegation-2 decision table.
- [ ] 537. Verify no delegation code claims a live backend.
- [ ] 538. Add a no-mock audit for delegation-2 code.
- [ ] 539. Add a secret scan for delegation-2 fixtures.
- [ ] 540. Document delegation-2 limits and residual risks.

## O2AS — Seventh rollup (541–550)

- [ ] 541. Add an O2AO–O2AR evidence rollup.
- [ ] 542. Reconcile the O2AE–O2AN rollups with O2AO–O2AR.
- [ ] 543. List every deferred executable check with its owner.
- [ ] 544. Add a no-mock audit for web/browser/skill/delegation-2 code.
- [ ] 545. Add a secret scan for wave-five fixtures.
- [ ] 546. Verify no later-tool schema claims a live backend.
- [ ] 547. Verify no registry test uses a live server.
- [ ] 548. Add a changelog entry for the wave-five edges.
- [ ] 549. Add a static review matrix for tasks 501–550.
- [ ] 550. Add a package acceptance check for wave-five work.

## O2AT — Registry hardening 5 (551–560)

- [ ] 551. Test registry export includes versions and caps.
- [ ] 552. Test registry diff between snapshots reported.
- [ ] 553. Test registry merge of two sets with conflicts typed.
- [ ] 554. Test registry with reserved tool names rejected.
- [ ] 555. Test registry-5 fixtures replay without services.
- [ ] 556. Snapshot the registry-5 decision table.
- [ ] 557. Verify registry-5 code has no fake backend.
- [ ] 558. Add a no-mock audit for registry-5 code.
- [ ] 559. Add a secret scan for registry-5 fixtures.
- [ ] 560. Document registry-5 limits and residual risks.

## O2AU — Schema hardening 5 (561–570)

- [ ] 561. Test schema with if/then/else branches.
- [ ] 562. Test schema with contains and minContains.
- [ ] 563. Test schema with unevaluatedProperties fenced.
- [ ] 564. Test schema with multiple types in arrays.
- [ ] 565. Test schema-5 fixtures replay without services.
- [ ] 566. Snapshot the schema-5 decision table.
- [ ] 567. Verify schema-5 tests use no live service.
- [ ] 568. Add a no-mock audit for schema-5 code.
- [ ] 569. Add a secret scan for schema-5 fixtures.
- [ ] 570. Document schema-5 limits and residual risks.

## O2AV — MCP hardening 5 (571–580)

- [ ] 571. Test MCP ping keeps idle sessions alive.
- [ ] 572. Test MCP shutdown notifies with a typed event.
- [ ] 573. Test MCP with duplicate ids from servers typed.
- [ ] 574. Test MCP large id values handled.
- [ ] 575. Test MCP-5 fixtures replay with fixture servers.
- [ ] 576. Snapshot the MCP-5 decision table.
- [ ] 577. Verify MCP-5 tests use fixture servers only.
- [ ] 578. Add a no-mock audit for MCP-5 code.
- [ ] 579. Add a secret scan for MCP-5 fixtures.
- [ ] 580. Document MCP-5 limits and residual risks.

## O2AW — Toolsets hardening 3 (581–590)

- [ ] 581. Test toolset profiles for dev, review, and readonly.
- [ ] 582. Test toolset with per-tool rate limits.
- [ ] 583. Test toolset audit log records enable/disable.
- [ ] 584. Test toolset with expired grants revoked.
- [ ] 585. Test toolsets-3 fixtures replay without services.
- [ ] 586. Snapshot the toolsets-3 decision table.
- [ ] 587. Verify toolsets-3 code has no fake backend.
- [ ] 588. Add a no-mock audit for toolsets-3 code.
- [ ] 589. Add a secret scan for toolsets-3 fixtures.
- [ ] 590. Document toolsets-3 limits and residual risks.

## O2AX — Eighth rollup (591–600)

- [ ] 591. Add an O2AT–O2AW evidence rollup.
- [ ] 592. Reconcile the O2AO–O2AS rollups with O2AT–O2AW.
- [ ] 593. List every deferred executable check with its owner.
- [ ] 594. Add a no-mock audit for registry/schema/MCP wave-five code.
- [ ] 595. Add a secret scan for wave-five-b fixtures.
- [ ] 596. Verify no later-tool schema claims a live backend.
- [ ] 597. Verify no registry test uses a live server.
- [ ] 598. Add a changelog entry for the wave-five-b edges.
- [ ] 599. Add a static review matrix for tasks 551–600.
- [ ] 600. Add a package acceptance check for wave-five-b work.

## O2AY — Web hardening 3 (601–610)

- [ ] 601. Test web-fetch with cookie jars disabled by default.
- [ ] 602. Test web-fetch with HSTS honored in fixtures.
- [ ] 603. Test web-fetch with mixed-content blocked typed.
- [ ] 604. Test web-fetch-3 fixtures replay without network.
- [ ] 605. Snapshot the web-3 decision table.
- [ ] 606. Verify no web code claims a live backend.
- [ ] 607. Add a no-mock audit for web-3 code.
- [ ] 608. Add a secret scan for web-3 fixtures.
- [ ] 609. Document web-3 limits and residual risks.
- [ ] 610. Add a changelog entry for the web-3 edges.

## O2AZ — Browser hardening 3 (611–620)

- [ ] 611. Test browser with file-URL access denied.
- [ ] 612. Test browser with download events surfaced typed.
- [ ] 613. Test browser with navigation timeouts typed.
- [ ] 614. Test browser-3 fixtures replay without a browser.
- [ ] 615. Snapshot the browser-3 decision table.
- [ ] 616. Verify no browser code claims a live backend.
- [ ] 617. Add a no-mock audit for browser-3 code.
- [ ] 618. Add a secret scan for browser-3 fixtures.
- [ ] 619. Document browser-3 limits and residual risks.
- [ ] 620. Add a changelog entry for the browser-3 edges.

## O2BA — Skill hardening 3 (621–630)

- [ ] 621. Test skill with resource limits enforced.
- [ ] 622. Test skill with capability grants scoped.
- [ ] 623. Test skill with update checks pinned to versions.
- [ ] 624. Test skill-3 fixtures replay without services.
- [ ] 625. Snapshot the skill-3 decision table.
- [ ] 626. Verify no skill code claims a live backend.
- [ ] 627. Add a no-mock audit for skill-3 code.
- [ ] 628. Add a secret scan for skill-3 fixtures.
- [ ] 629. Document skill-3 limits and residual risks.
- [ ] 630. Add a changelog entry for the skill-3 edges.

## O2BB — Delegation hardening 3 (631–640)

- [ ] 631. Test delegation with fan-out caps enforced.
- [ ] 632. Test delegation with result aggregation ordered.
- [ ] 633. Test delegation with subtask cancellation typed.
- [ ] 634. Test delegation-3 fixtures replay without services.
- [ ] 635. Snapshot the delegation-3 decision table.
- [ ] 636. Verify no delegation code claims a live backend.
- [ ] 637. Add a no-mock audit for delegation-3 code.
- [ ] 638. Add a secret scan for delegation-3 fixtures.
- [ ] 639. Document delegation-3 limits and residual risks.
- [ ] 640. Add a changelog entry for the delegation-3 edges.

## O2BC — Ninth rollup (641–650)

- [ ] 641. Add an O2AY–O2BB evidence rollup.
- [ ] 642. Reconcile the O2AT–O2AX rollups with O2AY–O2BB.
- [ ] 643. List every deferred executable check with its owner.
- [ ] 644. Add a no-mock audit for web/browser/skill/delegation-3 code.
- [ ] 645. Add a secret scan for wave-six fixtures.
- [ ] 646. Verify no later-tool schema claims a live backend.
- [ ] 647. Verify no registry test uses a live server.
- [ ] 648. Add a changelog entry for the wave-six edges.
- [ ] 649. Add a static review matrix for tasks 601–650.
- [ ] 650. Add a package acceptance check for wave-six work.

## O2BD — Registry hardening 6 (651–660)

- [ ] 651. Test registry with case-insensitive name lookup fenced.
- [ ] 652. Test registry with alias resolution one level only.
- [ ] 653. Test registry-6 fixtures replay without services.
- [ ] 654. Snapshot the registry-6 decision table.
- [ ] 655. Verify registry-6 code has no fake backend.
- [ ] 656. Add a no-mock audit for registry-6 code.
- [ ] 657. Add a secret scan for registry-6 fixtures.
- [ ] 658. Document registry-6 limits and residual risks.
- [ ] 659. Verify enablement survives concurrent reloads.
- [ ] 660. Add a changelog entry for the registry-6 edges.

## O2BE — Schema hardening 6 (661–670)

- [ ] 661. Test schema with custom format validators opt-in.
- [ ] 662. Test schema error recovery suggests the closest field.
- [ ] 663. Test schema-6 fixtures replay without services.
- [ ] 664. Snapshot the schema-6 decision table.
- [ ] 665. Verify schema-6 tests use no live service.
- [ ] 666. Add a no-mock audit for schema-6 code.
- [ ] 667. Add a secret scan for schema-6 fixtures.
- [ ] 668. Document schema-6 limits and residual risks.
- [ ] 669. Verify validation never shells out.
- [ ] 670. Add a changelog entry for the schema-6 edges.

## O2BF — MCP hardening 6 (671–680)

- [ ] 671. Test MCP with compression negotiated or skipped.
- [ ] 672. Test MCP with session affinity across reconnects.
- [ ] 673. Test MCP-6 fixtures replay with fixture servers.
- [ ] 674. Snapshot the MCP-6 decision table.
- [ ] 675. Verify MCP-6 tests use fixture servers only.
- [ ] 676. Add a no-mock audit for MCP-6 code.
- [ ] 677. Add a secret scan for MCP-6 fixtures.
- [ ] 678. Document MCP-6 limits and residual risks.
- [ ] 679. Verify no MCP-6 path touches the live network.
- [ ] 680. Add a changelog entry for the MCP-6 edges.

## O2BG — Audit sweep (681–690)

- [ ] 681. Audit all registry error types for typed completeness.
- [ ] 682. Audit all schema caps documented in one table.
- [ ] 683. Audit all MCP timeouts bounded.
- [ ] 684. Audit all fixtures for secret leakage.
- [ ] 685. Audit all later-tool schemas inert.
- [ ] 686. Snapshot the audit-sweep table.
- [ ] 687. Verify no audit target uses a live service.
- [ ] 688. Add a no-mock audit for the audit-sweep itself.
- [ ] 689. Publish the audit-sweep evidence with exact commands.
- [ ] 690. Document audit-sweep limits and residual risks.

## O2BH — Lane completion rollup (691–700)

- [ ] 691. Add an O2BD–O2BG evidence rollup.
- [ ] 692. Reconcile all O2 rollups 1–700.
- [ ] 693. List every deferred executable check with its owner.
- [ ] 694. Add a no-mock audit for all registry and MCP code.
- [ ] 695. Add a secret scan for all registry fixtures.
- [ ] 696. Verify no later-tool schema claims a live backend.
- [ ] 697. Verify no registry test uses a live server.
- [ ] 698. Add a changelog entry for the completion wave.
- [ ] 699. Add a static review matrix for all 700 tasks.
- [ ] 700. Publish the lane completion report for registry and MCP.
