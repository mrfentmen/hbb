# Terminal harness survey

Status: first pass, sourced from public docs on 2026-12-05.
Owner: Buffy. Scope: frontend behavior only, not agent runtime internals.

Goal: identify terminal UX patterns worth adopting for `hbb`, separate them from
runtime features `hbb` cannot own, and avoid claiming Hermes lacks something it
already has.

**Clean-room note:** copy behavior and interaction patterns, never source code,
assets, themes, or licensed text. Implementation is original Rust.

## Sources

- Codex CLI: <https://developers.openai.com/codex/cli>,
  <https://developers.openai.com/codex/cli/reference>,
  <https://developers.openai.com/codex/cli/slash-commands>,
  <https://developers.openai.com/codex/noninteractive>,
  <https://developers.openai.com/codex/config-sample>.
- Claude Code: <https://code.claude.com/docs/en/interactive-mode>,
  <https://code.claude.com/docs/en/fullscreen>,
  <https://code.claude.com/docs/en/agent-view>,
  <https://code.claude.com/docs/en/terminal-config>.
- Gemini CLI: <https://github.com/google-gemini/gemini-cli>,
  <https://github.com/google-gemini/gemini-cli/blob/main/docs/cli/cli-reference.md>,
  <https://geminicli.com/docs>,
  <https://developers.googleblog.com/en/say-hello-to-a-new-level-of-interactivity-in-gemini-cli/>.
- OpenCode: <https://opencode.ai/terminal>,
  <https://opencode.ai/docs/tui>,
  <https://opencode.ai/docs/cli/tui>,
  <https://opencode.ai/docs/cli>.
- Crush: <https://crush.charm.land>, <https://crush.charm.land/llms-full.txt>,
  <https://github.com/charmbracelet/crush>.
- Hermes: `website/docs/user-guide/cli.md`,
  `website/docs/user-guide/tui.md`, `website/docs/reference/slash-commands.md`
  in the installed tree.

## Interface modes

| Harness | Default | Secondary mode | Switch mechanism |
|---|---|---|---|
| Codex | Interactive TUI | `codex exec` non-interactive | Subcommand |
| Claude Code | CLI with optional fullscreen renderer | `/tui fullscreen`, `/tui default` | Slash command |
| Gemini CLI | Interactive REPL | `-p` headless | Flag |
| OpenCode | TUI | `opencode mini` scrollback, `opencode run` | Subcommand |
| Crush | TUI | `crush run` headless, server mode | Subcommand |
| Hermes | Classic CLI | Modern TUI | `--tui`, `--cli`, `HERMES_TUI`, `display.interface` |
| **hbb target** | **CLI** | **TUI** | `--tui`, `--cli`, `HB_INTERFACE`, `display.interface` |

Observation: every mature harness has exactly this split — a scriptable
non-interactive path and a rich interactive path. Hermes already has it too.
`hbb`'s difference is one Rust binary, one session model, and one switch across
both renderers.

## Capability matrix

Legend: Y = documented, P = partial or context-dependent, — = not found in the
reviewed docs, `?` = needs verification.

