# Rowan — CLI, TUI, and release work order

> Historical: this is the client-only work order. It is superseded by
> [`ASSIGNMENTS.md`](ASSIGNMENTS.md). Rowan now owns the real `hbb` CLI and
> later the TUI.

Owner: Rowan. Branch prefix: `agent/rowan/`.
Read [`RULES.md`](../RULES.md) and [`agents/README.md`](README.md) first.
Owned paths: `crates/hb-cli/**`, `crates/hb-tui/**`, `crates/hb-compat/**`,
`.github/**`, `LICENSE`, `README.md`, `CONTRIBUTING.md`.

Consume Lyra's `hb-core` / `hb-protocol` / `hb-rpc` APIs from `main`. Do not
edit those crates or root `Cargo.toml`. No mock code: real commands, real
gateway, real terminal. Fixtures only in tests.
Do not edit `TODO.md`, `SPEC.md`, `PLAN.md`, `RULES.md`, `FILEMAP.md`, or
`CHANGELOG.md`. Buffy owns shared docs; report changelog text in the PR.

Plan the file set in [`FILEMAP.md`](../FILEMAP.md). One file, one owner.

## R1 — CI, license, contributor docs

Branch: `agent/rowan/r1-repo-ops` · TODO 12, 14

- [ ] `.github/workflows/ci.yml`: fmt, clippy `-D warnings`, test on macOS and
      Linux; cache cargo; do not upload or commit `target/`.
- [ ] Add MIT `LICENSE` matching the workspace manifest.
- [ ] `CONTRIBUTING.md`: branch naming, no-mock rule, verification gate, PR
      evidence, no direct commits to `main`.
- [ ] Update `README.md` status and build commands without claiming unwritten
      features.
- [ ] Add a pull request template that requires package ID, task IDs,
      commands run, results, and known gaps.
- [ ] Docs-only check: links resolve, commands match the workspace.

Acceptance: CI workflow is valid YAML; `cargo fmt --check` passes.

## R2 — CLI shell, logging, passthrough, completion

Branch: `agent/rowan/r2-cli-shell` · TODO 11, 45, 46

- [ ] Initialize `tracing` with a global `--log-file` flag; redact secrets and
      tickets. Do not log full prompts or tool output by default.
- [ ] Enforce exit codes from `hb-core` for every command, including clap usage
      errors. No command returns `0` after a failure.
- [ ] Keep global `--profile`; pass the selected `HERMES_HOME` to children.
- [ ] Add the global interface flags `--tui` and `--cli`; leave precedence to
      `interface.rs`, not scattered conditionals.
- [ ] Implement explicit passthrough: unknown `hb <cmd>` runs
      `hermes <cmd>` with inherited stdio and propagates its exit code.
- [ ] Make every known-but-unported command an explicit passthrough, not a
      silent success or a fake response.
- [ ] Generate shell completion for bash, zsh, fish, and PowerShell from clap.
- [ ] Generate man pages from clap.
- [ ] Do not implement chat or gateway calls in this package.
- [ ] Tests: usage exit code, passthrough exit propagation, completion
      generation.

Acceptance: `cargo test -p hb`; `hb does-not-exist` delegates and returns the
child's status.

## R3 — Offline commands

Branch: `agent/rowan/r3-offline-commands` · TODO 18, 19, 41 (offline parts)

- [ ] `hb config path` uses `hb-core` profile resolution, not a local copy.
- [ ] `hb config show` prints masked config; `get` uses the gateway-supported
      key map, otherwise delegates to `hermes config get`.
- [ ] `hb config set|unset|edit` delegate in v1. Do not write `config.yaml`
      from Rust.
- [ ] `hb doctor` checks path, config presence, gateway discovery, and
      credential presence by name only. Read-only; no repair.
- [ ] `hb profile create|delete|use|rename` delegates to `hermes` with the
      selected profile environment.
- [ ] Add `--json` only where the existing Hermes command already defines a
      stable shape; do not invent one.
- [ ] Tests: doctor missing config, masked output, delegation argv, exit codes.

Acceptance: no Rust path writes config or credentials.

## R4 — CLI interaction layer

Branch: `agent/rowan/r4-cli-interaction` · TODO 36, 37, 38, 39, 40

- [ ] Line-oriented chat loop: prompt on stderr, streamed assistant text on
      stdout, single-line tool/status summaries on stderr.
- [ ] No alternate screen, raw mode, mouse tracking, boxed layout, or overlays.
- [ ] Markdown, fenced code, and unified diffs rendered as ANSI when stdout is
      a TTY; plain text otherwise; no raw JSON default.
