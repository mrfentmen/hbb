# Merge log

Date: 2026-12-05. Integrator: Buffy.

## Merged

- PR #22, base import and retarget: merge commit `f3f3897` on `main`.
  Import pin `09c3003`; oracle `a6d60ed`; 2,398 tests; CI run `47512531694`
  green on macOS, Ubuntu, and repo gates.
- B2 clippy follow-up: PR #24, `agent/buffy/b2-clippy`, based on `f3f3897`.
  Clippy is clean and the CI gate is restored. Evidence:
  `verification/b2-clippy.md`.
- M0 closeout and Python plugin decision: PR #25, `agent/buffy/b4-m0-m1`,
  merge `fdded0d`. CI run `47515636609` green: macOS 3m20s, Ubuntu 2m27s,
  repo gates 4s. Evidence: `verification/m0.md`,
  `research/option-b/plugin-compatibility.md`.

## Open pull requests

Every open lane PR still targets the old `main` at `7b66c28`. The base is now
on `main`, so each needs a rebase and a workspace test run.

| PR | Package | Branch | Paths | Ownership check | Evidence reviewed | Decision |
|---:|---|---|---|---|---|---|
| #11 | O20 registry | `agent/opencode-2/o20-registry` | `crates/hermes-tools/{Cargo.toml,src/lib.rs,src/registry.rs,src/schema.rs}` | OpenCode-2 | 11 tests claimed | Rebase and integrate into existing crate |
| #12 | O10 terminal | `agent/opencode-1/o10-terminal` | `hermes-tools/src/{terminal.rs,guard.rs,lib.rs}`, manifest | `lib.rs` is OpenCode-2-owned | 16 tests claimed | Rebase, split `lib.rs` change |
| #13 | O11 files | `agent/opencode-1/o11-files` | `read.rs`, `write.rs`, `guard.rs`, `lib.rs`, `terminal.rs` | `lib.rs` is OpenCode-2-owned | 31 tests claimed | Stacked on #12 |
| #14 | O21 toolsets | `agent/opencode-2/o21-toolsets` | `crates/hermes-toolsets/**`, inherited O20 files | OpenCode-2 | 6 + 11 tests claimed | Stacked on #11 |
| #15 | O12 edit/search | `agent/opencode-1/o12-edit-search` | `edit.rs`, `search.rs`, `lib.rs`, earlier files | `lib.rs` is OpenCode-2-owned | 47 tests claimed | Stacked on #13 |
| #16 | O13 todo/approval | `agent/opencode-1/o13-todo-guards` | `todo.rs`, `lib.rs`, earlier files | `lib.rs` is OpenCode-2-owned | 53 tests claimed | Stacked on #15 |
| #17 | O22 MCP | `agent/opencode-2/o22-mcp` | `mcp.rs`, registry/schema, manifests, tests | OpenCode-2 | 14 + 3 tests claimed | Stacked on #14 |
| #18 | O14 evidence | `agent/opencode-1/o14-tests` | full local-tool source and tests | `lib.rs` is OpenCode-2-owned | 55 tests claimed | Stacked on #16 |
| #19 | O23 later tools | `agent/opencode-2/o23-later-tools` | `skill.rs`, `web.rs`, `browser.rs`, manifests | OpenCode-2 | 24 + 6 tests claimed | Stacked on #17 |
| #20 | O24 integration | `agent/opencode-2/o24-integration` | render/evidence, inherited O23 files | OpenCode-2 | 28 + 6 tests claimed | Stacked on #19 |
| #21 | R0 CLI shell | `agent/rowan/r0-cli-shell` | `crates/hb-cli/**` | Not in the ownership map; path removed by #22 | 18 tests claimed | Reject; re-cut on `hermes-cli` |

The test claims above were reviewed from each PR body. They were not re-run:
the branches still add or replace crates that do not match the merged tree, so
a green detached-crate run is not evidence. Each lane must re-run
`cargo test --workspace` after rebasing.

## Path conflicts

- OpenCode-1 and OpenCode-2 both modify `crates/hermes-tools/Cargo.toml` and
  `crates/hermes-tools/src/lib.rs`. The ownership map gives `lib.rs` to
  OpenCode-2. OpenCode-1 must route module declarations through OpenCode-2.
- The OpenCode-2 stack is serial: #11 → #14 → #17 → #19 → #20.
- The OpenCode-1 stack is serial: #12 → #13 → #15 → #16 → #18.
- PR #21 adds the removed `crates/hb-cli` scaffold; the merged tree uses
  `crates/hermes-cli`.

## Merge order from here

1. #11 O20 registry, rebased onto current `main`.
2. #12 O10, #13 O11, #15 O12, #16 O13, #18 O14 in stack order.
3. #14 O21, #17 O22, #19 O23, #20 O24 in stack order.
4. A re-cut Rowan R0 branch that implements against `hermes-cli`.

No lane waits by stubbing another lane's API. A stack whose lower PR has not
landed stays draft/blocked.

## Branch audit

All open PR branch names follow `agent/<name>/<package>-<slug>`. PR #21's branch
name is valid; its base architecture is not.

## Gate status

- fmt: pass locally.
- clippy `-D warnings`: pass, zero warnings; CI step restored.
- tests: 2,398 passed, 0 failed, 6 ignored, 222 suites.
- secret/no-mock/docs gates: pass.
- CI at `f3f3897`: macOS, Ubuntu, and repo gates pass on run `47512531694`.
- Linux CI: GitHub Ubuntu job passes.
- Oracle: still red under Python 3.14.8, same routing case. See
  `verification/m0.md`.
