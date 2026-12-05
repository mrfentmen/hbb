# Task index — 650 tasks

Nine lanes. One owner per lane, one branch per package.

| Lane | Task file | Tasks | Owned paths |
|---|---|---:|---|
| Buffy | [`buffy.md`](buffy.md) | 30 | base, contracts, CI, merge train, evidence |
| Lyra | [`lyra.md`](lyra.md) | 30 | constants, time, utils, logging, state, config |
| Rowan | [`rowan.md`](rowan.md) | 30 | `hermes-cli`, later `hermes-tui` |
| Lapis | [`lapis.md`](lapis.md) | 60 | providers, prompt/context |
| Codex | [`codex.md`](codex.md) | 100 | loop, turn, events, approval, dispatch |
| OpenCode-1 | [`opencode-1.md`](opencode-1.md) | 100 | terminal, read, write, edit, search, todo, guards |
| OpenCode-2 | [`opencode-2.md`](opencode-2.md) | 100 | registry, schemas, toolsets, MCP, later tools |
| Hermes | [`hermes.md`](hermes.md) | 100 | oracle, verification, gateway, cron, ACP |
| Vibe | [`vibe.md`](vibe.md) | 100 | batch, platforms |

Total: **650 concrete tasks**. Lapis carries 60: providers (LA0–LA4) and
prompt/context (LA5–LA9). Codex, OpenCode-1, OpenCode-2, Hermes, and Vibe
carry 100 each. Lyra and Rowan carry 30 each.

## Dependency order

The M1 contracts are merged. The five expanded lanes are independent: each
task targets crates already on `main` (`hermes-config`, `hermes-providers`,
`hermes-agent` prompt, `hermes-state`, `hermes-tools` `ToolHandler`) or its
own new crate. No expanded-lane task waits on another lane's unmerged branch.

1. Buffy B0–B2: base, contracts, CI.
2. Lyra L0/L1: foundation and config.
3. Lapis LA0/LA5: provider and prompt contracts.
4. Codex C0–C9: event, turn, loop, approval, dispatch.
5. OpenCode-2 O20–O29: tool contract, registry, MCP.
6. OpenCode-1 O10–O19: local tools.
7. Rowan R0–R4: binary and offline commands.
8. Hermes H0–H9: oracle, verification, gateway, cron, ACP.
9. Vibe V0–V9: batch and platforms.

## Rules

- A task is done only when its acceptance check passes.
- Every task maps to one owner. Do not edit another lane's paths.
- `TODO.md` is the milestone view; these files are the granular work orders.
- No fake task completion. A blocked task stays open with the blocker named.
- A package branch covers five tasks; one branch per agent per package.