- [ ] Line editor with history, bracketed paste, and slash/path completion.
- [ ] Keys: Enter send, Ctrl-J newline, Ctrl-C clear/interrupt, Ctrl-D exit,
      Ctrl-G `$EDITOR`, Tab complete, Esc Esc clear.
- [ ] Width from the terminal; wrap output and send `terminal.resize` on
      SIGWINCH when a session is attached.
- [ ] Color themes from `config.yaml` as ANSI palettes; honor `NO_COLOR`,
      `TERM=dumb`, and non-TTY.
- [ ] Terminal state unchanged on exit, including panic and signal; echo
      restored after secret prompts.
- [ ] Tests: line rendering snapshots, key table, no-TTY and `NO_COLOR`
      behavior.

Acceptance: `cargo test -p hb`; no alternate-screen escape is emitted.

## R5 — Chat UX shared with the backend

Branch: `agent/rowan/r5-chat-ux` · TODO 29, 30, 33, 34 (keys), 35 (prompts)

Wait for Lyra L4/L6 on `main`; do not stub the client.

- [ ] Interactive CLI loop over the real `hb-rpc` session.
- [ ] `hb -z "prompt"` prints only final text; no banner, no tool noise.
- [ ] `--format stream-json` emits valid JSONL `system`, `text`, `tool_use`,
      `tool_result`, and terminal `result` records. `result.exit_code` matches
      the process exit code.
- [ ] Render tool start/progress/complete as single-line summaries with name,
      args, duration, and status; `--verbose` adds result text and diff.
- [ ] Render reasoning, usage, status, notices, errors, title, and todo updates.
- [ ] Ctrl-C interrupts the turn via `session.interrupt`; second Ctrl-C exits.
- [ ] Ctrl-D exits; Ctrl-G opens `$EDITOR`; Esc Esc clears; Tab completes.
- [ ] Approval line prompt: redacted command, choices, risk; empty/EOF/
      timeout/interrupt = deny. Never auto-allow.
- [ ] Clarify line prompts: all questions or cancel-all; null means skipped.
- [ ] `sudo`/`secret` input is no-echo.
- [ ] Slash commands use `commands.catalog`, `complete.slash`, `complete.path`,
      `command.dispatch`, and `slash.exec`; do not parse slash syntax in Rust.
- [ ] Tests: fixture event stream renders expected CLI output; stream-json
      terminal record; approval deny default.

Acceptance: one real local CLI session streams a reply and a tool event;
`hb -z` returns 0 only when final text exists.

## R6 — Gateway command parity

Branch: `agent/rowan/r6-gateway-commands` · TODO 42, 43

Wait for Lyra L4/L6 on `main`.

- [ ] `hb sessions list|show|resume|history|delete|title|export`.
- [ ] `hb tools list|show|enable|disable`.
- [ ] `hb skills list|search|install|inspect`.
- [ ] `hb mcp list|add|remove|test|login`.
- [ ] `hb cron list|add|remove|pause|resume`.
- [ ] `hb model list|use` for models the gateway exposes.
- [ ] `hb status`, `hb logs`, and `hb gateway ...` delegate where v1 requires
      it; never fake gateway state.
- [ ] Human output and stable exit codes; no raw JSON unless `--json` is
      defined.
- [ ] Tests: argv mapping to RPC params, table output, empty results,
      gateway error display.

Acceptance: every command either calls the real gateway or delegates; none
prints placeholder data.

## R7 — Delegation, tests, benchmarks, release

Branch: `agent/rowan/r7-release` · TODO 6, 44, 48, 49, 50

- [ ] `hb auth`, `hb secrets`, and `hb setup` delegate credential flows to
      `hermes`; propagate stdin/stdout and exit code.
- [ ] CLI PTY tests: chat prompt, line approval, cancel, Ctrl-C, width, and no
      alternate-screen escape.
- [ ] Record baseline startup, RSS, and session-open latency for the CLI.
- [ ] Benchmark the release binary; compare with the targets in `SPEC.md` and
      report exact numbers, not claims.
- [ ] Packaging: cargo install and Homebrew recipe, version from the workspace.
- [ ] Release checklist: full gate, `cargo build --release` once, artifact
      size, `cargo clean`, Python `hermes` fallback documented.
- [ ] Update `README.md` for released behavior only; report changelog text to
      Buffy, who edits `CHANGELOG.md`.

Acceptance: PTY suite passes; benchmark numbers recorded with machine and
command; no build artifacts committed.

## R8 — TUI shell and interface switch

Branch: `agent/rowan/r8-tui-shell` · TODO 51, 52, 53, 54

