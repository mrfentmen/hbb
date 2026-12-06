# OpenCode-2 — 2500 tasks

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
- [x] 104. Reject a malformed schema before registration.
- [x] 105. Add a compile-time adapter coverage test.
- [x] 106. Assert stable schema property ordering.
- [ ] 107. Document approval metadata on the tool contract.
- [x] 108. Add a capability-to-approval matrix test.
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

- [x] 141. Add a no-Python audit for MCP fixtures.
- [x] 142. Add registry/schema tests to the CI target list.
- [x] 143. Add MCP stdio/HTTP tests to the CI target list.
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

- [x] 171. Reject duplicate toolset members.
- [x] 172. Keep unknown members as explicit blocked entries.
- [x] 173. Reject an empty distribution.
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
- [x] 217. Snapshot validation errors for golden tests.
- [x] 218. Test schema caching with eviction.
- [x] 219. Redact example secrets from schema errors.
- [x] 220. Document schema limits and error taxonomy.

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

## O2BI — Registry duplicates wave 5 (701–710)

- [ ] 701. Test duplicate registration with different schemas rejects typed.
- [ ] 702. Test re-registration with identical schema is idempotent.
- [ ] 703. Test duplicate names across toolsets stay isolated.
- [ ] 704. Test duplicate detection is case-sensitive per contract.
- [ ] 705. Snapshot duplicate fixtures with error shapes.
- [ ] 706. Verify no duplicate test uses a live server.
- [ ] 707. Verify no duplicate test touches the network.
- [ ] 708. Add a no-mock audit for duplicate edge code.
- [ ] 709. Add a secret scan for duplicate fixtures.
- [ ] 710. Document duplicate limits and residual risks.

## O2BJ — Registry aliases wave 5 (711–720)

- [ ] 711. Test alias cycles reject with a typed error.
- [ ] 712. Test alias to unknown tool rejects typed.
- [ ] 713. Test alias chains resolve transitively.
- [ ] 714. Test alias shadowing a real tool rejects typed.
- [ ] 715. Snapshot alias fixtures with resolutions.
- [ ] 716. Verify no alias test uses a live server.
- [ ] 717. Verify no alias test touches the network.
- [ ] 718. Add a no-mock audit for alias edge code.
- [ ] 719. Add a secret scan for alias fixtures.
- [ ] 720. Document alias limits and residual risks.

## O2BK — Registry names wave 5 (721–730)

- [ ] 721. Test empty names reject typed.
- [ ] 722. Test over-limit names reject with the limit value.
- [ ] 723. Test names with slashes reject typed.
- [ ] 724. Test unicode names follow the documented policy.
- [ ] 725. Snapshot name fixtures with verdicts.
- [ ] 726. Verify no name test uses a live server.
- [ ] 727. Verify no name test touches the network.
- [ ] 728. Add a no-mock audit for name edge code.
- [ ] 729. Add a secret scan for name fixtures.
- [ ] 730. Document name limits and residual risks.

## O2BL — Schema unions wave 5 (731–740)

- [ ] 731. Test nested unions validate every branch.
- [ ] 732. Test union with null branch accepts missing optional.
- [ ] 733. Test ambiguous unions report all branch errors.
- [ ] 734. Test union error paths index the failing branch.
- [ ] 735. Snapshot union fixtures with verdicts.
- [ ] 736. Verify no union test uses a live server.
- [ ] 737. Verify no union test touches the network.
- [ ] 738. Add a no-mock audit for union edge code.
- [ ] 739. Add a secret scan for union fixtures.
- [ ] 740. Document union limits and residual risks.

## O2BM — Schema arrays wave 5 (741–750)

- [ ] 741. Test nested-array paths validate item-by-item.
- [ ] 742. Test array length bounds enforce min and max.
- [ ] 743. Test sparse arrays with nulls validate per schema.
- [ ] 744. Test array item errors carry indices.
- [ ] 745. Snapshot array fixtures with verdicts.
- [ ] 746. Verify no array test uses a live server.
- [ ] 747. Verify no array test touches the network.
- [ ] 748. Add a no-mock audit for array edge code.
- [ ] 749. Add a secret scan for array fixtures.
- [ ] 750. Document array limits and residual risks.

## O2BN — Schema objects wave 5 (751–760)

- [ ] 751. Test nested additionalProperties validate recursively.
- [ ] 752. Test unknown properties reject or strip per policy.
- [ ] 753. Test property order preserved in errors.
- [ ] 754. Test required-property chains report full paths.
- [ ] 755. Snapshot object fixtures with verdicts.
- [ ] 756. Verify no object test uses a live server.
- [ ] 757. Verify no object test touches the network.
- [ ] 758. Add a no-mock audit for object edge code.
- [ ] 759. Add a secret scan for object fixtures.
- [ ] 760. Document object limits and residual risks.

## O2BO — Schema bounds wave 5 (761–770)

- [ ] 761. Test numeric bounds clamp or reject per policy.
- [ ] 762. Test string length bounds enforce min and max.
- [ ] 763. Test bound errors name the violated constraint.
- [ ] 764. Test bounds compose across nested schemas.
- [ ] 765. Snapshot bound fixtures with verdicts.
- [ ] 766. Verify no bound test uses a live server.
- [ ] 767. Verify no bound test touches the network.
- [ ] 768. Add a no-mock audit for bound edge code.
- [ ] 769. Add a secret scan for bound fixtures.
- [ ] 770. Document bound limits and residual risks.

## O2BP — Toolsets wave 5 (771–780)

- [ ] 771. Test enable/disable round-trips per session.
- [ ] 772. Test disabled tools block dispatch typed.
- [ ] 773. Test toolset reload preserves session overrides.
- [ ] 774. Test unknown toolset names reject typed.
- [ ] 775. Snapshot toolset fixtures with states.
- [ ] 776. Verify no toolset test uses a live server.
- [ ] 777. Verify no toolset test touches the network.
- [ ] 778. Add a no-mock audit for toolset edge code.
- [ ] 779. Add a secret scan for toolset fixtures.
- [ ] 780. Document toolset limits and residual risks.

## O2BQ — MCP transport wave 5 (781–790)

- [ ] 781. Test version mismatch rejects before handshake.
- [ ] 782. Test id matching pairs responses exactly.
- [ ] 783. Test bounded reads cap frame sizes.
- [ ] 784. Test retry cap stops after N attempts typed.
- [ ] 785. Snapshot MCP transport fixtures.
- [ ] 786. Verify no MCP test uses a live server.
- [ ] 787. Verify no MCP test touches the network.
- [ ] 788. Add a no-mock audit for MCP transport code.
- [ ] 789. Add a secret scan for MCP fixtures.
- [ ] 790. Document MCP transport limits.

## O2BR — MCP stdio wave 5 (791–800)

- [ ] 791. Test child crash surfaces a typed transport error.
- [ ] 792. Test malformed frames reject without panic.
- [ ] 793. Test shutdown closes pipes cleanly.
- [ ] 794. Test concurrent calls multiplex by id.
- [ ] 795. Snapshot stdio fixtures.
- [ ] 796. Verify no stdio test spawns real servers.
- [ ] 797. Verify no stdio test touches the network.
- [ ] 798. Add a no-mock audit for stdio code.
- [ ] 799. Add a secret scan for stdio fixtures.
- [ ] 800. Document stdio limits.

## O2BS — MCP HTTP wave 5 (801–810)

- [ ] 801. Test Streamable HTTP handshake negotiates version.
- [ ] 802. Test reconnect resumes the session typed.
- [ ] 803. Test auth failure maps to McpError typed.
- [ ] 804. Test timeout splits connect vs read.
- [ ] 805. Snapshot HTTP fixtures.
- [ ] 806. Verify no HTTP test uses a live server.
- [ ] 807. Verify no HTTP test needs credentials.
- [ ] 808. Add a no-mock audit for HTTP code.
- [ ] 809. Add a secret scan for HTTP fixtures.
- [ ] 810. Document HTTP limits.

## O2BT — Web fetch wave 5 (811–820)

- [ ] 811. Test redirect chains cap at N hops typed.
- [ ] 812. Test redirect to private IPs denied.
- [ ] 813. Test content-type sniffing bounds reads.
- [ ] 814. Test fetch timeout aborts typed.
- [ ] 815. Snapshot web fixtures.
- [ ] 816. Verify no web test touches the live network.
- [ ] 817. Verify no web test needs credentials.
- [ ] 818. Add a no-mock audit for web code.
- [ ] 819. Add a secret scan for web fixtures.
- [ ] 820. Document web limits.

## O2BU — Browser wave 5 (821–830)

- [ ] 821. Test dialog auto-dismiss policy pinned.
- [ ] 822. Test navigation timeout typed.
- [ ] 823. Test secret fields never logged.
- [ ] 824. Test headless flag always set in tests.
- [ ] 825. Snapshot browser fixtures.
- [ ] 826. Verify no browser test launches a real browser.
- [ ] 827. Verify no browser test touches the network.
- [ ] 828. Add a no-mock audit for browser code.
- [ ] 829. Add a secret scan for browser fixtures.
- [ ] 830. Document browser limits.

## O2BV — Delegation wave 5 (831–840)

- [ ] 831. Test delegation output schema validates strictly.
- [ ] 832. Test nested delegation depth capped.
- [ ] 833. Test delegation errors propagate typed.
- [ ] 834. Test delegation budget enforced.
- [ ] 835. Snapshot delegation fixtures.
- [ ] 836. Verify no delegation test uses a live server.
- [ ] 837. Verify no delegation test touches the network.
- [ ] 838. Add a no-mock audit for delegation code.
- [ ] 839. Add a secret scan for delegation fixtures.
- [ ] 840. Document delegation limits.

## O2BW — Dispatch wave 5 (841–850)

- [ ] 841. Test unknown tool maps to typed dispatch error.
- [ ] 842. Test disabled tool blocks before schema check.
- [ ] 843. Test dispatch timeout cancels typed.
- [ ] 844. Test dispatch records per-tool timings.
- [ ] 845. Snapshot dispatch fixtures.
- [ ] 846. Verify no dispatch test uses a live server.
- [ ] 847. Verify no dispatch test touches the network.
- [ ] 848. Add a no-mock audit for dispatch code.
- [ ] 849. Add a secret scan for dispatch fixtures.
- [ ] 850. Document dispatch limits.

## O2BX — Approval wave 5 (851–860)

- [ ] 851. Test fail-closed matrix denies by default.
- [ ] 852. Test timeout maps to deny with a record.
- [ ] 853. Test prompt-required tools never auto-allow.
- [ ] 854. Test approval audit redacts secrets.
- [ ] 855. Snapshot approval fixtures.
- [ ] 856. Verify no approval test auto-allows.
- [ ] 857. Verify no approval test uses a live server.
- [ ] 858. Add a no-mock audit for approval code.
- [ ] 859. Add a secret scan for approval fixtures.
- [ ] 860. Document approval limits.

## O2BY — Evidence wave 5 (861–870)

- [ ] 861. Test EVIDENCE.md cites every merged pin.
- [ ] 862. Test parity rejections recorded with reasons.
- [ ] 863. Test evidence commands reproduce from main.
- [ ] 864. Test evidence has no live-service claims.
- [ ] 865. Snapshot evidence fixtures.
- [ ] 866. Verify no evidence test needs network.
- [ ] 867. Verify evidence scans clean.
- [ ] 868. Add a no-mock audit for evidence code.
- [ ] 869. Add a secret scan for evidence fixtures.
- [ ] 870. Document evidence limits.

## O2BZ — Wave-5 rollup (871–880)

- [ ] 871. Add an O2BI–O2BY evidence rollup.
- [ ] 872. Reconcile O2BI–O2BY with earlier rollups.
- [ ] 873. List every deferred executable check with its owner.
- [ ] 874. Add a no-mock audit for wave-5 code.
- [ ] 875. Add a secret scan for wave-5 fixtures.
- [ ] 876. Verify no later-tool schema claims a live backend.
- [ ] 877. Verify no registry test uses a live server.
- [ ] 878. Add a changelog entry for wave-5 edges.
- [ ] 879. Add a static review matrix for tasks 701–880.
- [ ] 880. Publish the wave-5 rollup.

## O2DA — Registry versions wave 6 (881–890)

- [ ] 881. Test version bumps migrate stored schemas.
- [ ] 882. Test downgrade refuses with a typed error.
- [ ] 883. Test version matrix snapshot stable.
- [ ] 884. Test unknown versions reject before load.
- [ ] 885. Snapshot version fixtures.
- [ ] 886. Verify no version test uses a live server.
- [ ] 887. Verify no version test touches the network.
- [ ] 888. Add a no-mock audit for version code.
- [ ] 889. Add a secret scan for version fixtures.
- [ ] 890. Document version limits.

## O2DB — Registry capacity wave 6 (891–900)

- [ ] 891. Test capacity cap rejects over-limit registration typed.
- [ ] 892. Test capacity opt-in flag documented.
- [ ] 893. Test capacity counts exact under concurrency.
- [ ] 894. Test capacity errors name current and max.
- [ ] 895. Snapshot capacity fixtures.
- [ ] 896. Verify no capacity test uses a live server.
- [ ] 897. Verify no capacity test touches the network.
- [ ] 898. Add a no-mock audit for capacity code.
- [ ] 899. Add a secret scan for capacity fixtures.
- [ ] 900. Document capacity limits.

## O2DC — Schema refs wave 6 (901–910)

- [ ] 901. Test $ref cycles reject typed.
- [ ] 902. Test deep $ref chains resolve bounded.
- [ ] 903. Test missing $ref targets reject typed.
- [ ] 904. Test $ref errors carry full paths.
- [ ] 905. Snapshot ref fixtures.
- [ ] 906. Verify no ref test uses a live server.
- [ ] 907. Verify no ref test touches the network.
- [ ] 908. Add a no-mock audit for ref code.
- [ ] 909. Add a secret scan for ref fixtures.
- [ ] 910. Document ref limits.

## O2DD — Schema formats wave 6 (911–920)

- [ ] 911. Test date-time format validates strictly.
- [ ] 912. Test unknown formats ignored with a note.
- [ ] 913. Test format errors name the value.
- [ ] 914. Test formats compose with bounds.
- [ ] 915. Snapshot format fixtures.
- [ ] 916. Verify no format test uses a live server.
- [ ] 917. Verify no format test touches the network.
- [ ] 918. Add a no-mock audit for format code.
- [ ] 919. Add a secret scan for format fixtures.
- [ ] 920. Document format limits.

## O2DE — Schema enums wave 6 (921–930)

