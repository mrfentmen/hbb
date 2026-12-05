# Agent coordination

Three original agents plus the new parallel lanes build `hbb`. Read
[`RULES.md`](../RULES.md), then this file, then
[`ASSIGNMENTS.md`](ASSIGNMENTS.md).

The old `buffy.md`, `lyra.md`, and `rowan.md` work orders are from the
client-only plan. They are historical. Use `ASSIGNMENTS.md` and `TODO.md` for
new work.

## Lanes

| Agent | Lane | Paths |
|---|---|---|
| Buffy | Base, retarget, contracts, CI, merge | root manifests, `SPEC.md`, `PLAN.md`, `TODO.md`, `RULES.md`, `FILEMAP.md`, `agents/**`, `research/**`, `upstream/**`, `tools/**`, `.github/**` |
| Lyra | Foundation, config, state | `crates/hermes-constants`, `hermes-time`, `hermes-utils`, `hermes-logging`, `hermes-state`, `hermes-config` |
| Rowan | CLI, later TUI | `crates/hermes-cli`, `hermes-tui` |
| Muse-A | Providers | `crates/hermes-providers` |
| Muse-B | Prompt and context | `crates/hermes-agent/src/prompt*`, `context*`, `compression*` |
| Codex | Agent loop, events, approvals | `crates/hermes-agent/src/loop*`, `turn*`, `event*`, `approval*`, `dispatch*` |
| OpenCode | Tools and toolsets | `crates/hermes-tools`, `hermes-toolsets` |
| Hermes | Oracle, verification, later gateway/cron/ACP | `verification/**`, `crates/hermes-gateway`, `hermes-cron`, `hermes-acp` |
| Vibe | Batch, later messaging | `crates/hermes-batch`, `hermes-platforms` |

One file, one owner. Never edit another lane's paths. If an interface must
change, comment on the PR; Buffy merges the contract first.

## Branches

- Name: `agent/<agent>/<package-id>-<slug>`, for example
  `agent/codex/c1-loop` or `agent/muse-a/m1-provider`.
- Cut from `origin/main`. One package per branch.
- Commit only to your own branch. Never commit, merge, or push to `main`.
- Never switch to, rebase, reset, amend, or force-push another agent's branch.
- If another agent holds the worktree, use a separate worktree:

  ```bash
  git worktree add ../hbb-<agent> -b agent/<agent>/<package> origin/main
  ```

- Push when the package is done, then open a pull request into `main`:

  ```bash
  git push -u origin <branch>
  gh pr create --base main --head <branch>
  ```

- Do not merge your own PR. Buffy merges in dependency order.

## No mock code

- Production paths use the real provider, real config, real filesystem, and
  real terminal.
- No fake success, hard-coded output, placeholder module, `todo!()`,
  `unimplemented!()`, or “wire this later” branch.
- Tests may use local HTTP doubles, temp directories, and recorded fixtures.
  Production code must never select a fixture.
- If a package needs an API that has not merged, write tests or take another
  independent package. Do not stub the API.
- Frontend patterns from other harnesses are clean-room. No copied code,
  assets, themes, or licensed text.

## Integration order

1. Buffy B1–B4: base import, retarget, CI, contracts.
2. Lyra L1–L6 and Rowan R1–R3 after contracts.
3. Muse-A M1–M4 and Muse-B U1–U4 after config contracts.
4. Codex C1–C4 after provider and prompt interfaces.
5. OpenCode O1–O6 after the tool trait; tests can start earlier.
6. Rowan R5–R8 integrates the loop; Hermes H5 verifies.
7. Vibe starts at M2; do not invent week-one work.

## Definition of done

- [ ] Changes only in owned paths.
- [ ] `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, and the
      relevant `cargo test` pass.
- [ ] No mock code; every production path is real or a documented blocker.
- [ ] Branch pushed to `origin`, PR open against `main`, not merged.
- [ ] PR body lists package ID, task IDs, commands run, exact results, gaps.
- [ ] Buffy updates `TODO.md` and `CHANGELOG.md` after merge; package owners do
      not edit them.
