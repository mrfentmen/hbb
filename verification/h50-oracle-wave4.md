# H50 oracle wave four — coverage, skips, regeneration, negative scan (501–510)

Date: 2026-12-06. Lane: Hermes/Buffy. Branch:
`agent/buffy/h49-h53-483-532`. Pin: `a6d60ed` (Hermes Agent v0.23.6).
Interpreter: `/Users/test/.hermes/cache/scratch/hbb-oracle-venv/bin/python`
(Python 3.14.8, pytest 9.2.0), passed as `HBB_ORACLE_PYTHON`.

This wave was executed, not transcribed. The committed 13-file
`M1_TESTS` array in `crates/xtask/src/oracle.rs` is the selection.

## 501 — oracle coverage for every week-one module: PASS

Command (from `.upstream-pin/a6d60ed`, the same 13 files the xtask runner
uses):

```bash
PYTHONDONTWRITEBYTECODE=1 <venv>/bin/python -m pytest -p no:cacheprovider \
  -q -rs tests/hermes_cli/test_config_env_refs.py tests/hermes_cli/test_config.py \
  tests/session_rules/test_session_ids.py tests/test_hermes_state_standin.py \
  tests/providers/test_provider_registry.py tests/agent/test_vertex_adapter.py \
  tests/agent/test_prompt_builder.py tests/agent/test_system_prompt.py \
  tests/tools/test_todo_tool.py tests/tools/test_terminal_tool.py \
  tests/tools/test_read_file_schema_gating.py tests/hermes_cli/test_doctor.py \
  tests/hermes_cli/test_active_sessions.py
# 525 passed, 6 skipped, 6 warnings in 94.40s
# exit 0
```

Per-module counts are stable from H40 §403 on the same pin; the current
aggregate reconciles to the same **13/13 files, 525 passed, 6 skipped**.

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

No week-one module is outside the selection. Modules outside the 13-file
set remain outside this oracle (H35 §359).

## 502 — skipped-module reasons, owner sign-off: PASS

The `-rs` run reports all six skips with host or environment stamps:

| Count | File:line | Reason | Classification |
|---:|---|---|---|
| 4 | `tests/hermes_cli/test_config.py:1437` | `platforms(windows); host is darwin` | host-conditioned, not a coverage gap |
| 1 | `tests/test_hermes_state_standin.py:390` | no install stamp or release tag names the running release | environment-conditioned, not a product gap |
| 1 | `tests/agent/test_prompt_builder.py:519` | `platforms(not macos); host is darwin` | host-conditioned, not a coverage gap |

Owner sign-off: **Hermes/Buffy**, 2026-12-06. None of the six is an
unimplemented module or a silently skipped behavior. The appropriate
next step is to run the Windows-only four on a Windows runner if
cross-platform config coverage is required; that is not a blocker for
this macOS/oracle claim.

## 503 — byte-identical fixture regeneration: FAIL (finding)

Two consecutive `oracle capture` + `redact` runs produced **identical
redacted fixtures** on this tree:

| Fixture | Two-run `cmp` | SHA-256 prefix |
|---|---|---:|
| `prompt.json` | equal | `c16de70f8cd5435d` |
| `provider.json` | equal | `ac2bcee9a3b15a02` |
| `tool.json` | equal | `193cac5f7eaebe7f` |

But the regenerated `prompt.json` is **not byte-identical to the
committed fixture**. The diff is six lines (three additions, three
deletions): the committed copy says
`Conversation started: Saturday, December 05, 2026`, while the current
capture says `Sunday, December 06, 2026`; the current capture also adds
the host `Python toolchain: python3=3.9.6, python=3.14.9, pip→python3.14
(mismatch), uv=installed` line. Redaction normalizes temp/home paths, not
calendar date or host toolchain probes.

Verdict: **FAIL for "byte-identical to committed"; PASS for same-day
rerun stability.** The committed fixture was left untouched and the
generated raw captures were reverted. A future fix should freeze the
date and stub the host toolchain probe in `CAPTURE_PROMPT`, then
regenerate once and add a byte-equality test. Owner: Hermes oracle
harness (next hardening wave).

## 504 — negative scan trips on planted secrets: PASS

```bash
printf '%s\n' '{"api_key":"sk-abcdefghijklmnopqrstuvwxyz0123456789"}' \
  > verification/fixtures/h50-planted-secret.json
cargo run -q -p xtask -- oracle-scan
# verification/fixtures/h50-planted-secret.json:1: ...
# LEAK matching: sk-* key
# exit 1
rm verification/fixtures/h50-planted-secret.json
```

The file was removed in the same shell, before any staging. A clean
re-run then printed `scan clean: no secrets in .../verification/fixtures`
and exited 0. This is a real negative test, not a quoted past result.