- [ ] 921. Test large enums validate exactly.
- [ ] 922. Test enum mismatch lists allowed values.
- [ ] 923. Test enums compose inside unions.
- [ ] 924. Test case-sensitive enums documented.
- [ ] 925. Snapshot enum fixtures.
- [ ] 926. Verify no enum test uses a live server.
- [ ] 927. Verify no enum test touches the network.
- [ ] 928. Add a no-mock audit for enum code.
- [ ] 929. Add a secret scan for enum fixtures.
- [ ] 930. Document enum limits.

## O2DF — Toolset distribution wave 6 (931–940)

- [ ] 931. Test empty distribution rejects typed.
- [ ] 932. Test unknown members blocked explicitly.
- [ ] 933. Test duplicate members reject typed.
- [ ] 934. Test distribution snapshot stable.
- [ ] 935. Snapshot distribution fixtures.
- [ ] 936. Verify no distribution test uses a live server.
- [ ] 937. Verify no distribution test touches the network.
- [ ] 938. Add a no-mock audit for distribution code.
- [ ] 939. Add a secret scan for distribution fixtures.
- [ ] 940. Document distribution limits.

## O2DG — Toolset sessions wave 6 (941–950)

- [ ] 941. Test per-session enable lists isolate.
- [ ] 942. Test session close drops overrides.
- [ ] 943. Test concurrent sessions never share state.
- [ ] 944. Test session ids validate typed.
- [ ] 945. Snapshot session fixtures.
- [ ] 946. Verify no session test uses a live server.
- [ ] 947. Verify no session test touches the network.
- [ ] 948. Add a no-mock audit for session code.
- [ ] 949. Add a secret scan for session fixtures.
- [ ] 950. Document session limits.

## O2DH — MCP renegotiation wave 6 (951–960)

- [ ] 951. Test renegotiation keeps session state.
- [ ] 952. Test version downgrade mid-session rejects.
- [ ] 953. Test capability shrink flags removed tools.
- [ ] 954. Test renegotiation audit logged.
- [ ] 955. Snapshot renegotiation fixtures.
- [ ] 956. Verify no renegotiation test uses a live server.
- [ ] 957. Verify no renegotiation test touches the network.
- [ ] 958. Add a no-mock audit for renegotiation code.
- [ ] 959. Add a secret scan for renegotiation fixtures.
- [ ] 960. Document renegotiation limits.

## O2DI — MCP backpressure wave 6 (961–970)

- [ ] 961. Test bounded reads drop with typed errors.
- [ ] 962. Test slow consumers time out typed.
- [ ] 963. Test queue caps reject new calls typed.
- [ ] 964. Test backpressure metrics recorded.
- [ ] 965. Snapshot backpressure fixtures.
- [ ] 966. Verify no backpressure test uses a live server.
- [ ] 967. Verify no backpressure test touches the network.
- [ ] 968. Add a no-mock audit for backpressure code.
- [ ] 969. Add a secret scan for backpressure fixtures.
- [ ] 970. Document backpressure limits.

## O2DJ — Web cache wave 6 (971–980)

- [ ] 971. Test cache TTL honors headers.
- [ ] 972. Test stale cache revalidates or serves typed.
- [ ] 973. Test cache keys exclude credentials.
- [ ] 974. Test cache eviction bounded.
- [ ] 975. Snapshot cache fixtures.
- [ ] 976. Verify no cache test touches the live network.
- [ ] 977. Verify no cache test needs credentials.
- [ ] 978. Add a no-mock audit for web-cache code.
- [ ] 979. Add a secret scan for web-cache fixtures.
- [ ] 980. Document web-cache limits.

## O2DK — Web robots wave 6 (981–990)

- [ ] 981. Test robots.txt respected by default.
- [ ] 982. Test opt-out flag documented.
- [ ] 983. Test crawl delay honored bounded.
- [ ] 984. Test disallowed URLs reject typed.
- [ ] 985. Snapshot robots fixtures.
- [ ] 986. Verify no robots test touches the live network.
- [ ] 987. Verify no robots test needs credentials.
- [ ] 988. Add a no-mock audit for robots code.
- [ ] 989. Add a secret scan for robots fixtures.
- [ ] 990. Document robots limits.

## O2DL — Skill schemas wave 6 (991–1000)

- [ ] 991. Test skill schemas validate strictly.
- [ ] 992. Test hidden definitions documented as gaps.
- [ ] 993. Test skill errors map typed.
- [ ] 994. Test skill timeouts cancel typed.
- [ ] 995. Snapshot skill fixtures.
- [ ] 996. Verify no skill test claims a live backend.
- [ ] 997. Verify no skill test touches the network.
- [ ] 998. Add a no-mock audit for skill code.
- [ ] 999. Add a secret scan for skill fixtures.
- [ ] 1000. Document skill limits.

## O2DM — Composition wave 6 (1001–1010)

- [ ] 1001. Test registry+toolset+MCP compose without cycles.
- [ ] 1002. Test leftover composition edges pinned.
- [ ] 1003. Test composition errors name the layer.
- [ ] 1004. Test composition snapshot stable.
- [ ] 1005. Snapshot composition fixtures.
- [ ] 1006. Verify no composition test uses a live server.
- [ ] 1007. Verify no composition test touches the network.
- [ ] 1008. Add a no-mock audit for composition code.
- [ ] 1009. Add a secret scan for composition fixtures.
- [ ] 1010. Document composition limits.

## O2DN — Golden tables wave 6 (1011–1020)

- [ ] 1011. Test golden tables cover all adapters.
- [ ] 1012. Test table drift fails loudly.
- [ ] 1013. Test table ordering stable.
- [ ] 1014. Test table secrets redacted.
- [ ] 1015. Snapshot golden tables.
- [ ] 1016. Verify no golden test uses a live server.
- [ ] 1017. Verify no golden test touches the network.
- [ ] 1018. Add a no-mock audit for golden code.
- [ ] 1019. Add a secret scan for golden fixtures.
- [ ] 1020. Document golden limits.

## O2DO — Error catalog wave 6 (1021–1030)

- [ ] 1021. Test every McpError maps from a trigger.
- [ ] 1022. Test error codes stable across runs.
- [ ] 1023. Test error messages redact secrets.
- [ ] 1024. Test unknown errors map to a fallback.
- [ ] 1025. Snapshot error catalog fixtures.
- [ ] 1026. Verify no catalog test uses a live server.
- [ ] 1027. Verify no catalog test touches the network.
- [ ] 1028. Add a no-mock audit for catalog code.
- [ ] 1029. Add a secret scan for catalog fixtures.
- [ ] 1030. Document catalog limits.

## O2DP — Perf wave 6 (1031–1040)

- [ ] 1031. Test registry lookup latency within budget.
- [ ] 1032. Test 10k-tool registry stays responsive.
- [ ] 1033. Test schema validation throughput recorded.
- [ ] 1034. Test perf numbers carry machine and date.
- [ ] 1035. Snapshot perf fixtures.
- [ ] 1036. Verify no perf test asserts wall-clock on CI.
- [ ] 1037. Verify no perf test uses a live server.
- [ ] 1038. Add a no-mock audit for perf code.
- [ ] 1039. Add a secret scan for perf fixtures.
- [ ] 1040. Document perf limits.

## O2DQ — Fuzz wave 6 (1041–1050)

- [ ] 1041. Test random schemas never panic validation.
- [ ] 1042. Test random tool names resolve or reject typed.
- [ ] 1043. Test fuzzer corpus checked in with seeds.
- [ ] 1044. Test fuzz time bounded per case.
- [ ] 1045. Snapshot fuzz fixtures.
- [ ] 1046. Verify no fuzz test uses a live server.
- [ ] 1047. Verify no fuzz test touches the network.
- [ ] 1048. Add a no-mock audit for fuzz code.
- [ ] 1049. Add a secret scan for fuzz fixtures.
- [ ] 1050. Document fuzz limits.

## O2DR — Docs wave 6 (1051–1060)

- [ ] 1051. Test every error code has a docs entry.
- [ ] 1052. Test docs examples validate as schemas.
- [ ] 1053. Test broken-link audit covers new docs.
- [ ] 1054. Test task counts reconcile with lane file.
- [ ] 1055. Snapshot docs fixtures.
- [ ] 1056. Verify no docs test needs network.
- [ ] 1057. Verify no docs test needs credentials.
- [ ] 1058. Add a no-mock audit for docs code.
- [ ] 1059. Add a secret scan for docs fixtures.
- [ ] 1060. Document docs limits.

## O2DS — Compat wave 6 (1061–1070)

- [ ] 1061. Test parity with upstream oracle shapes.
- [ ] 1062. Test divergences recorded with reasons.
- [ ] 1063. Test version skew handled typed.
- [ ] 1064. Test platform differences noted.
- [ ] 1065. Snapshot compat fixtures.
- [ ] 1066. Verify no compat test needs live upstream.
- [ ] 1067. Verify no compat test needs credentials.
- [ ] 1068. Add a no-mock audit for compat code.
- [ ] 1069. Add a secret scan for compat fixtures.
- [ ] 1070. Document compat limits.

## O2DT — Hardening wave 6 (1071–1080)

- [ ] 1071. Test TOCTOU re-checks on registry mutations.
- [ ] 1072. Test error paths release all locks.
- [ ] 1073. Test audit records survive rotation.
- [ ] 1074. Test lock poisoning handled typed.
- [ ] 1075. Snapshot hardening fixtures.
- [ ] 1076. Verify no hardening test uses a live server.
- [ ] 1077. Verify no hardening test touches the network.
- [ ] 1078. Add a no-mock audit for hardening code.
- [ ] 1079. Add a secret scan for hardening fixtures.
- [ ] 1080. Document hardening limits.

## O2DU — Rollup wave-6A (1081–1090)

- [ ] 1081. Add an O2DA–O2DT evidence rollup.
- [ ] 1082. Reconcile O2DA–O2DT with earlier rollups.
- [ ] 1083. List every deferred executable check with its owner.
- [ ] 1084. Add a no-mock audit for wave-6A code.
- [ ] 1085. Add a secret scan for wave-6A fixtures.
- [ ] 1086. Verify no later-tool schema claims a live backend.
- [ ] 1087. Verify no registry test uses a live server.
- [ ] 1088. Add a changelog entry for wave-6A edges.
- [ ] 1089. Add a static review matrix for tasks 881–1090.
- [ ] 1090. Publish the wave-6A rollup.

## O2DV — Registry watch wave 6 (1091–1100)

- [ ] 1091. Test registry reload picks up new files.
- [ ] 1092. Test reload with invalid file keeps old state typed.
- [ ] 1093. Test watch coalesces rapid writes.
- [ ] 1094. Test watch cancel stops events.
- [ ] 1095. Snapshot watch fixtures.
- [ ] 1096. Verify no watch test uses a live server.
- [ ] 1097. Verify no watch test touches the network.
- [ ] 1098. Add a no-mock audit for watch code.
- [ ] 1099. Add a secret scan for watch fixtures.
- [ ] 1100. Document watch limits.

## O2DW — Schema cache wave 6 (1101–1110)

- [ ] 1101. Test compiled-schema cache hits identical.
- [ ] 1102. Test cache invalidates on registry reload.
- [ ] 1103. Test cache memory bounded.
- [ ] 1104. Test cache bypass flag documented.
- [ ] 1105. Snapshot cache fixtures.
- [ ] 1106. Verify no cache test uses a live server.
- [ ] 1107. Verify no cache test touches the network.
- [ ] 1108. Add a no-mock audit for cache code.
- [ ] 1109. Add a secret scan for cache fixtures.
- [ ] 1110. Document cache limits.

## O2DX — MCP auth wave 6 (1111–1120)

- [ ] 1111. Test missing credentials reject before connect.
- [ ] 1112. Test wrong credentials map to McpError typed.
- [ ] 1113. Test credential rotation without restart.
- [ ] 1114. Test credentials never logged.
- [ ] 1115. Snapshot auth fixtures redacted.
- [ ] 1116. Verify no auth test uses real credentials.
- [ ] 1117. Verify no auth test uses a live server.
- [ ] 1118. Add a no-mock audit for auth code.
- [ ] 1119. Add a secret scan for auth fixtures.
- [ ] 1120. Document auth limits.

## O2DY — MCP proxy wave 6 (1121–1130)

- [ ] 1121. Test proxy env honored per policy.
- [ ] 1122. Test proxy bypass for local addresses.
- [ ] 1123. Test proxy auth redacted in errors.
- [ ] 1124. Test no-proxy without env direct-connects.
- [ ] 1125. Snapshot proxy fixtures.
- [ ] 1126. Verify no proxy test uses a live server.
- [ ] 1127. Verify no proxy test needs credentials.
- [ ] 1128. Add a no-mock audit for proxy code.
- [ ] 1129. Add a secret scan for proxy fixtures.
- [ ] 1130. Document proxy limits.

## O2DZ — Rollup wave-6B (1131–1140)

- [ ] 1131. Add an O2DV–O2DY evidence rollup.
- [ ] 1132. Reconcile O2DV–O2DY with the wave-6A rollup.
- [ ] 1133. List every deferred executable check with its owner.
- [ ] 1134. Add a no-mock audit for wave-6B code.
- [ ] 1135. Add a secret scan for wave-6B fixtures.
- [ ] 1136. Verify no later-tool schema claims a live backend.
- [ ] 1137. Verify no registry test uses a live server.
- [ ] 1138. Add a changelog entry for wave-6B edges.
- [ ] 1139. Add a static review matrix for tasks 1111–1140.
- [ ] 1140. Publish the wave-6B rollup.

## O2EA — Registry import wave 7 (1141–1150)

- [ ] 1141. Test import rejects malformed JSON typed.
- [ ] 1142. Test import with unknown fields documented.
- [ ] 1143. Test import preserves registration order.
- [ ] 1144. Test import-then-export round-trips.
- [ ] 1145. Snapshot import fixtures.
- [ ] 1146. Verify no import test uses a live server.
- [ ] 1147. Verify no import test touches the network.
- [ ] 1148. Add a no-mock audit for import code.
- [ ] 1149. Add a secret scan for import fixtures.
- [ ] 1150. Document import limits.

## O2EB — Registry export wave 7 (1151–1160)

- [ ] 1151. Test export schema versioned.
- [ ] 1152. Test export redacts secrets.
- [ ] 1153. Test export with empty registry valid.
- [ ] 1154. Test export stable key order.
- [ ] 1155. Snapshot export fixtures.
- [ ] 1156. Verify no export test uses a live server.
- [ ] 1157. Verify no export test touches the network.
- [ ] 1158. Add a no-mock audit for export code.
- [ ] 1159. Add a secret scan for export fixtures.
- [ ] 1160. Document export limits.

## O2EC — Schema const wave 7 (1161–1170)

