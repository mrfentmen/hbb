# OpenCode-2 — 30 tasks

Owner: OpenCode-2. Branch prefix: `agent/opencode-2/`.
Read [`RULES.md`](../RULES.md), [`ASSIGNMENTS.md`](ASSIGNMENTS.md), [`SPEC.md`](../SPEC.md),
and [`research/option-b/week-one.md`](../research/option-b/week-one.md) first.

Owned paths: `crates/hermes-tools/src/lib.rs`, `registry.rs`, `schema.rs`,
`mcp.rs`, `web.rs`, `browser.rs`, `skill.rs`; `crates/hermes-toolsets/**`;
registry/MCP tests.

OpenCode-1 owns the local tool modules. Do not edit them.

No invented tool names. No fake MCP server. No hidden tool enablement.

## O20 — Tool contract and registry (1–6)

Branch: `agent/opencode-2/o20-registry`

- [ ] 1. Define the `Tool` trait: name, schema, execute, approval metadata.
- [ ] 2. Define `ToolCall`, `ToolResult`, and `ToolError`.
- [ ] 3. Define JSON schema generation and stable ordering.
- [ ] 4. Validate model arguments against the schema before execution.
- [ ] 5. Build the registry and register OpenCode-1's tools.
- [ ] 6. Resolve tool aliases and reject unknown names with a typed error.

Acceptance: the loop can list and call every M1 tool; invalid args fail early.

## O21 — Toolsets (7–12)

Branch: `agent/opencode-2/o21-toolsets`

- [ ] 7. Implement tool enable/disable per session.
- [ ] 8. Define the M1 toolset distribution.
- [ ] 9. Load toolset descriptions from real data.
- [ ] 10. Reject a toolset that references an unknown tool.
- [ ] 11. Add toolset tests for enable, disable, and unknown names.
- [ ] 12. Document the M1 toolset and the later parity target.

Acceptance: the loop sees only enabled tools; no silent fallback.

## O22 — MCP client (13–19)

Branch: `agent/opencode-2/o22-mcp`

- [ ] 13. Freeze the MCP client contract: server, transport, tool, call.
- [ ] 14. Implement MCP stdio transport.
- [ ] 15. Implement MCP HTTP transport.
- [ ] 16. Discover server tools and map them into the registry.
- [ ] 17. Call a tool and decode the result.
- [ ] 18. Map MCP errors into `ToolError` without string matching.
- [ ] 19. Add an MCP fixture server and tests.

Acceptance: one real MCP server lists and executes one tool.

## O23 — Later tool surfaces (20–25)

Branch: `agent/opencode-2/o23-later-tools`

- [ ] 20. Define the skill tool schema and loader contract.
- [ ] 21. Implement the read-only skill loader.
- [ ] 22. Define the web fetch tool schema; implement after M1.
- [ ] 23. Define the web search tool schema; implement after M1.
- [ ] 24. Define the browser tool schema; do not fake a browser.
- [ ] 25. Define delegation/subagent tool schema; wire only with the real loop.

Acceptance: no later tool is advertised to the model before it works.

## O24 — Integration and evidence (26–30)

Branch: `agent/opencode-2/o24-integration`

- [ ] 26. Define the tool-output rendering contract for CLI and TUI.
- [ ] 27. Publish the tool permission matrix: read, write, network, approval.
- [ ] 28. Integrate registry + toolsets with the agent loop.
- [ ] 29. Save redacted registry/MCP fixtures and docs.
- [ ] 30. Publish registry/toolset evidence with exact commands and gaps.

Acceptance: registry, toolsets, and MCP tests pass; no mock in production.
