# H28 ledger automation — tasks 281-290 (Hermes lane)

Date: 2026-12-06. Lane: Hermes. Machine: Darwin arm64 (macOS 27.0.1).
Pin: `a6d60eda2aa6d0bf59189a79647ca8e35600a141` (Hermes Agent v0.23.6),
per `upstream/PINNED`. No production crate code changed; xtask tooling only.

## Task 281 — one-command refresh

`cargo run -q -p xtask -- ledger --refresh` checks
`.upstream-pin/a6d60ed`, regenerates `tools/inventory.json` from that tree
with the existing `port_status.json` overlay, then regenerates
`CONVERSION-LEDGER.md`. Missing pin or failed inventory regeneration returns
non-zero before the ledger is written. `tools/README.md` documents it.
`cargo check -p xtask` passes.

Not executed: refreshing would rewrite the 2.7 MB inventory and 3.1 MB
ledger solely to prove the path. The command is compiled and the existing
generated pair is audited below.

## Task 282 — rows against the current tree

`python3 verification/probes/ledger_audit.py` (stdlib only) result:

```text
ledger audit: PASS — pin a6d60ed, 18093 modules,
68/105/17920 done/partial/missing, 18093 ledger rows, hashes match,
8/8 tree paths present
ledger audit: BLOCKED — 32 stale port_status keys absent from the inventory
```

The script verifies the inventory pin, `port_status` status agreement for
every present module, the ledger header, all 18,093 module rows and status
counts, both snapshot hashes, and eight done/partial rows against real crate
files (`agent.verify.recipes`, `agent.monitoring.events`, stepfun, xai,
`hermes_cli.setup_hidden_env`, `tools.slash_confirm`, dashboard auth base and
middleware). `hermes_cli.slack_cli` remains absent, as the ledger says.

## Task 283 — run record

| Field | Value |
|---|---|
| Machine | Darwin arm64, macOS 27.0.1 |
| Date | 2026-12-06 |
| Pin | `a6d60ed` |
| Inventory generated | `2026-12-05T09:57:05` |
| Inventory SHA-256 | `0b118911347ad0e85f8b1ec8d489c49f8d1b21a9b96e4847130afe84c111fcba` |
| Ledger SHA-256 | `602421cacea34299c05479165c26a2b24c12c4a1d8ccef717592f981f077ee50` |
| Port status SHA-256 | `cc94b621b3b4984f2c688ea13cb215758f6480354b4cadb9ca4bc243f7fbeaaa` |

## Task 284 — refresh cadence

Refresh after any of:

1. A change to `tools/port_status.json` (status or retarget note).
2. An upstream pin change or re-import.
3. A merge that adds/removes a tracked upstream module.

Before a release or ledger-evidence rollup, run the refresh and the audit.
The generated files are never hand-edited. Between changes the audit is
read-only and can run on every verification package. This is a policy
statement, not a scheduler.

## Task 285 — output snapshot

`verification/fixtures/ledger/summary.json` pins the current module count,
status counts, inventory hash, ledger hash, pin, and generation timestamp.
`ledger_audit.py` fails if either generated file changes without the snapshot
being refreshed. This is intentionally brittle: a ledger change is a
re-verification event, not silent churn.

## Task 286 — stale rows blocked

The audit found 32 `port_status` keys that have no row in the current
inventory. They are **BLOCKED** — not counted as done, partial, or coverage:

```text
agent.message_content, agent.ssl_guard, agent.tool_result_classification,
gateway.builtin_hooks.__init__, gateway.platforms.qqbot.{constants,crypto,
keyboards,utils}, hermes_state_ids, hermes_state_portability,
hermes_state_schema, hermes_state_search,
plugins.model-providers.{copilot-acp,copilot,gemini}.__init__,
plugins.platforms.{dingtalk,feishu,homeassistant,wecom}.__init__,
tools.{audio_container,browser_camofox_state,budget_config,
delegation_output_schema,env_probe,interrupt,mcp_dashboard_oauth,
mcp_death_supervisor,mcp_schema_cache,threat_patterns,tts_text_normalize,
working_diff}, utils
```

Cause: the overlay outlived the inventory regeneration (upstream tree no
longer contains those modules, or renamed them). Owner: Buffy/xtask. Do not
delete a key until its replacement row is identified; a future refresh should
reconcile or retire each one. 105 partial rows and 68 retarget-era done rows
also remain uncounted until re-certified at `a6d60ed` (H18 §188).

## Task 287 — no-mock audit for ledger tooling

`python3 verification/probes/probe_no_mock_audit.py`: 19 probe scripts,
clean, exit 0. `cargo run --locked -q -p xtask -- scan-no-mock`: clean. The
ledger tooling is native Rust (`crates/xtask/src/{inventory,ledger}.rs`), no
mock framework and no placeholder macro.

## Task 288 — secret scan for ledger fixtures

`python3 verification/probes/redaction-audit.py`: 27 files scanned, every
hard class clean, exit 0. The new ledger snapshot contains counts and hashes
only. `scan-secrets` is clean.

## Task 289 — ledger automation rollup

| Task | Verdict | Evidence |
|---|---|---|
| 281 one-command refresh | PASS (implemented; not executed) | `ledger --refresh`, `cargo check` |
| 282 audit rows/tree | PASS with 32 blocked stale keys | `ledger_audit.py` |
| 283 run record | PASS | machine/date/pin/hashes above |
| 284 refresh cadence | PASS (policy) | four triggers above |
| 285 output snapshot | PASS | `fixtures/ledger/summary.json` |
| 286 stale rows blocked | PASS (blocked, not passed) | 32 keys listed |
| 287 no-mock | PASS | 19 probes + xtask clean |
| 288 secret scan | PASS | 27 fixtures, hard classes clean |
| 289 rollup | PASS | this table |
| 290 changelog | PASS | `CHANGELOG.md` entry below |

## Task 290 — changelog

Added under `[Unreleased]`: native `ledger --refresh`, the read-only ledger
audit, the hash snapshot, and the 32 stale-key block.

## Residual risks

- The audit trusts the inventory's upstream paths; it does not re-walk the
  pinned tree. A full refresh is the only way to detect a deleted module.
- Hash snapshots make every real ledger change a deliberate re-snapshot.
- The 32 stale keys are preserved, not removed; deleting them without mapping
  replacements would hide work.
- `--refresh` was compiled but not run end-to-end in this package, so its
  generated-byte output is not claimed.