- [ ] 1161. Test const values validate exactly.
- [ ] 1162. Test const mismatch reports expected.
- [ ] 1163. Test const composes inside objects.
- [ ] 1164. Test const with null handled.
- [ ] 1165. Snapshot const fixtures.
- [ ] 1166. Verify no const test uses a live server.
- [ ] 1167. Verify no const test touches the network.
- [ ] 1168. Add a no-mock audit for const code.
- [ ] 1169. Add a secret scan for const fixtures.
- [ ] 1170. Document const limits.

## O2ED — Schema if-then wave 7 (1171–1180)

- [ ] 1171. Test conditional branches validate.
- [ ] 1172. Test else-branch fallback validated.
- [ ] 1173. Test condition errors carry paths.
- [ ] 1174. Test nesting depth bounded.
- [ ] 1175. Snapshot conditional fixtures.
- [ ] 1176. Verify no conditional test uses a live server.
- [ ] 1177. Verify no conditional test touches the network.
- [ ] 1178. Add a no-mock audit for conditional code.
- [ ] 1179. Add a secret scan for conditional fixtures.
- [ ] 1180. Document conditional limits.

## O2EE — Schema pattern wave 7 (1181–1190)

- [ ] 1181. Test patternProperties validate matches.
- [ ] 1182. Test invalid regex rejects typed.
- [ ] 1183. Test catastrophic patterns time out typed.
- [ ] 1184. Test pattern errors name the key.
- [ ] 1185. Snapshot pattern fixtures.
- [ ] 1186. Verify no pattern test uses a live server.
- [ ] 1187. Verify no pattern test touches the network.
- [ ] 1188. Add a no-mock audit for pattern code.
- [ ] 1189. Add a secret scan for pattern fixtures.
- [ ] 1190. Document pattern limits.

## O2EF — Toolset defaults wave 7 (1191–1200)

- [ ] 1191. Test default toolset defined and pinned.
- [ ] 1192. Test empty session falls back to default.
- [ ] 1193. Test default changes versioned.
- [ ] 1194. Test default snapshot stable.
- [ ] 1195. Snapshot default fixtures.
- [ ] 1196. Verify no default test uses a live server.
- [ ] 1197. Verify no default test touches the network.
- [ ] 1198. Add a no-mock audit for default code.
- [ ] 1199. Add a secret scan for default fixtures.
- [ ] 1200. Document default limits.

## O2EG — Toolset audit wave 7 (1201–1210)

- [ ] 1201. Test every enable/disable emits audit.
- [ ] 1202. Test audit redacts tool args.
- [ ] 1203. Test audit rotation caps size.
- [ ] 1204. Test audit readback filters by session.
- [ ] 1205. Snapshot audit fixtures.
- [ ] 1206. Verify no audit test writes real secrets.
- [ ] 1207. Verify no audit test uses a live server.
- [ ] 1208. Add a no-mock audit for toolset-audit code.
- [ ] 1209. Add a secret scan for toolset-audit fixtures.
- [ ] 1210. Document toolset-audit limits.

## O2EH — MCP batch wave 7 (1211–1220)

- [ ] 1211. Test batch calls multiplex by id.
- [ ] 1212. Test partial failures report per-call.
- [ ] 1213. Test batch cancel stops pending.
- [ ] 1214. Test batch size capped typed.
- [ ] 1215. Snapshot batch fixtures.
- [ ] 1216. Verify no batch test uses a live server.
- [ ] 1217. Verify no batch test touches the network.
- [ ] 1218. Add a no-mock audit for batch code.
- [ ] 1219. Add a secret scan for batch fixtures.
- [ ] 1220. Document batch limits.

## O2EI — MCP pins wave 7 (1221–1230)

- [ ] 1221. Test pinned versions negotiate exactly.
- [ ] 1222. Test pin drift fails loudly.
- [ ] 1223. Test pins recorded with dates.
- [ ] 1224. Test pin update procedure documented.
- [ ] 1225. Snapshot pin fixtures.
- [ ] 1226. Verify no pin test uses a live server.
- [ ] 1227. Verify no pin test touches the network.
- [ ] 1228. Add a no-mock audit for pin code.
- [ ] 1229. Add a secret scan for pin fixtures.
- [ ] 1230. Document pin limits.

## O2EJ — Web headers wave 7 (1231–1240)

- [ ] 1231. Test sensitive headers stripped from logs.
- [ ] 1232. Test header size capped typed.
- [ ] 1233. Test duplicate headers resolve documented.
- [ ] 1234. Test header errors typed.
- [ ] 1235. Snapshot header fixtures redacted.
- [ ] 1236. Verify no header test touches the live network.
- [ ] 1237. Verify no header test needs credentials.
- [ ] 1238. Add a no-mock audit for header code.
- [ ] 1239. Add a secret scan for header fixtures.
- [ ] 1240. Document header limits.

## O2EK — Web forms wave 7 (1241–1250)

- [ ] 1241. Test form encoding validates strictly.
- [ ] 1242. Test file uploads cap size typed.
- [ ] 1243. Test form secrets never logged.
- [ ] 1244. Test malformed forms reject typed.
- [ ] 1245. Snapshot form fixtures.
- [ ] 1246. Verify no form test touches the live network.
- [ ] 1247. Verify no form test needs credentials.
- [ ] 1248. Add a no-mock audit for form code.
- [ ] 1249. Add a secret scan for form fixtures.
- [ ] 1250. Document form limits.

## O2EL — Skill timeouts wave 7 (1251–1260)

- [ ] 1251. Test skill timeout cancels typed.
- [ ] 1252. Test partial skill output preserved with flags.
- [ ] 1253. Test timeout budget per skill documented.
- [ ] 1254. Test timeout errors name the skill.
- [ ] 1255. Snapshot skill-timeout fixtures.
- [ ] 1256. Verify no skill test claims a live backend.
- [ ] 1257. Verify no skill test touches the network.
- [ ] 1258. Add a no-mock audit for skill-timeout code.
- [ ] 1259. Add a secret scan for skill-timeout fixtures.
- [ ] 1260. Document skill-timeout limits.

## O2EM — Rollup wave-7A (1261–1270)

- [ ] 1261. Add an O2EA–O2EL evidence rollup.
- [ ] 1262. Reconcile O2EA–O2EL with earlier rollups.
- [ ] 1263. List every deferred executable check with its owner.
- [ ] 1264. Add a no-mock audit for wave-7A code.
- [ ] 1265. Add a secret scan for wave-7A fixtures.
- [ ] 1266. Verify no later-tool schema claims a live backend.
- [ ] 1267. Verify no registry test uses a live server.
- [ ] 1268. Add a changelog entry for wave-7A edges.
- [ ] 1269. Add a static review matrix for tasks 1141–1270.
- [ ] 1270. Publish the wave-7A rollup.

## O2EN — Delegation depth wave 7 (1271–1280)

- [ ] 1271. Test max depth enforced typed.
- [ ] 1272. Test depth counter resets per root call.
- [ ] 1273. Test depth errors name the chain.
- [ ] 1274. Test depth with budget composes.
- [ ] 1275. Snapshot depth fixtures.
- [ ] 1276. Verify no depth test uses a live server.
- [ ] 1277. Verify no depth test touches the network.
- [ ] 1278. Add a no-mock audit for depth code.
- [ ] 1279. Add a secret scan for depth fixtures.
- [ ] 1280. Document depth limits.

## O2EO — Dispatch metrics wave 7 (1281–1290)

- [ ] 1281. Test per-tool latency recorded.
- [ ] 1282. Test error rates counted by code.
- [ ] 1283. Test metrics endpoint redacts args.
- [ ] 1284. Test metric overflow saturates typed.
- [ ] 1285. Snapshot metrics fixtures.
- [ ] 1286. Verify no metrics test uses a live server.
- [ ] 1287. Verify no metrics test touches the network.
- [ ] 1288. Add a no-mock audit for metrics code.
- [ ] 1289. Add a secret scan for metrics fixtures.
- [ ] 1290. Document metrics limits.

## O2EP — Approval scoped wave 7 (1291–1300)

- [ ] 1291. Test per-tool approval policies pinned.
- [ ] 1292. Test scope narrowing never widens.
- [ ] 1293. Test policy conflicts deny by default.
- [ ] 1294. Test policy audit logged.
- [ ] 1295. Snapshot scoped-approval fixtures.
- [ ] 1296. Verify no scoped test auto-allows.
- [ ] 1297. Verify no scoped test uses a live server.
- [ ] 1298. Add a no-mock audit for scoped code.
- [ ] 1299. Add a secret scan for scoped fixtures.
- [ ] 1300. Document scoped limits.

## O2EQ — Approval expiry wave 7 (1301–1310)

- [ ] 1301. Test approvals expire after TTL typed.
- [ ] 1302. Test expired approval denies silently.
- [ ] 1303. Test TTL configurable per tool.
- [ ] 1304. Test expiry with frozen clock deterministic.
- [ ] 1305. Snapshot expiry fixtures.
- [ ] 1306. Verify no expiry test depends on wall clock.
- [ ] 1307. Verify no expiry test uses a live server.
- [ ] 1308. Add a no-mock audit for expiry code.
- [ ] 1309. Add a secret scan for expiry fixtures.
- [ ] 1310. Document expiry limits.

## O2ER — Evidence par wave 7 (1311–1320)

- [ ] 1311. Test evidence cites exact commits.
- [ ] 1312. Test stale cites flagged.
- [ ] 1313. Test evidence has no live claims.
- [ ] 1314. Test evidence scans clean.
- [ ] 1315. Snapshot evidence-par fixtures.
- [ ] 1316. Verify no evidence test needs network.
- [ ] 1317. Verify evidence scans clean.
- [ ] 1318. Add a no-mock audit for evidence-par code.
- [ ] 1319. Add a secret scan for evidence-par fixtures.
- [ ] 1320. Document evidence-par limits.

## O2ES — Registry multi wave 7 (1321–1330)

- [ ] 1321. Test multi-registry merge deterministic.
- [ ] 1322. Test merge conflicts reject typed.
- [ ] 1323. Test merge preserves provenance.
- [ ] 1324. Test merge snapshot stable.
- [ ] 1325. Snapshot multi fixtures.
- [ ] 1326. Verify no multi test uses a live server.
- [ ] 1327. Verify no multi test touches the network.
- [ ] 1328. Add a no-mock audit for multi code.
- [ ] 1329. Add a secret scan for multi fixtures.
- [ ] 1330. Document multi limits.

## O2ET — Rollup wave-7B (1331–1340)

- [ ] 1331. Add an O2EN–O2ES evidence rollup.
- [ ] 1332. Reconcile O2EN–O2ES with the wave-7A rollup.
- [ ] 1333. List every deferred executable check with its owner.
- [ ] 1334. Add a no-mock audit for wave-7B code.
- [ ] 1335. Add a secret scan for wave-7B fixtures.
- [ ] 1336. Verify no later-tool schema claims a live backend.
- [ ] 1337. Verify no registry test uses a live server.
- [ ] 1338. Add a changelog entry for wave-7B edges.
- [ ] 1339. Add a static review matrix for tasks 1271–1340.
- [ ] 1340. Publish the wave-7B rollup.

## O2EU — Schema oneOf wave 8 (1341–1350)

- [ ] 1341. Test oneOf exactly-one enforced.
- [ ] 1342. Test zero-match errors list branches.
- [ ] 1343. Test multi-match errors name all.
- [ ] 1344. Test oneOf composes with required.
- [ ] 1345. Snapshot oneOf fixtures.
- [ ] 1346. Verify no oneOf test uses a live server.
- [ ] 1347. Verify no oneOf test touches the network.
- [ ] 1348. Add a no-mock audit for oneOf code.
- [ ] 1349. Add a secret scan for oneOf fixtures.
- [ ] 1350. Document oneOf limits.

## O2EV — Schema not wave 8 (1351–1360)

- [ ] 1351. Test not-schemas reject matches.
- [ ] 1352. Test double negation validates.
- [ ] 1353. Test not errors name the schema.
- [ ] 1354. Test not composes with allOf.
- [ ] 1355. Snapshot not fixtures.
- [ ] 1356. Verify no not test uses a live server.
- [ ] 1357. Verify no not test touches the network.
- [ ] 1358. Add a no-mock audit for not code.
- [ ] 1359. Add a secret scan for not fixtures.
- [ ] 1360. Document not limits.

## O2EW — Schema deps wave 8 (1361–1370)

- [ ] 1361. Test dependentRequired enforced.
- [ ] 1362. Test dependentSchemas validate.
- [ ] 1363. Test missing deps report paths.
- [ ] 1364. Test deps compose with conditionals.
- [ ] 1365. Snapshot deps fixtures.
- [ ] 1366. Verify no deps test uses a live server.
- [ ] 1367. Verify no deps test touches the network.
- [ ] 1368. Add a no-mock audit for deps code.
- [ ] 1369. Add a secret scan for deps fixtures.
- [ ] 1370. Document deps limits.

## O2EX — Toolset quota wave 8 (1371–1380)

- [ ] 1371. Test per-tool call quotas enforced.
- [ ] 1372. Test quota exhaustion errors typed.
- [ ] 1373. Test quota reset per session.
- [ ] 1374. Test quota audit logged.
- [ ] 1375. Snapshot quota fixtures.
- [ ] 1376. Verify no quota test uses a live server.
- [ ] 1377. Verify no quota test touches the network.
- [ ] 1378. Add a no-mock audit for quota code.
- [ ] 1379. Add a secret scan for quota fixtures.
- [ ] 1380. Document quota limits.

## O2EY — MCP stream wave 8 (1381–1390)

- [ ] 1381. Test stream resume after drop typed.
- [ ] 1382. Test stream gaps detected.
- [ ] 1383. Test stream backfill bounded.
- [ ] 1384. Test stream errors typed per frame.
- [ ] 1385. Snapshot stream fixtures.
- [ ] 1386. Verify no stream test uses a live server.
- [ ] 1387. Verify no stream test touches the network.
- [ ] 1388. Add a no-mock audit for stream code.
- [ ] 1389. Add a secret scan for stream fixtures.
- [ ] 1390. Document stream limits.

## O2EZ — Rollup wave-8A (1391–1400)

- [ ] 1391. Add an O2EU–O2EY evidence rollup.
- [ ] 1392. Reconcile O2EU–O2EY with earlier rollups.
- [ ] 1393. List every deferred executable check with its owner.
- [ ] 1394. Add a no-mock audit for wave-8A code.
- [ ] 1395. Add a secret scan for wave-8A fixtures.
- [ ] 1396. Verify no later-tool schema claims a live backend.
- [ ] 1397. Verify no registry test uses a live server.
- [ ] 1398. Add a changelog entry for wave-8A edges.
- [ ] 1399. Add a static review matrix for tasks 1341–1400.
- [ ] 1400. Publish the wave-8A rollup.

