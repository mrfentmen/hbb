# H40 oracle wave three — pin, determinism, inventory (tasks 401–410)

Date: 2026-12-06. Lane: Hermes/Buffy. Machine: macOS 27.0.1, arm64.
Pin: `a6d60ed` (Hermes Agent v0.23.6). This is the newest pin and the
current pin; `upstream/PINNED` and all four fixture `PROVENANCE.md` files
still name it. The wave was **executed**, not transcribed.

Interpreter: `/Users/test/.hermes/cache/scratch/hbb-oracle-venv/bin/python`
(Python 3.14.8, pytest 9.2.0), passed explicitly as `HBB_ORACLE_PYTHON`.

## 401 — oracle pass/fail on the newest pin: PASS

Two consecutive full runs on the same tree:

| Run | Command | Raw tail | Exit |
|---|---|---|---:|
| 1 | `HBB_ORACLE_PYTHON=<venv>/bin/python cargo run -q -p xtask -- oracle all` | `525 passed, 6 skipped, 6 warnings in 91.50s` | 0 |
| 2 | same | `525 passed, 6 skipped, 6 warnings in 89.01s` | 0 |

No failures. The 13-file M1 selection is the committed `M1_TESTS` array in
`crates/xtask/src/oracle.rs`; there is no newer pin to select.

## 402 — week-one module fixtures / gaps: PASS (no new modules)

The pin did not move, so no new week-one module exists to fixture. The
week-one runtime surface is the fixed 13-file M1 set; every file is
covered by upstream pytest, and the repo already carries redacted
`prompt`, `provider`, and `tool` captures for the parts Rust consumes.
Modules outside the 13-file set remain outside this oracle and are named
in `h35-oracle-compat.md` §359. No new module is left without a test or a
named gap.

## 403 — per-module pass counts: PASS

Run per file from `.upstream-pin/a6d60ed` with
`PYTHONDONTWRITEBYTECODE=1 <venv>/bin/python -m pytest -p no:cacheprovider -q`.
All 13 exited 0.

| Area | File | Result |
|---|---|---:|
| config | `hermes_cli/test_config_env_refs.py` | 2 passed |
| config | `hermes_cli/test_config.py` | 169 passed, 4 skipped |
| state/session | `session_rules/test_session_ids.py` | 3 passed |
| state/session | `test_hermes_state_standin.py` | 38 passed, 1 skipped |
| provider | `providers/test_provider_registry.py` | 4 passed |
| provider | `agent/test_vertex_adapter.py` | 8 passed |
| prompt | `agent/test_prompt_builder.py` | 65 passed, 1 skipped |
| prompt | `agent/test_system_prompt.py` | 77 passed |
| tools | `tools/test_todo_tool.py` | 27 passed |
| tools | `tools/test_terminal_tool.py` | 12 passed |
| tools | `tools/test_read_file_schema_gating.py` | 6 passed |
| CLI | `hermes_cli/test_doctor.py` | 92 passed |
| CLI | `hermes_cli/test_active_sessions.py` | 22 passed |
| **Total** | 13 files | **525 passed, 6 skipped** |

## 404 — rerun determinism: PASS after a capture-cwd fix

The first determinism probe exposed a real defect: the prompt `context`
slot snapshotted the host worktree (`Root`, `Branch`, `Status`, recent
commits). Two captures differed only because the first write changed
`git status`. Fixed in `crates/xtask/src/oracle.rs`: `cmd_capture` now
runs the pinned Python from `std::env::temp_dir()` instead of the pin
directory, so the oracle no longer reads the host repository.

Two post-fix captures, with temp paths normalized:

| Slot | Equal | SHA-256 prefix |
|---|---:|---|
| `stable` | yes | `6a16b28152f45161` |
| `volatile` | yes | `d5c8baf856569446` |
| `context` | yes (both empty) | `e3b0c44298fc1c14` |
| `tool.json` | yes | `afadd8e83dc6ee6e` |
| `provider.json` | yes | `ac2bcee9a3b15a02` |

The two full `oracle all` runs in §401 also produced the same 525/6
result. Determinism is assertion-level and capture-level on a stable
tree; the raw temp paths still differ and are redacted, as designed.

