# Frozen interfaces — M0

Date: 2026-12-05. Owner: Buffy. Implementations belong to the lane named below.

These eight shapes are the contract. A lane may not invent a parallel type. The
base's existing public types are the starting point; where a type is absent, the
lane adds it with the name and behavior below. Signatures may gain private
helpers, but a rename or a shape change needs a contract PR first.

| Contract | Required shape | Owner | State |
|---|---|---|---|
| Config/profile | `HermesHome`, `Profile`, `Config`, `resolve_home`, `load`, `masked_view` | Lyra | planned |
| State read/write | open read-only and writable; `list`, `get`, `create`, `append`; no schema fork | Lyra | planned |
| Provider | `Provider`, `ChatRequest`, `ChatEvent`, `ProviderError`, `stream_chat`; real HTTP in production | Lapis | partial base |
| Prompt | `PromptInput`, `build_system_prompt`, stable slot order | Lapis | planned |
| Tool | `Tool`, `ToolCall`, `ToolResult`, `ToolError`, JSON schema | OpenCode-2 | partial base |
| Approval | `ApprovalRequest`, `ApprovalDecision`, deny by default | Codex | planned |
| Events | `AgentEvent` for `message.start`, `message.delta`, `message.complete`, `tool.*`, `usage`, `error`, `status` | Codex | planned |
| Session | `SessionStore` used by the loop and CLI | Lyra | planned |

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

## Compile-test blocker

Task B1-12 asks for compile-time drift tests. They cannot be written against
`HermesHome`, `Config`, `SessionStore`, `AgentEvent`, or `ApprovalDecision`
because those types do not exist in the base yet. Adding placeholder types to
make the tests compile would be mock code, so the tests stay open until the
owning lane lands the real type. The freeze above is documentation plus review,
not a substitute for those tests.

Base types that do exist can be pinned immediately once their owner confirms
the exported name; the provider and tool rows are the first candidates.
