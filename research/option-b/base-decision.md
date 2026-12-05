# Option B — base decision

Date: 2026-12-05.
Scope: full Rust reimplementation of Hermes Agent, including the agent runtime
and the `hermes` CLI. This is not a gateway client and not a frontend-only
rewrite.

## Decision

Use [`1deat0r/hermes-agent-rust`](https://github.com/1deat0r/hermes-agent-rust)
as the **parity base**.

Retarget its oracle from `5d59366` to the locally installed Hermes:

- Local install: Hermes Agent v0.23.6 (2026.9.24), git install, Python 3.14.9.
- Local commit: `a6d60eda2aa6d0bf59189a79647ca8e35600a141`.
- Base pin: `5d59366` (`5d59366010640c1d6b8f170d8a4ee109db2bbdef`), which is
  Hermes v0.21.3 (2026.9.14).
- Gap: roughly 2.5 months of upstream work and one release line.

The base is MIT licensed: copyright Hermes-Agent-Rust contributors, original
Hermes Agent copyright Nous Research. Keep the upstream `LICENSE`, `NOTICE`,
and provenance notes.

## Why this base

It is the only public project that defines “1:1” the way this project does:

- Same `hermes` CLI surface, flags, help, exit codes.
- Same `~/.hermes` layout, config schema, and `state.db` schema.
- Same provider and tool names, inputs, outputs, and streaming behavior.
- Python behavior and upstream tests are the oracle, not a design essay.
- A per-module conversion ledger, not a feature checklist.
- Intentional divergences must be documented.

It is also the only candidate with an executable parity process:

- `tools/inventory.json` tracks 8,895 modules, 2,467,838 lines.
- `tools/port_status.json` records per-module status.
- `CONVERSION-LEDGER.md` is generated from the ledger.
- `GATES.md` records build, test, formatting, and upstream-oracle evidence.
- `PLAN.md`, `HANDOFF.md`, and `GATES.md` must agree at every checkpoint.

## Reality check

The base is not a working agent. It is a parity factory.

| Measure | Value |
|---|---:|
| Commits at inspection | 368 |
| Last push | 2026-09-23 |
| All tracked modules done | 192 / 8,895 (2.16%) |
| Production modules done | 192 / 3,481 (5.52%) |
| Partial modules | 11 |
| Production modules missing | 3,278 |
| Checkpoint test count | 2,036 passed, 0 failed |
| Rust version required | 1.97 |
| Local Rust | 1.99.1 |

Important: `crates/hermes-cli` is **not a CLI binary**. It is a library of
leaf modules from `hermes_cli/`:

- `src/lib.rs` only declares modules.
- There is no `src/main.rs`.
- There is no `[[bin]]` target.
- No `clap` command tree exists.
- `hermes_cli.main` is a partial ledger row, not a working entry point.

So “pick up where they left off” means continuing a strict module port, not
starting from a runnable `hermes`.

Expect the nominal 5.52% to fall after retargeting. The previous retarget from
`b9aa928` to `5d59366` demoted 162 drifted rows because upstream refactored
them. A retarget to `a6d60ed` will do the same to some of the 192 rows.

## Rejected bases

| Repository | License | Why not the base |
|---|---|---|
| [`yungSNAT/reformed-agent`](https://github.com/yungSNAT/reformed-agent) | MIT for fork contributions; upstream Lumio is MIT | Active and runnable, but a different product: binary `hermes-ultra`, home `~/.hermes-agent-ultra`, Ultra-specific features, and no strict parity ledger. Useful as a behavioral reference, not as the 1:1 base. |
| [`sheawinkler/hermes-agent-ultra`](https://github.com/sheawinkler/hermes-agent-ultra) | GitHub reports `NOASSERTION` | Stale since 2026-07-26. Reformed is its active fork. |
| [`Lumio-Research/hermes-agent-rs`](https://github.com/Lumio-Research/hermes-agent-rs) | MIT | 110k LOC, 17 crates, stale since 2026-07-08, pinned to Hermes v2026.4.13. Modular but not 1:1. |
| [`infiquetra/talaria`](https://github.com/infiquetra/talaria) | MIT | Rust terminal client for the Hermes gateway. Wrong boundary: it does not own the agent runtime. |
| [`yangyifei123/hermes-rust-win`](https://github.com/yangyifei123/hermes-rust-win) / `hermes-agent-cli` | Check per file | Standalone Windows-first CLI with its own command set, config model, and scope. Not a drop-in `hermes`. |
| [`ArtyormSatori/Hermes-Omega.rs`](https://github.com/ArtyormSatori/Hermes-Omega.rs) | Check per file | Separate runtime with its own `hermes-omega` command surface. |
| [`willamhou/hermes-agent-rs`](https://github.com/willamhou/hermes-agent-rs) | MIT | Smaller runtime, stale since 2026-05. |

### Reformed is a reference, not a donor

Reformed is the most complete runnable Rust runtime, but using it as the base
would trade a measurable parity target for an unmeasurable one. It has its own
architecture, feature set, home directory, binary name, and release history.
A “compatibility shim” on top would not be 1:1; it would be a different agent
wearing Hermes command names.

Do not copy code from Reformed, Ultra, or Lumio into the parity tree without a
file-level provenance review. Behavior, test cases, and bug reports are fair
references. Code is not.

## Success condition for this decision

This decision is correct if, after the base import and retarget:

1. `cargo build --workspace` and the existing serial test suite are green on
   macOS and Linux.
2. The ledger regenerates against `a6d60ed` without hand-edited percentages.
3. A `hbb` binary exists and can print version, resolve `HERMES_HOME`, and read
   config without starting Python.
4. One real provider turn and one tool call run end to end without Python.
5. Every status claim points to a ledger row, a test, or a live command.

If item 1 or 2 fails, stop and reassess the base before writing agent code.

## Immediate risks

| Risk | Impact | Mitigation |
|---|---|---|
| Retarget drift | Starting percentage drops; some “done” modules reopen | Regenerate inventory first; do not trust the README percentage |
| No CLI binary | Week one starts with plumbing | Add the binary early; keep it thin |
| Agent loop missing | No real turn | Freeze provider/prompt/tool traits before parallel work |
| Linux desktop code | macOS build failures | Exclude `hermes-desktop` from the week-one workspace if it breaks the build; document the exclusion |
| Rust 1.97 requirement | Toolchain mismatch | Pin `rust-toolchain.toml` to 1.99.1 or the base's required version |
| License/provenance | Public repo risk | Keep MIT notices; no code from unclear-license repos |
