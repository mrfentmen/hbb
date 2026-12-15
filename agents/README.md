# Agent coordination

Six active lanes build `hbb`. Read [`RULES.md`](../RULES.md), then
[`ASSIGNMENTS.md`](ASSIGNMENTS.md), then [`TASK-INDEX.md`](TASK-INDEX.md).

Six active lanes carry 70–750-task work orders (3570 tasks total; see
`TASK-INDEX.md`). The expanded lanes (OpenCode-1, OpenCode-2, Hermes,
Vibe-1, Vibe-2) are independent: their tasks use contracts already on `main`
and never wait on another lane's unmerged branch. The Codex lane is cut; its
300 tasks are archived in `codex.md`, and its loop/turn/event ownership moved
to Vibe-2.

**Execution disabled:** read/edit files and use git only on your own branch.
Do not run `cargo`, tests, scripts, binaries, package managers, or project
code (RULES §0.1). CI or Buffy runs the executable gate. Re-read `RULES.md` at
the start of every task.

## Lanes

| Agent | Lane | Paths |
|---|---|---|
| Buffy | Base, retarget, contracts, CI, merge | root manifests, `SPEC.md`, `PLAN.md`, `TODO.md`, `RULES.md`, `FILEMAP.md`, `agents/**`, `research/**`, `upstream/**`, `tools/**`, `.github/**` |
| Vibe-2 | Agent loop, turn, events, approvals, dispatch | `crates/hermes-agent/src/loop*`, `turn*`, `event*`, `approval*`, `dispatch*` |
| OpenCode-1 | Local tools | `hermes-tools` terminal/read/write/edit/search/todo/guard |
| OpenCode-2 | Registry, toolsets, MCP | `hermes-tools` lib/registry/schema/mcp; `hermes-toolsets` |
| Hermes | Oracle, verification, later gateway/cron/ACP | `verification/**`, `crates/hermes-gateway`, `hermes-cron`, `hermes-acp` |
| Vibe-1 | Batch, later messaging | `crates/hermes-batch`, `hermes-platforms` |

Task files:

- [`buffy.md`](buffy.md), [`vibe-2.md`](vibe-2.md)
- [`opencode-1.md`](opencode-1.md), [`opencode-2.md`](opencode-2.md)
- [`hermes.md`](hermes.md), [`vibe.md`](vibe.md)

Inactive, preserved for history only: [`lyra.md`](lyra.md),
[`rowan.md`](rowan.md), [`lapis.md`](lapis.md), [`codex.md`](codex.md).

One active file, one active owner. Never edit another lane's paths. Inactive
Lyra, Rowan, and Lapis paths are frozen. If an interface must change there,
comment on the PR; Buffy reassigns or merges the contract change first.

## Branches

- Name: `agent/<agent>/<package-id>-<slug>`, for example
  `agent/codex/c1-loop` or `agent/opencode-1/o10-terminal`.
- Cut from `origin/main`. One package per branch.
- Commit only to your own branch. Never commit, merge, or push to `main`.
- Never switch to, rebase, reset, amend, or force-push another agent's branch.
- If another agent holds the worktree, use a separate worktree:

  ```bash
  git worktree add .worktrees/<agent>/<package> -b agent/<agent>/<package> origin/main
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

1. Buffy B0–B12: base import, retarget, CI, contracts, drift tests.
2. Vibe-2 W0–W29: loop, turn, events, approval, dispatch; W0–W5 supersede
   the conflicted Codex PRs.
3. OpenCode-2 O20–O29 and OpenCode-1 O10–O19 proceed independently; both
   target the merged `ToolHandler` contract.
4. Hermes H0–H9 and Vibe-1 V0–V9 own their crates and do not wait on the loop.

## Definition of done

- [ ] Changes only in owned paths.
- [ ] Code and tests are written; CI or Buffy runs `cargo fmt --check`,
      clippy, and the relevant tests. The agent does not execute them.
- [ ] No mock code; every production path is real or a documented blocker.
- [ ] Branch pushed to `origin`, PR open against `main`, not merged.
- [ ] PR body lists package ID, task IDs, checks expected, “not run (agent
      execution disabled)”, and gaps.
- [ ] Buffy updates `TODO.md` and `CHANGELOG.md` after merge; package owners do
      not edit them.
