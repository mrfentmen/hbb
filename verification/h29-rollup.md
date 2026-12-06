# H29 third verification rollup — H25-H28, fixtures, matrices (tasks 291-300)

Date: 2026-12-06. Lane: Hermes. Machine: Darwin arm64 (macOS 27.0.1).
Pin: `a6d60eda2aa6d0bf59189a79647ca8e35600a141`. This file indexes
committed/open evidence; it does not re-run the gateway, cron, ACP, or oracle
runtimes. Scans and fixture parsing are real runs, recorded below.

## Task 291 — H25-H28 evidence rollup

| Package | Evidence | Verdict | Basis |
|---|---|---|---|
| H25 gateway probes (251-260) | `h25-gateway-probe2.md`, `h25_probe_edges.rs` | PASS with 7 blocks | error codes, reconnect order, capabilities, latency, coverage, scans |
| H26 cron probes (261-270) | `h26-cron-probe2.md`, `h26_probe_edges.rs` | PASS (fixtures/helpers) | retry ladder, history, overlap, latency, scans |
| H27 ACP probes (271-280) | `h27-acp-probe2.md`, `h27_probe_edges.rs` | PASS (state machine) | cancel/close, tool shapes, 9-case permissions |
| H28 ledger automation (281-290) | `h28-ledger-automation.md`, `ledger_audit.py` | PASS with 32 blocks | refresh command, 18,093 rows, hash snapshot |

## Task 292 — reconciliation with H0-H24

- H14/H19/H34's "no runtime" rows are now partially superseded: gateway,
  cron, and ACP cores are on main; H25-H27 probe those real cores. H25-H27 do
  not claim live dispatch, live client, or model execution.
- H18's ledger audit (68/105/17,920, 10-row sample) is superseded by H28's
  programmatic 18,093-row audit and hash snapshot. H28 also finds 32 stale
  `port_status` keys H18 did not enumerate.
- H22's ACP probe table remains uncounted because its checkboxes are still
  open; H27 supersedes its cancel/close/permission rows with executed
  state-machine tests and new fixtures.
- H30-H34 rows (301-350) are unchanged except their shared "runtime blocked"
  caveats; no re-certification is claimed here.
- H0-H13 rollups remain historical; no H29 result retracts a prior PASS, but
  every "blocked because no crate" statement is read as superseded by the
  merged core.

## Task 293 — deferred executable checks and owners

| Check | Owner | Unblock |
|---|---|---|
| Cron job actually fires / jitter | Hermes + CI/Buffy | dispatch runtime and an enabled short job |
| Cron retry application / quota hold | Hermes | retry parking and repeat budget |
| Cron offset/limit history API | Hermes | history endpoint |
| Live ACP client over stdio | Hermes H7/H43 | real client process |
| Gateway live latency/reconnect benchmark | Hermes H5/H8 | release-build server and targets |
| Gateway 4064/5035 backend paths | Hermes H5 | profile/config and retiring modes |
| Permission command redaction | Hermes H7 | implementation, not verification |
| Oracle clean-clone reproduction | Buffy/CI | committed pin policy and oracle venv in CI |
| Real provider one-shot turn | Hermes H3 | credentials and one-shot CLI |
| 105 partial + 68 retarget-era ledger rows | Buffy/xtask | re-certification at `a6d60ed` |
| 32 stale `port_status` keys | Buffy/xtask | reconcile or retire after refresh |

## Task 294 — oracle from a clean clone: BLOCKED

The oracle is not reproducible from a clean clone as committed: the pinned
tree `.upstream-pin/a6d60ed` is gitignored, and the 3.14.x venv is outside the
repo. `verification/oracle/README.md` gives the procedure, but a clean clone
has neither input. This is recorded BLOCKED, not passed. H30 adds the version
pin and missing-tree checks; CI would need a pin-fetch step and venv to close
this. No clean-clone run was executed.

## Task 295 — fixture inventory audit

`python3 verification/parse_all_fixtures.py` (real run): **26 JSON files,
all parse OK, exit 0**.

| Surface | JSON fixtures | Notes |
|---|---:|---|
| `verification/fixtures/` root | 3 | prompt, provider, tool |
| `fixtures/acp/` | 5 | 2 original + 3 H27 |
| `fixtures/cron/` | 7 | schedule/fire/overlap/retry/history |
| `fixtures/gateway/` | 9 | handshake/session/prompt/error/replay |
| `fixtures/ledger/` | 1 | H28 hash snapshot |
| `fixtures/oracle/` | 1 | H30 preflight cases |
| **Total** | **26** | parse gate covers every file |

`verification/fixtures/acp/PROVENANCE.md` now carries the H27 rows. The
ledger and oracle snapshots carry inline provenance.

## Task 296 — no-mock audit for verification paths

`python3 verification/probes/probe_no_mock_audit.py`: **20 probe scripts**,
`clean mock framework`, `clean placeholder marker`, exit 0.
`cargo run --locked -q -p xtask -- scan-no-mock`: clean. This covers the new
`ledger_audit.py` and all committed probe scripts; it does not prove absence
of hidden behavior, only absence of named mock frameworks/placeholders.

