# H30 oracle hardening + failure modes — tasks 321-332 (Hermes lane)

Date: 2026-12-06. Machine: Darwin arm64 (macOS 27.0.1), rustc 1.99.1.
Pin: `a6d60eda2aa6d0bf59189a79647ca8e35600a141`. Tasks 321-330 are H32;
331-332 are the first two H33 rows. No product code changed; xtask tests and
fixtures only.

## Task 321 — oracle python pin

`crates/xtask/src/oracle.rs` now pins the oracle to **exactly Python 3.14.x**
(major/minor); patch releases are accepted, 3.13 and 4.0 are rejected.
`cargo test -p xtask` passes `oracle_python_pin_is_exact_major_minor`.

## Task 322 — missing pin tree

`find_pin_tree(base, want)` returns a typed `pin tree missing: ...` error for
an absent base, and `pin tree for ... not found under ...` for a base without
the commit. `missing_pin_tree_and_wrong_pin_are_typed_errors` creates both
cases in a temp dir and passes.

## Task 323 — wrong python version

The same preflight test covers `3.13.9`, `3.15.0`, `4.0.0`, and `unknown` as
unsupported; `preflight` now reports `need python 3.14.x, have <version>`.
This is an in-process check, not a run of a wrong interpreter.

## Task 324 — preflight output fixture

`verification/fixtures/oracle/preflight.json` records seven version cases
(3.14.0/3.14.8/3.14.99 supported; 3.13.9/3.15.0/4.0.0/unknown rejected). The
unit test reads the committed fixture and asserts every case.

## Task 325 — setup procedure

`verification/oracle/README.md` now states the 3.14.x pin, the
`HBB_ORACLE_PYTHON` override, the missing-pin error, and the pin-fetch/venv
requirements before the one-command reproduce.

## Task 326 — unrunnable setups blocked

A full `xtask oracle all` is **BLOCKED** here: the pinned tree is gitignored
and the 3.14.x scratch venv is outside the repo. No oracle or pytest run is
claimed. The harness checks above are static/unit evidence, not an oracle
reproduction. Owner: Buffy/CI (pin fetch + venv).

## Task 327 — no-mock audit for harness scripts

`probe_no_mock_audit.py`: 20 probe scripts, clean, exit 0. The oracle harness
is Rust and `scan-no-mock` is clean. No mock framework is linked into the
product; the oracle's own inline capture code is intentionally Python because
the pinned tree is the reference under test.

## Task 328 — secret scan for harness fixtures

`redaction-audit.py`: 28 files scanned, hard classes clean, exit 0. The new
preflight fixture contains version strings only. `scan-secrets` is clean.

## Task 329 — harness run record

| Field | Value |
|---|---|
| Machine | Darwin arm64, macOS 27.0.1 |
| Date | 2026-12-06 |
| Pin | `a6d60ed` |
| Python pin | 3.14.x |
| Test command | `cargo test -p xtask` |
| Result | 2 passed, 0 failed |

## Task 330 — harness rollup

| Task | Verdict |
|---|---|
| 321 python pin | PASS |
| 322 missing pin tree | PASS |
| 323 wrong version | PASS |
| 324 preflight fixture | PASS |
| 325 setup procedure | PASS |
| 326 unrunnable setups | BLOCKED (clean-clone oracle) |
| 327 no-mock | PASS |
| 328 secret scan | PASS |
| 329 run record | PASS |
| 330 rollup | PASS |

## Task 331 — gateway failure modes

| Mode | Wire result | Fixture/source |
|---|---|---|
| malformed JSON | `-32700` | `server_core`, `error.json` |
| invalid request / non-object | `-32600` | `server_core`, H25 |
| unknown method | `-32601` | `unknown_method.json` |
| missing required params | `4000` | H25 contract violation |
| unknown session | `4001` | `server_core`, H25 |
| wrong bearer | `-32001` | TCP auth tests |
| frame over 16 MiB | `-32600` before buffering | `transport_edges.rs` |
| disconnect with open session | teardown, no panic | `client_disconnect_with_open_session_ends_cleanly` |
| profile/config unavailable `4064` | fixture-only | `error.json`, BLOCKED |
| backend retiring `5035` | fixture-only | `error.json`, BLOCKED |

## Task 332 — cron failure modes

| Mode | Contract behavior | Fixture/source |
|---|---|---|
| model unreachable | three rungs 5/15/30m then natural schedule | `retry-ladder.json` |
| storage busy | 1m then 5m | `retry-ladder.json` |
| retry after schedule edit | re-anchor, no inherited retry | `retry-ladder.json` |
| same-job overlap | skip, log "already running" | `overlap.json` |
| queued work | claim only when worker starts | `overlap.json` |
| stale wedge | force-release, no repeat spend | `overlap.json` |
| missed slot | pending-slot restore / `missed xN` | `missed-run.json` |
| history overflow | newest 50 outputs, 1000 ledger rows | `run-history.json` |

Runtime application of every cron mode remains BLOCKED: `hermes-cron` has
pure scheduling math, not dispatch, claims, retries, or the SQLite ledger.

## Scans and commands

```bash
cargo fmt -p xtask -- --check
cargo test -p xtask
python3 verification/parse_all_fixtures.py
python3 verification/probes/probe_no_mock_audit.py
python3 verification/probes/redaction-audit.py
cargo run --locked -q -p xtask -- scan-no-mock
cargo run --locked -q -p xtask -- scan-secrets
```

## Limits

- No oracle run, no clean-clone reproduction, no cron dispatch.
- Gateway 4064/5035 remain fixture-only.
- Failure-mode tables cite committed tests/fixtures; they are not new runtime
  coverage.
- The Python pin is checked against a version string; it cannot stop someone
  invoking a different binary without `HBB_ORACLE_PYTHON`.
