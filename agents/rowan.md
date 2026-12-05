# Rowan — CLI, TUI, and release work order

Owner: Rowan. Branch prefix: `agent/rowan/`.
Read [`RULES.md`](../RULES.md) and [`agents/README.md`](README.md) first.
Owned paths: `crates/hb-cli/**`, `crates/hb-tui/**`, `crates/hb-compat/**`,
`.github/**`, `LICENSE`, `README.md`, `CONTRIBUTING.md`.

Consume Lyra's `hb-core` / `hb-protocol` / `hb-rpc` APIs from `main`. Do not
edit those crates or root `Cargo.toml`. No mock code: real commands, real
gateway, real terminal. Fixtures only in tests.
Do not edit `TODO.md`, `SPEC.md`, `PLAN.md`, `RULES.md`, or `CHANGELOG.md`.
Buffy owns shared docs; report changelog text in the PR.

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
- [ ] Implement explicit passthrough: unknown `hb <cmd>` runs
      `hermes <cmd>` with inherited stdio and propagates its exit code.
- [ ] Make every known-but-unported command an explicit passthrough, not a
      silent success or a fake response.
- [ ] Generate shell completion for bash, zsh, fish, and PowerShell from clap.
- [ ] Generate man pages from clap.
- [ ] Do not implement chat or gateway calls in this package; use `hb-core`
      errors only.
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

## R4 — TUI foundation

Branch: `agent/rowan/r4-tui-foundation` · TODO 36, 37, 38, 39, 40

- [ ] ratatui layout: transcript, composer, status line, overlays.
- [ ] Enter alternate screen and raw mode only when stdin and stdout are TTYs.
- [ ] Restore the terminal on normal exit, error, panic, and signal.
- [ ] Markdown, fenced code blocks, and unified diffs; no raw JSON wall by
      default.
- [ ] Multiline editor with history, bracketed paste, and slash autocomplete.
- [ ] Keybindings: Ctrl-C, Ctrl-D, Ctrl-G, Ctrl-T, Esc Esc, Tab; documented in
      the help overlay.
- [ ] Skins/themes from `config.yaml` and `~/.hermes/skins`; repaint on
      `skin.changed`.
- [ ] Resize sends `terminal.resize` when a session is attached.
- [ ] Tests: pure render snapshots, keymap table, no-TTY guard.

Acceptance: `cargo test -p hb-tui`; TUI never starts on a non-TTY.

## R5 — Chat UX

Branch: `agent/rowan/r5-chat-ux` · TODO 29, 30, 33, 34 (UI), 35 (UI)

Wait for Lyra L4/L6 on `main`; do not stub the client.

- [ ] Interactive `hb` / `hb chat` loop over the real `hb-rpc` session.
- [ ] `hb -z "prompt"` prints only final text; no banner, no tool noise.
- [ ] `--format stream-json` emits valid JSONL `system`, `text`, `tool_use`,
      `tool_result`, and terminal `result` records. `result.exit_code` matches
      the process exit code.
- [ ] Render tool start/progress/complete with name, args, duration, summary,
      result text, and inline diff; compact by default with a detail view.
- [ ] Render reasoning, usage, status, notices, errors, title, and todo updates.
- [ ] Ctrl-C interrupts the turn via `session.interrupt`; second Ctrl-C exits.
- [ ] Ctrl-D exits; Ctrl-G opens `$EDITOR`; Esc Esc clears; Tab completes.
- [ ] Approval overlay: redacted command, choices, risk; dismiss/timeout/
      interrupt = deny. Never auto-allow.
- [ ] Clarify overlay: all questions or cancel-all; null means skipped.
- [ ] `sudo`/`secret` input is no-echo.
- [ ] Slash commands use `commands.catalog`, `complete.slash`, `complete.path`,
      `command.dispatch`, and `slash.exec`; do not parse slash syntax in Rust.
- [ ] Tests: fixture event stream renders expected transcript; stream-json
      terminal record; approval deny default.

Acceptance: one real local session streams a reply and a tool event; `hb -z`
returns 0 only when final text exists.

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
- [ ] PTY tests: chat, approval modal, cancel, resize, alternate-screen restore.
- [ ] Record baseline startup, RSS, and session-open latency on this machine.
- [ ] Benchmark the release binary; compare with the targets in `PLAN.md` and
      report the exact numbers, not claims.
- [ ] Packaging: cargo install and Homebrew recipe, version from the workspace.
- [ ] Release checklist: full gate, `cargo build --release` once, artifact
      size, `cargo clean`, Python `hermes` fallback documented.
- [ ] Update `README.md` for released behavior only; report changelog text to
      Buffy, who edits `CHANGELOG.md`.

Acceptance: PTY suite passes; benchmark numbers recorded with machine and
command; no build artifacts committed.

## Rules for every package

- One branch, one package. Commit only there. Push before opening the PR.
- Run the full gate once per package, not after every edit.
- Do not edit Lyra's crates or shared docs. Report needed API changes in the PR.
- If Lyra's API is missing, pick an independent package; do not stub it.
