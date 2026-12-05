# Backlog — 70 tasks

Status: `[x]` done, `[ ]` open. Ordered by dependency.
Owner tags: `[lyra/Lx]`, `[rowan/Rx]`, `[buffy/Bx]`; mixed tasks state the split.
Integrator tasks: `agents/buffy.md`. Ownership map: `SPEC.md` §19.
File map: `FILEMAP.md`.
Verified client contract: `research/cli-rewrite-requirements.md`.

## A. Research and contracts (1–8)

- [x] 1. Inventory every top-level command and its options from the live CLI.
- [x] 2. Capture the full help corpus to `research/cli-help.txt` (67 sections).
- [x] 3. Document exact profile + config precedence, including sticky `active_profile`.
- [x] 4. Document gateway attach handshake and `hermes-gateway-v1` requirements.
- [x] 5. Document ACP method surface and its feature gaps vs the TUI gateway.
- [ ] 6. Record baseline startup, RSS, and session-open latency on this machine. [rowan/R7]
- [x] 7. Catalog slash commands, keybindings, and approval/clarify UX.
- [x] 8. Write the architecture and parity plan in `PLAN.md`.

## B. Workspace foundation (9–14)

- [x] 9. Create the Cargo workspace and `hb-cli` binary (scaffold started).
- [ ] 10. Define the error enum and exit-code mapping (0/1/2/3/75/130). [lyra/L1]
- [ ] 11. Add tracing/logging with `tracing` and a `--log-file` flag. [rowan/R2]
- [ ] 12. Add CI: `cargo fmt --check`, `clippy -D warnings`, `cargo test`. [rowan/R1]
- [x] 13. Configure release profile: LTO, strip, panic=abort, reproducible build.
- [ ] 14. Add license, README, and `CONTRIBUTING.md` for the new binary. [rowan/R1]

## C. Config and profiles (15–20)

- [ ] 15. Implement `HERMES_HOME` / `--profile` / sticky-profile resolution. [lyra/L2]
- [ ] 16. Parse `config.yaml` with serde and mirror defaults for required keys. [lyra/L2]
- [ ] 17. Load `.env` with substitution and never log secret values. [lyra/L2]
- [ ] 18. Implement `hb config path|get|set|unset|show|edit`. [rowan/R3]
- [ ] 19. Implement `hb doctor` config validation and missing-credential checks. [rowan/R3]
- [ ] 20. Add config migration/backup guard before any write. [lyra/L2]

## D. Gateway client (21–28)

- [ ] 21. Implement `hermes gateway attach --json [--start] [--recover]` discovery. [lyra/L3]
- [ ] 22. WebSocket connect with the single-use ticket and protocol negotiation. [lyra/L3]
- [ ] 23. Implement JSON-RPC request/response/notification framing with ids. [lyra/L4]
- [ ] 24. Reconnect with backoff, fresh tickets, and bounded retries. [lyra/L5]
- [ ] 25. Send `client.capabilities {server_requests:true}` and handle approvals. [lyra/L4]
- [ ] 26. Handle `runtime.describe` feature detection and `-32601`. [lyra/L4]
- [ ] 27. Demux `message.delta`, `message.complete`, `tool.*`, lifecycle events. [lyra/L5]
- [ ] 28. Map JSON-RPC errors into typed user-facing errors. [lyra/L4]

## E. Chat MVP (29–35)

- [ ] 29. Implement interactive `hb` / `hb chat` CLI against the gateway. [rowan/R5]
- [ ] 30. Implement `hb -z` and `--format stream-json` output contracts. [rowan/R5]
- [ ] 31. Implement session create/resume/list/transcript RPC calls. [lyra/L6]
- [ ] 32. Implement `--model`, `--provider`, `--reasoning`, `--toolsets` overrides. [lyra/L6 wire; rowan/R5 flags]
- [ ] 33. Render tool start/progress/complete with name, args, duration, result. [rowan/R5]
- [ ] 34. Implement cancel, interrupt, queue, and steer. [lyra/L6 wire; rowan/R5 keys]
- [ ] 35. Implement native approval and clarify prompts with safe defaults. [lyra/L6 wire; rowan/R5 CLI + TUI]