## 505 — oracle-4 fixtures replay from committed files: PARTIAL

`python3 verification/parse_all_fixtures.py` checked **26 JSON files, all
parse OK**. Direct fixture consumers on the current tree:

- Gateway: 9/9 JSON fixtures are referenced by committed tests
  (`approval`, `clarify`, `error`, `h25_reconnect`, `handshake`, `prompt`,
  `session`, `stream`, `unknown_method`).
- Cron: 7/7 JSON fixtures are referenced (`catch-up`, `leap-day`,
  `missed-run`, `next-fire`, `overlap`, `retry-ladder`, `run-history`).
- ACP: 2 contract fixtures are replayed by `tests/fixtures.rs` and
  `tests/server_core.rs`; the three H27 edge fixtures are parsed too.
- Oracle captures: `prompt.json`, `provider.json`, and `tool.json` are
  produced by capture and normalized by `xtask redact`; the preflight
  fixture is exercised by the xtask unit test.

GAP: there is no consumer-level replay of the three oracle captures
against a Rust surface in this wave. They are parse/redact-round-trip
verified, not behaviorally replayed. Owner: H35/H50 harness follow-up.

## 506 — oracle-4 table

| Surface | Pin | Fixtures / tests | Executed result |
|---|---|---|---|
| Oracle pytest | `a6d60ed` | 13 files | 525 passed, 6 skipped, exit 0 |
| Skip accounting | `a6d60ed` | 6 skips | 4 Windows, 1 macOS, 1 no release stamp |
| Capture stability | `a6d60ed` | prompt/provider/tool | redacted runs equal; committed prompt differs (503) |
| Negative scan | `a6d60ed` | planted `sk-…` | exit 1; cleaned; clean scan exit 0 |
| Fixture inventory | `a6d60ed` | 26 JSON | parse 26/26, exit 0 |
| Gateway fixtures | `a6d60ed` | 9 JSON | 9/9 referenced |
| Cron fixtures | `a6d60ed` | 7 JSON | 7/7 referenced |

## 507 — no oracle-4 fixture contains a secret: PASS

```bash
cargo run -q -p xtask -- oracle-scan
# scan clean: no secrets in verification/fixtures
cargo run -q -p xtask -- scan-secrets
# secret scan: clean
```

The only path-like soft hits remain the pre-existing synthetic
`/tmp/hbb-fixture` and `/home/dev` values recorded by H40 §407. No
credential class is present.

## 508 — no-mock audit for oracle-4 fixtures: PASS

```bash
cargo run -q -p xtask -- scan-no-mock
# no-mock scan: clean
# exit 0
```

This wave adds Markdown evidence only; no `todo!`, `unimplemented!`, or
explicit not-implemented panic was added.

## 509 — publish the oracle-4 evidence with exact commands: PASS

```bash
HBB_ORACLE_PYTHON=<venv>/bin/python \
  cargo run -q -p xtask -- oracle tests          # 525/6, exit 0
HBB_ORACLE_PYTHON=<venv>/bin/python \
  cargo run -q -p xtask -- oracle capture        # twice, exit 0
cargo run -q -p xtask -- redact                  # twice, exit 0
cargo run -q -p xtask -- oracle-scan             # clean; planted key exit 1
cargo run -q -p xtask -- scan-no-mock            # clean, exit 0
cargo run -q -p xtask -- scan-secrets            # clean, exit 0
python3 verification/parse_all_fixtures.py       # 26/26, exit 0
```

Publish = this file plus the H49 rollup entry. The committed fixture
bytes were not changed; the raw captures produced during the check were
reverted.

## 510 — limits and residual risks

1. The pin did not move; this is not a cross-pin upgrade proof.
2. **503 is a real determinism finding.** The committed prompt fixture
   embeds the conversation date and host Python-toolchain probe, so an
   unchanged pin still regenerates different bytes on a different day or
   host. Same-day redacted runs are stable.
3. The clean-clone proof still needs the 329M pin copied; a bare clone
   exits 2 typed.
4. The 525/6 total is the 13-file M1 set only; modules outside it are not
   claimed.
5. No live provider turn, streaming delta, or credential-bearing traffic
   exists in this oracle; those remain H3 blockers.
6. Oracle captures have no consumer-level Rust replay (§505); they are
   parse/redact verified only.

## Provenance

- Executed on 2026-12-06: the exact pytest command in §501; three
  `oracle capture` runs and two `redact` runs; planted-secret negative
  scan; clean scans; fixture parse.
- Read: `crates/xtask/src/oracle.rs` (`M1_TESTS`, capture scripts,
  redaction rules, `scan`), `verification/h40-oracle-wave3.md`,
  `verification/fixtures/PROVENANCE.md`, `verification/oracle/README.md`.
- No crate code, fixture, or pin file modified. No live credentials used.
