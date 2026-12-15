# H35 oracle compatibility wave — tasks 351–360

Date: 2026-12-06. Lane: Hermes/Buffy. Branch:
`agent/buffy/h25-260-h26-261-262`. Machine: macOS 27.0.1, arm64.
Upstream pin: `a6d60ed` (Hermes Agent v0.23.6, unchanged).
Oracle interpreter: Python 3.14.8 in
`~/.hermes/cache/scratch/hbb-oracle-venv` (not committed).

This wave was **executed**, not transcribed. Every result below is from a
command run in this session on the tree that carries these evidence files.

## 351 — oracle pass/fail on the newest pinned module set

Verdict: **PASS**. The newest pin is also the current pin (`a6d60ed`);
`upstream/PINNED` and all four fixture `PROVENANCE.md` files still name it.

```bash
HBB_ORACLE_PYTHON=~/.hermes/cache/scratch/hbb-oracle-venv/bin/python \
  cargo run -q -p xtask -- oracle tests
```

Raw tail: `525 passed, 6 skipped, 6 warnings in 93.86s (0:01:33)`,
`ORACLE_EXIT=0`. The 13-file per-module breakdown is unchanged in
`verification/oracle/m1-results.md` (config, state/session, provider,
prompt, tools, CLI). No newer pin exists, so no newer module set exists to
run.

## 352 — fixture inventory diff vs the previous pin

The pin did **not** move, so there is no upstream fixture delta. The repo
inventory did change since H34's 20-file snapshot. Current walk:

| Surface | JSON files | Cases (this walk) | Delta vs H34 file set |
|---|---:|---:|---|
| `fixtures/acp/` | 5 | 16 | +3 files: `h27_cancel_close` (1), `h27_permission_matrix` (9), `h27_tool_notifications` (1) |
| `fixtures/cron/` | 7 | 51 | none |
| `fixtures/gateway/` | 9 | 33 | +1 file: `h25_reconnect` (1) |
| `fixtures/ledger/` | 1 | 1 | +1 file: `summary` |
| `fixtures/oracle/` | 1 | 7 | +1 file: preflight cases |
| `fixtures/` root | 3 | 3 | none |
| **Total** | **26** | **111** | **+6 files / +20 cases** |

`python3 verification/parse_all_fixtures.py` → `26 JSON files checked`,
`all parse OK`, exit 0.

Case counts use this file's walker (each `cases`/`steps`/`frames` array
counts its entries; a standalone fixture counts 1). H34's older `85` case
total used a different aggregation and is not subtracted here; the file
delta (+6) and the new files' 20 cases are exact.

## 353 — compatibility note for version-skewed clients

- **Gateway:** the frozen contract has no protocol-version field and the
  Rust dispatch reads none (contract §46; H36 §361). A client that sends a
  version field is accepted and ignored; there is no typed version reject
  because there is no version negotiation to reject. Clients must use the
  capability exchange (`gateway.capabilities` / `client.capabilities`).
- **Gateway replay:** the current tree caps the replay ring at 512 frames
  (`REPLAY_BUFFER_MAX`, `server_core.rs` asserts 512), matching contract
  §45. The earlier 1024-vs-512 divergence recorded in H31/H36 is closed in
  this tree.
- **ACP:** `initialize` echoes the client's `protocolVersion` without a
  range check, and advertises `sessionCapabilities.{fork,list,resume}`
  while those methods still answer `-32601`. A version-skewed ACP client
  must not treat advertised capabilities as implemented; this is H38 §381
  / §390's open finding, not a pass.
- **Cron:** scheduling math is pin-stable; no protocol version is exposed.

## 354 — redaction cover for the new fixture fields

```bash
python3 verification/probes/redaction-audit.py
```

`redaction audit: 28 files scanned, exit 0`. Every hard class (`api_key`,
`bearer`, `jwt`, `cookie`, `query_cred`, `password`, `private_key`,
`username`) is clean. Three soft hits remain, all pre-existing synthetic
paths: `fixtures/gateway/session.json:20,34` (`/tmp/hbb-fixture`) and
`fixtures/acp/ide-client-session.json:38` (`/home/dev`). New fields
covered by the same scan: H27 permission-matrix option ids, H25 reconnect
frames, ledger hashes, and oracle preflight version strings. No
re-redaction needed.

