# Repo tooling

All repository tooling is Rust in `crates/xtask`:

```bash
cargo run -q -p xtask -- docs
cargo run -q -p xtask -- scan-secrets
cargo run -q -p xtask -- scan-no-mock
cargo run -q -p xtask -- inventory .upstream-pin/a6d60ed --out tools/inventory.json
cargo run -q -p xtask -- ledger
```

One-command ledger refresh (inventory from the pinned tree, then the ledger):

```bash
cargo run -q -p xtask -- ledger --refresh
```

The refresh refuses a missing `.upstream-pin/a6d60ed`. After it changes either
generated file, re-run `python3 verification/probes/ledger_audit.py` and update
`verification/fixtures/ledger/summary.json` hashes if the change is intended.

Production tooling is Rust: no Python or shell script is linked into `hbb`.
Legacy verification helpers (`verification/parse_all_fixtures.py`,
`verification/run_gates.sh`) remain test-only. The former `inventory.py`,
`conversion_ledger.py`, `run_oracle.py`, `redact.py`, `scan_fixtures.sh`,
capture scripts, and MCP fixtures were replaced by `xtask` commands and the
Rust `mcp_fixture` test binary.

## Oracle boundary

The upstream Hermes Agent tree is Python; it is the reference under test, not
hbb code. `xtask oracle all` executes that pinned tree through
`HBB_ORACLE_PYTHON` (default `python3`) with inline capture code, then writes
the same raw fixtures as before. The runner, redaction, leak scan, inventory,
and ledger are native Rust.

```bash
HBB_ORACLE_PYTHON=~/.hermes/cache/scratch/hbb-oracle-venv/bin/python \
  cargo run -q -p xtask -- oracle all
cargo run -q -p xtask -- redact
cargo run -q -p xtask -- oracle-scan
```

Delete the upstream pin and the product still builds and runs. No oracle code
is linked into `hbb`, imported by a crate, or required by CI.