## O2FA — Schema allOf wave 8 (1401–1410)

- [ ] 1401. Test allOf merges properties.
- [ ] 1402. Test conflicting allOf rejects typed.
- [ ] 1403. Test allOf errors aggregate paths.
- [ ] 1404. Test allOf with refs resolves.
- [ ] 1405. Snapshot allOf fixtures.
- [ ] 1406. Verify no allOf test uses a live server.
- [ ] 1407. Verify no allOf test touches the network.
- [ ] 1408. Add a no-mock audit for allOf code.
- [ ] 1409. Add a secret scan for allOf fixtures.
- [ ] 1410. Document allOf limits.

## O2FB — Registry search wave 8 (1411–1420)

- [ ] 1411. Test search by name substring.
- [ ] 1412. Test search with capability filter.
- [ ] 1413. Test search ranking deterministic.
- [ ] 1414. Test search with no index typed empty.
- [ ] 1415. Snapshot search fixtures.
- [ ] 1416. Verify no search test uses a live server.
- [ ] 1417. Verify no search test touches the network.
- [ ] 1418. Add a no-mock audit for search code.
- [ ] 1419. Add a secret scan for search fixtures.
- [ ] 1420. Document search limits.

## O2FC — Toolset templates wave 8 (1421–1430)

- [ ] 1421. Test template instantiation validates.
- [ ] 1422. Test unknown template vars reject typed.
- [ ] 1423. Test template defaults documented.
- [ ] 1424. Test template snapshot stable.
- [ ] 1425. Snapshot template fixtures.
- [ ] 1426. Verify no template test uses a live server.
- [ ] 1427. Verify no template test touches the network.
- [ ] 1428. Add a no-mock audit for template code.
- [ ] 1429. Add a secret scan for template fixtures.
- [ ] 1430. Document template limits.

## O2FD — MCP logging wave 8 (1431–1440)

- [ ] 1431. Test log capture redacts secrets.
- [ ] 1432. Test log levels filter correctly.
- [ ] 1433. Test log rotation caps size.
- [ ] 1434. Test log readback per session.
- [ ] 1435. Snapshot logging fixtures.
- [ ] 1436. Verify no logging test writes real secrets.
- [ ] 1437. Verify no logging test uses a live server.
- [ ] 1438. Add a no-mock audit for logging code.
- [ ] 1439. Add a secret scan for logging fixtures.
- [ ] 1440. Document logging limits.

## O2FE — Web extract wave 8 (1441–1450)

- [ ] 1441. Test readability extraction bounded.
- [ ] 1442. Test extraction strips scripts.
- [ ] 1443. Test extraction caps output typed.
- [ ] 1444. Test extraction errors typed.
- [ ] 1445. Snapshot extraction fixtures.
- [ ] 1446. Verify no extraction test touches live network.
- [ ] 1447. Verify no extraction test needs credentials.
- [ ] 1448. Add a no-mock audit for extraction code.
- [ ] 1449. Add a secret scan for extraction fixtures.
- [ ] 1450. Document extraction limits.

## O2FF — Browser tabs wave 8 (1451–1460)

- [ ] 1451. Test tab open/close lifecycle.
- [ ] 1452. Test tab isolation enforced.
- [ ] 1453. Test tab timeout typed.
- [ ] 1454. Test tab secrets never logged.
- [ ] 1455. Snapshot tab fixtures.
- [ ] 1456. Verify no tab test launches a real browser.
- [ ] 1457. Verify no tab test touches the network.
- [ ] 1458. Add a no-mock audit for tab code.
- [ ] 1459. Add a secret scan for tab fixtures.
- [ ] 1460. Document tab limits.

## O2FG — Delegation cache wave 8 (1461–1470)

- [ ] 1461. Test delegation cache hits identical.
- [ ] 1462. Test cache invalidates on schema change.
- [ ] 1463. Test cache memory bounded.
- [ ] 1464. Test cache bypass documented.
- [ ] 1465. Snapshot delegation-cache fixtures.
- [ ] 1466. Verify no delegation test uses a live server.
- [ ] 1467. Verify no delegation test touches the network.
- [ ] 1468. Add a no-mock audit for delegation-cache code.
- [ ] 1469. Add a secret scan for delegation-cache fixtures.
- [ ] 1470. Document delegation-cache limits.

## O2FH — Rollup wave-8B (1471–1480)

- [ ] 1471. Add an O2FA–O2FG evidence rollup.
- [ ] 1472. Reconcile O2FA–O2FG with the wave-8A rollup.
- [ ] 1473. List every deferred executable check with its owner.
- [ ] 1474. Add a no-mock audit for wave-8B code.
- [ ] 1475. Add a secret scan for wave-8B fixtures.
- [ ] 1476. Verify no later-tool schema claims a live backend.
- [ ] 1477. Verify no registry test uses a live server.
- [ ] 1478. Add a changelog entry for wave-8B edges.
- [ ] 1479. Add a static review matrix for tasks 1401–1480.
- [ ] 1480. Publish the wave-8B rollup.

## O2FI — Schema anchors wave 9 (1481–1490)

- [ ] 1481. Test $anchor resolution scoped.
- [ ] 1482. Test duplicate anchors reject typed.
- [ ] 1483. Test anchor errors carry paths.
- [ ] 1484. Test anchors compose with refs.
- [ ] 1485. Snapshot anchor fixtures.
- [ ] 1486. Verify no anchor test uses a live server.
- [ ] 1487. Verify no anchor test touches the network.
- [ ] 1488. Add a no-mock audit for anchor code.
- [ ] 1489. Add a secret scan for anchor fixtures.
- [ ] 1490. Document anchor limits.

## O2FJ — Schema vocab wave 9 (1491–1500)

- [ ] 1491. Test unknown vocabularies ignored with note.
- [ ] 1492. Test vocab flags documented.
- [ ] 1493. Test vocab errors typed.
- [ ] 1494. Test vocab snapshot stable.
- [ ] 1495. Snapshot vocab fixtures.
- [ ] 1496. Verify no vocab test uses a live server.
- [ ] 1497. Verify no vocab test touches the network.
- [ ] 1498. Add a no-mock audit for vocab code.
- [ ] 1499. Add a secret scan for vocab fixtures.
- [ ] 1500. Document vocab limits.

## O2FK — Registry sign wave 9 (1501–1510)

- [ ] 1501. Test signature verification on import.
- [ ] 1502. Test bad signatures reject typed.
- [ ] 1503. Test unsigned imports flagged.
- [ ] 1504. Test key rotation documented.
- [ ] 1505. Snapshot sign fixtures.
- [ ] 1506. Verify no sign test uses real keys.
- [ ] 1507. Verify no sign test uses a live server.
- [ ] 1508. Add a no-mock audit for sign code.
- [ ] 1509. Add a secret scan for sign fixtures.
- [ ] 1510. Document sign limits.

## O2FL — Toolset share wave 9 (1511–1520)

- [ ] 1511. Test shared toolsets read-only.
- [ ] 1512. Test mutation of shared rejects typed.
- [ ] 1513. Test share versioning pinned.
- [ ] 1514. Test share audit logged.
- [ ] 1515. Snapshot share fixtures.
- [ ] 1516. Verify no share test uses a live server.
- [ ] 1517. Verify no share test touches the network.
- [ ] 1518. Add a no-mock audit for share code.
- [ ] 1519. Add a secret scan for share fixtures.
- [ ] 1520. Document share limits.

## O2FM — MCP resume wave 9 (1521–1530)

- [ ] 1521. Test session resume restores tools.
- [ ] 1522. Test resume with stale id errors typed.
- [ ] 1523. Test resume preserves approvals.
- [ ] 1524. Test resume audit logged.
- [ ] 1525. Snapshot resume fixtures.
- [ ] 1526. Verify no resume test uses a live server.
- [ ] 1527. Verify no resume test touches the network.
- [ ] 1528. Add a no-mock audit for resume code.
- [ ] 1529. Add a secret scan for resume fixtures.
- [ ] 1530. Document resume limits.

## O2FN — MCP quota wave 9 (1531–1540)

- [ ] 1531. Test per-method quotas enforced.
- [ ] 1532. Test quota errors typed with retry-after.
- [ ] 1533. Test quota reset documented.
- [ ] 1534. Test quota metrics recorded.
- [ ] 1535. Snapshot quota fixtures.
- [ ] 1536. Verify no quota test uses a live server.
- [ ] 1537. Verify no quota test touches the network.
- [ ] 1538. Add a no-mock audit for quota code.
- [ ] 1539. Add a secret scan for quota fixtures.
- [ ] 1540. Document quota limits.

## O2FO — Web snapshot wave 9 (1541–1550)

- [ ] 1541. Test snapshot format versioned.
- [ ] 1542. Test snapshot redacts secrets.
- [ ] 1543. Test snapshot diff lists changes.
- [ ] 1544. Test snapshot errors typed.
- [ ] 1545. Snapshot web-snapshot fixtures.
- [ ] 1546. Verify no snapshot test touches live network.
- [ ] 1547. Verify no snapshot test needs credentials.
- [ ] 1548. Add a no-mock audit for web-snapshot code.
- [ ] 1549. Add a secret scan for web-snapshot fixtures.
- [ ] 1550. Document web-snapshot limits.

## O2FP — Rollup wave-9A (1551–1560)

- [ ] 1551. Add an O2FI–O2FO evidence rollup.
- [ ] 1552. Reconcile O2FI–O2FO with earlier rollups.
- [ ] 1553. List every deferred executable check with its owner.
- [ ] 1554. Add a no-mock audit for wave-9A code.
- [ ] 1555. Add a secret scan for wave-9A fixtures.
- [ ] 1556. Verify no later-tool schema claims a live backend.
- [ ] 1557. Verify no registry test uses a live server.
- [ ] 1558. Add a changelog entry for wave-9A edges.
- [ ] 1559. Add a static review matrix for tasks 1481–1560.
- [ ] 1560. Publish the wave-9A rollup.

## O2FQ — Browser forms wave 9 (1561–1570)

- [ ] 1561. Test form fill never logs secrets.
- [ ] 1562. Test submit timeout typed.
- [ ] 1563. Test file inputs cap size.
- [ ] 1564. Test form audit redacted.
- [ ] 1565. Snapshot form fixtures.
- [ ] 1566. Verify no form test launches a real browser.
- [ ] 1567. Verify no form test touches the network.
- [ ] 1568. Add a no-mock audit for form code.
- [ ] 1569. Add a secret scan for form fixtures.
- [ ] 1570. Document form limits.

## O2FR — Browser console wave 9 (1571–1580)

- [ ] 1571. Test console capture bounded.
- [ ] 1572. Test console secrets redacted.
- [ ] 1573. Test console errors typed.
- [ ] 1574. Test console overflow drops oldest.
- [ ] 1575. Snapshot console fixtures.
- [ ] 1576. Verify no console test launches a real browser.
- [ ] 1577. Verify no console test touches the network.
- [ ] 1578. Add a no-mock audit for console code.
- [ ] 1579. Add a secret scan for console fixtures.
- [ ] 1580. Document console limits.

## O2FS — Delegation trace wave 9 (1581–1590)

- [ ] 1581. Test trace ids propagate end to end.
- [ ] 1582. Test trace redacts secrets.
- [ ] 1583. Test trace rotation caps size.
- [ ] 1584. Test trace readback per session.
- [ ] 1585. Snapshot trace fixtures.
- [ ] 1586. Verify no trace test uses a live server.
- [ ] 1587. Verify no trace test touches the network.
- [ ] 1588. Add a no-mock audit for trace code.
- [ ] 1589. Add a secret scan for trace fixtures.
- [ ] 1590. Document trace limits.

## O2FT — Dispatch chain wave 9 (1591–1600)

- [ ] 1591. Test chained dispatch preserves order.
- [ ] 1592. Test chain failure aborts typed.
- [ ] 1593. Test chain budget enforced.
- [ ] 1594. Test chain audit logged.
- [ ] 1595. Snapshot chain fixtures.
- [ ] 1596. Verify no chain test uses a live server.
- [ ] 1597. Verify no chain test touches the network.
- [ ] 1598. Add a no-mock audit for chain code.
- [ ] 1599. Add a secret scan for chain fixtures.
- [ ] 1600. Document chain limits.

## O2FU — Approval log wave 9 (1601–1610)

- [ ] 1601. Test approval log append-only.
- [ ] 1602. Test log tamper detected typed.
- [ ] 1603. Test log rotation preserves head.
- [ ] 1604. Test log readback redacts secrets.
- [ ] 1605. Snapshot approval-log fixtures.
- [ ] 1606. Verify no approval-log test auto-allows.
- [ ] 1607. Verify no approval-log test uses a live server.
- [ ] 1608. Add a no-mock audit for approval-log code.
- [ ] 1609. Add a secret scan for approval-log fixtures.
- [ ] 1610. Document approval-log limits.

## O2FV — Evidence sign wave 9 (1611–1620)

- [ ] 1611. Test evidence signatures verify.
- [ ] 1612. Test bad signatures reject typed.
- [ ] 1613. Test evidence timestamps recorded.
- [ ] 1614. Test evidence chain ordered.
- [ ] 1615. Snapshot evidence-sign fixtures.
- [ ] 1616. Verify no evidence test needs network.
- [ ] 1617. Verify evidence scans clean.
- [ ] 1618. Add a no-mock audit for evidence-sign code.
- [ ] 1619. Add a secret scan for evidence-sign fixtures.
- [ ] 1620. Document evidence-sign limits.

## O2FW — Registry final wave 9 (1621–1630)

- [ ] 1621. Test all registry errors carry stable codes.
- [ ] 1622. Test registry docs cover every error.
- [ ] 1623. Test registry snapshot byte-stable.
- [ ] 1624. Test registry fuzz never panics.
- [ ] 1625. Snapshot final registry fixtures.
- [ ] 1626. Verify no final test uses a live server.
- [ ] 1627. Verify no final test touches the network.
- [ ] 1628. Add a no-mock audit for final registry code.
- [ ] 1629. Add a secret scan for final registry fixtures.
- [ ] 1630. Document final registry limits.

## O2FX — Rollup wave-9B (1631–1640)

- [ ] 1631. Add an O2FQ–O2FW evidence rollup.
- [ ] 1632. Reconcile O2FQ–O2FW with the wave-9A rollup.
- [ ] 1633. List every deferred executable check with its owner.
- [ ] 1634. Add a no-mock audit for wave-9B code.
- [ ] 1635. Add a secret scan for wave-9B fixtures.
- [ ] 1636. Verify no later-tool schema claims a live backend.
- [ ] 1637. Verify no registry test uses a live server.
- [ ] 1638. Add a changelog entry for wave-9B edges.
- [ ] 1639. Add a static review matrix for tasks 1561–1640.
- [ ] 1640. Publish the wave-9B rollup.

