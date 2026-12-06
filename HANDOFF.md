# Handoff — contracts frozen, merge desk live

Date: 2026-12-06. `main` at `5ec601e` (B12 contract drift tests, #108).
3570 active tasks across six lanes; 22 open PRs; 192 merged PRs.
CI repo gates now also run `xtask oracle-scan` (fixture scan); it passed on
PR #227 head `46fc989`. Main CI recovered: the `wire.rs:67` flake failed the
first macOS job and passed on rerun at the same head.
- `Cargo.lock` now includes the `hermes-contracts` workspace member; CI passes
  `--locked` to Clippy, Tests, and every repo-gate `cargo run`, so drift fails
  instead of being silently rewritten.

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
- 22 PRs remain open. #227 (Buffy docs + CI loopback guard + lock sync) has
  been CLEAN through `46fc989`; the author does not merge it. The other 21 are 18 DIRTY and
  3 UNSTABLE: Clippy fails on #136/#168; Format on #137/#141/#142/#151/#166/
  #169/#178/#206/#207/#74; conflicts only on #69/#71/#73/#75/#102/#103/#163/
  #209; #226 adds a pending macOS job. All need an owner rebase on `5ec601e`.
  #185 (old B10 roster snapshot) was closed as superseded after its gate went
  red.
- B10 is 10/10: task 67 records `chat_request_and_response_cross_the_wire`
  panicking at `crates/hermes-providers/tests/wire.rs:67` on five heads
  (`05bd6c7c`, `821bf349`, `2cd17c22`, `504380fd`, `e5e8e675`); `wire.rs`
  was unchanged on every merged head, so the failures were environmental.
- Buffy B10 review matrix, wave-seven–ten merge audit, execution-provenance
  audit, and the B10 67 flake record  are in PR #227 (CLEAN through `46fc989`;
  author does not merge it).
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

1. **Main CI flake.** Run 47688519436 at `5ec601e` failed macOS `Tests` on
   `chat_request_and_response_cross_the_wire`
   (`crates/hermes-providers/tests/wire.rs:67:56`, transport send error;
   2 passed, 1 failed). Ubuntu and repo gates passed. The failed job reran
   green on the same head; the merge freeze is lifted. Diagnosis and controlled
   reproduction: `verification/wire-flake.md`. The CI `Tests` step now appends
   `127.0.0.1,localhost` to the existing `NO_PROXY`/`no_proxy`.
2. **Open PR rebases.** 21 of the 22 open PRs are DIRTY or UNSTABLE on state.
   The Vibe-2 event/turn PRs moved under #195/#208/#217; the Codex six
   (#69, #71, #73, #75, #102, #103) stay superseded until #136/#137 land green.
   Conflict map: `turn.rs` blocks 10 PRs, `event.rs` four; #137/#142/#207 have
   no content conflicts (Format only), so #137 is the first re-cut candidate.
3. **Oracle failure.** `tests/test_hermes_logging.py` at the pin fails one case,
   `test_routed_records_follow_their_own_profiles_redaction_policy[routed-env-opt-out]`,
   under both Python 3.15.2 and 3.14.8. 119 passed, 1 failed, 10 skipped.
   `hermes_logging` stays `partial`; do not promote it on the strength of a red
   oracle.
4. **Live evidence.** Tasks that need a model call, gateway server, cron
   runtime, or ACP session are BLOCKED by RULES §0.1 (agents do not execute
   project code) and by missing credentials. See `verification/status-matrix.md`
   H3/H5/H7/H8 and `verification/known-gaps.md`.
5. **M1 runtime crates.** `hermes-config`, state/session writes, the provider
   loop, and CLI chat are not implemented. Contract and drift work does not
   substitute for them.

## Next unit

1. Confirm the main rerun is green; keep the merge freeze until it is.
2. Owners rebase the 21 stale open PRs on `5ec601e` and re-push; the desk
   merges lowest-open first only when a head is CLEAN and green.
3. Maintainer merges or rejects #227 (B10 matrix + wave-seven–ten audit;
   CLEAN at `7c0356e2`).
4. Land the `hermes-config`/session-store slice, then resume the real-type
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
- 81 registered worktrees: 7 dirty, 39 clean-merged, 3 `target/` caches
  (6.8 GB) left in place. See `verification/cache-cleanup.md`.
