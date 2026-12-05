# Task index — 300 tasks

Ten lanes. Thirty tasks each. One owner per lane, one branch per package.

| Lane | Task file | Tasks | Owned paths |
|---|---|---:|---|
| Buffy | [`buffy.md`](buffy.md) | 30 | base, contracts, CI, merge train, evidence |
| Lyra | [`lyra.md`](lyra.md) | 30 | constants, time, utils, logging, state, config |
| Rowan | [`rowan.md`](rowan.md) | 30 | `hermes-cli`, later `hermes-tui` |
| Muse-A | [`muse-a.md`](muse-a.md) | 30 | `hermes-providers` |
| Muse-B | [`muse-b.md`](muse-b.md) | 30 | prompt, context, compression |
| Codex | [`codex.md`](codex.md) | 30 | loop, turn, events, approval, dispatch |
| OpenCode-1 | [`opencode-1.md`](opencode-1.md) | 30 | terminal, read, write, edit, search, todo, guards |
| OpenCode-2 | [`opencode-2.md`](opencode-2.md) | 30 | registry, schemas, toolsets, MCP, later tools |
| Hermes | [`hermes.md`](hermes.md) | 30 | oracle, verification, gateway, cron, ACP |
| Vibe | [`vibe.md`](vibe.md) | 30 | batch, platforms |

Total: **300 concrete tasks**.

## Dependency order

1. Buffy B0: import base and retarget.
2. Buffy B1: freeze contracts.
3. Lyra L0/L1: foundation and config.
4. Muse-A MA0: provider contract.
5. Muse-B MB0: prompt contract.
6. Codex C0: event/loop contract.
7. OpenCode-2 O20: tool contract and registry.
8. OpenCode-1 O10: local tools.
9. Rowan R0: binary and offline commands.
10. Integrate M1, then Hermes H0/H2/H3 verify.
11. Only after M1: Hermes H4/H5, Vibe V0–V4.

## Rules

- A task is done only when its acceptance check passes.
- Every task maps to one owner. Do not edit another lane's paths.
- `TODO.md` is the milestone view; these files are the granular work orders.
- No fake task completion. A blocked task stays open with the blocker named.
- A package branch covers five tasks; one branch per agent per package.