## Task 297 — secret scan for all fixtures

`python3 verification/probes/redaction-audit.py`: **28 files scanned**, all
hard classes (`api_key`, `bearer`, `jwt`, `cookie`, `query_cred`, `password`,
`private_key`) clean, exit 0. Soft hits remain the known synthetic
`/tmp/hbb-fixture` (gateway session) and `/home/dev` (ACP cwd).
`cargo run --locked -q -p xtask -- scan-secrets`: clean.

## Task 298 — changelog

Added a `[Unreleased]` entry for the H29 fixture/oracle/failure-mode
verification wave below.

## Task 299 — static review matrix, tasks 1-350

Range-level review; `agents/hermes.md` checkboxes are the per-task authority.
"Checked" is the count after this package. A zero-checked range is OPEN, not a
pass.

| Range | Checked | Evidence / verdict |
|---|---:|---|
| 1-10 | 10/10 | H0 oracle PASS (h14-rollup) |
| 11-20 | 10/10 | H1 fixtures/redaction PASS |
| 21-30 | 10/10 | H2 oracle comparison PASS |
| 31-40 | 3/10 | H3 live evidence BLOCKED (no credentials/runtime) |
| 41-50 | 10/10 | H4 gateway contract PASS |
| 51-60 | 10/10 | H5 gateway server PASS (live perf open) |
| 61-70 | 10/10 | H6 cron contract PASS (live fire blocked) |
| 71-80 | 9/10 | H7 ACP PASS; 80 live client blocked |
| 81-90 | 6/10 | H8 static audits PASS; perf blocked |
| 91-100 | 10/10 | H9 release evidence PASS |
| 101-110 | 0/10 | H10 gateway hardening OPEN |
| 111-120 | 0/10 | H11 cron hardening OPEN |
| 121-130 | 0/10 | H12 ACP hardening OPEN (tests exist, boxes open) |
| 131-140 | 0/10 | H13 cross-surface OPEN |
| 141-150 | 10/10 | H14 rollup PASS |
| 151-160 | 9/10 | H15 gateway probes PASS; 154 not run |
| 161-170 | 0/10 | H16 cron runtime OPEN |
| 171-180 | 0/10 | H17 ACP runtime OPEN |
| 181-190 | 10/10 | H18 ledger audit PASS |
| 191-200 | 0/10 | H19 rollup OPEN |
| 201-210 | 0/10 | H20 gateway probe wave OPEN |
| 211-220 | 0/10 | H21 cron probe wave OPEN |
| 221-230 | 0/10 | H22 ACP probes OPEN |
| 231-240 | 0/10 | H23 fixture lifecycle OPEN |
| 241-250 | 0/10 | H24 third rollup OPEN |
| 251-260 | 10/10 | H25 gateway probes PASS |
| 261-270 | 10/10 | H26 cron probes PASS |
| 271-280 | 10/10 | H27 ACP probes PASS |
| 281-290 | 10/10 | H28 ledger automation PASS |
| 291-300 | 10/10 | H29 this file PASS |
| 301-310 | 10/10 | H30 redaction wave two PASS |
| 311-320 | 10/10 | H31 compatibility wave two PASS |
| 321-330 | 10/10 | H30 oracle harness PASS (clean clone blocked) |
| 331-340 | 2/10 | H30 gateway/cron failure modes PASS; 333-340 OPEN |
| 341-350 | 0/10 | H34 rollup OPEN |

## Task 300 — package acceptance matrix

| Package | Acceptance | Evidence |
|---|---|---|
| H9/H14/H19/H34 rollups | PASS (index) | committed/open rollups; open PR status named |
| H25 gateway probe | PASS with blocks | 10/10 tasks, 7 blocked paths |
| H26 cron probe | PASS with blocks | 10/10 tasks, runtime blocked |
| H27 ACP probe | PASS with blocks | 10/10 tasks, 7 blocked paths |
| H28 ledger | PASS with 32 stale blocks | 10/10 tasks, hash snapshot |
| H29 verification | PASS | this file, 26 fixtures, scans clean |
| H30 oracle harness | PASS with clean-clone block | 10/10 tasks, 2 tests |
| H30 failure modes | 2/10 tasks | gateway + cron recorded; matrix remainder open |

## Exact commands

```bash
python3 verification/parse_all_fixtures.py
python3 verification/probes/probe_no_mock_audit.py
python3 verification/probes/redaction-audit.py
python3 verification/probes/ledger_audit.py
cargo run --locked -q -p xtask -- scan-no-mock
cargo run --locked -q -p xtask -- scan-secrets
cargo run --locked -q -p xtask -- docs
```

## Limits

- Range-level matrix is not a substitute for per-task review; 0/10 ranges are
  OPEN and are not counted as coverage.
- The clean-clone oracle is blocked, not passed.
- Scan coverage is static text scanning, not behavioral proof.
