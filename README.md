# hbb — Hermes but better

A native Rust reimplementation of [Hermes Agent](https://hermes-agent.nousresearch.com/).
The Rust binary owns the agent runtime, not just the terminal frontend:
configuration, sessions, providers, prompt assembly, the agent loop, tools,
approvals, and the CLI. The Python agent is a test oracle during development,
not a runtime dependency.

## Status

Option B pivot. The parity base is imported at `09c3003`; the old `hb-*`
client scaffold is removed. The workspace builds and CI runs fmt, clippy
`-D warnings`, and tests on macOS and Ubuntu. The `hbb` binary target exists
(`[[bin]]` in `crates/hermes-cli/Cargo.toml`); the M1 runtime slice — real
provider turn, loop, approvals, chat — is still open. Rowan and Codex are cut;
Vibe-2 owns loop/turn/event work.

- Parity target: Hermes Agent **v0.23.6** (2026.9.24), commit
  `a6d60eda2aa6d0bf59189a79647ca8e35600a141`.
- Base: [`1deat0r/hermes-agent-rust`](https://github.com/1deat0r/hermes-agent-rust),
  MIT, commit `09c3003d752259d860d6c975c53c11e7b8f71021`.
- Ledger: **66 of 18,093 rows done** (0.36% strict; 1.03% of production
  modules), last recorded after retargeting from `5d59366` to `a6d60ed`. A
  done row means a reviewed port with oracle evidence, not a compiling crate.
- Target binary: `hbb`; a `hermes` compatibility alias is added after the
  command surface is stable.
- 1:1 is measured by the parity ledger and oracle tests, never by a claim.

## Week one target

One real Rust agent turn with no Python process:

```bash
hbb --version
hbb doctor
hbb config path
hbb config show --masked
hbb sessions list
hbb -z "Reply with exactly: ok"
hbb chat
```

That is a vertical slice: config, state read, one provider, prompt assembly,
agent loop, terminal/file tools, approval, session persistence, CLI. It is not
1:1 parity and not all 70 commands. See
[`research/option-b/week-one.md`](research/option-b/week-one.md).

## Documents

- Product contract: [`SPEC.md`](SPEC.md)
- Engineering rules: [`RULES.md`](RULES.md)
- Architecture and milestones: [`PLAN.md`](PLAN.md)
- Ordered backlog: [`TODO.md`](TODO.md)
- Planned files and owners: [`FILEMAP.md`](FILEMAP.md)
- Agent lanes: [`agents/ASSIGNMENTS.md`](agents/ASSIGNMENTS.md)
- Agent task files: [`agents/TASK-INDEX.md`](agents/TASK-INDEX.md)
- Base decision and license: [`research/option-b/base-decision.md`](research/option-b/base-decision.md)
- Week-one plan: [`research/option-b/week-one.md`](research/option-b/week-one.md)
- Changelog: [`CHANGELOG.md`](CHANGELOG.md)

## Build

The workspace is the imported parity base:

```bash
cargo build --workspace
cargo fmt --all --check
cargo test --workspace --no-fail-fast -- --test-threads=1
```

The `hbb` binary is the M1 entry point; its runtime slice is incomplete. Build
artifacts stay ignored and are cleaned per [`RULES.md`](RULES.md).

## History

The earlier plan was a Rust gateway client with CLI and TUI frontends. That
scope was rejected because it leaves the Python agent in place. The client
research is retained for CLI/gateway protocol reference, but the product is now
a full Rust agent.

## License

MIT. The parity base's MIT notice and Nous Research's original copyright are
preserved when the base is imported.