## F. CLI interaction (36–40)

- [ ] 36. Build the line-oriented chat loop: stderr prompt, streaming stdout, single-line tool status. [rowan/R4]
- [ ] 37. Render markdown, code blocks, and unified diffs as ANSI text with plain fallback. [rowan/R4]
- [ ] 38. Add line editor, history, paste, and slash/path completion without full-screen UI. [rowan/R4]
- [ ] 39. Match CLI keys: Ctrl+C, Ctrl+D, Ctrl+G, Esc Esc, Tab. [rowan/R4]
- [ ] 40. Implement config color themes and NO_COLOR for CLI output. [rowan/R4]

## G. Command parity (41–46)

- [ ] 41. Port `model`, `config`, `profile` command families. [rowan/R3]
- [ ] 42. Port `sessions`, `skills`, `tools`, `mcp` read/write commands. [rowan/R6]
- [ ] 43. Port `status`, `doctor`, `logs`, `gateway`, `cron`. [rowan/R6]
- [ ] 44. Port `auth`, `secrets`, and `setup` with delegated credential flows. [rowan/R7]
- [ ] 45. Add shell completion and man pages generated from clap. [rowan/R2]
- [ ] 46. Implement explicit passthrough to `hermes <cmd>` for unimplemented commands. [rowan/R2]

## H. Verification and release (47–50)

- [ ] 47. Record and replay gateway contract fixtures in tests. [lyra/L7]
- [ ] 48. Add PTY/e2e tests for CLI chat, approval, cancel, and width. [rowan/R7]
- [ ] 49. Benchmark startup, RSS, binary size, and render latency against targets. [rowan/R7]
- [ ] 50. Package for Homebrew/cargo, document rollout, keep Python fallback. [rowan/R7]

## I. Dual frontend (51–62)

- [ ] 51. Restore and build the `hb-tui` crate with a renderer-agnostic app shell. [rowan/R8]
- [ ] 52. Implement `--tui`/`--cli`/`HB_INTERFACE`/`display.interface` precedence and fallback. [rowan/R8]
- [ ] 53. TUI terminal setup: alternate screen, raw mode, restore, resize, no-TTY guard. [rowan/R8]
- [ ] 54. TUI layout: session tabs, transcript, composer, status line, banner. [rowan/R8]
- [ ] 55. TUI overlays: approval, clarify, model, session, help, rewind. [rowan/R9]
- [ ] 56. TUI markdown, code, diffs, LaTeX, themes, light/dark detection. [rowan/R9]
- [ ] 57. TUI default keymap, configurable bindings, optional Vim mode, mouse toggle. [rowan/R9]
- [ ] 58. TUI session tabs and background agent view with attach/stop/steer. [rowan/R10]
- [ ] 59. TUI command palette, `@` file refs with ranges, transcript search, rewind/fork. [rowan/R10]
- [ ] 60. TUI local PTY shell drawer with explicit approval and env allowlist. [rowan/R10]
- [ ] 61. TUI notifications, auto-recap, light/dark, inline image fallback. [rowan/R10]
- [ ] 62. PTY/e2e for CLI, TUI, switching, restore, resize, and failure fallback. [rowan/R11]

## J. Frontend investigation (63–70)

- [ ] 63. Publish the Codex/Claude/Gemini/OpenCode/Crush frontend survey. [buffy/B11]
- [ ] 64. Triage gaps into frontend-only, runtime, research, and reject. [buffy/B12]
- [ ] 65. Inventory Hermes CLI/TUI/slash/keymap/overlay parity. [buffy/B11]
- [ ] 66. Define renderer-agnostic event API, switch/resume contract, and `@`/shell decisions. [lyra/L8]
- [ ] 67. Publish the planned file map and module boundaries. [buffy/B11]
- [ ] 68. Choose the TUI test harness: state snapshots, buffer snapshots, or PTY golden frames. [rowan/R11]
- [ ] 69. Assess remote/app-server attach without weakening auth or TLS. [lyra/L8]
- [ ] 70. Publish the macOS/Linux/Windows/tmux/SSH terminal compatibility matrix. [rowan/R11]
