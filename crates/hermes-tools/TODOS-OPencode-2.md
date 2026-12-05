# OpenCode-2 work plan — 72 todos (O20–O24, 30 tasks expanded)

Branch: `agent/opencode-2/o20-registry` (O20 now). Later packages branch off same prefix.
Scope: owned paths only. No edits outside `crates/hermes-tools/src/lib.rs, registry.rs, schema.rs, mcp.rs, web.rs, browser.rs, skill.rs` and `crates/hermes-toolsets/**`.
Base blocker: parity base not imported; root Cargo.toml (Buffy) lacks hermes-* members. New crates ship detached `[workspace]` so `cargo test --manifest-path` works without touching Buffy files. Buffy merge needed to join workspace.

## O20 — Tool contract and registry (tasks 1–6) — THIS BRANCH
- [x] T01 (t1) Draft Tool trait shape: name, description, schema, execute, approval metadata
- [x] T02 (t1) Implement ApprovalLevel enum (read-only vs needs-approval) with docs
- [x] T03 (t1) Implement Tool trait in lib.rs, Send+Sync, no todo!/unimplemented!
- [x] T04 (t2) Define ToolCall struct (name, arguments Value, session id)
- [x] T05 (t2) Define ToolResult struct (output, structured, truncated flag)
- [x] T06 (t2) Define ToolError enum (UnknownTool, InvalidArgs, ExecutionFailed, Timeout, Denied, Internal) with Display, no string-matching API
- [x] T07 (t3) Define ToolSchema + ParameterSchema with BTreeMap properties
- [x] T08 (t3) Implement to_json() with stable key ordering, additionalProperties false
- [x] T09 (t3) Add schema ordering test (serialize twice identical, keys sorted)
- [x] T10 (t4) Implement validate() subset: object, required, types, enum, additionalProperties
- [x] T11 (t4) Wire validate-before-execute in registry call path
- [x] T12 (t4) Add invalid-args-fail-early test (execute counter stays 0)
- [x] T13 (t5) Implement Registry: register, list sorted, get
- [x] T14 (t5) Registry holds Arc<dyn Tool>, duplicate-name typed error
- [x] T15 (t5) Document OpenCode-1 blocker: real M1 tool registration pending their impls, no stubs
- [x] T16 (t6) Implement alias map with resolve(), loop detection
- [x] T17 (t6) Unknown name returns ToolError::UnknownTool (typed), test it
- [x] T18 (gate) Run cargo fmt, clippy -D warnings, cargo test for hermes-tools; record results

## O21 — Toolsets (tasks 7–12) — NEXT BRANCH agent/opencode-2/o21-toolsets
- [ ] T19 (t7) Define Toolset struct: name, description, tools list, enabled flag
- [ ] T20 (t7) Implement per-session enable/disable (HashSet/BTreeSet overlay)
- [ ] T21 (t7) Registry.list_enabled() filters by session enablement
- [ ] T22 (t8) Define M1 toolset distribution constant (terminal, read, write, edit, search, todo)
- [ ] T23 (t8) No invented names: assert M1 names match SPEC §13 only
- [ ] T24 (t9) Load toolset descriptions from real data file (JSON in crate, not hardcoded marketing copy)
- [ ] T25 (t9) Description loader test with temp file
- [ ] T26 (t10) Reject toolset referencing unknown tool at load time, typed error
- [ ] T27 (t11) Tests: enable, disable, unknown names, empty toolset
- [ ] T28 (t11) No silent fallback test: disabled tool resolves to Denied/Unknown, never runs
- [ ] T29 (t12) Document M1 toolset + later parity target in toolsets README/docs
- [ ] T30 (gate) fmt/clippy/test for hermes-toolsets; record

