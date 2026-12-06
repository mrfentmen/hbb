# OpenCode-2 — 400 tasks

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
