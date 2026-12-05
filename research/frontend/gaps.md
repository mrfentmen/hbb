# Frontend gap triage

Status: first pass. Companion to
[`harness-survey.md`](harness-survey.md).
Owner: Buffy. Decisions are product-level, not implementation approval.

## Decision legend

- **Adopt** — frontend-only, fits `hbb`, scheduled in `TODO.md`.
- **Match** — Hermes already has it; `hbb` TUI must reach parity before v1.
- **Research** — needs a contract, security model, or terminal test first.
- **Reject** — runtime/service feature outside the client boundary.

## Ranked gaps

| # | Gap | Evidence | Hermes today | Decision | Task |
|---:|---|---|---|---|---|
| 1 | One Rust binary with explicit CLI/TUI switch | Codex TUI/`exec`; Claude `/tui`; OpenCode `mini`/TUI | Has switch, but TUI is a Node subprocess | **Adopt** | 51, 52 |
| 2 | Shared session across interfaces | All harnesses resume sessions | Shared gateway sessions already | **Match** | 31, 62 |
| 3 | Command palette | OpenCode `Ctrl+P` | Slash commands only | **Adopt** | 59 |
| 4 | `@` file refs with ranges | OpenCode `@src/auth.ts#20-45` | Path completion; exact `@` semantics unverified | **Adopt** | 59, 66 |
| 5 | Transcript search/viewer | Claude `Ctrl+O`, `Ctrl+R`; Codex workspace | Transcript browsing, no full search found | **Adopt** | 59 |
| 6 | Configurable keymap + Vim mode | Codex `tui.keymap`; Claude/Gemini Vim | Fixed keymap | **Adopt** | 57 |
| 7 | Session tabs + agent view | Claude agent view; OpenCode tabs; Codex workspace | Session switcher + subagent dock | **Match + improve** | 54, 58 |
| 8 | Real PTY shell drawer | Gemini interactive shell; OpenCode/Crush `!` | `!` shell mode, PTY depth unverified | **Research + adopt** | 60, 74 |
| 9 | Diff timeline / review | OpenCode/Codex/Claude | Inline tool diffs | **Adopt as view** | 56 |
| 10 | Notifications + auto-recap | Codex notifications/recap | Bell config; recap unverified | **Research + adopt** | 61 |
| 11 | Flicker-free fullscreen, flat memory | Claude fullscreen; Gemini renderer | Alternate screen TUI | **Match** | 53, 62 |
| 12 | Light/dark detection + theme override | Codex/Claude/Crush | Skins + light detection | **Match** | 56 |
| 13 | Inline images / clipboard image | Codex/Claude/Gemini/OpenCode | Yes | **Match** | 61 |
| 14 | Mouse optional, keyboard complete | Claude/Gemini/OpenCode/Crush | Mouse-friendly TUI | **Match** | 57, 62 |
| 15 | Remote app-server attach | Codex `--remote`; OpenCode/Crush server | Loopback only | **Research** | 69, 80 |
| 16 | IDE context | Codex `/ide` | ACP/IDE integration exists separately | **Research** | 79 |
| 17 | LSP context | Crush | Runtime tools, not client | **Reject** | — |
| 18 | MCP channels | Crush | Runtime/plugin feature | **Reject** | — |
| 19 | Share conversation link | OpenCode | Needs service/privacy model | **Reject** | — |
| 20 | Theme marketplace | Crush | Skins exist; distribution is separate | **Defer** | — |

## Hermes features that must match in the TUI

These are not gaps. Shipping a TUI without them is a regression:

- modal approval and clarify with deny default
- model picker, session picker, help, usage
- queued prompts, steer, interrupt
- subagent/process dock
- rewind/backtrack and fork
- skins and light-terminal detection
- LaTeX, inline images, paste collapse
- external editor, history, completion
- status line: model, context, cost, branch, queue, background work
- terminal restore and resize

## Features that must stay out of the client

| Feature | Why |
|---|---|
| LSP diagnostics/rename | Requires runtime tool integration and workspace indexing |
| MCP channels | Requires plugin/runtime event delivery |
| Multi-model routing | Gateway/provider concern |
| Conversation hosting/share | Service, storage, privacy, retention |
| Agent-loop changes | Python runtime is out of scope |

If Hermes later exposes an RPC for one of these, add it as a frontend consumer,
not a reimplementation.

## Improvement thesis

Hermes already has the richest terminal feature set in this survey. `hbb` should
not try to out-feature it by reimplementing the agent. The credible improvement
is:

1. Native Rust speed and a single binary.
2. One switch that keeps the same session and protocol.
3. CLI-first scriptability without sacrificing the TUI.
4. A few frontend gaps Hermes does not cover well: palette, `@` ranges,
   transcript search, configurable keys, tabs, PTY drawer.
5. Better failure behavior: clear fallback, session id on crash, no fake state.

## Next research

See [`investigation-backlog.md`](investigation-backlog.md). Nothing in this file
authorizes implementation before the relevant investigation is resolved.
