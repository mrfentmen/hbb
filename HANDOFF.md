# Handoff — base import and retarget

Date: 2026-12-05. Branch: `agent/buffy/b0-base-retarget`.

## State

- Parity base imported at `09c3003d752259d860d6c975c53c11e7b8f71021`
  (MIT; `LICENSE`, `NOTICE`, `upstream/PROVENANCE.md`).
- Oracle retargeted to `a6d60eda2aa6d0bf59189a79647ca8e35600a141`
  (Hermes Agent v0.23.6). Pin record: `upstream/PINNED`.
- Workspace builds. `cargo test --workspace --no-fail-fast --
  --test-threads=1`: **2,398 passed, 0 failed, 6 ignored, 222 suites**.
- Ledger after retarget: **66 / 18,093 rows done** (0.36% strict;
  1.03% of 6,383 production modules). 126 done rows were demoted at retarget:
  96 line-count drifts, 30 modules absent at the new pin.
- Contract freeze: `research/option-b/contracts.md`.
- M0 evidence: `verification/m0.md`. Merge state: `verification/merge-log.md`.

## Blockers

1. **Clippy gate.** `cargo clippy --workspace --all-targets -- -D warnings`
   exits 101 with 61 warnings (47 unique sites). Most are structural and live in
   lane-owned code: too-many-arguments in provider/agent helpers, complex types
   in CLI/tools, and dead test helpers. Fixed only where an import needed it;
   the rest belongs to the owning lane. CI runs fmt, tests, and the repo gates;
   the clippy step is intentionally absent until this is green. Do not add a
   blanket allow.
2. **Contract compile tests (B1-12).** Blocked on the config, state/session,
   event, and approval types actually existing. See the contracts file.
3. **Oracle failure.** `tests/test_hermes_logging.py` at the pin fails one case,
   `test_routed_records_follow_their_own_profiles_redaction_policy[routed-env-opt-out]`,
   under Python 3.15.2. 119 passed, 10 skipped across the four targeted files.
   `hermes_logging` stays `partial`; do not promote it on the strength of a red
   oracle.
4. **Gateway MCP exposure.** The gateway answers at `127.0.0.1:8931` and its own
   `mcp_call.py` successfully listed tools and called `fs__list_directory`. This
   harness did not expose gateway tools natively, so file/git work used the
   harness tools. Recorded in `verification/m0.md`.

## Next unit

1. Lyra: land `hermes-config` plus the `SessionStore` trait; then unblock B1-12.
2. Lane owners: clear clippy in owned crates, then restore the CI clippy step.
3. Lapis: confirm the provider public names so the first compile-time contract
   test can land.
4. Rowan: thin `hbb` binary after the config/state types exist.

## Reproduce

```bash
git -C ~/.hermes/hermes-agent archive a6d60eda2aa6d0bf59189a79647ca8e35600a141 \
  | tar -x -C .upstream-pin/a6d60ed
python3 tools/inventory.py .upstream-pin/a6d60ed --out tools/inventory.json
python3 tools/conversion_ledger.py
cargo build --workspace
cargo fmt --all --check
cargo test --workspace --no-fail-fast -- --test-threads=1
```

## Tree notes

- The old `hb-*` client scaffold is removed; it is replaced by the 14 base
  crates. `hermes-cli` is still a library, not the `hbb` binary.
- `.upstream-pin/` is local-only and gitignored; the committed pin is
  `upstream/PINNED`.
- Do not commit `.env`, credentials, `target/`, or oracle caches.
