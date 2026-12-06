# B30 static review — tools upkeep (tasks 261–270)

Date: 2026-12-06. Lane: Buffy. Base: `main` `3b044eb` (after the 38-PR merge
train). No project tooling was executed (RULES §0.1); every executable check is
recorded as deferred. Commands are named exactly so CI or the integrator can
run them.

Sources: `crates/xtask/src/main.rs`, `crates/xtask/src/inventory.rs`,
`crates/xtask/src/ledger.rs`, `tools/README.md`, `tools/inventory.json`,
`tools/port_status.json`, `CONVERSION-LEDGER.md`, `README.md`,
`.github/workflows/ci.yml`.

| Task | Check | Verdict | Evidence |
|---:|---|---|---|
| 261 | `tools/inventory.json` regenerates from the pinned tree | BLOCKED (needs execution) | `.upstream-pin/a6d60ed` exists; `xtask inventory <upstream> [--out tools/inventory.json]` is the generator (`inventory.rs:296`, `fs::write` at `inventory.rs:461`). Command deferred — agent execution disabled. |
| 262 | `tools/port_status.json` matches the ledger | **DRIFT** | `port_status.json` (205 rows) carries 68 `done` + **137** `partial`; `CONVERSION-LEDGER.md` reports 68 `done` + **105** `partial`. The ledger was generated 2026-12-05T09:57:05, before the last `port_status` edits. Fix is the documented regeneration pair, not a hand edit. |
| 263 | Ledger counts match README claims | PASS | README: "68 of 18,093 rows done (0.38% strict; 1.07% of production modules)". Ledger: 68/18093 = 0.38%, 68/6383 = 1.07%. `inventory.json` totals 18093 modules / 4158815 lines / 6383 production / 1791438 production lines match the ledger header. |
| 264 | Docs gate coverage (counts + links) | PASS | `tools/check_docs.py` no longer exists; `xtask docs` is the gate. It checks every tracked `*.md` relative link and counts task boxes against the six active lanes (2000 / 2500 × 5) plus `TODO.md` = 80. `repo gates` runs it in CI. |
| 265 | `scan_secrets` covers `.env` and keys | PASS | Rejects tracked `.env` (allowing only `*.example/sample/template`) and greps for private-key headers, `AKIA…`, `ghp_/gho_…`, `xox[baprs]-…`, `sk-…`; three known-safe files are excluded by path with the `secret-scan: allow` filter. |
| 266 | `scan_no_mock` covers `todo!`/`unimplemented!` | PASS | Patterns `todo!\(|unimplemented!\(` and `panic!("not implemented|unimplemented|todo` over `:(glob)crates/**/*.rs`; any hit fails the gate. |
| 267 | Rust-replacement status per Python/shell tool | PASS | `tools/README.md` names the removed scripts (`inventory.py`, `conversion_ledger.py`, `run_oracle.py`, `redact.py`, `scan_fixtures.sh`, capture scripts, MCP fixtures) and the `xtask` command that replaced each. |
| 268 | No tool writes outside its documented output path | PASS | `inventory` writes only its `--out` target (default `tools/inventory.json`); `ledger` writes only `--output` (default `CONVERSION-LEDGER.md`); `docs`, `scan-secrets`, `scan-no-mock` write nothing. `redact`/`oracle` write only under `verification/fixtures/`. |
| 269 | Tool READMEs match behavior | PASS | `tools/README.md` command list (`docs`, `scan-secrets`, `scan-no-mock`, `inventory`, `ledger`, `oracle`, `redact`, `oracle-scan`) matches the `main.rs` dispatch table one-for-one. |
| 270 | Static review matrix | PASS (this file) | Rows above. |

## Gap opened by this review

**G3 — ledger/inventory drift.** `tools/port_status.json` has 137 partial rows
while the committed ledger credits 105; 32 rows were edited after the last
inventory run. The ledger is generated-only, so the fix is:

```bash
cargo run -q -p xtask -- inventory .upstream-pin/a6d60ed --out tools/inventory.json
cargo run -q -p xtask -- ledger
```

Deferred — agent execution disabled. Until it runs, ledger percentages can
understate partial coverage; `done` counts (68) are unaffected because no row
moved to `done` without a regeneration.

## Scope note

261 stays **open** (needs the executable regeneration) and 262 stays **open**
(the drift above). A tick would claim a gate that was not run or a state that
is not true.