## O2FY — Schema final wave 10 (1641–1650)

- [ ] 1641. Test all schema errors carry stable codes.
- [ ] 1642. Test schema docs cover every error.
- [ ] 1643. Test schema fuzz never panics.
- [ ] 1644. Test schema snapshot byte-stable.
- [ ] 1645. Snapshot final schema fixtures.
- [ ] 1646. Verify no final test uses a live server.
- [ ] 1647. Verify no final test touches the network.
- [ ] 1648. Add a no-mock audit for final schema code.
- [ ] 1649. Add a secret scan for final schema fixtures.
- [ ] 1650. Document final schema limits.

## O2FZ — Rollup wave-10A (1651–1660)

- [ ] 1651. Add an O2FY evidence rollup.
- [ ] 1652. Reconcile O2FY with earlier rollups.
- [ ] 1653. List every deferred executable check with its owner.
- [ ] 1654. Add a no-mock audit for wave-10A code.
- [ ] 1655. Add a secret scan for wave-10A fixtures.
- [ ] 1656. Verify no later-tool schema claims a live backend.
- [ ] 1657. Verify no registry test uses a live server.
- [ ] 1658. Add a changelog entry for wave-10A edges.
- [ ] 1659. Add a static review matrix for tasks 1641–1660.
- [ ] 1660. Publish the wave-10A rollup.

## O2GA — MCP final wave 10 (1661–1670)

- [ ] 1661. Test all MCP errors carry stable codes.
- [ ] 1662. Test MCP docs cover every error.
- [ ] 1663. Test MCP fuzz never panics.
- [ ] 1664. Test MCP snapshot byte-stable.
- [ ] 1665. Snapshot final MCP fixtures.
- [ ] 1666. Verify no final test uses a live server.
- [ ] 1667. Verify no final test touches the network.
- [ ] 1668. Add a no-mock audit for final MCP code.
- [ ] 1669. Add a secret scan for final MCP fixtures.
- [ ] 1670. Document final MCP limits.

## O2GB — Web final wave 10 (1671–1680)

- [ ] 1671. Test all web errors carry stable codes.
- [ ] 1672. Test web docs cover every error.
- [ ] 1673. Test web snapshot byte-stable.
- [ ] 1674. Test web redirect matrix pinned.
- [ ] 1675. Snapshot final web fixtures.
- [ ] 1676. Verify no final test touches live network.
- [ ] 1677. Verify no final test needs credentials.
- [ ] 1678. Add a no-mock audit for final web code.
- [ ] 1679. Add a secret scan for final web fixtures.
- [ ] 1680. Document final web limits.

## O2GC — Skill final wave 10 (1681–1690)

- [ ] 1681. Test all skill errors carry stable codes.
- [ ] 1682. Test skill docs cover every error.
- [ ] 1683. Test skill snapshot byte-stable.
- [ ] 1684. Test skill gaps listed explicitly.
- [ ] 1685. Snapshot final skill fixtures.
- [ ] 1686. Verify no final test claims a live backend.
- [ ] 1687. Verify no final test touches the network.
- [ ] 1688. Add a no-mock audit for final skill code.
- [ ] 1689. Add a secret scan for final skill fixtures.
- [ ] 1690. Document final skill limits.

## O2GD — Browser final wave 10 (1691–1700)

- [ ] 1691. Test all browser errors carry stable codes.
- [ ] 1692. Test browser docs cover every error.
- [ ] 1693. Test browser snapshot byte-stable.
- [ ] 1694. Test browser policy matrix pinned.
- [ ] 1695. Snapshot final browser fixtures.
- [ ] 1696. Verify no final test launches a real browser.
- [ ] 1697. Verify no final test touches the network.
- [ ] 1698. Add a no-mock audit for final browser code.
- [ ] 1699. Add a secret scan for final browser fixtures.
- [ ] 1700. Document final browser limits.

## O2GE — Delegation final wave 10 (1701–1710)

- [ ] 1701. Test all delegation errors carry stable codes.
- [ ] 1702. Test delegation docs cover every error.
- [ ] 1703. Test delegation snapshot byte-stable.
- [ ] 1704. Test delegation budget matrix pinned.
- [ ] 1705. Snapshot final delegation fixtures.
- [ ] 1706. Verify no final test uses a live server.
- [ ] 1707. Verify no final test touches the network.
- [ ] 1708. Add a no-mock audit for final delegation code.
- [ ] 1709. Add a secret scan for final delegation fixtures.
- [ ] 1710. Document final delegation limits.

## O2GF — Dispatch final wave 10 (1711–1720)

- [ ] 1711. Test all dispatch errors carry stable codes.
- [ ] 1712. Test dispatch docs cover every error.
- [ ] 1713. Test dispatch snapshot byte-stable.
- [ ] 1714. Test dispatch metrics matrix pinned.
- [ ] 1715. Snapshot final dispatch fixtures.
- [ ] 1716. Verify no final test uses a live server.
- [ ] 1717. Verify no final test touches the network.
- [ ] 1718. Add a no-mock audit for final dispatch code.
- [ ] 1719. Add a secret scan for final dispatch fixtures.
- [ ] 1720. Document final dispatch limits.

## O2GG — Approval final wave 10 (1721–1730)

- [ ] 1721. Test all approval errors carry stable codes.
- [ ] 1722. Test approval docs cover every error.
- [ ] 1723. Test approval snapshot byte-stable.
- [ ] 1724. Test approval matrix pinned fail-closed.
- [ ] 1725. Snapshot final approval fixtures.
- [ ] 1726. Verify no final test auto-allows.
- [ ] 1727. Verify no final test uses a live server.
- [ ] 1728. Add a no-mock audit for final approval code.
- [ ] 1729. Add a secret scan for final approval fixtures.
- [ ] 1730. Document final approval limits.

## O2GH — Rollup wave-10B (1731–1740)

- [ ] 1731. Add an O2GA–O2GG evidence rollup.
- [ ] 1732. Reconcile O2GA–O2GG with the wave-10A rollup.
- [ ] 1733. List every deferred executable check with its owner.
- [ ] 1734. Add a no-mock audit for wave-10B code.
- [ ] 1735. Add a secret scan for wave-10B fixtures.
- [ ] 1736. Verify no later-tool schema claims a live backend.
- [ ] 1737. Verify no registry test uses a live server.
- [ ] 1738. Add a changelog entry for wave-10B edges.
- [ ] 1739. Add a static review matrix for tasks 1661–1740.
- [ ] 1740. Publish the wave-10B rollup.

## O2GI — Registry interop wave 11 (1741–1750)

- [ ] 1741. Test adapters render all tool schemas.
- [ ] 1742. Test adapter coverage complete.
- [ ] 1743. Test render distinctions pinned.
- [ ] 1744. Test adapter errors typed.
- [ ] 1745. Snapshot interop fixtures.
- [ ] 1746. Verify no interop test uses a live server.
- [ ] 1747. Verify no interop test touches the network.
- [ ] 1748. Add a no-mock audit for interop code.
- [ ] 1749. Add a secret scan for interop fixtures.
- [ ] 1750. Document interop limits.

## O2GJ — Schema interop wave 11 (1751–1760)

- [ ] 1751. Test schemas round-trip through adapters.
- [ ] 1752. Test lossy mappings flagged.
- [ ] 1753. Test interop errors typed.
- [ ] 1754. Test interop snapshot stable.
- [ ] 1755. Snapshot schema-interop fixtures.
- [ ] 1756. Verify no interop test uses a live server.
- [ ] 1757. Verify no interop test touches the network.
- [ ] 1758. Add a no-mock audit for schema-interop code.
- [ ] 1759. Add a secret scan for schema-interop fixtures.
- [ ] 1760. Document schema-interop limits.

## O2GK — Toolset interop wave 11 (1761–1770)

- [ ] 1761. Test toolsets filter adapter output.
- [ ] 1762. Test per-session filtering composes.
- [ ] 1763. Test interop errors typed.
- [ ] 1764. Test interop snapshot stable.
- [ ] 1765. Snapshot toolset-interop fixtures.
- [ ] 1766. Verify no interop test uses a live server.
- [ ] 1767. Verify no interop test touches the network.
- [ ] 1768. Add a no-mock audit for toolset-interop code.
- [ ] 1769. Add a secret scan for toolset-interop fixtures.
- [ ] 1770. Document toolset-interop limits.

## O2GL — MCP interop wave 11 (1771–1780)

- [ ] 1771. Test MCP tools appear in adapter output.
- [ ] 1772. Test MCP errors map through adapters.
- [ ] 1773. Test interop timeouts compose.
- [ ] 1774. Test interop snapshot stable.
- [ ] 1775. Snapshot MCP-interop fixtures.
- [ ] 1776. Verify no interop test uses a live server.
- [ ] 1777. Verify no interop test touches the network.
- [ ] 1778. Add a no-mock audit for MCP-interop code.
- [ ] 1779. Add a secret scan for MCP-interop fixtures.
- [ ] 1780. Document MCP-interop limits.

## O2GM — Later-tools interop wave 11 (1781–1790)

- [ ] 1781. Test web/skill/browser schemas adapter-clean.
- [ ] 1782. Test delegation schemas adapter-clean.
- [ ] 1783. Test interop errors typed per surface.
- [ ] 1784. Test interop snapshot stable.
- [ ] 1785. Snapshot later-interop fixtures.
- [ ] 1786. Verify no interop test claims a live backend.
- [ ] 1787. Verify no interop test touches the network.
- [ ] 1788. Add a no-mock audit for later-interop code.
- [ ] 1789. Add a secret scan for later-interop fixtures.
- [ ] 1790. Document later-interop limits.

## O2GN — Cross-surface wave 11 (1791–1800)

- [ ] 1791. Test registry+schema+MCP+later compose.
- [ ] 1792. Test cross-surface errors name the layer.
- [ ] 1793. Test cross-surface snapshot stable.
- [ ] 1794. Test cross-surface fuzz never panics.
- [ ] 1795. Snapshot cross-surface fixtures.
- [ ] 1796. Verify no cross test uses a live server.
- [ ] 1797. Verify no cross test touches the network.
- [ ] 1798. Add a no-mock audit for cross-surface code.
- [ ] 1799. Add a secret scan for cross-surface fixtures.
- [ ] 1800. Document cross-surface limits.

## O2GO — Fuzz final wave 11 (1801–1810)

- [ ] 1801. Test registry fuzz corpus covers mutations.
- [ ] 1802. Test schema fuzz corpus covers nesting.
- [ ] 1803. Test MCP fuzz corpus covers frames.
- [ ] 1804. Test fuzz regressions pinned.
- [ ] 1805. Snapshot fuzz-final fixtures.
- [ ] 1806. Verify no fuzz test exceeds its bound.
- [ ] 1807. Verify no fuzz test uses a live server.
- [ ] 1808. Add a no-mock audit for fuzz-final code.
- [ ] 1809. Add a secret scan for fuzz-final fixtures.
- [ ] 1810. Document fuzz-final limits.

## O2GP — Rollup wave-11A (1811–1820)

- [ ] 1811. Add an O2GI–O2GO evidence rollup.
- [ ] 1812. Reconcile O2GI–O2GO with earlier rollups.
- [ ] 1813. List every deferred executable check with its owner.
- [ ] 1814. Add a no-mock audit for wave-11A code.
- [ ] 1815. Add a secret scan for wave-11A fixtures.
- [ ] 1816. Verify no later-tool schema claims a live backend.
- [ ] 1817. Verify no registry test uses a live server.
- [ ] 1818. Add a changelog entry for wave-11A edges.
- [ ] 1819. Add a static review matrix for tasks 1741–1820.
- [ ] 1820. Publish the wave-11A rollup.

## O2GQ — Registry policy wave 11 (1821–1830)

- [ ] 1821. Test registry policy file versioned.
- [ ] 1822. Test unknown policy keys reject typed.
- [ ] 1823. Test policy reload without restart.
- [ ] 1824. Test default-deny when policy missing.
- [ ] 1825. Snapshot policy fixtures.
- [ ] 1826. Verify no policy test uses a live server.
- [ ] 1827. Verify no policy test touches the network.
- [ ] 1828. Add a no-mock audit for policy code.
- [ ] 1829. Add a secret scan for policy fixtures.
- [ ] 1830. Document policy limits.

## O2GR — Schema policy wave 11 (1831–1840)

- [ ] 1831. Test strict-mode flag documented.
- [ ] 1832. Test lenient-mode warnings logged.
- [ ] 1833. Test mode switch per call.
- [ ] 1834. Test mode snapshot stable.
- [ ] 1835. Snapshot mode fixtures.
- [ ] 1836. Verify no mode test uses a live server.
- [ ] 1837. Verify no mode test touches the network.
- [ ] 1838. Add a no-mock audit for mode code.
- [ ] 1839. Add a secret scan for mode fixtures.
- [ ] 1840. Document mode limits.

## O2GS — Audit wave 11 (1841–1850)

- [ ] 1841. Test registry audit append-only.
- [ ] 1842. Test audit tamper detected typed.
- [ ] 1843. Test audit rotation preserves head.
- [ ] 1844. Test audit readback redacts secrets.
- [ ] 1845. Snapshot audit fixtures.
- [ ] 1846. Verify no audit test writes real secrets.
- [ ] 1847. Verify no audit test uses a live server.
- [ ] 1848. Add a no-mock audit for registry-audit code.
- [ ] 1849. Add a secret scan for registry-audit fixtures.
- [ ] 1850. Document registry-audit limits.

## O2GT — Perf final wave 11 (1851–1860)

- [ ] 1851. Test cold-start overhead within budget.
- [ ] 1852. Test memory ceiling under worst cases.
- [ ] 1853. Test contention bounded.
- [ ] 1854. Test perf numbers carry machine and date.
- [ ] 1855. Snapshot perf-final fixtures.
- [ ] 1856. Verify no perf test asserts wall-clock on CI.
- [ ] 1857. Verify no perf test uses a live server.
- [ ] 1858. Add a no-mock audit for perf-final code.
- [ ] 1859. Add a secret scan for perf-final fixtures.
- [ ] 1860. Document perf-final limits.

## O2GU — Hardening final wave 11 (1861–1870)

- [ ] 1861. Test TOCTOU re-checks everywhere.
- [ ] 1862. Test canonicalization before verdicts.
- [ ] 1863. Test error paths release locks.
- [ ] 1864. Test audit survives rotation.
- [ ] 1865. Snapshot hardening-final fixtures.
- [ ] 1866. Verify no hardening test uses a live server.
- [ ] 1867. Verify no hardening test touches the network.
- [ ] 1868. Add a no-mock audit for hardening-final code.
- [ ] 1869. Add a secret scan for hardening-final fixtures.
- [ ] 1870. Document hardening-final limits.

