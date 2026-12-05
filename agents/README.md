# Agent coordination — Lyra and Rowan

Two agents build `hbb` in parallel. Read [`RULES.md`](../RULES.md), then this
file, then your work order: [`lyra.md`](lyra.md) or [`rowan.md`](rowan.md).

## Ownership

| Path | Owner |
|---|---|
| `Cargo.toml` (workspace) | Lyra |
| `Cargo.lock` | generated; never hand-edit |
| `crates/hb-core/**` | Lyra |
| `crates/hb-protocol/**` | Lyra |
| `crates/hb-rpc/**` | Lyra |
| `research/**` | Lyra |
| `crates/hb-cli/**` | Rowan |
| `crates/hb-tui/**` | Rowan |
| `crates/hb-compat/**` | Rowan |
| `.github/**` | Rowan |
| `LICENSE`, `README.md`, `CONTRIBUTING.md` | Rowan |
| `SPEC.md`, `PLAN.md`, `TODO.md`, `RULES.md`, `agents/**` | integrator; do not edit |
| `CHANGELOG.md` | both; append only under `Unreleased`, keep both entries on conflict |

Never edit the other agent's paths. If you need a change there, describe the
exact change in your pull request; do not touch the file.

## Branches

- Name: `agent/lyra/<package-id>-<slug>` or
  `agent/rowan/<package-id>-<slug>`.
- Cut from `origin/main`. One work package per branch.
- Commit only to your own branch. Never commit, merge, or push to `main`.
- Never switch to, rebase, reset, amend, or force-push another agent's branch.
- If another agent holds the worktree, do not switch it. Use a separate
  worktree:

  ```bash
  git worktree add ../hbb-<agent> -b <branch> origin/main
  ```

- Push when the package is done, then open a pull request into `main`:

  ```bash
  git push -u origin <branch>
  gh pr create --base main --head <branch>
  ```

- Do not merge your own pull request unless the integrator asks.

## No mock code

- Production paths use the real gateway, real config files, and real terminal.
- No fake success, hard-coded output, placeholder module, `todo!()`,
  `unimplemented!()`, or "wire this later" branch in production code.
- Tests may use recorded gateway fixtures or a local fake `hermes` executable
  only as test doubles. Production code must never select a fixture.
- If a package needs an API the other agent has not merged yet, take a
  different independent package. Do not stub the API.

## Integration order

1. Lyra L1 (errors/foundation) → L2 (config core) → L3/L4 (attach/RPC).
2. Rowan R1 (CI/docs), R2 (CLI shell after L1), and R4 (TUI shell) start
   immediately.
3. Rowan R5/R6 wait until Lyra L4/L6 are merged into `main`.
4. Lyra L5/L6 and Rowan R4 run in parallel.
5. Rebase your own clean branch on `main` before the pull request. Only the
   integrator merges.

## Definition of done (per package)

- [ ] Changes only in owned paths.
- [ ] `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, and
      `cargo test` pass. Docs-only packages need a consistency check instead.
- [ ] No mock code; every production path is real.
- [ ] Branch pushed to `origin`, pull request open against `main`, not merged.
- [ ] Pull request body lists the package ID, task IDs, commands run, exact
      results, and known gaps.
- [ ] `TODO.md` is not edited; completed task IDs are reported in the pull
      request.
