# Oracle harness

Repeatable Python-oracle runner + fixture captures for the pinned Hermes
Agent tree. Lane: Hermes. Writes only `verification/**`.

## One-command reproduce

From repo root, with the scratch venv (see `references/oracle-env.md` in the
`hbb-verification` skill for the venv recipe):

```bash
PYTHONDONTWRITEBYTECODE=1 ~/.hermes/cache/scratch/hbb-oracle-venv/bin/python \
  verification/oracle/run_oracle.py all
PYTHONDONTWRITEBYTECODE=1 ~/.hermes/cache/scratch/hbb-oracle-venv/bin/python \
  verification/oracle/redact.py
bash verification/oracle/scan_fixtures.sh
```

## Files

| File | Role |
|---|---|
| `run_oracle.py` | `tests` = 13 M1 upstream test files via pytest; `capture` = 3 capture scripts; `all` = both. Logs raw output to `results/`. |
| `capture_prompt.py` | H0.3 system-prompt fixture → `results/prompt.json` |
| `capture_provider.py` | H0.4 provider wire fixture (mock-intercepted, no HTTP) → `results/provider.json` |
| `capture_tool.py` | H0.5 tool fixture (sandbox dispatch) → `results/tool.json` |
| `redact.py` | H1.7 raw → redacted `verification/fixtures/*.json` |
| `scan_fixtures.sh` | H1.8 fail-on-leak scan over `verification/fixtures/` |
| `m1-results.md` | H0.2 per-file pass/fail table |
| `results/` | raw captures + pytest log (temp paths inside) |

Rules: never write into `.upstream-pin/` (read-only symlink);
`HERMES_HOME` is per-run temp inside capture scripts, never preset for
pytest (conftest manages homes); dummy key lives in env only, never in a
file; no network calls anywhere in this harness.
Run `bash verification/oracle/scan_fixtures.sh` before every commit that
touches `verification/fixtures/`; `HBB_FROZEN_CLOCK=<iso>` pins log
timestamps so reruns are byte-identical.