## O2GV — Docs final wave 11 (1871–1880)

- [ ] 1871. Test every error code documented.
- [ ] 1872. Test docs examples validate.
- [ ] 1873. Test broken-link audit covers new docs.
- [ ] 1874. Test counts reconcile with lane file.
- [ ] 1875. Snapshot docs-final fixtures.
- [ ] 1876. Verify no docs test needs network.
- [ ] 1877. Verify no docs test needs credentials.
- [ ] 1878. Add a no-mock audit for docs-final code.
- [ ] 1879. Add a secret scan for docs-final fixtures.
- [ ] 1880. Document docs-final limits.

## O2GW — Compat final wave 11 (1881–1890)

- [ ] 1881. Test oracle parity recorded.
- [ ] 1882. Test divergences with reasons.
- [ ] 1883. Test version skew typed.
- [ ] 1884. Test platform notes per OS.
- [ ] 1885. Snapshot compat-final fixtures.
- [ ] 1886. Verify no compat test needs live upstream.
- [ ] 1887. Verify no compat test needs credentials.
- [ ] 1888. Add a no-mock audit for compat-final code.
- [ ] 1889. Add a secret scan for compat-final fixtures.
- [ ] 1890. Document compat-final limits.

## O2GX — Rollup wave-11B (1891–1900)

- [ ] 1891. Add an O2GQ–O2GW evidence rollup.
- [ ] 1892. Reconcile O2GQ–O2GW with the wave-11A rollup.
- [ ] 1893. List every deferred executable check with its owner.
- [ ] 1894. Add a no-mock audit for wave-11B code.
- [ ] 1895. Add a secret scan for wave-11B fixtures.
- [ ] 1896. Verify no later-tool schema claims a live backend.
- [ ] 1897. Verify no registry test uses a live server.
- [ ] 1898. Add a changelog entry for wave-11B edges.
- [ ] 1899. Add a static review matrix for tasks 1821–1900.
- [ ] 1900. Publish the wave-11B rollup.

## O2GY — Final boxes wave 12 (1901–1910)

- [ ] 1901. Test max-schema-depth boundary typed.
- [ ] 1902. Test max-tools boundary typed.
- [ ] 1903. Test combined budgets enforced.
- [ ] 1904. Test all errors carry stable codes.
- [ ] 1905. Snapshot final-boundary fixtures.
- [ ] 1906. Verify no final test uses a live server.
- [ ] 1907. Verify no final test touches the network.
- [ ] 1908. Add a no-mock audit for final-boundary code.
- [ ] 1909. Add a secret scan for final-boundary fixtures.
- [ ] 1910. Document final-boundary limits.

## O2GZ — Rollup wave-12A (1911–1920)

- [ ] 1911. Add an O2GY evidence rollup.
- [ ] 1912. Reconcile O2GY with earlier rollups.
- [ ] 1913. List every deferred executable check with its owner.
- [ ] 1914. Add a no-mock audit for wave-12A code.
- [ ] 1915. Add a secret scan for wave-12A fixtures.
- [ ] 1916. Verify no later-tool schema claims a live backend.
- [ ] 1917. Verify no registry test uses a live server.
- [ ] 1918. Add a changelog entry for wave-12A edges.
- [ ] 1919. Add a static review matrix for tasks 1901–1920.
- [ ] 1920. Publish the wave-12A rollup.

## O2HA — Cross-surface wave 12 (1921–1930)

- [ ] 1921. Test registry+schema+MCP+dispatch compose.
- [ ] 1922. Test cross errors name the layer.
- [ ] 1923. Test cross snapshot stable.
- [ ] 1924. Test cross fuzz never panics.
- [ ] 1925. Snapshot cross fixtures.
- [ ] 1926. Verify no cross test uses a live server.
- [ ] 1927. Verify no cross test touches the network.
- [ ] 1928. Add a no-mock audit for cross code.
- [ ] 1929. Add a secret scan for cross fixtures.
- [ ] 1930. Document cross limits.

## O2HB — Fuzz wave 12 (1931–1940)

- [ ] 1931. Test random registries never panic.
- [ ] 1932. Test random MCP frames reject or parse typed.
- [ ] 1933. Test fuzzer corpus seeds checked in.
- [ ] 1934. Test fuzz time bounded per case.
- [ ] 1935. Snapshot fuzz wave-12 fixtures.
- [ ] 1936. Verify no fuzz test exceeds its bound.
- [ ] 1937. Verify no fuzz test touches the network.
- [ ] 1938. Add a no-mock audit for fuzz wave-12 code.
- [ ] 1939. Add a secret scan for fuzz wave-12 fixtures.
- [ ] 1940. Document fuzz wave-12 limits.

## O2HC — Docs wave 12 (1941–1950)

- [ ] 1941. Test error-code docs complete.
- [ ] 1942. Test docs examples validate.
- [ ] 1943. Test link audit covers new docs.
- [ ] 1944. Test counts reconcile with lane file.
- [ ] 1945. Snapshot docs wave-12 fixtures.
- [ ] 1946. Verify no docs test needs network.
- [ ] 1947. Verify no docs test needs credentials.
- [ ] 1948. Add a no-mock audit for docs wave-12 code.
- [ ] 1949. Add a secret scan for docs wave-12 fixtures.
- [ ] 1950. Document docs wave-12 limits.

## O2HD — Compat wave 12 (1951–1960)

- [ ] 1951. Test oracle parity recorded.
- [ ] 1952. Test divergences with reasons.
- [ ] 1953. Test version skew typed.
- [ ] 1954. Test platform notes per OS.
- [ ] 1955. Snapshot compat wave-12 fixtures.
- [ ] 1956. Verify no compat test needs live upstream.
- [ ] 1957. Verify no compat test needs credentials.
- [ ] 1958. Add a no-mock audit for compat wave-12 code.
- [ ] 1959. Add a secret scan for compat wave-12 fixtures.
- [ ] 1960. Document compat wave-12 limits.

## O2HE — Perf wave 12 (1961–1970)

- [ ] 1961. Test cold-start within budget.
- [ ] 1962. Test memory ceiling worst-case.
- [ ] 1963. Test contention bounded.
- [ ] 1964. Test perf numbers carry machine+date.
- [ ] 1965. Snapshot perf wave-12 fixtures.
- [ ] 1966. Verify no perf test asserts wall-clock on CI.
- [ ] 1967. Verify no perf test uses a live server.
- [ ] 1968. Add a no-mock audit for perf wave-12 code.
- [ ] 1969. Add a secret scan for perf wave-12 fixtures.
- [ ] 1970. Document perf wave-12 limits.

## O2HF — Hardening wave 12 (1971–1980)

- [ ] 1971. Test TOCTOU re-checks everywhere.
- [ ] 1972. Test canonicalization before verdicts.
- [ ] 1973. Test error paths release locks.
- [ ] 1974. Test audit survives rotation.
- [ ] 1975. Snapshot hardening wave-12 fixtures.
- [ ] 1976. Verify no hardening test uses a live server.
- [ ] 1977. Verify no hardening test touches the network.
- [ ] 1978. Add a no-mock audit for hardening wave-12 code.
- [ ] 1979. Add a secret scan for hardening wave-12 fixtures.
- [ ] 1980. Document hardening wave-12 limits.

## O2HG — Rollup wave-12B (1981–1990)

- [ ] 1981. Add an O2HA–O2HF evidence rollup.
- [ ] 1982. Reconcile O2HA–O2HF with earlier rollups.
- [ ] 1983. List every deferred executable check with its owner.
- [ ] 1984. Add a no-mock audit for wave-12B code.
- [ ] 1985. Add a secret scan for wave-12B fixtures.
- [ ] 1986. Verify no later-tool schema claims a live backend.
- [ ] 1987. Verify no registry test uses a live server.
- [ ] 1988. Add a changelog entry for wave-12B edges.
- [ ] 1989. Add a static review matrix for tasks 1921–1990.
- [ ] 1990. Publish the wave-12B rollup.

## O2HH — Wave-12 completion (1991–2000)

- [ ] 1991. Add a final O2BI–O2HG evidence rollup.
- [ ] 1992. Reconcile all O2 rollups 1–2000 (wave scope).
- [ ] 1993. List every deferred executable check with its owner.
- [ ] 1994. Add a no-mock audit for the full lane.
- [ ] 1995. Add a secret scan for the full lane.
- [ ] 1996. Verify no later-tool schema claims a live backend.
- [ ] 1997. Verify no registry test uses a live server.
- [ ] 1998. Add a changelog entry for the 2000-box wave.
- [ ] 1999. Add a static review matrix for tasks 1–2000.
- [ ] 2000. Publish the wave completion report for registry and MCP.

## O2HI — Registry hardening 4 (2001–2010)

- [ ] 2001. Test registry with 10k tools registered without slowdown note.
- [ ] 2002. Test registry duplicate-name error carries existing source.
- [ ] 2003. Test registry alias loop rejected typed.
- [ ] 2004. Test registry remove of unknown name rejected typed.
- [ ] 2005. Test registry concurrent reads safe under load.
- [ ] 2006. Test registry snapshot isolates mutation.
- [ ] 2007. Test registry with unicode names handled, documented.
- [ ] 2008. Test registry name-length cap enforced typed.
- [ ] 2009. Snapshot the registry-4 decision table.
- [ ] 2010. Add a static review matrix for tasks 2001–2010.

## O2HJ — Schema hardening 4 (2011–2020)

- [ ] 2011. Test schema with nested anyOf validated.
- [ ] 2012. Test schema with exclusiveMinimum/Maximum edges pinned.
- [ ] 2013. Test schema with patternProperties validated.
- [ ] 2014. Test schema with additionalProperties false enforced.
- [ ] 2015. Test schema error paths use JSON-pointer format.
- [ ] 2016. Test schema with recursive $ref depth-capped typed.
- [ ] 2017. Test schema byte-stability across processor versions.
- [ ] 2018. Test schema with unicode enum values validated.
- [ ] 2019. Snapshot the schema-4 decision table.
- [ ] 2020. Add a static review matrix for tasks 2011–2020.

## O2HK — Toolset hardening 4 (2021–2030)

- [ ] 2021. Test toolset with empty allowlist denies all, recorded.
- [ ] 2022. Test toolset with overlapping names fenced per session.
- [ ] 2023. Test toolset deactivation mid-turn fails closed.
- [ ] 2024. Test toolset listing shows only enabled tools.
- [ ] 2025. Test toolset switch mid-session invalidates cache.
- [ ] 2026. Test toolset with unknown tool name rejected typed.
- [ ] 2027. Test toolset enable-all requires explicit flag.
- [ ] 2028. Test toolset metadata redacts secret defaults.
- [ ] 2029. Snapshot the toolset-4 decision table.
- [ ] 2030. Add a static review matrix for tasks 2021–2030.

## O2HL — MCP hardening 4 (2031–2040)

- [ ] 2031. Test MCP client argv spawn without shell.
- [ ] 2032. Test MCP initialize handshake timeout typed.
- [ ] 2033. Test MCP sampling requests rejected by default.
- [ ] 2034. Test MCP roots capability advertised correctly.
- [ ] 2035. Test MCP reconnect backoff bounded with cap.
- [ ] 2036. Test MCP malformed frame rejected typed.
- [ ] 2037. Test MCP server crash surfaces typed, no hang.
- [ ] 2038. Test MCP tool list pagination handled.
- [ ] 2039. Snapshot the MCP-4 decision table.
- [ ] 2040. Add a static review matrix for tasks 2031–2040.

## O2HM — Skill hardening 4 (2041–2050)

- [ ] 2041. Test skill with missing entrypoint rejected typed.
- [ ] 2042. Test skill sandbox denies network by default.
- [ ] 2043. Test skill manifest schema validated pre-load.
- [ ] 2044. Test skill with circular dependency rejected typed.
- [ ] 2045. Test skill resource caps documented.
- [ ] 2046. Test skill read-only loader fence verified.
- [ ] 2047. Test skill version mismatch rejected typed.
- [ ] 2048. Test skill with unicode paths handled.
- [ ] 2049. Snapshot the skill-4 decision table.
- [ ] 2050. Add a static review matrix for tasks 2041–2050.

## O2HN — Web-fetch hardening 4 (2051–2060)

- [ ] 2051. Test web-fetch content-type sniffing with cap.
- [ ] 2052. Test web-fetch redirect chain capped with count.
- [ ] 2053. Test web-fetch TLS failure surfaces typed.
- [ ] 2054. Test web-fetch with private-IP target blocked typed.
- [ ] 2055. Test web-fetch body cap truncates with marker.
- [ ] 2056. Test web-fetch timeout aborts with typed error.
- [ ] 2057. Test web-fetch caching honors etag, documented.
- [ ] 2058. Test web-fetch with auth header redacted in logs.
- [ ] 2059. Snapshot the web-4 decision table.
- [ ] 2060. Add a static review matrix for tasks 2051–2060.

## O2HO — Browser schema hardening 4 (2061–2070)

- [ ] 2061. Pin browser navigate schema shape without backend.
- [ ] 2062. Pin browser snapshot schema shape without backend.
- [ ] 2063. Pin browser click schema shape without backend.
- [ ] 2064. Verify `Browser::execute` always `Err(Unavailable)` pinned.
- [ ] 2065. Verify no test asserts on strings the code never reads.
- [ ] 2066. Verify browser tests use schema fixtures only.
- [ ] 2067. Document the real-backend unlock condition.
- [ ] 2068. Verify no live browser launched by any test.
- [ ] 2069. Snapshot the browser-schema-4 decision table.
- [ ] 2070. Add a static review matrix for tasks 2061–2070.

## O2HP — Delegation hardening 4 (2071–2080)

- [ ] 2071. Test delegation depth reported in metadata.
- [ ] 2072. Test delegation with denied subtasks fails closed.
- [ ] 2073. Test delegation output schemas validated.
- [ ] 2074. Test delegation budget enforced across levels.
- [ ] 2075. Test delegation cycle rejected typed.
- [ ] 2076. Test delegation result redaction at each level.
- [ ] 2077. Test delegation timeout propagates to subtasks.
- [ ] 2078. Test delegation with unknown agent rejected typed.
- [ ] 2079. Snapshot the delegation-4 decision table.
- [ ] 2080. Add a static review matrix for tasks 2071–2080.

## O2HQ — Registry hardening 5 (2081–2090)

