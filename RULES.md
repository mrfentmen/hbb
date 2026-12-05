# hbb — Engineering Rules

These rules follow the FBB project conventions, adapted for the Hermes terminal
client. They are mandatory for every change.

## 1. Scope

- Rewrite the terminal front-end only. The Hermes Python runtime, gateway,
  tools, providers, storage, and messaging adapters are out of scope.
- Treat the installed `hermes` tree as a read-only black-box reference. Never
  edit, patch, copy, or vendor its files.
- Do not add features, options, dependencies, or abstractions nobody asked for.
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

## 6. TUI rules

- Raw mode and alternate screen only when stdin and stdout are TTYs.
- Restore the terminal on normal exit, error, panic, and signal.
- Approval defaults to deny. No auto-allow path.
- No secrets in the transcript, logs, or panic output.
- Render tool results compactly; no raw JSON wall by default.
- Keep keyboard behavior consistent with the documented keymap.

## 7. Documentation rules

- `SPEC.md` is the product contract. Update it when behavior or scope changes.
- `CHANGELOG.md` records every user-visible change under `Unreleased`.
- `TODO.md` is the ordered backlog. Mark tasks done only when verified.
- `research/` holds captured evidence and protocol contracts. Do not invent
  values that were not observed; mark unknowns explicitly.
- `PLAN.md` holds architecture and parity detail. Link to the research instead
  of duplicating it.
- Update `README.md` when the entry points or status change.

## 8. Git and commits

- Commit small, coherent changes with a descriptive message.
- Do not commit `.env`, credentials, `target/`, logs, or `.DS_Store`.
- Do not rewrite or force-push shared history.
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
