# Agent coordination

Six active lanes build `hbb`. Read [`RULES.md`](../RULES.md), then
[`ASSIGNMENTS.md`](ASSIGNMENTS.md), then [`TASK-INDEX.md`](TASK-INDEX.md).

Every lane carries a fixed work order: Buffy 2000, OpenCode-1 2500,
OpenCode-2 2500, Hermes 2500, Vibe-1 2500, Vibe-2 2500 (shared loop ledger).
Lanes are independent: their tasks use contracts already on `main` and never
wait on another lane's unmerged branch.

**Execution disabled:** read/edit files and use git only on your own branch.
Do not run `cargo`, tests, scripts, binaries, package managers, or project
code (RULES §0.1). CI or Buffy runs the executable gate. Re-read `RULES.md` at
the start of every task.

## Lanes

| Agent | Lane | Paths |
|---|---|---|
| Buffy | Base, contracts, CI, merge, foundation/config/state, providers, prompt, CLI | root manifests, `SPEC.md`, `PLAN.md`, `TODO.md`, `RULES.md`, `FILEMAP.md`, `agents/**`, `research/**`, `upstream/**`, `tools/**`, `.github/**`; `hermes-constants`, `hermes-time`, `hermes-utils`, `hermes-logging`, `hermes-state`, `hermes-config`, `hermes-providers`, `hermes-agent/src/prompt*`/`context*`/`compression*`, `hermes-cli`, `hermes-tui` |
| OpenCode-1 | Local tools + W0–W82 | `hermes-tools` terminal/read/write/edit/search/todo/guard; `hermes-agent/src/event*`/`turn*` (W ranges) |
| OpenCode-2 | Registry, toolsets, MCP + W83–W165 | `hermes-tools` lib/registry/schema/mcp; `hermes-toolsets`; `hermes-agent/src/approval*`/`dispatch*` (W ranges) |
| Hermes | Oracle, verification, later gateway/cron/ACP | `verification/**`, `crates/hermes-gateway`, `hermes-cron`, `hermes-acp` |
| Vibe-1 | Batch, platforms + W166–W249 | `crates/hermes-batch`, `hermes-platforms`; `hermes-agent/src/loop*` (W ranges) |
| Vibe-2 | Merge desk, ticks the W ledger | no production code; merge-log, status-matrix |

Task files:

- [`buffy.md`](buffy.md) — 2000 boxes, including B41 (the folded Lyra, Rowan,
  and Lapis work; their files are deleted)
- [`opencode-1.md`](opencode-1.md), [`opencode-2.md`](opencode-2.md)
- [`hermes.md`](hermes.md), [`vibe.md`](vibe.md), [`vibe-2.md`](vibe-2.md)
- [`codex.md`](codex.md) — superseded seed of the W ledger, not a lane

One active file, one active owner. Never edit another lane's paths.

## Branches

- Name: `agent/<agent>/<package-id>-<slug>`, for example
  `agent/codex/c1-loop` or `agent/opencode-1/o10-terminal`.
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

## Merge permissions

- Only Buffy (integrator) merges. Lane owners never merge their own PR or
  another lane's branch.
- The integrator token needs `pull_request: write`, `contents: write`, and
  `checks: read`; no admin and no force-push.
- Own PRs (#108, #185) are flagged for the maintainer, never self-merged.
- Kill switch: apply `no-automerge` or tell Buffy to halt the queue.
- Full eligibility, blocklist, retry, rollback, throttle, and dry-run rules:
  [`verification/auto-merge-policy.md`](../verification/auto-merge-policy.md).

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

1. Buffy B0–B2: base import, retarget, CI, contracts.
2. Codex C0–C2 after provider and prompt interfaces.
5. OpenCode-2 O20 and OpenCode-1 O10 proceed independently; both target the
   merged `ToolHandler` contract.
6. Codex C0–C9 proceeds against the merged provider and prompt contracts.
7. Hermes H0–H9 and Vibe V0–V9 own their crates and do not wait on the loop.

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