- [ ] 2081. Test registry with namespaced names (`a/b`) fenced.
- [ ] 2082. Test registry case-sensitivity documented and pinned.
- [ ] 2083. Test registry with reserved-name list rejected typed.
- [ ] 2084. Test registry bulk-register validates all first.
- [ ] 2085. Test registry with 100 aliases resolves without loop.
- [ ] 2086. Test registry deregister-then-reregister clean.
- [ ] 2087. Test registry introspection lists sources per tool.
- [ ] 2088. Test registry with tool move op (blocked: surface decision).
- [ ] 2089. Snapshot the registry-5 decision table.
- [ ] 2090. Add a static review matrix for tasks 2081–2090.

## O2HR — Schema hardening 5 (2091–2100)

- [ ] 2091. Test schema with if/then/else validated.
- [ ] 2092. Test schema with dependentRequired validated.
- [ ] 2093. Test schema error for unknown format documented.
- [ ] 2094. Test schema with large enum (10k) handled.
- [ ] 2095. Test schema with float precision edges pinned.
- [ ] 2096. Test schema draft version documented and frozen.
- [ ] 2097. Test schema with `$dynamicRef` rejected or pinned.
- [ ] 2098. Test schema error snapshot stability across runs.
- [ ] 2099. Snapshot the schema-5 decision table.
- [ ] 2100. Add a static review matrix for tasks 2091–2100.

## O2HS — Toolset hardening 5 (2101–2110)

- [ ] 2101. Test toolset composition of two sets unioned.
- [ ] 2102. Test toolset diff command lists delta.
- [ ] 2103. Test toolset export redacts secret defaults.
- [ ] 2104. Test toolset import validates schema version.
- [ ] 2105. Test toolset with 1k tools listed under cap.
- [ ] 2106. Test toolset audit log records enable/disable.
- [ ] 2107. Test toolset per-session memory isolated.
- [ ] 2108. Test toolset with expired grant fails closed.
- [ ] 2109. Snapshot the toolset-5 decision table.
- [ ] 2110. Add a static review matrix for tasks 2101–2110.

## O2HT — MCP hardening 5 (2111–2120)

- [ ] 2111. Test MCP stdio transport frame boundaries pinned.
- [ ] 2112. Test MCP HTTP transport headers pinned.
- [ ] 2113. Test MCP notification vs request routing.
- [ ] 2114. Test MCP error code taxonomy snapshot.
- [ ] 2115. Test MCP cancellation propagates to server.
- [ ] 2116. Test MCP with 100 tools listed, paged.
- [ ] 2117. Test MCP auth header never logged.
- [ ] 2118. Test MCP version negotiation pinned.
- [ ] 2119. Snapshot the MCP-5 decision table.
- [ ] 2120. Add a static review matrix for tasks 2111–2120.

## O2HU — Skill/web hardening 5 (2121–2130)

- [ ] 2121. Test skill with oversized manifest rejected typed.
- [ ] 2122. Test skill timeout kills sandbox, recorded.
- [ ] 2123. Test web-fetch with chunked body capped.
- [ ] 2124. Test web-search hidden pending backend (no fake).
- [ ] 2125. Test skill with env passthrough deny-by-default.
- [ ] 2126. Test web-fetch with cookie jar disabled.
- [ ] 2127. Test skill output schema validated.
- [ ] 2128. Test web-fetch with proxy env honored, documented.
- [ ] 2129. Snapshot the skill/web-5 decision table.
- [ ] 2130. Add a static review matrix for tasks 2121–2130.

## O2HV — Delegation hardening 5 (2131–2140)

- [ ] 2131. Test delegation with 5-level depth capped typed.
- [ ] 2132. Test delegation fan-out cap enforced.
- [ ] 2133. Test delegation with partial failures aggregates typed.
- [ ] 2134. Test delegation approval required per level.
- [ ] 2135. Test delegation trace ids unique per subtask.
- [ ] 2136. Test delegation with retry-once semantics pinned.
- [ ] 2137. Test delegation result size cap enforced.
- [ ] 2138. Test delegation with cancelled parent aborts children.
- [ ] 2139. Snapshot the delegation-5 decision table.
- [ ] 2140. Add a static review matrix for tasks 2131–2140.

## O2HW — Dispatch/validation 5 (2141–2150)

- [ ] 2141. Test dispatch unknown-tool error carries suggestions.
- [ ] 2142. Test dispatch with disabled tool fails closed.
- [ ] 2143. Test dispatch validates args pre-execution.
- [ ] 2144. Test dispatch timeout applies per tool.
- [ ] 2145. Test dispatch with alias resolves, recorded.
- [ ] 2146. Test dispatch concurrency cap enforced.
- [ ] 2147. Test dispatch result redaction post-execution.
- [ ] 2148. Test McpError mapping covers all codes.
- [ ] 2149. Snapshot the dispatch-5 decision table.
- [ ] 2150. Add a static review matrix for tasks 2141–2150.

## O2HX — Error snapshots 5 (2151–2160)

- [ ] 2151. Snapshot registry golden errors.
- [ ] 2152. Snapshot schema golden errors.
- [ ] 2153. Snapshot toolset golden errors.
- [ ] 2154. Snapshot MCP golden errors.
- [ ] 2155. Snapshot delegation golden errors.
- [ ] 2156. Verify snapshots byte-stable across runs.
- [ ] 2157. Verify snapshots carry no secret values.
- [ ] 2158. Verify error taxonomy matches registry code on main.
- [ ] 2159. Snapshot the errors-5 index.
- [ ] 2160. Add a static review matrix for tasks 2151–2160.

## O2HY — Redaction audit 5 (2161–2170)

- [ ] 2161. Audit registry fixtures for secret leakage.
- [ ] 2162. Audit MCP fixtures for credential leakage.
- [ ] 2163. Audit toolset export fixtures for leakage.
- [ ] 2164. Audit delegation trace fixtures for leakage.
- [ ] 2165. Audit error snapshots for leaked values.
- [ ] 2166. Verify scanner covers all new fixture dirs.
- [ ] 2167. Verify no key material in test names.
- [ ] 2168. Verify `.env` content never in fixtures.
- [ ] 2169. Snapshot the redaction-5 checklist.
- [ ] 2170. Add a static review matrix for tasks 2161–2170.

## O2HZ — No-mock audit 5 (2171–2180)

- [ ] 2171. Audit registry tests for fake-success patterns.
- [ ] 2172. Audit MCP tests for real-stdio usage (no fake server).
- [ ] 2173. Audit toolset tests for real session isolation.
- [ ] 2174. Verify test doubles live in `tests/` only.
- [ ] 2175. Verify no test asserts on unread strings.
- [ ] 2176. Verify browser tests stay schema-only.
- [ ] 2177. Verify no live network touched by registry tests.
- [ ] 2178. Verify timeout tests use short real timeouts.
- [ ] 2179. Snapshot the no-mock-5 checklist.
- [ ] 2180. Add a static review matrix for tasks 2171–2180.

## O2IA — Registry hardening 6 (2181–2190)

- [ ] 2181. Test registry with versioned tools coexisting.
- [ ] 2182. Test registry version-pinned lookup.
- [ ] 2183. Test registry deprecation flag warns, allows.
- [ ] 2184. Test registry with hidden tools excluded from list.
- [ ] 2185. Test registry search by prefix with cap.
- [ ] 2186. Test registry with metadata filter option.
- [ ] 2187. Test registry export includes versions.
- [ ] 2188. Test registry with yanked version rejected typed.
- [ ] 2189. Snapshot the registry-6 decision table.
- [ ] 2190. Add a static review matrix for tasks 2181–2190.

## O2IB — Schema hardening 6 (2191–2200)

- [ ] 2191. Test schema with contentMediaType noted, unvalidated.
- [ ] 2192. Test schema with deprecated fields allowed, flagged.
- [ ] 2193. Test schema with examples validated optionally.
- [ ] 2194. Test schema error for type coercion refused.
- [ ] 2195. Test schema with 100-property object handled.
- [ ] 2196. Test schema with unicode property names validated.
- [ ] 2197. Test schema refs to external files rejected typed.
- [ ] 2198. Test schema with boolean-schema branches validated.
- [ ] 2199. Snapshot the schema-6 decision table.
- [ ] 2200. Add a static review matrix for tasks 2191–2200.

## O2IC — Toolset/MCP hardening 6 (2201–2210)

- [ ] 2201. Test toolset with version constraints enforced.
- [ ] 2202. Test MCP with session resumption token.
- [ ] 2203. Test toolset with conflict resolution last-wins pinned.
- [ ] 2204. Test MCP with 1k-frame session stable.
- [ ] 2205. Test toolset snapshot/restore round-trip.
- [ ] 2206. Test MCP logging channel ignored safely.
- [ ] 2207. Test toolset with audit export redacted.
- [ ] 2208. Test MCP progress notifications bounded.
- [ ] 2209. Snapshot the toolset/MCP-6 decision table.
- [ ] 2210. Add a static review matrix for tasks 2201–2210.

## O2ID — Skill/web/delegation 6 (2211–2220)

- [ ] 2211. Test skill with dependency install blocked, recorded.
- [ ] 2212. Test web-fetch with h2/h3 negotiated, noted.
- [ ] 2213. Test delegation with 10-level depth rejected typed.
- [ ] 2214. Test skill with stdout cap enforced.
- [ ] 2215. Test web-fetch with 10-redirect chain capped.
- [ ] 2216. Test delegation with duplicate subtask ids rejected.
- [ ] 2217. Test skill with signal handling contained.
- [ ] 2218. Test delegation with large fan-in aggregated.
- [ ] 2219. Snapshot the swd-6 decision table.
- [ ] 2220. Add a static review matrix for tasks 2211–2220.

## O2IE — Composition edges 6 (2221–2230)

- [ ] 2221. Test registry→toolset→dispatch chain end to end.
- [ ] 2222. Test MCP tool surfaced via registry with prefix.
- [ ] 2223. Test skill tool surfaced via toolset fence.
- [ ] 2224. Test delegation calling registry tools with budget.
- [ ] 2225. Test web-fetch via approval fence end to end.
- [ ] 2226. Test unknown-name error identical across surfaces.
- [ ] 2227. Test first-terminal-wins across dispatch paths.
- [ ] 2228. Verify no composition test uses live backends.
- [ ] 2229. Snapshot the composition-6 decision table.
- [ ] 2230. Add a static review matrix for tasks 2221–2230.

## O2IF — Capacity edges 6 (2231–2240)

- [ ] 2231. Test registry at capacity rejects with typed error.
- [ ] 2232. Test toolset with 5k tools listed under cap.
- [ ] 2233. Test MCP with 5k-frame session ring-capped.
- [ ] 2234. Test schema cache invalidates on change.
- [ ] 2235. Test dispatch queue depth cap enforced.
- [ ] 2236. Test delegation depth cap enforced at 5.
- [ ] 2237. Test web-fetch body cap at 5MB.
- [ ] 2238. Test skill output cap at 1MB.
- [ ] 2239. Snapshot the capacity-6 decision table.
- [ ] 2240. Add a static review matrix for tasks 2231–2240.

## O2IG — Deep edges 6 (2241–2250)

- [ ] 2241. Test duplicate members reject with typed error.
- [ ] 2242. Test unknown members reject with typed error.
- [ ] 2243. Test empty distribution rejected typed.
- [ ] 2244. Test anchor duplicates reject typed.
- [ ] 2245. Test anchor errors carry paths.
- [ ] 2246. Test tab-completion data without live browser.
- [ ] 2247. Test cache invalidation on schema change.
- [ ] 2248. Test no later-tool schema claims a live backend.
- [ ] 2249. Snapshot the deep-6 decision table.
- [ ] 2250. Add a static review matrix for tasks 2241–2250.

## O2IH — Registry hardening 7 (2251–2260)

- [ ] 2251. Test registry with tool aliases versioned independently.
- [ ] 2252. Test registry with tombstoned names rejected typed.
- [ ] 2253. Test registry with migration map applied on load.
- [ ] 2254. Test registry with shadowing warning recorded.
- [ ] 2255. Test registry with lazy-load flag documented.
- [ ] 2256. Test registry with integrity hash verified.
- [ ] 2257. Test registry with rollback to snapshot.
- [ ] 2258. Test registry with diff between snapshots.
- [ ] 2259. Snapshot the registry-7 decision table.
- [ ] 2260. Add a static review matrix for tasks 2251–2260.

## O2II — Schema hardening 7 (2261–2270)

- [ ] 2261. Test schema with unevaluatedProperties noted.
- [ ] 2262. Test schema with prefixItems validated.
- [ ] 2263. Test schema with contains/minContains validated.
- [ ] 2264. Test schema with propertyNames validated.
- [ ] 2265. Test schema error for invalid regex pattern.
- [ ] 2266. Test schema with 1MB instance handled under cap.
- [ ] 2267. Test schema with duplicate ref targets deduped.
- [ ] 2268. Test schema compile cache keyed by bytes.
- [ ] 2269. Snapshot the schema-7 decision table.
- [ ] 2270. Add a static review matrix for tasks 2261–2270.

## O2IJ — Toolset hardening 7 (2271–2280)

- [ ] 2271. Test toolset with time-boxed grant expiry.
- [ ] 2272. Test toolset with single-use grant consumed.
- [ ] 2273. Test toolset with grant delegation blocked.
- [ ] 2274. Test toolset with break-glass procedure documented.
- [ ] 2275. Test toolset with 10 nested sets composed.
- [ ] 2276. Test toolset with deny-list override recorded.
- [ ] 2277. Test toolset with default-deny baseline verified.
- [ ] 2278. Test toolset grant revocation immediate.
- [ ] 2279. Snapshot the toolset-7 decision table.
- [ ] 2280. Add a static review matrix for tasks 2271–2280.

## O2IK — MCP hardening 7 (2281–2290)

- [ ] 2281. Test MCP with 10k-frame session ring-capped.
- [ ] 2282. Test MCP with out-of-order delivery tolerated.
- [ ] 2283. Test MCP with duplicate delivery deduped.
- [ ] 2284. Test MCP with heartbeat interval pinned.
- [ ] 2285. Test MCP with auth refresh mid-session.
- [ ] 2286. Test MCP with server feature-list cached.
- [ ] 2287. Test MCP with tool icons ignored safely.
- [ ] 2288. Test MCP with elicitation requests rejected.
- [ ] 2289. Snapshot the MCP-7 decision table.
- [ ] 2290. Add a static review matrix for tasks 2281–2290.

## O2IL — Later-tool hardening 7 (2291–2300)

- [ ] 2291. Test skill with lockfile validated.
- [ ] 2292. Test web-fetch with integrity hash option.
- [ ] 2293. Test delegation with checkpoint/resume note.
- [ ] 2294. Test skill with seccomp note (no enforcement claim).
- [ ] 2295. Test web-fetch with 100-continue handled.
- [ ] 2296. Test delegation with priority lanes documented.
- [ ] 2297. Test skill with deterministic-seed option.
- [ ] 2298. Test delegation with cost accounting note.
- [ ] 2299. Snapshot the later-tool-7 decision table.
- [ ] 2300. Add a static review matrix for tasks 2291–2300.

