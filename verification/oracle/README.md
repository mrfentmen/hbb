# Oracle harness

Rust runner plus fixture capture for the pinned Hermes Agent tree. The harness
lives in `crates/xtask/src/oracle.rs`; it writes only `verification/**`. The
capture step executes the pinned upstream Python modules because those modules
are the oracle. No Python file is tracked.

## One-command reproduce

From repo root, with the scratch venv (see `references/oracle-env.md` in the
`hbb-verification` skill for the venv recipe):

```bash
HBB_ORACLE_PYTHON=~/.hermes/cache/scratch/hbb-oracle-venv/bin/python \
  cargo run -q -p xtask -- oracle all
cargo run -q -p xtask -- redact
cargo run -q -p xtask -- oracle-scan
```

## Commands

| Command | Role |
|---|---|
| `xtask oracle tests` | 13 M1 upstream test files via pytest. Logs raw output to `results/`. |
| `xtask oracle capture` | Prompt, provider, and tool captures via inline upstream Python. |
| `xtask oracle all` | Both. |
| `xtask redact` | Raw `results/*.json` → redacted `verification/fixtures/*.json`. |
| `xtask oracle-scan` | Fail-on-leak scan over `verification/fixtures/`. |

`verification/oracle/m1-results.md` is the per-file pass/fail table;
`results/` holds raw captures and the pytest log.

Rules: never write into `.upstream-pin/` (read-only symlink); `HERMES_HOME` is a
per-run temp inside the capture code, never preset for pytest (conftest manages
homes); the dummy key lives in env only, never in a file; no network calls
anywhere in this harness.

Run `cargo run -q -p xtask -- oracle-scan` before every commit that touches
`verification/fixtures/`; `HBB_FROZEN_CLOCK=<iso>` pins log timestamps so
reruns are byte-identical.