## 405 — Python version and environment: PASS

- Interpreter: `Python 3.14.8`
- pytest: `9.2.0`
- Venv: `/Users/test/.hermes/cache/scratch/hbb-oracle-venv` (not committed)
- Override: `HBB_ORACLE_PYTHON` set on every command
- `HERMES_HOME` is not preset; the capture code creates a fresh temp home
- Preflight accepts only 3.14.x; `python` on the host currently resolves
  to 3.15.2, which is why the explicit override is required

## 406 — oracle wave-three table

| Surface | Pin | Fixtures / tests | Executed result |
|---|---|---|---|
| Oracle pytest | `a6d60ed` | 13 files | 525 passed, 6 skipped, exit 0 |
| Prompt capture | `a6d60ed` | `prompt.json` | deterministic after cwd fix |
| Provider capture | `a6d60ed` | `provider.json` | deterministic |
| Tool capture | `a6d60ed` | `tool.json`, 4 calls | deterministic |
| Repo fixture inventory | `a6d60ed` | 26 JSON / 111 cases | parse 26/26, exit 0 |
| Clean clone + copied pin | `a6d60ed` | 13 files | 525 passed, 6 skipped, exit 0 |

## 407 — no new fixture contains a secret: PASS

```bash
cargo run -q -p xtask -- scan-secrets     # secret scan: clean, exit 0
cargo run -q -p xtask -- oracle-scan      # scan clean: no secrets in verification/fixtures, exit 0
python3 verification/probes/redaction-audit.py  # 28 files scanned, exit 0
```

The only soft hits are the three pre-existing synthetic paths:
`fixtures/gateway/session.json:20,34` (`/tmp/hbb-fixture`) and
`fixtures/acp/ide-client-session.json:38` (`/home/dev`). No credential
class is present.

## 408 — no-mock audit: PASS

```bash
cargo run -q -p xtask -- scan-no-mock     # no-mock scan: clean, exit 0
```

No new `todo!`, `unimplemented!`, or explicit not-implemented panic was
added by this wave.

## 409 — published evidence with exact commands: PASS

```bash
HBB_ORACLE_PYTHON=~/.hermes/cache/scratch/hbb-oracle-venv/bin/python \
  cargo run -q -p xtask -- oracle all          # twice: 525/6, exit 0
HBB_ORACLE_PYTHON=~/.hermes/cache/scratch/hbb-oracle-venv/bin/python \
  cargo run -q -p xtask -- oracle capture      # twice: all slots equal
cargo run -q -p xtask -- scan-secrets          # clean, exit 0
cargo run -q -p xtask -- scan-no-mock          # clean, exit 0
cargo run -q -p xtask -- oracle-scan           # clean, exit 0
python3 verification/parse_all_fixtures.py      # 26/26, exit 0
python3 verification/probes/redaction-audit.py  # 28 files, exit 0
```

H39 task 394's clean-clone run used `git clone . /tmp/hbb-h40-clean`
(HEAD `1f69000`, status clean), copied `.upstream-pin/a6d60ed` (329M)
into the clone, and ran `oracle tests`: 525 passed, 6 skipped, exit 0.
A bare clone without the pin still exits 2 with the typed missing-pin
error; that limitation is unchanged.

## 410 — limits and residual risks

1. **No pin delta.** This wave runs `a6d60ed`, the newest/current pin; it
   does not prove a cross-pin upgrade. A future re-pin needs a fresh
   §401–§403 run.
2. **Clean clone needs a 329M pin copy.** The pin is gitignored; a bare
   clone is still blocked. Only the bootstrapped clone was green.
3. **13-file aggregate only.** The 525/6 total is the committed M1 set;
   modules outside it are not claimed.
4. **Capture-cwd fix is manually witnessed, not unit-tested.** Two
   post-fix captures are byte-identical after temp normalization; no test
   asserts the neutral cwd.
5. **No live provider turn.** Streaming deltas, 429/timeout/cancel, and
   credential-bearing traffic remain H3 blockers.
6. **Raw captures contain temp paths.** They are redacted into
   `verification/fixtures/`; the raw files were not committed from this
   run.
