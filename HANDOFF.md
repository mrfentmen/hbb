# Handoff — base import and retarget

Date: 2026-12-05. Branch: `agent/buffy/b0-base-retarget`. PR: #22.

## State

- Parity base imported at `09c3003d752259d860d6c975c53c11e7b8f71021`
  (MIT; `LICENSE`, `NOTICE`, `upstream/PROVENANCE.md`).
- Oracle retargeted to `a6d60eda2aa6d0bf59189a79647ca8e35600a141`
  (Hermes Agent v0.23.6). Pin record: `upstream/PINNED`.
- Workspace builds. `cargo test --workspace --no-fail-fast --
  --test-threads=1`: **2,398 passed, 0 failed, 6 ignored, 222 suites**.
- CI run `47511810499` at `fabda6c`: macOS pass 3m55s, Ubuntu pass 2m49s,
  repo gates pass 5s.
- Ledger after retarget: **66 / 18,093 rows done** (0.36% strict;
  1.03% of 6,383 production modules). Regeneration is diff-free with the
  status overlay present.
- Contract freeze: `research/option-b/contracts.md`.
- M0 evidence: `verification/m0.md`. Merge state: `verification/merge-log.md`.
- M1 tracking issue: #23 (`agents/M1-KICKOFF.md`).

## Blockers

1. **Clippy gate.** `cargo clippy --workspace --all-targets -- -D warnings`
   exits 101 with 28 unique sites, all lane-owned: `hermes-agent` 19,
   `hermes-cli` 6, `hermes-state` 3. Events and state tests account for most
   complex types and argument lists. No Buffy-owned source is involved. CI runs
   fmt, tests, and the repo gates; the clippy step is intentionally absent
   until this is green. Do not add a blanket allow.
2. **Contract compile tests (B1-12).** No real `HermesHome`, `Profile`,
   `Config`, `SessionStore`, `AgentEvent`, `ApprovalDecision`, `Tool`,
   `ToolCall`, `ToolError`, `Provider`, `ChatRequest`, `ChatEvent`, or provider
   `ProviderError` exists. `ToolHandler`/`ToolResult`/`ToolRegistry` and
   `ProviderProfile` are base-era types, not the frozen shapes. Adding
   placeholders would be mock code. See the exact inventory in
   `research/option-b/contracts.md`.
3. **Oracle failure.** `tests/test_hermes_logging.py` at the pin fails one case,
   `test_routed_records_follow_their_own_profiles_redaction_policy[routed-env-opt-out]`,
   under both Python 3.15.2 and 3.14.8. 119 passed, 1 failed, 10 skipped.
   `hermes_logging` stays `partial`; do not promote it on the strength of a red
   oracle.
4. **Merge train.** PR #22 must land first. Open PRs #11–#21 all target `main`
   at `7b66c28`, before the import. #11–#20 add a detached `hermes-tools` crate
   that already exists in the imported tree; #21 adds the removed
   `crates/hb-cli` scaffold. All are blocked pending rebase; #21 should be
   re-cut under `crates/hermes-cli`. Comments are on #11, #12, #14, and #21.
5. **Gateway MCP exposure.** The gateway answers at `127.0.0.1:8931` and its own
   `mcp_call.py` successfully listed tools and called `fs__list_directory`. This
   harness did not expose gateway tools natively, so file/git work used the
   harness tools. Recorded in `verification/m0.md`.

## Next unit

1. Rebase the OpenCode stacks after #22; registry (#11) first, then the
   OpenCode-1 stack, then toolsets/MCP.
2. Lyra: land `hermes-config` plus the `SessionStore` trait; then unblock B1-12.
3. Lane owners: clear their crate's clippy sites, then restore the CI clippy
   step.
4. Rowan: re-cut R0 on `hermes-cli` and add the thin `hbb` binary.
5. Lapis: confirm the provider public names so the first compile-time contract
   test can land.

## Reproduce

```bash
git -C ~/.hermes/hermes-agent archive a6d60eda2aa6d0bf59189a79647ca8e35600a141 \
  | tar -x -C .upstream-pin/a6d60ed
python3 tools/inventory.py .upstream-pin/a6d60ed --out tools/inventory.json
python3 tools/conversion_ledger.py
cargo build --workspace
cargo fmt --all --check
cargo test --workspace --no-fail-fast -- --test-threads=1
bash tools/scan_secrets.sh
bash tools/scan_no_mock.sh
python3 tools/check_docs.py
```

The inventory output must stay under `tools/`: the generator resolves
`port_status.json` relative to `--out`.

## Tree notes

- The old `hb-*` client scaffold is removed; it is replaced by the 14 base
  crates. `hermes-cli` is still a library, not the `hbb` binary.
- `.upstream-pin/` is local-only and gitignored; the committed pin is
  `upstream/PINNED`.
- Do not commit `.env`, credentials, `target/`, or oracle caches.
