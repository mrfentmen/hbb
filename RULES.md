# hbb — Engineering Rules

These rules follow the FBB project conventions, adapted for the Hermes terminal
client. They are mandatory for every change and for every agent working in this
repository.

## 1. Scope

- Rewrite the terminal front-end as a shared backend with two frontends: a
  line-oriented CLI (default) and an opt-in TUI. The Hermes Python runtime,
  gateway, tools, providers, storage, and messaging adapters are out of scope.
- Treat the installed `hermes` tree as a read-only black-box reference. Never
  edit, patch, copy, or vendor its files.
- Do not add features, options, dependencies, or abstractions nobody asked for.
- No mock code: no fake success, hard-coded output, placeholder module,
  `todo!()`, `unimplemented!()`, or production path that reads a test fixture.
  Tests may use recorded fixtures and local test doubles only.
- Take the smallest complete change that works and finish its callers, tests,
  fixtures, and docs.

## 2. Data ownership

- Never write `state.db`, `config.yaml`, or `.env` from Rust in v1.
- Session creation, resume, history, mutation, and deletion go through the
  gateway RPCs.
- Config writes go through `config.set` for supported keys, or delegate to
  `hermes`. Back up and use atomic replace only if a direct write is ever
  approved.
- Never log the gateway ticket, API keys, tokens, passwords, or `.env` values.

## 3. Verification gate

Run the smallest relevant check while iterating. Before a commit, run:

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

- Run these once per batch of edits, not after every line.
- Docs-only changes need a consistency check, not a Rust rebuild.
- A failing check is fixed at the cause. Never skip a test, weaken an
  assertion, swallow an error, or add a lint suppression to get green.
- Report checks that did not run as limitations, never as passes.

## 4. Rust build and storage hygiene

**No constant Rust rebuilds. Build artifacts take disk space and time.**

- Do not run `cargo build` or `cargo check` after every edit. Batch edits, then
  run one check.
- Use `cargo check` for compile validation. Use `cargo build` only when a
  binary is actually needed. Use `cargo build --release` only for packaging or
  a measured performance run.
- Keep exactly one `target/` directory. Never commit it, copy it, or create
  per-experiment target directories.
- `target/` stays in `.gitignore`.
- Check free space before a build session:

  ```bash
  df -h /
  ```

  If free space is under 10 GB, stop and run `cargo clean` before building.
- Run `cargo clean` after a build session, or when `target/` exceeds 2 GB and
  no immediate next step needs the artifacts.
- Do not vendor Rust crates, prebuilt binaries, or generated build output.
- Do not commit large research dumps or captured logs without a reason.

## 5. Protocol rules

- Speak `hermes-gateway-v1`; do not invent a private protocol.
- Use the attach `url` and `protocols` verbatim. Do not rebuild the URL.
- The ticket is a single-use WebSocket subprotocol. Get a new ticket for every
  reconnect and never log it.
- Send `client.capabilities` and call `runtime.describe` before the first
  prompt.
- Params are closed: the gateway rejects unknown keys with `4000`. Gate
  optional fields on `runtime.describe` capabilities.
- Results are open: do not deny unknown fields.
- Answer every server request. Unknown methods get `-32601`; handler failures
  get `-32603`. Never leave the backend waiting.
- Keep `error.data.reason`; do not collapse distinct refusals into one error.
- Replay from `session.events.since`, deduplicate by `(session_id, seq)`, and
  refetch history on `truncated` or epoch change.

## 6. Interface rules

**CLI is the default. TUI is opt-in. Both share the same backend and session.**

- CLI: line-oriented, no alternate screen, no raw mode, no mouse capture.
  Assistant text streams to stdout; prompt, status, tool progress, and
  diagnostics go to stderr.
- TUI: alternate screen and raw mode only when stdin/stdout are TTYs. Restore
  the terminal on normal exit, error, panic, and signal. Disable mouse capture
  on exit.
- Interface selection is flag → `HB_INTERFACE` → `display.interface` → CLI.
  `-z`/stream-json never launch the TUI. Non-TTY TUI falls back with a
  diagnostic and prints the session id on fatal error.
- Approvals and clarify default to deny; EOF, empty input, timeout, and
  interrupt deny in both interfaces.
- No ANSI when stdout is not a TTY. Honor `NO_COLOR` and `TERM=dumb`.
- Render tool results compactly; no raw JSON wall by default.
- Keep key behavior consistent with the documented CLI or TUI key table.

## 7. Documentation rules

- `SPEC.md` is the product contract. Update it when behavior or scope changes.
- `CHANGELOG.md` records every user-visible change under `Unreleased`.
- `TODO.md` is the ordered backlog. Mark tasks done only when verified.
- `research/` holds captured evidence and protocol contracts. Do not invent
  values that were not observed; mark unknowns explicitly.
- `PLAN.md` holds architecture and parity detail. Link to the research instead
  of duplicating it.
- Update `README.md` when the entry points or status change.

## 8. Git, branches, and commits

**Every agent works on its own branch. Never commit to `main`.**

- Start from an up-to-date `main` and create a branch named
  `agent/<agent>/<slug>`:

  ```bash
  git switch main
  git pull --ff-only
  git switch -c agent/<agent>/<slug>
  ```

  Example: `agent/codex/session-replay`. One branch per agent per task.
- Commit only to your own branch. Never commit, merge, or push directly to
  `main`; `main` moves only through reviewed pull requests.
- Never switch to, rebase, amend, reset, or force-push another agent's branch.
  If you need its work, wait for it to merge and rebase on `main`.
- One agent per branch. Never share a branch between agents.
- If the worktree is already on another agent's branch, do not switch it. Use a
  separate worktree instead:

  ```bash
  git worktree add ../hbb-<agent> -b agent/<agent>/<slug> origin/main
  ```
- Keep the branch small and focused. Rebase on `main` before opening the pull
  request (`git rebase main`) only when the branch is yours alone.
- Push your branch with `git push -u origin <branch>`, then open a pull request
  into `main`. Do not merge your own pull request unless the user asks.
- A package is done only when its branch is pushed to `origin` and a pull
  request is open. Unpushed commits are not done.
- Commit small, coherent changes with a descriptive message.
- Do not commit `.env`, credentials, `target/`, logs, or `.DS_Store`.
- Never rewrite or force-push shared history, including `main` and any branch
  you did not create.
- Push only after the verification gate passes.
- Keep `Cargo.lock` committed for the binary.

## 9. Dependencies

- Prefer the standard library and already-installed crates.
- Add a dependency only for a concrete need, not for a few lines of code.
- Keep the dependency tree small; it affects build time, binary size, and
  storage.
- No OpenSSL requirement; use rustls for WebSocket/TLS.

## 10. Release

- A release is a tagged commit with a matching `CHANGELOG.md` entry.
- Run the full gate, then `cargo build --release`.
- Record binary size, startup time, and RSS in the release notes when claimed.
- Clean `target/` after packaging.
- Keep the Python `hermes` fallback documented and working.
