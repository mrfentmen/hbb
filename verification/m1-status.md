# M1 status

Date: 2026-12-05. Status: **not complete**. Do not call M1 passed.

## Identity

| Item | Value |
|---|---|
| Upstream pin | `a6d60eda2aa6d0bf59189a79647ca8e35600a141` (Hermes Agent v0.23.6) |
| Parity base | `09c3003d752259d860d6c975c53c11e7b8f71021` |
| `origin/main` at audit | `0b11f15` |
| Ledger | **68 / 18,093** rows done — **0.38% strict**, **1.07% production** |
| Pin record | [`upstream/PINNED`](../upstream/PINNED) |

## M1 exit criterion

One real Rust turn with no Python process: config → state read → provider →
prompt → loop → tool + approval → CLI, then one disposable-DB session. Live
provider evidence is blocked, not passed, when no provider is configured.

## Current state

| Surface | State | Evidence |
|---|---|---|
| `HermesHome` | type exists | `crates/hermes-config/src/home.rs` |
| `AgentEvent` | event contract exists; two edge PRs open | `crates/hermes-agent/src/event.rs`; PRs #64, #69 |
| `hbb` binary target | declared; R1 offline PR open | `crates/hermes-cli/Cargo.toml`; PR #66 |
| End-to-end loop | not proven | no `verification/week-one.md` |
| Live provider turn | not run | no live evidence |
| Disposable-DB session | not proven end to end | M1 kickoff criteria remain |

Open work is tracked in [`merge-queue.md`](merge-queue.md). #64 and #69 touch
the same event file and merge sequentially; #66 is disjoint CLI work.

## Verdict and next gate

M1 is **blocked on integration and live evidence**, not on a parity claim. The
next gate is the one-PR queue: #70 → #66 → #64 → #69, then one real no-Python
turn with a tool and approval, then a disposable-DB session. Until
`verification/week-one.md` exists with a real command and redacted output, M1
stays incomplete.

No cargo, test, oracle, or fixture command was run for this status; it is
derived from files and PR metadata under [`RULES.md`](../RULES.md) §0.1.
