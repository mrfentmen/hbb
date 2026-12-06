# Handoff — contracts frozen, merge desk live

Date: 2026-12-06. `main` at `5ec601e` (B12 contract drift tests, #108).
3570 active tasks across six lanes; 22 open PRs; 192 merged PRs.
CI repo gates now also run `xtask oracle-scan` (fixture scan); it passed on
PR #227 head `51079ec`.

Repo gates are Rust (`cargo run -p xtask -- docs|scan-secrets|scan-no-mock`).
No Python or shell file is linked into `hbb`; verification-only probes remain
under `verification/`, and the oracle runs the pinned upstream Python tree
through `xtask`; see `tools/README.md`.

## State

- Parity base merged to `main` in PR #22 (`09c3003` import; MIT notices kept).
- Oracle retargeted to `a6d60eda2aa6d0bf59189a79647ca8e35600a141`
  (Hermes Agent v0.23.6). Pin record: `upstream/PINNED`.
- Checkbox state measured on this tree (2026-12-06):
  Buffy 70/70, OpenCode-1 19/750, OpenCode-2 35/700, Hermes 124/700,
  Vibe-1 0/700, Vibe-2 0/650. `TODO.md` milestone view: 15 done, 65 open.
- 192 PRs merged in total. This wave: #108 (B12 `hermes-contracts` drift
  tests for the eight frozen interfaces, squash at `5ec601e`) plus the six
  O2 pin PRs (#194, #196–#200) and the O1/O2/Vibe-2 wave (#171, #180, #181,
  #183, #184, #193, #208, #217, #219–#222).
- 22 PRs remain open. #227 (Buffy docs) was CLEAN with all three checks green
  at `51079ec`; the B10-close commit re-triggers its CI. The other 21 are
  DIRTY or UNSTABLE and need an owner rebase on `5ec601e`. #185 (old B10
  roster snapshot) was closed as superseded after its gate went red.
- B10 is 10/10: task 67 records `chat_request_and_response_cross_the_wire`
  panicking at `crates/hermes-providers/tests/wire.rs:67` on five heads
  (`05bd6c7c`, `821bf349`, `2cd17c22`, `504380fd`, `e5e8e675`); `wire.rs`
  was unchanged on every merged head, so the failures were environmental.
- Buffy B10 review matrix, wave-seven–nine merge audit, execution-provenance
  audit, and the B10 67 flake record are in PR #227 (last green head
  `51079ec`; author does not merge it).
- Ledger last recorded at the retarget: **66 / 18,093 rows** (0.36% strict;
  1.03% of 6,383 production modules). Not regenerated since; treat as the last
  recorded figure, not a fresh measurement.
- Contract freeze: `research/option-b/contracts.md`. Drift tests now pin the
  frozen shapes; the real `HermesHome`, `Profile`, `Config`, `SessionStore`,
  `AgentEvent`, `ApprovalDecision`, `Tool`, `ToolCall`, `ToolError`,
  `Provider`, `ChatRequest`, `ChatEvent`, and provider `ProviderError` types
  still do not exist, so compile parity against real types stays blocked.
- Python plugin compatibility decided: documented gap through M4; opt-in
  sidecar at M5; native ABI rejected.
  `research/option-b/plugin-compatibility.md` (TODO 80).
- M1 tracking issue: #23 (`agents/M1-KICKOFF.md`).
- Gate-claim audit (2026-12-06): all 192 merged PR bodies scanned; none claims
  a locally executed gate, consistent with RULES §0.1.

## Blockers

1. **Open PR rebases.** 21 of the 22 open PRs are DIRTY or UNSTABLE on state;
   #227 was CLEAN at `51079ec` before its final docs commit re-triggered CI.
   The Vibe-2 event/turn PRs moved under #195/#208/#217; the Codex six
   (#69, #71, #73, #75, #102, #103) stay superseded until #136/#137 land green.
2. **Oracle failure.** `tests/test_hermes_logging.py` at the pin fails one case,
   `test_routed_records_follow_their_own_profiles_redaction_policy[routed-env-opt-out]`,
   under both Python 3.15.2 and 3.14.8. 119 passed, 1 failed, 10 skipped.
   `hermes_logging` stays `partial`; do not promote it on the strength of a red
   oracle.
3. **Live evidence.** Tasks that need a model call, gateway server, cron
   runtime, or ACP session are BLOCKED by RULES §0.1 (agents do not execute
   project code) and by missing credentials. See `verification/status-matrix.md`
   H3/H5/H7/H8 and `verification/known-gaps.md`.
4. **M1 runtime crates.** `hermes-config`, state/session writes, the provider
   loop, and CLI chat are not implemented. Contract and drift work does not
   substitute for them.

## Next unit

1. Owners rebase the 21 stale open PRs on `5ec601e` and re-push; the desk
   merges lowest-open first only when a head is CLEAN and green.
2. Maintainer merges or rejects #227 (B10 matrix + wave-seven–nine audit;
   green at `51079ec` before the B10-close commit).
3. Land the `hermes-config`/session-store slice, then resume the real-type
   contract parity that B12's drift tests cannot cover.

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
`port_status.json` relative to `--out`. Last recorded workspace run (2026-12-05,
before this wave): 2,398 passed, 0 failed, 6 ignored, 222 suites; clippy clean.
Re-run before quoting it as current.

## Tree notes

- The old `hb-*` client scaffold is removed; it is replaced by the 14 base
  crates. `hermes-cli` is still a library, not the `hbb` binary.
- `.upstream-pin/` is local-only and gitignored; the committed pin is
  `upstream/PINNED`.
- Do not commit `.env`, credentials, `target/`, or oracle caches.