| Capability | Codex | Claude | Gemini | OpenCode | Crush | Hermes | hbb plan |
|---|---|---|---|---|---|---|---|
| Full-screen TUI | Y | Y (opt-in renderer) | Y (REPL) | Y | Y | Y | Y opt-in |
| Scrollback/classic mode | Y (`exec`) | Y | Y | Y (`mini`) | Y (`run`) | Y (classic CLI) | Y default |
| Alternate-screen toggle | Y config | Y `/tui` | P | — | — | Y (`--tui-native`) | Y via mode |
| Session resume | Y | Y | Y | Y | Y | Y | Y |
| Multiple live sessions/tabs | Y workspace | Y agent view | — | Y tabs | P | Y switcher | Y tabs |
| Subagent/background view | Y | Y | P | Y agents | P | Y dock/overlay | Y agent view |
| Approval policy switch | Y `/permissions` | Y modes | Y | Y | Y | Y | Y |
| Diff timeline/review | Y | Y | Y | Y | Y | Y inline | Y cards + detail |
| Command palette | P slash | P | P | Y `Ctrl+P` | P | — | Y |
| `@` file refs with range | Y images/files | P | P | Y `@file#20-45` | P | P path completion | Y |
| `!` shell mode | P | P | Y PTY shell | Y | Y | Y classic | Y + PTY drawer |
| Transcript search | Y | Y `Ctrl+O`/`Ctrl+R` | P | P | P | ? | Y |
| Rewind/fork | P | Y | Y checkpoints | Y undo/redo | P | Y rewind/fork | Y |
| Configurable keymap | Y | Y | P | Y leader | P | — | Y |
| Vim input mode | P | Y | Y `/vim` | P | — | — | Y optional |
| Themes / light-dark | Y | Y | Y | Y | Y | Y skins | Y |
| Notifications / auto-recap | Y | P | P | P | Y | P | Y optional |
| Inline images | Y | Y | Y | P | P | Y | Y optional |
| Mouse support | Y | Y fullscreen | Y | Y | Y | Y TUI | Y optional |
| Remote/server attach | Y app-server | P | — | Y server | Y server | — (loopback only) | research only |
| LSP context | — | P | P | Y | Y | P runtime | out of frontend |
| MCP channels | — | P | — | — | Y | P runtime | out of frontend |
| Share conversation | — | — | — | Y | — | — | out of frontend |
| Headless JSON/stream | Y `exec` | Y `-p` | Y | Y `run` | Y `run` | Y `-z` | Y |

## Hermes baseline (do not re-add as novel)

Hermes already documents:

- CLI default and modern TUI, switchable by `--tui`, `--cli`, `HERMES_TUI`, and
  `display.interface`.
- Non-blocking input, queued prompts, steer, interrupt.
- Modal approvals, clarify, model picker, session picker, help, usage, agents.
- Live subagent/process dock and session switcher.
- Rewind/backtrack and fork, transcript browsing.
- Skins, light-terminal detection, status line, LaTeX, inline images, voice,
  auto-resume.
- Mouse selection and drag, paste collapse, external editor.

`hbb` must match these before claiming improvement. The TUI is not a new idea;
the improvement is a native Rust implementation with a shared session/protocol
layer and a first-class CLI twin.

## Patterns worth adopting

1. **Two modes, one product** (Claude `/tui`, OpenCode `mini`/TUI, Codex
   TUI/`exec`). `hbb` exposes both in one binary and makes switching explicit.
2. **Command palette** (OpenCode `Ctrl+P`): every action discoverable without a
   keymap.
3. **`@` file references with line ranges** (OpenCode): precise context without
   retyping paths.
4. **Transcript search/viewer** (Claude `Ctrl+O`, `Ctrl+R`): long sessions need
   retrieval, not just scrolling.
5. **Configurable keymap + optional Vim mode** (Codex, Claude, Gemini): terminal
   users have strong muscle memory.
6. **Session tabs and agent view** (Claude agent view, Codex workspace,
   OpenCode tabs): one terminal, many live tasks.
7. **Real PTY shell drawer** (Gemini): interactive commands should not hang the
   agent or force a second terminal.
8. **Diff timeline** (OpenCode/Codex/Claude): edits should be reviewable in
   place, not only as tool output.
9. **Notifications and auto-recap** (Codex): long turns should not require
   staring at the terminal.
10. **Flicker-free alternate-screen rendering** (Claude fullscreen, Gemini
    renderer): stable memory and no scroll jump in long sessions.

## Patterns to defer or reject

| Pattern | Decision | Reason |
|---|---|---|
| Remote app-server attach | Research | Hermes exposes loopback attach only; auth/TLS unverified |
| LSP-enhanced context | Reject from frontend | Requires runtime/tool integration, not a renderer |
| MCP channels | Reject from frontend | Runtime/plugin feature |
| Share-link hosting | Reject | Needs a service and privacy model |
| IDE context acquisition | Research | Needs editor protocol; not core terminal UX |
| Full theme marketplace | Defer | Skins exist; do not build a distribution service |
| Copying upstream UI code/assets | Reject | License and clean-room policy |

## Open questions carried to `gaps.md`

- Which capabilities are frontend-only versus gateway/runtime?
- Which Hermes features already satisfy the pattern, and at what fidelity?
- Which additions are v1, which are research, and which are permanent
  non-goals?
