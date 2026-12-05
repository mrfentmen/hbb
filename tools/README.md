# Repo tooling

All repository gates are Rust:

```bash
cargo run -q -p xtask -- docs
cargo run -q -p xtask -- scan-secrets
cargo run -q -p xtask -- scan-no-mock
```

There are no Python or shell gate scripts. The former `check_docs.py`,
`scan_secrets.sh`, and `scan_no_mock.sh` were replaced by `crates/xtask`.

## Python is oracle-only

Python remains only where it must run the pinned upstream Python tree:

- `verification/oracle/capture_*.py` imports upstream Python modules to record
  prompt, provider, and tool fixtures.
- `verification/oracle/run_oracle.py`, `redact.py`, and `scan_fixtures.sh`
  drive and sanitize that oracle run.
- `tools/inventory.py` and `tools/conversion_ledger.py` regenerate the parity
  inventory and ledger from an upstream checkout.

None of this is linked into `hbb`, imported by a crate, or required to build or
run the binary. The product and every CI gate are Rust. Rewriting the oracle
capture in Rust would either drop upstream coverage or require embedding
CPython; that trade is not taken.
