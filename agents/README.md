# Agent coordination — Buffy, Lyra, and Rowan

Three agents build `hbb`. Read [`RULES.md`](../RULES.md), then this file, then
your work order:

- [`buffy.md`](buffy.md) — integrator: research, spec, review, conformance,
  release, frontend parity sign-off.
- [`lyra.md`](lyra.md) — backend: core, protocol, RPC.
- [`rowan.md`](rowan.md) — CLI, TUI, and release tooling.

Planned files and owners are in [`FILEMAP.md`](../FILEMAP.md). One file, one
owner. The backlog is [`TODO.md`](../TODO.md), 70 tasks.

## Ownership

| Path | Owner |
|---|---|
| `Cargo.toml` (workspace) | Lyra |
| `Cargo.lock` | generated; never hand-edit |
| `crates/hb-core/**` | Lyra |
| `crates/hb-protocol/**` | Lyra |
| `crates/hb-rpc/**` | Lyra |
| `research/**` (protocol, Hermes inventories) | Lyra |
| `crates/hb-cli/**` | Rowan |
| `crates/hb-tui/**` | Rowan |
| `crates/hb-compat/**` | Rowan |
| `.github/**` | Rowan (Buffy verifies settings) |
| `LICENSE`, `README.md`, `CONTRIBUTING.md` | Rowan |
| `SPEC.md`, `PLAN.md`, `TODO.md`, `RULES.md`, `FILEMAP.md`, `AGENTS.md` | Buffy |
| `agents/**`, `verification/**`, `research/frontend/**` | Buffy |
| `CHANGELOG.md` | Buffy; package owners report entries in the PR |

Never edit another agent's paths. If you need a change there, describe the exact
change in your pull request; do not touch the file.

## Branches

- Name: `agent/<name>/<package-id>-<slug>`, for example
  `agent/lyra/l3-attach-transport`, `agent/rowan/r8-tui-shell`, or
  `agent/buffy/b11-harness-survey`.
- Cut from `origin/main`. One work package per branch.
- Commit only to your own branch. Never commit, merge, or push to `main`.
- Never switch to, rebase, reset, amend, or force-push another agent's branch.
- If another agent holds the worktree, use a separate worktree:

  ```bash
  git worktree add ../hbb-<agent> -b <branch> origin/main
  ```

- Push when the package is done, then open a pull request into `main`:

  ```bash
  git push -u origin <branch>
  gh pr create --base main --head <branch>
  ```

- Do not merge your own pull request. Buffy merges in dependency order.

## No mock code

- Production paths use the real gateway, real config files, and real terminal.
- No fake success, hard-coded output, placeholder module, `todo!()`,
  `unimplemented!()`, or "wire this later" branch in production code.
- Tests may use recorded gateway fixtures or a local fake `hermes` executable
  only as test doubles. Production code must never select a fixture.
- If a package needs an API the other agent has not merged yet, take a
  different independent package. Do not stub the API.
- Frontend patterns from other harnesses are clean-room: no copied code,
  assets, themes, or licensed text.

## Integration order

1. Buffy B1 (spec/backlog), B11 (survey/file map), B8 (repo hygiene) start
   immediately.
2. Lyra L1 (errors/foundation) → L2 (config core) → L3/L4 (attach/RPC).
3. Rowan R1 (CI/docs), R2 (CLI shell after L1), and R4 (CLI interaction) start
   immediately.
4. Rowan R5/R6 wait for Lyra L4/L6. R8 (TUI shell) waits for L4.
5. R9–R11 follow R8; Lyra L8 resolves switch/remote/`@` decisions in parallel.
6. Buffy B2 (PR gate) runs continuously; B3–B6 after M3; B12 after M5.
7. Rebase your own clean branch on `main` before the pull request. Only Buffy
   merges.

## Definition of done (per package)

- [ ] Changes only in owned paths.
- [ ] `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, and
      `cargo test` pass. Docs-only packages need a consistency check instead.
- [ ] No mock code; every production path is real.
- [ ] Branch pushed to `origin`, pull request open against `main`, not merged.
- [ ] Pull request body lists the package ID, task IDs, commands run, exact
      results, and known gaps.
- [ ] Buffy updates `TODO.md` and `CHANGELOG.md` after merge; package owners do
      not edit them.