Start after Lyra L4 exposes the renderer-agnostic client API. Do not stub it.

- [ ] Build `hb-tui` as the opt-in ratatui app; CLI remains default.
- [ ] `interface.rs` implements flag → `HB_INTERFACE` → `display.interface` →
      CLI. `--tui`/`--cli` always win.
- [ ] `-z` and stream-json never start the TUI.
- [ ] Non-TTY `--tui` prints a diagnostic and falls back to CLI or one-shot.
- [ ] TUI launch failure prints the session id and does not lose the session.
- [ ] Alternate screen and raw mode only on TTY; restore on normal exit, error,
      panic, and signal; disable mouse on exit.
- [ ] Layout: session tabs, transcript, composer, status line, banner, overlay
      layer. No flicker on stream; bounded memory.
- [ ] Resize sends `terminal.resize`.
- [ ] Tests: precedence matrix, non-TTY fallback, restore on panic, resize.

Acceptance: `hb --tui` opens a real local session, streams one turn, exits with
the terminal restored.

## R9 — TUI rendering, overlays, keymap

Branch: `agent/rowan/r9-tui-render` · TODO 55, 56, 57

- [ ] Approval overlay: redacted command, choices, risk, deny default.
- [ ] Clarify overlay: all questions or cancel-all; null skipped.
- [ ] Model picker, session picker, help, rewind overlay.
- [ ] Markdown, fenced code, unified diffs, LaTeX with plain fallback.
- [ ] Tool cards with name, args, status, duration, summary, detail, diff.
- [ ] Status line: model, context, cost, branch, queue, background work, YOLO.
- [ ] Skins/themes from config and `~/.hermes/skins`; `skin.changed` repaints.
- [ ] Light/dark detection with explicit override; `NO_COLOR` and plain mode.
- [ ] Default keymap plus user-configurable bindings; optional Vim mode.
- [ ] Mouse optional, keyboard-only reaches every action.
- [ ] Tests: render snapshots, overlay focus, keymap conflicts, theme reload.

Acceptance: `cargo test -p hb-tui`; no raw JSON wall, no color-only state.

## R10 — TUI productivity features

Branch: `agent/rowan/r10-tui-productivity` · TODO 58, 59, 60, 61

- [ ] Session tabs: list live sessions, attach, close, new; bounded resources.
- [ ] Agent view: subagent/background state, attach transcript, stop, steer.
- [ ] Command palette with every action; searchable.
- [ ] `@` file references with fuzzy path search and optional line range;
      respect the decision from Lyra L8 on local read vs gateway attach.
- [ ] Transcript search across prompts, replies, tool names, and tool text.
- [ ] Rewind/fork through gateway operations; no SQLite writes.
- [ ] Local PTY shell drawer, opt-in and approved; env allowlist; no secret
      logging; not a model turn.
- [ ] Notifications: OSC 9, BEL, native where supported; opt-in.
- [ ] Auto-recap only while unfocused; opt-in.
- [ ] Inline image capability detection with text fallback.
- [ ] Tests: tabs, palette actions, search hits, shell approval, notification
      fallback.

Acceptance: every action is reachable without a mouse and without memorizing a
key; shell never bypasses approval.

## R11 — TUI tests, switch e2e, terminal matrix

Branch: `agent/rowan/r11-frontend-verification` · TODO 62, 68, 70

- [ ] Choose the TUI test harness after researching state snapshots, buffer
      snapshots, and PTY golden frames.
- [ ] PTY/e2e: CLI chat, TUI chat, switch, restore, resize, overlays, tabs.
- [ ] Failure paths: no TTY, missing terminal capability, panic, SIGTERM,
      SIGHUP; session id printed; fallback works.
- [ ] Terminal matrix: macOS Terminal, iTerm2, Ghostty, Linux, Windows Terminal,
      PowerShell, WSL, tmux, SSH.
- [ ] Verify no alternate-screen escape leaks in CLI and no raw-mode leak after
      TUI exit.
- [ ] Record results in `research/frontend/terminal-matrix.md` and
      `verification/acceptance.md`.
- [ ] Benchmark TUI first frame, RSS at 1/100/1000 turns, and tab count.

Acceptance: both interfaces pass the matrix; every failure restores the
terminal and names the session.

## Rules for every package

- One branch, one package. Commit only there. Push before opening the PR.
- Run the full gate once per package, not after every edit.
- Do not edit Lyra's crates or shared docs. Report needed API changes in the PR.
- If Lyra's API is missing, pick an independent package; do not stub it.
- Frontend patterns are clean-room; do not copy harness code or assets.
