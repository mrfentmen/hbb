# Frozen interfaces — M0

Date: 2026-12-05. Refreshed 2026-12-06 against `main` `383ed62` + this
branch. Owner: Buffy. Implementations belong to the lane named below.

Plugin compatibility: documented gap through M4, opt-in sidecar revisit at
M5. See [`plugin-compatibility.md`](plugin-compatibility.md).

These eight shapes are the contract. A lane may not invent a parallel type. The
base's existing public types are the starting point; where a type is absent, the
lane adds it with the name and behavior below. Signatures may gain private
helpers, but a rename or a shape change needs a contract PR first.

| Contract | Required shape | Owner | State |
|---|---|---|---|
| Config/profile | `HermesHome`, `Profile`, `Config`, `resolve_home`, `load`, `masked_view` | Buffy | landed (`hermes-config`) |
| State read/write | open read-only and writable; `list`, `get`, `create`, `append`; no schema fork | Buffy | landed (`SessionDB`; see deviation 1) |
| Provider | `Provider`, `ChatRequest`, `ChatEvent`, `ProviderError`, `stream_chat`; real HTTP in production | Buffy | landed (`contract.rs`) |
| Prompt | `PromptInput`, `build_system_prompt`, stable slot order | Buffy | landed (`prompt.rs`) |
| Tool | `Tool`, `ToolCall`, `ToolResult`, `ToolError`, JSON schema | OpenCode-2 | landed; duplicate `ToolResult` (deviation 2) |
| Approval | `ApprovalRequest`, `ApprovalDecision`, deny by default | OpenCode-2 (W83–W165) | landed (`approval.rs`) |
| Events | `AgentEvent` for `message.start`, `message.delta`, `message.complete`, `tool.*`, `usage`, `error`, `status` | OpenCode-1 (W0–W82) | landed (`event.rs`) |
| Session | `SessionStore` used by the loop and CLI | Buffy | deviation 1: `SessionDB` seam, no trait |

## Rules

- No trait or handler contains `todo!()`, `unimplemented!()`, or a fake success
  path. A partial module stays `partial` in the ledger.
- A test double lives under `#[cfg(test)]` or `tests/` and is unreachable from
  production code.
- A provider is tested against a local HTTP server; the production path still
  uses `reqwest`.
- A tool is tested against a temp directory; the production path still touches
  the real filesystem through the sandbox guards.
- Errors are typed at the boundary. An error is never converted into an empty
  success.
- Approval is fail-closed: denial, EOF, empty input, timeout, interrupt, and
  dismissal all deny.

## Slot order (prompt)

The prompt builder emits the upstream order and nothing invented:

1. base/system identity
2. `SOUL.md`
3. `MEMORY.md`
4. `USER.md`
5. scoped `AGENTS.md` / `.hermes.md`
6. toolset descriptions and real tool schemas
7. conversation history with tool-call/result pairing
8. current input, then budget/truncation metadata

Discovery scope and precedence are Lapis's; the order above is frozen.

## Landing order

1. Config/profile and state/session interfaces (Lyra).
2. Provider and prompt interfaces (Lapis).
3. Tool registry interface (OpenCode-2), then local tools (OpenCode-1).
4. Event, loop, and approval interfaces (Codex).
5. CLI consumes the runtime (Rowan).

## Compile-test status

Task B1-12 compile-time drift tests remain open in PR #108. The frozen types
now exist; the open work is assert-based drift tests, not placeholder types:

| Contract | Type location |
|---|---|
| Config/profile | `crates/hermes-config/src/{home,load,mask}.rs` |
| State/session | `crates/hermes-state/src/{state,crud}.rs` (`SessionDB`) |
| Provider | `crates/hermes-providers/src/contract.rs` |
| Prompt | `crates/hermes-agent/src/prompt.rs` |
| Tool | `crates/hermes-tools/src/tool.rs`, `registry.rs` |
| Approval | `crates/hermes-agent/src/approval.rs` |
| Events | `crates/hermes-agent/src/event.rs` |

## Contract deviations (2026-12-06)

1. **No `SessionStore` trait.** The loop and CLI use the `SessionDB` methods in
   `hermes-state`; the frozen name is absent. Follow-up: B1-12 either pins
   `SessionDB` as the seam or introduces the trait with a real caller.
2. **Two `ToolResult` types.** `hermes-tools/src/tool.rs` defines a struct and
   `registry.rs` defines an enum with the same name. Follow-up: OpenCode-2
   collapses callers onto the single contract type; no alias-only fix.

Neither deviation is a pass. They are recorded so the drift tests cannot
silently pin two shapes.