## O22 — MCP client (tasks 13–19) — BRANCH agent/opencode-2/o22-mcp
- [ ] T31 (t13) Freeze MCP client contract: ServerConfig, Transport, McpTool, McpCall structs
- [ ] T32 (t13) Document contract in mcp.rs docs + how it maps to Tool trait
- [ ] T33 (t14) Implement MCP stdio transport (spawn, JSON-RPC framing, real pipes)
- [ ] T34 (t14) Stdio test with fixture server script (test-only helper, #[cfg(test)])
- [ ] T35 (t15) Implement MCP HTTP transport (POST JSON-RPC, real reqwest)
- [ ] T36 (t15) HTTP test against local test server (#[cfg(test)] only)
- [ ] T37 (t16) Discover server tools: list_tools + map to registry entries
- [ ] T38 (t16) Schema conversion MCP->ToolSchema preserves required/order
- [ ] T39 (t17) Call tool: send call, decode result content blocks to ToolResult
- [ ] T40 (t17) Truncation + control-char sanitization on MCP output
- [ ] T41 (t18) Map MCP errors to ToolError variants without string matching (typed codes)
- [ ] T42 (t19) Add MCP fixture server + integration tests (list + execute one tool)
- [ ] T43 (gate) fmt/clippy/test incl. MCP; live-server evidence separate from local doubles

## O23 — Later tool surfaces (tasks 20–25) — BRANCH agent/opencode-2/o23-later-tools
- [ ] T44 (t20) Define skill tool schema + loader contract (read-only)
- [ ] T45 (t20) Loader contract test: missing dir = typed error, not empty success
- [ ] T46 (t21) Implement read-only skill loader (list + read SKILL.md, no exec)
- [ ] T47 (t21) Skill loader redaction test (no secrets in output)
- [ ] T48 (t22) Define web fetch schema; gate impl behind M1 (not advertised)
- [ ] T49 (t22) Web fetch impl only with real HTTP, tests on local server
- [ ] T50 (t23) Define web search schema; gate impl behind M1
- [ ] T51 (t23) Web search impl only with real provider key or blocked status
- [ ] T52 (t24) Define browser schema; never fake browser (blocked until real backend)
- [ ] T53 (t25) Define delegation/subagent schema; wire only with real loop (Codex), else blocked
- [ ] T54 (gate) Assert later tools hidden from M1 list_enabled test

## O24 — Integration and evidence (tasks 26–30) — BRANCH agent/opencode-2/o24-integration
- [ ] T55 (t26) Define tool-output rendering contract (stdout vs stderr, caps, sanitization)
- [ ] T56 (t26) Rendering tests: control chars stripped, cap applied, no raw JSON default
- [ ] T57 (t27) Publish permission matrix doc: read/write/network/approval per M1 tool
- [ ] T58 (t27) Matrix matches SPEC §13 + guard rules, no invented permissions
- [ ] T59 (t28) Integrate registry+toolsets with agent loop (Codex interface only, no loop stub)
- [ ] T60 (t28) If loop interface missing: leave blocked, tests only, no stub
- [ ] T61 (t29) Save redacted registry/MCP fixtures under tests/fixtures (scan for secrets)
- [ ] T62 (t29) Docs: registry + toolset usage for loop/CLI consumers
- [ ] T63 (t30) Publish evidence: exact commands, outputs, gaps, blocked items
- [ ] T64 (gate) Full gate: fmt --check, clippy --all-targets -- -D warnings, cargo test

## Cross-cutting (all branches)
- [ ] T65 No mock in production: grep todo!/unimplemented!/fixture selectors in src/
- [ ] T66 Secrets scan: no keys/tokens/.env values in code, tests, fixtures
- [ ] T67 License headers: MIT + provenance notes where base-derived
- [ ] T68 Keep diffs small: one commit per logical module, coherent messages
- [ ] T69 Push only to agent/opencode-2/*, never main; open PR with task IDs + commands + results
- [ ] T70 Never edit Buffy/Lyra/Rowan/Lapis/Codex/OpenCode-1/Hermes/Vibe paths; propose contracts via PR comments
- [ ] T71 Rebase only own branch on main when needed; never touch another agent branch
- [ ] T72 After each session: cargo clean if target/ >2GB or session ends and no build needed next
