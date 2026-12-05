# Frontend investigation backlog

Status: open. Owner: Buffy triage; named agent runs the investigation.
Each item ends with evidence in `verification/` or `research/frontend/`.

## I1 — Exact Hermes CLI/TUI parity inventory

- Why: hbb TUI must not regress documented Hermes behavior.
- Method: extract keymap, slash commands, overlays, status fields, and config
  keys from the installed docs and source; compare with `SPEC.md` §13.
- Owner: Buffy. Output: `research/frontend/hermes-parity.md`.

## I2 — TUI test harness

- Why: PTY tests for alternate screen, overlays, tabs, and restore are fragile.
- Method: compare pure state snapshots, ratatui buffer snapshots, and PTY golden
  frames; choose one primary and one integration layer.
- Owner: Rowan. Output: `research/frontend/tui-testing.md`.

## I3 — Keymap configuration format

- Why: "configurable keymap" needs conflict and migration rules.
- Method: inspect Codex `tui.keymap`, Claude keybindings, OpenCode leader keys;
  define a minimal TOML shape with unknown-action errors.
- Owner: Rowan. Output: `research/frontend/keymap-inventory.md`.

## I4 — `@` file reference semantics

- Why: reading files locally bypasses gateway tools and approvals.
- Method: decide local read vs gateway attachment, range syntax, binary/large
  file limits, secret-file refusal, and path traversal rules.
- Owner: Lyra. Output: decision in `verification/decisions.md`.

## I5 — PTY shell drawer security

- Why: a local shell is outside the agent's approval boundary.
- Method: define opt-in, working directory, env allowlist, approval, output
  capture, and no-secret logging; compare Gemini/OpenCode/Crush behavior.
- Owner: Buffy + Lyra. Output: `verification/security.md`.

## I6 — Remote attach feasibility

- Why: Codex/OpenCode/Crush support remote servers; Hermes exposes loopback only.
- Method: inspect `hermes gateway attach`, auth, ticket scope, TLS, and
  `start_context`; decide if a remote mode is possible without weakening auth.
- Owner: Lyra. Output: `research/frontend/remote-attach.md`.

## I7 — Session tabs resource limits

- Why: multiple live sessions multiply sockets and memory.
- Method: measure gateway session cost, define max tabs, lazy subscribe, and
  unload behavior.
- Owner: Lyra. Output: `verification/performance.md`.

## I8 — Notifications and auto-recap portability

- Why: OSC 9/BEL/native notifications differ across terminals.
- Method: test macOS Terminal, iTerm2, Ghostty, WezTerm, VS Code, tmux, SSH;
  fall back to BEL; recap only when unfocused.
- Owner: Rowan. Output: `research/frontend/terminal-matrix.md`.

## I9 — Inline image protocols

- Why: kitty/iTerm/sixel/unicode support differs.
- Method: capability detect and fallback order; strip images in non-TTY and
  `NO_COLOR`-safe output.
- Owner: Rowan. Output: `research/frontend/terminal-matrix.md`.

## I10 — Windows ConPTY and terminal matrix

- Why: TUI raw mode, resize, paste, and shell drawer behave differently.
- Method: test Windows Terminal, PowerShell, WSL, macOS Terminal, iTerm2,
  Ghostty, Linux, tmux, SSH.
- Owner: Rowan. Output: `research/frontend/terminal-matrix.md`.

## I11 — TUI performance and memory

- Why: full-screen rendering must not leak or grow with transcript length.
- Method: measure first frame, event-to-render p95, RSS at 1/100/1000 turns,
  and tab count; compare with CLI.
- Owner: Buffy. Output: `verification/performance.md`.

## I12 — Accessibility and plain mode

- Why: color, motion, and mouse cannot be required.
- Method: verify `NO_COLOR`, `TERM=dumb`, high contrast, screen-reader-safe
  plain output, and keyboard-only reachability.
- Owner: Buffy. Output: `verification/acceptance.md`.

## I13 — Frontend extension hooks

- Why: Claude mods and Codex plugins draw UI; hbb has no extension model.
- Method: decide whether any hooks are safe in v1 or whether plugins remain
  gateway/runtime-only.
- Owner: Lyra. Output: `verification/decisions.md`.

## I14 — Session export and share boundary

- Why: transcript export shape is unverified; share links are a service.
- Method: capture `session.export`; keep sharing out unless a local file export
  is enough.
- Owner: Lyra. Output: `research/cli-rewrite-requirements.md`.

## I15 — Voice and audio

- Why: Hermes has voice; hbb has no audio stack.
- Method: decide delegate-only for v1, or a native capture/playback path later.
- Owner: Rowan. Output: `verification/decisions.md`.

## I16 — Clipboard and paste safety

- Why: image paste and bracketed paste can leak secrets or hang.
- Method: cap size, detect binary, strip control chars, never log payload.
- Owner: Rowan. Output: `verification/security.md`.

## I17 — Diff review model

- Why: tools edit files directly; a frontend-only "reject hunk" may lie.
- Method: map review actions to gateway checkpoints/rewind, or keep review
  read-only.
- Owner: Buffy. Output: `verification/decisions.md`.

## I18 — Interface switch failure UX

- Why: a TUI crash must not lose the turn or session.
- Method: test no-TTY, missing terminal capability, panic, SIGTERM, SIGHUP;
  require session id and CLI fallback.
- Owner: Rowan. Output: `research/frontend/switch-failures.md`.

## I19 — Harness licensing and clean-room policy

- Why: "copy their front end" must not copy code or assets.
- Method: record licenses and separate behavior notes from implementation.
- Owner: Buffy. Output: `verification/repo.md`.

## I20 — Which gaps are real

- Why: Hermes already has many surveyed features; avoid duplicate work.
- Method: run the parity inventory before scheduling any TUI feature.
- Owner: Buffy. Output: `research/frontend/gaps.md` revision.
