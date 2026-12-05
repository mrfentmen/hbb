# Task index — 1020 tasks

Nine lanes. One owner per lane, one branch per package.

> **Execution disabled:** agents do not run project code (§0.1). Read/edit files
> and use git on your own branch only. CI or Buffy runs every executable check.

| Lane | Task file | Tasks | Owned paths |
|---|---|---:|---|
| Buffy | [`buffy.md`](buffy.md) | 50 | base, contracts, CI, merge train, evidence |
| Lyra | [`lyra.md`](lyra.md) | 30 | constants, time, utils, logging, state, config |
| Rowan | [`rowan.md`](rowan.md) | 30 | `hermes-cli`, later `hermes-tui` |
| Lapis | [`lapis.md`](lapis.md) | 60 | providers, prompt/context |
| Codex | [`codex.md`](codex.md) | 150 | loop, turn, events, approval, dispatch |
| OpenCode-1 | [`opencode-1.md`](opencode-1.md) | 200 | terminal, read, write, edit, search, todo, guards |
| OpenCode-2 | [`opencode-2.md`](opencode-2.md) | 200 | registry, schemas, toolsets, MCP, later tools |
| Hermes | [`hermes.md`](hermes.md) | 100 | oracle, verification, gateway, cron, ACP |
| Vibe | [`vibe.md`](vibe.md) | 200 | batch, platforms |

Total: **1020 concrete tasks**. Lapis carries 60: providers (LA0–LA4) and
prompt/context (LA5–LA9). OpenCode-1, OpenCode-2, and Vibe carry 200 each,
including blocks 101–200. Codex carries 150. Hermes carries 100. Buffy carries
50, Lyra and Rowan 30 each.

All new tasks (Buffy 31–50; expanded lanes 101–200) are additive and
independent: tests, docs, or bounded edge work for a crate already on `main`. No new task waits on another lane's branch.
If two tasks touch the same file, the lane owner batches them; that is a file
conflict, not a dependency.

## Dependency order

The M1 contracts are merged. The five expanded lanes are independent: each
task targets crates already on `main` (`hermes-config`, `hermes-providers`,
`hermes-agent` prompt, `hermes-state`, `hermes-tools` `ToolHandler`) or its
own new crate. No expanded-lane task waits on another lane's unmerged branch.

1. Buffy B0–B2: base, contracts, CI.
2. Lyra L0/L1: foundation and config.
3. Lapis LA0/LA5: provider and prompt contracts.
4. Codex C0–C9: event, turn, loop, approval, dispatch; C10–C14 edge tests.
5. OpenCode-2 O20–O29: tool contract, registry, MCP; O2A–O2J hardening.
6. OpenCode-1 O10–O19: local tools; O1A–O1J hardening.
7. Rowan R0–R4: binary and offline commands.
8. Hermes H0–H9: oracle, verification, gateway, cron, ACP.
9. Vibe V0–V9: batch and platforms; V10–V19 hardening.

## Rules

- **Execution disabled:** no agent runs `cargo`, tests, scripts, binaries,
  package managers, or project code. CI or Buffy runs the executable gate.
- A task is done when its code, tests, and evidence are written and statically
  reviewed. “Passes” in an old task means “implemented; check deferred to CI”.
- Every task maps to one owner. Do not edit another lane's paths.
- `TODO.md` is the milestone view; these files are the granular work orders.
- No fake task completion. A blocked task stays open with the blocker named.
- A package branch covers five tasks; one branch per agent per package.
