# Handoff — M0 closed, clippy green

Date: 2026-12-05. `main` at `48dddac`; M0 closed; 650 task work orders.
One Buffy task remains: B1-12 contract compile tests.

Repo gates are Rust (`cargo run -p xtask -- docs|scan-secrets|scan-no-mock`).
No Python or shell file is tracked; the oracle runs the pinned upstream Python
tree through `xtask`; see `tools/README.md`.

## State

- Parity base merged to `main` in PR #22 (`09c3003` import; MIT notices kept).
- Oracle retargeted to `a6d60eda2aa6d0bf59189a79647ca8e35600a141`
  (Hermes Agent v0.23.6). Pin record: `upstream/PINNED`.
- Workspace tests: **2,398 passed, 0 failed, 6 ignored, 222 suites**.
- Clippy: `cargo clippy --workspace --all-targets -- -D warnings` exits **0**
  with zero warnings. CI now enforces it. Evidence:
  `verification/b2-clippy.md`.
- Ledger after retarget: **66 / 18,093 rows done** (0.36% strict;
  1.03% of 6,383 production modules). Regeneration is diff-free with the
  status overlay present.
- Contract freeze: `research/option-b/contracts.md`.
- M0 evidence and checklist closeout: `verification/m0.md`.
  Merge state: `verification/merge-log.md`.
- Python plugin compatibility decided: documented gap through M4; opt-in
  sidecar at M5; native ABI rejected.
  `research/option-b/plugin-compatibility.md` (TODO 80).
- M1 tracking issue: #23 (`agents/M1-KICKOFF.md`).

## Blockers

1. **Contract compile tests (B1-12).** No real `HermesHome`, `Profile`,
   `Config`, `SessionStore`, `AgentEvent`, `ApprovalDecision`, `Tool`,
   `ToolCall`, `ToolError`, `Provider`, `ChatRequest`, `ChatEvent`, or provider
   `ProviderError` exists. `ToolHandler`/`ToolResult`/`ToolRegistry` and
   `ProviderProfile` are base-era types, not the frozen shapes. Adding
   placeholders would be mock code. See the exact inventory in
   `research/option-b/contracts.md`.
2. **Oracle failure.** `tests/test_hermes_logging.py` at the pin fails one case,
   `test_routed_records_follow_their_own_profiles_redaction_policy[routed-env-opt-out]`,
   under both Python 3.15.2 and 3.14.8. 119 passed, 1 failed, 10 skipped.
   `hermes_logging` stays `partial`; do not promote it on the strength of a red
   oracle.
3. **Lane rebases.** The base is on `main`. Open PRs #12, #13, #15, #16, #17,
   and #18 still target the old `7b66c28` tree and must rebase into the existing
   `hermes-tools` crate. #11, #14, #19, and #20 are closed; #21 must be re-cut
   under `crates/hermes-cli`. The agent-branch blockers are cleared once each
   lane rebases.
4. **Gateway MCP exposure.** The gateway answers at `127.0.0.1:8931` and its own
   `mcp_call.py` successfully listed tools and called `fs__list_directory`. This
   harness did not expose gateway tools natively, so file/git work used the
   harness tools. Recorded in `verification/m0.md`.

## Next unit

1. Lanes rebase onto `main`: #11 registry, then the OpenCode-1 stack, then
   toolsets/MCP.
2. Lyra: land `hermes-config` plus the `SessionStore` trait; then unblock B1-12.
3. Rowan: re-cut R0 on `hermes-cli` and add the thin `hbb` binary.
4. Lapis: confirm the provider public names so the first compile-time contract
   test can land.

## Reproduce

```bash
git -C ~/.hermes/hermes-agent archive a6d60eda2aa6d0bf59189a79647ca8e35600a141 \
  | tar -x -C .upstream-pin/a6d60ed
cargo run -q -p xtask -- inventory .upstream-pin/a6d60ed --out tools/inventory.json
cargo run -q -p xtask -- ledger
cargo build --workspace
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --no-fail-fast -- --test-threads=1
cargo run -q -p xtask -- scan-secrets
cargo run -q -p xtask -- scan-no-mock
cargo run -q -p xtask -- docs
```

The inventory output must stay under `tools/`: the generator resolves
`port_status.json` relative to `--out`.

## Tree notes

- The old `hb-*` client scaffold is removed; it is replaced by the 14 base
  crates. `hermes-cli` is still a library, not the `hbb` binary.
- `.upstream-pin/` is local-only and gitignored; the committed pin is
  `upstream/PINNED`.
- Do not commit `.env`, credentials, `target/`, or oracle caches.