## O2IM — Composition edges 7 (2301–2310)

- [ ] 2301. Test full chain: MCP→registry→toolset→dispatch.
- [ ] 2302. Test skill→toolset→approval→execute chain.
- [ ] 2303. Test delegation spanning registry + MCP tools.
- [ ] 2304. Test unknown-tool identical error on all surfaces.
- [ ] 2305. Test timeout identical semantics on all surfaces.
- [ ] 2306. Test redaction identical on all surfaces.
- [ ] 2307. Test budget enforced across composed calls.
- [ ] 2308. Verify no composition test touches network.
- [ ] 2309. Snapshot the composition-7 decision table.
- [ ] 2310. Add a static review matrix for tasks 2301–2310.

## O2IN — Capacity edges 7 (2311–2320)

- [ ] 2311. Test registry with 50k tools rejected-or-capped typed.
- [ ] 2312. Test schema with 10MB instance capped typed.
- [ ] 2313. Test toolset export of 5k tools capped.
- [ ] 2314. Test MCP listing of 5k tools paged.
- [ ] 2315. Test dispatch with 1k queued calls capped.
- [ ] 2316. Test delegation with 1k subtasks capped.
- [ ] 2317. Test web-fetch with 50MB body capped typed.
- [ ] 2318. Test skill with 10MB output capped typed.
- [ ] 2319. Snapshot the capacity-7 decision table.
- [ ] 2320. Add a static review matrix for tasks 2311–2320.

## O2IO — Deep edges 7 (2321–2330)

- [ ] 2321. Test empty-string tool names rejected typed.
- [ ] 2322. Test whitespace-only names rejected typed.
- [ ] 2323. Test 1k-char names capped typed.
- [ ] 2324. Test control-char names rejected typed.
- [ ] 2325. Test path-separator names rejected typed.
- [ ] 2326. Test dot-dot names rejected typed.
- [ ] 2327. Test duplicate anchors across files rejected.
- [ ] 2328. Test anchor resolution depth-capped.
- [ ] 2329. Snapshot the deep-7 decision table.
- [ ] 2330. Add a static review matrix for tasks 2321–2330.

## O2IP — Error snapshots 7 (2331–2340)

- [ ] 2331. Snapshot connect-timeout error wires.
- [ ] 2332. Snapshot schema byte-stability errors.
- [ ] 2333. Snapshot toolset evidence errors.
- [ ] 2334. Snapshot adapter coverage errors.
- [ ] 2335. Snapshot McpError mapping errors.
- [ ] 2336. Verify snapshots stable across OS (mac/linux note).
- [ ] 2337. Verify snapshots carry request ids, not secrets.
- [ ] 2338. Verify taxonomy matches code on main.
- [ ] 2339. Snapshot the errors-7 index.
- [ ] 2340. Add a static review matrix for tasks 2331–2340.

## O2IQ — Redaction audit 7 (2341–2350)

- [ ] 2341. Audit registry-7 fixtures for leakage.
- [ ] 2342. Audit schema-7 fixtures for leakage.
- [ ] 2343. Audit toolset-7 fixtures for leakage.
- [ ] 2344. Audit MCP-7 fixtures for leakage.
- [ ] 2345. Audit composition-7 fixtures for leakage.
- [ ] 2346. Audit capacity-7 fixtures for planted secrets.
- [ ] 2347. Verify scanner covers paged-listing outputs.
- [ ] 2348. Verify no bearer tokens in any fixture.
- [ ] 2349. Snapshot the redaction-7 checklist.
- [ ] 2350. Add a static review matrix for tasks 2341–2350.

## O2IR — No-mock audit 7 (2351–2360)

- [ ] 2351. Audit composition-7 tests for real dispatch.
- [ ] 2352. Audit capacity-7 tests for real caps.
- [ ] 2353. Audit deep-7 tests for real rejections.
- [ ] 2354. Verify MCP tests use fixture servers, not live.
- [ ] 2355. Verify browser tests stay schema-only.
- [ ] 2356. Verify no test fabricates server responses.
- [ ] 2357. Verify approval fences use real deny logic.
- [ ] 2358. Verify timeout tests use real short timeouts.
- [ ] 2359. Snapshot the no-mock-7 checklist.
- [ ] 2360. Add a static review matrix for tasks 2351–2360.

## O2IS — Registry hardening 8 (2361–2370)

- [ ] 2361. Test registry with signed manifests noted (no verify claim).
- [ ] 2362. Test registry with provenance field stored.
- [ ] 2363. Test registry with license field stored.
- [ ] 2364. Test registry with owner field stored.
- [ ] 2365. Test registry query by owner with cap.
- [ ] 2366. Test registry with stale-entry TTL documented.
- [ ] 2367. Test registry with event log of changes.
- [ ] 2368. Test registry event log redacted.
- [ ] 2369. Snapshot the registry-8 decision table.
- [ ] 2370. Add a static review matrix for tasks 2361–2370.

## O2IT — Schema hardening 8 (2371–2380)

- [ ] 2371. Test schema registry of known tool schemas pinned.
- [ ] 2372. Test schema diff between versions reported.
- [ ] 2373. Test schema with migration note stored.
- [ ] 2374. Test schema lint for overly-permissive schemas.
- [ ] 2375. Test schema with 1k-property object handled.
- [ ] 2376. Test schema error hint quality spot-checked.
- [ ] 2377. Test schema with allOf/anyOf depth-capped.
- [ ] 2378. Test schema with not/composition edges pinned.
- [ ] 2379. Snapshot the schema-8 decision table.
- [ ] 2380. Add a static review matrix for tasks 2371–2380.

## O2IU — Toolset/MCP hardening 8 (2381–2390)

- [ ] 2381. Test toolset with scheduled enable note (no daemon claim).
- [ ] 2382. Test MCP with bidirectional ping pinned.
- [ ] 2383. Test toolset with usage quotas documented.
- [ ] 2384. Test MCP with 50k-frame session ring-capped.
- [ ] 2385. Test toolset with 10k-tool set composed.
- [ ] 2386. Test MCP with compression negotiated, noted.
- [ ] 2387. Test toolset with signed policy noted.
- [ ] 2388. Test MCP with idle-timeout disconnect typed.
- [ ] 2389. Snapshot the toolset/MCP-8 decision table.
- [ ] 2390. Add a static review matrix for tasks 2381–2390.

## O2IV — Later-tool hardening 8 (2391–2400)

- [ ] 2391. Test skill with marketplace metadata stored, unverified.
- [ ] 2392. Test web-fetch with 200-redirect chain capped.
- [ ] 2393. Test delegation with 20-level depth rejected typed.
- [ ] 2394. Test skill with GPU flag ignored safely.
- [ ] 2395. Test web-fetch with early-hints handled.
- [ ] 2396. Test delegation with 5k subtasks capped typed.
- [ ] 2397. Test skill with 100MB output capped typed.
- [ ] 2398. Test delegation with 100MB aggregate capped.
- [ ] 2399. Snapshot the later-tool-8 decision table.
- [ ] 2400. Add a static review matrix for tasks 2391–2400.

## O2IW — Composition edges 8 (2401–2410)

- [ ] 2401. Test chain with failing middle tool aborts typed.
- [ ] 2402. Test chain with approval-denied middle stops safely.
- [ ] 2403. Test chain with timeout middle reports partial.
- [ ] 2404. Test chain with redacted middle stays redacted downstream.
- [ ] 2405. Test chain with 100-step depth capped typed.
- [ ] 2406. Test chain with parallel branches capped.
- [ ] 2407. Test chain with cycle detected typed.
- [ ] 2408. Verify no composition test needs network.
- [ ] 2409. Snapshot the composition-8 decision table.
- [ ] 2410. Add a static review matrix for tasks 2401–2410.

## O2IX — Capacity edges 8 (2411–2420)

- [ ] 2411. Test registry with 100k tools rejected-or-capped typed.
- [ ] 2412. Test schema compile of 100 schemas cached.
- [ ] 2413. Test toolset with 10k grants evaluated.
- [ ] 2414. Test MCP with 100k-frame session ring-capped.
- [ ] 2415. Test dispatch with 10k queued capped typed.
- [ ] 2416. Test delegation with 10k subtasks capped typed.
- [ ] 2417. Test web-fetch with 100MB body capped typed.
- [ ] 2418. Test skill execution with 1GB cap typed.
- [ ] 2419. Snapshot the capacity-8 decision table.
- [ ] 2420. Add a static review matrix for tasks 2411–2420.

## O2IY — Audits 8 (2421–2430)

- [ ] 2421. Full redaction audit for tasks 2001–2420.
- [ ] 2422. Full no-mock audit for tasks 2001–2420.
- [ ] 2423. Verify scanner covers all new fixture dirs.
- [ ] 2424. Verify taxonomy matches code on main.
- [ ] 2425. Verify no live backend claimed by any test.
- [ ] 2426. Verify browser surfaces stay schema-only.
- [ ] 2427. Verify delegation tests use temp sandboxes.
- [ ] 2428. Verify MCP tests use fixture transports.
- [ ] 2429. Snapshot the audits-8 checklist.
- [ ] 2430. Add a static review matrix for tasks 2421–2430.

## O2IZ — Pre-final audit (2431–2440)

- [ ] 2431. Reconcile all O2 rollups 2001–2430.
- [ ] 2432. Verify numbering sequential 1..2500 with no gaps.
- [ ] 2433. Verify open boxes map to open PRs or named blockers.
- [ ] 2434. Verify no O2 file imports provider/loop/CLI code.
- [ ] 2435. Verify no registry test uses a live server.
- [ ] 2436. List every deferred executable check with its owner.
- [ ] 2437. Publish the pre-final index for registry and MCP.
- [ ] 2438. Snapshot the pre-final checklist.
- [ ] 2439. Verify decision tables 4–8 mutually consistent.
- [ ] 2440. Add a static review matrix for tasks 2431–2440.

## O2JA — Evidence rollup 8 (2441–2450)

- [ ] 2441. Roll up hardening-6/7/8 evidence per surface.
- [ ] 2442. Verify every 2001–2440 box cites a test or named blocker.
- [ ] 2443. Verify no 2001–2440 box duplicates an older box.
- [ ] 2444. Verify error snapshots byte-stable across runs.
- [ ] 2445. Verify redaction checklists 5–8 pass the scanner.
- [ ] 2446. Verify no-mock checklists 5–8 pass the scanner.
- [ ] 2447. Roll up capacity-6/7/8 evidence.
- [ ] 2448. Roll up composition-6/7/8 evidence.
- [ ] 2449. Snapshot the rollup-8 index.
- [ ] 2450. Add a static review matrix for tasks 2441–2450.

## O2JB — Lane 2500 completion (2451–2500, 50 boxes)

- [ ] 2451. Add a final O2HI–O2JA evidence rollup.
- [ ] 2452. Reconcile all O2 rollups 1–2500.
- [ ] 2453. List every deferred executable check with its owner.
- [ ] 2454. Add a no-mock audit for the full lane.
- [ ] 2455. Add a secret scan for the full lane.
- [ ] 2456. Verify no later-tool schema claims a live backend.
- [ ] 2457. Verify no registry test uses a live server.
- [ ] 2458. Add a changelog entry for the 2500-task lane.
- [ ] 2459. Add a static review matrix for all 2500 tasks.
- [ ] 2460. Publish the wave completion report for registry and MCP.
- [ ] 2461. Verify O2 block ranges are contiguous 1..2500.
- [ ] 2462. Verify each O2HI–O2JA block holds exactly 10 boxes (O2JB is the 50-box closeout).
- [ ] 2463. Verify no O2 box edits another lane's paths.
- [ ] 2464. Verify all O2 decision tables cite `main` code.
- [ ] 2465. Verify all O2 audits ran the real scanners (CI).
- [ ] 2466. Verify open O2 boxes have owners or blockers.
- [ ] 2467. Refresh the next-open-ranges note for O2.
- [ ] 2468. Date-stamp the O2 2500 completion with main commit.
- [ ] 2469. Snapshot the O2 lane-final checklist.
- [ ] 2470. Add a static review matrix for tasks 2461–2470.
- [ ] 2471. Verify browser-schema tasks stayed schema-only.
- [ ] 2472. Verify MCP tests never touched live network.
- [ ] 2473. Verify delegation tests used temp sandboxes.
- [ ] 2474. Verify capacity tests asserted real caps.
- [ ] 2475. Verify composition tests ran dispatch for real.
- [ ] 2476. Verify error snapshots match code on main.
- [ ] 2477. Verify redaction audits covered new fixtures.
- [ ] 2478. Verify no-mock audits covered new tests.
- [ ] 2479. Snapshot the O2 lane-closeout index.
- [ ] 2480. Add a static review matrix for tasks 2471–2480.
- [ ] 2481. Reconcile O2 checkbox ticks against merged PRs.
- [ ] 2482. Verify no box ticked by an unmerged PR.
- [ ] 2483. Verify no merged box left unticked past one session.
- [ ] 2484. Verify O2HI–O2JB headers state correct ranges.
- [ ] 2485. Verify TASK-INDEX O2 row reads 2500.
- [ ] 2486. Verify ASSIGNMENTS O2 ranges cover 1–2500.
- [ ] 2487. Verify docs-gate O2 count reads 2500.
- [ ] 2488. Publish the O2 2500-task lane report.
- [ ] 2489. Snapshot the O2 2500-task evidence map.
- [ ] 2490. Add a static review matrix for tasks 2481–2490.
- [ ] 2491. Verify no O2 task waits on another active lane.
- [ ] 2492. Verify cut-lane paths untouched by O2 work.
- [ ] 2493. Verify Hermes can consume O2 evidence as-is.
- [ ] 2494. Verify Buffy merge-log covers O2 merges in order.
- [ ] 2495. Verify CHANGELOG covers O2 waves in order.
- [ ] 2496. Close resolved O2 blocker rows with clearing PR.
- [ ] 2497. Carry open O2 blockers with named owners.
- [ ] 2498. Add a changelog entry for the O2 2500-box wave.
- [ ] 2499. Add a static review matrix for all 2500 O2 tasks.
- [ ] 2500. Publish the lane completion report for registry and MCP.

## Adopted Vibe-2 scope (W83–W165, tasks 831–1660)

Worked in place in `agents/vibe-2.md` (boxes keep W-numbers; ticked by
Vibe-2 merge desk on merge). Loop paths owned for these boxes only:
`crates/hermes-agent/src/approval*`, `dispatch*`, budget, outcome.
Same rules: max 3 boxes per PR, lowest-open first, fixture
provider/doubles only, no live provider.
