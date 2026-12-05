# Merge log

Date: 2026-12-05. Integrator: Buffy.

## Open pull requests

Every open lane PR targets `main` at `7b66c28`, which predates the parity base
import. None can merge as-is after PR #22; each needs a rebase and a workspace
test run first.

| PR | Package | Branch | Paths | Ownership check | Evidence reviewed | Decision |
|---:|---|---|---|---|---|---|
| #22 | B0 base | `agent/buffy/b0-base-retarget` | base import, docs, gates | Buffy | 2,398 tests; CI run 47511810499 green | Merge first |
| #11 | O20 registry | `agent/opencode-2/o20-registry` | `crates/hermes-tools/{Cargo.toml,src/lib.rs,src/registry.rs,src/schema.rs}` | OpenCode-2 | 11 tests claimed | Blocked: rebase and integrate into existing crate |
| #12 | O10 terminal | `agent/opencode-1/o10-terminal` | `hermes-tools/src/{terminal.rs,guard.rs,lib.rs}`, manifest | `lib.rs` is OpenCode-2-owned | 16 tests claimed | Blocked: rebase, split `lib.rs` change |
| #13 | O11 files | `agent/opencode-1/o11-files` | `read.rs`, `write.rs`, `guard.rs`, `lib.rs`, `terminal.rs` | `lib.rs` is OpenCode-2-owned | 31 tests claimed | Blocked: stacked on #12 |
| #14 | O21 toolsets | `agent/opencode-2/o21-toolsets` | `crates/hermes-toolsets/**`, inherited O20 files | OpenCode-2 | 6 + 11 tests claimed | Blocked: stacked on #11 |
| #15 | O12 edit/search | `agent/opencode-1/o12-edit-search` | `edit.rs`, `search.rs`, `lib.rs`, earlier files | `lib.rs` is OpenCode-2-owned | 47 tests claimed | Blocked: stacked on #13 |
| #16 | O13 todo/approval | `agent/opencode-1/o13-todo-guards` | `todo.rs`, `lib.rs`, earlier files | `lib.rs` is OpenCode-2-owned | 53 tests claimed | Blocked: stacked on #15 |
| #17 | O22 MCP | `agent/opencode-2/o22-mcp` | `mcp.rs`, registry/schema, manifests, tests | OpenCode-2 | 14 + 3 tests claimed | Blocked: stacked on #14 |
| #18 | O14 evidence | `agent/opencode-1/o14-tests` | full local-tool source and tests | `lib.rs` is OpenCode-2-owned | 55 tests claimed | Blocked: stacked on #16 |
| #19 | O23 later tools | `agent/opencode-2/o23-later-tools` | `skill.rs`, `web.rs`, `browser.rs`, manifests | OpenCode-2 | 24 + 6 tests claimed | Blocked: stacked on #17 |
| #20 | O24 integration | `agent/opencode-2/o24-integration` | render/evidence, inherited O23 files | OpenCode-2 | 28 + 6 tests claimed | Blocked: stacked on #19 |
| #21 | R0 CLI shell | `agent/rowan/r0-cli-shell` | `crates/hb-cli/**` | Not in the ownership map; path removed by #22 | 18 tests claimed | Reject; re-cut on #22 and use `hermes-cli` |

The test claims above were reviewed from each PR body. They were not re-run:
the branches add or replace crates that do not match the imported workspace, so
a green detached-crate run is not evidence for the merged tree. Each lane must
re-run `cargo test --workspace` after rebasing.

## Path conflicts

- OpenCode-1 and OpenCode-2 both modify `crates/hermes-tools/Cargo.toml` and
  `crates/hermes-tools/src/lib.rs`. The ownership map gives `lib.rs` to
  OpenCode-2. OpenCode-1 must either land its module declarations through an
  OpenCode-2 contract change or wait for the registry PR.
- The OpenCode-2 stack is serial: #11 → #14 → #17 → #19 → #20.
- The OpenCode-1 stack is serial: #12 → #13 → #15 → #16 → #18.
- PR #21 adds the old `crates/hb-cli` scaffold. The import replaced that
  scaffold with `crates/hermes-cli`; the path is not owned by any lane.

## Merge order from here

1. #22 base import and retarget.
2. #11 O20 registry, rebased onto #22.
3. #12 O10, #13 O11, #15 O12, #16 O13, #18 O14 in stack order.
4. #14 O21, #17 O22, #19 O23, #20 O24 in stack order.
5. A re-cut Rowan R0 branch that implements against `hermes-cli`.

No lane waits by stubbing another lane's API. A stack whose lower PR has not
landed stays draft/blocked.

## Branch audit

All open PR branch names follow `agent/<name>/<package>-<slug>`. The old merged
Buffy branches still on `origin` are historical and are not merge candidates.
PR #21's branch name is valid; its base architecture is not.

## Gate status

- fmt: pass locally.
- tests: 2,398 passed, 0 failed, 6 ignored, 222 suites on the final tree.
- CI: macOS, Ubuntu, and repo gates pass on run `47511810499` at `fabda6c`.
  The final docs-only commit re-runs the same three jobs.
- secret/no-mock/docs gates: pass.
- clippy `-D warnings`: blocked on 28 unique sites, all lane-owned:
  `hermes-agent` 19, `hermes-cli` 6, `hermes-state` 3. No Buffy-owned source is
  involved and no blanket allow was added.
- Linux CI: GitHub Ubuntu job passes on run `47511810499`.
- Oracle: still red under Python 3.14.8, same routing case. See
  `verification/m0.md`.