## 355 — oracle compatibility table

| Surface | Pin | Fixtures | Executed result | Version-skew posture |
|---|---|---|---|---|
| Oracle pytest | `a6d60ed` | 13 upstream test files | 525 passed, 6 skipped, exit 0 | Python major/minor pinned to 3.14 |
| Gateway | `a6d60ed` | 9 JSON / 33 cases | 17/17 `server_core` tests | capability exchange, no version field |
| Cron | `a6d60ed` | 7 JSON / 51 cases | 57/57 `hermes-cron` tests | schedule data only |
| ACP | `a6d60ed` | 5 JSON / 16 cases | 72/72 `hermes-acp` tests | echo-only version, advertised methods incomplete |
| Ledger | `a6d60ed` | 1 snapshot | 18,093 rows as recorded H28 | hash-pinned |
| Fixture parse | `a6d60ed` | 26 JSON / 111 cases | all parse, exit 0 | n/a |

## 356 — no oracle fixture contains a secret

```bash
cargo run -q -p xtask -- scan-secrets   # secret scan: clean, exit 0
cargo run -q -p xtask -- oracle-scan    # scan clean: no secrets in verification/fixtures, exit 0
python3 verification/probes/redaction-audit.py  # 28 files, exit 0
```

No oracle, ACP, cron, gateway, ledger, or root fixture carries a
credential-shaped value. The three soft path hits in §354 are synthetic
and not secrets.

## 357 — no-mock audit for the wave-two fixtures

```bash
cargo run -q -p xtask -- scan-no-mock   # no-mock scan: clean, exit 0
```

Scope is `crates/**/*.rs` (`todo!`, `unimplemented!`, and explicit
not-implemented panics). This wave adds one gateway test and evidence
documents; the scan is clean on the resulting tree.

## 358 — published compat evidence with exact commands

```bash
HBB_ORACLE_PYTHON=~/.hermes/cache/scratch/hbb-oracle-venv/bin/python \
  cargo run -q -p xtask -- oracle tests          # 525 passed, 6 skipped, exit 0
cargo test -q -p hermes-gateway --test server_core # 17 passed, exit 0
cargo test -q -p hermes-cron                       # 57 passed, exit 0
cargo test -q -p hermes-acp                        # 72 passed, exit 0
cargo run -q -p xtask -- docs                      # docs gate: clean, exit 0
cargo run -q -p xtask -- scan-no-mock              # clean, exit 0
cargo run -q -p xtask -- scan-secrets              # clean, exit 0
cargo run -q -p xtask -- oracle-scan               # clean, exit 0
python3 verification/parse_all_fixtures.py          # 26/26, exit 0
python3 verification/probes/redaction-audit.py      # 28 files, exit 0
```

## 359 — limits and residual risks

1. **No pin delta.** This wave runs the current pin; it does not prove a
   cross-pin upgrade. A future re-pin still needs the full §351–§352 rerun.
2. **Clean clone is blocked.** A bare clone has no `.upstream-pin`:
   `pin tree missing: .../.upstream-pin (No such file or directory (os
   error 2))`, exit 2. Bootstrap the pin and a 3.14.x venv before claiming
   clean-clone oracle reproduction.
3. **Oracle aggregate, not every module.** The 525/6 total covers the
   committed 13-file M1 set; modules outside that set remain outside this
   evidence.
4. **H27 ACP fixtures are synthetic.** They are contract fixtures, not
   captures from a live adapter process.
5. **ACP version skew remains permissive.** An unknown `protocolVersion`
   is echoed, and advertised resume/fork/list are unimplemented (H38
   §381/§390). Do not read §351's green oracle as ACP runtime parity.
6. **No live provider turn.** No credentialed 429/timeout/cancel or
   streaming-delta run was added here; those remain H3/H17 blockers.
7. **Case-count method.** §352's 111 is this walker's count; do not compare
   it numerically with H34's 85 without re-walking the 20-file set.

## 360 — changelog entry

Added under `CHANGELOG.md` → `[Unreleased]`: the H33–H38 closeout entry
records the 525/6 oracle run, the 17/17 gateway error-mode tests, the
clean-clone exit-2 limitation, the scan results, and the 26/111 inventory.
