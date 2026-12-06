# H32 oracle harness hardening — preflight map, setup doc, rollup (tasks 321–330)

Date: 2026-12-05. Lane: Hermes. Branch: `agent/hermes/h32-harness` (from
`origin/main` at `383ed62`). Machine: macOS arm64 (macOS 27.0.1).
Oracle pin: `a6d60eda2aa6d0bf59189a79647ca8e35600a141` (Hermes Agent v0.23.6,
short dir `a6d60ed`) per `upstream/PINNED:11-12`.

Static-only file: every command below is recorded DEFERRED (RULES §0.1, agent
execution disabled). Nothing here was re-run; all outputs are cited from
merged evidence or the xtask sources read statically. New file; no crate code
touched.

## Task 321 — venv-python pin (DEFERRED)

Pinned interpreter: scratch venv python **3.14.8** at
`~/.hermes/cache/scratch/hbb-oracle-venv` (`hbb-oracle-venv/bin/python`).

- `verification/h0-h1.md:5` — "Scratch venv:
  `~/.hermes/cache/scratch/hbb-oracle-venv`, python 3.14.8."
- `verification/h9-gates-rerun.md:5-6` — "scratch venv python 3.14.8
  (`~/.hermes/cache/scratch/hbb-oracle-venv`)."
- `verification/oracle/m1-results.md:3` — "Scratch venv python 3.14.8."
- `verification/oracle/README.md:13-15` — reproduce uses
  `HBB_ORACLE_PYTHON=~/.hermes/cache/scratch/hbb-oracle-venv/bin/python`.

Exact check command a runner uses (deferred, not run here):

```bash
HBB_ORACLE_PYTHON=~/.hermes/cache/scratch/hbb-oracle-venv/bin/python \
  cargo run -q -p xtask -- oracle all
```

Runner resolution order (static cite, `crates/xtask/src/oracle.rs:270-274`,
`python()`): `HBB_ORACLE_PYTHON` → `PYTHON` → `python3` fallback.

## Task 322 — missing-pin-tree preflight

Typed error text (cited from `verification/h9-gates-rerun.md:29-33`,
clean-clone run, bare clone with no `.upstream-pin`):

```
pin tree missing: /Users/test/.hermes/cache/scratch/hbb-clean-12282/.upstream-pin (No such file or directory (os error 2))
EXIT=2
```

xtask source location (read statically, not run):
`crates/xtask/src/oracle.rs:300-320` (`pin_dir()` — `fs::read_dir` failure
maps to `pin tree missing: {base} ({error})`; present-but-wrong pin maps to
`pin tree for {want} not found under {base}`), surfaced by the runner in
`oracle.rs:437-443` (`run()` returns 2) before any pytest spawn.
Characterization cite: `h9-gates-rerun.md:35-40` ("surfaced by the runner
before any pytest spawn").

## Task 323 — wrong-python-version preflight: GATE EXISTS (finding, not BLOCKED)

A version gate exists. `crates/xtask/src/oracle.rs:328-345` (`preflight()`):
parses `major.minor` from `python -c "import sys;
print(sys.version.split()[0])"`, rejects `(major, minor) < (3, 14)` with

```
need python >=3.14, have {version} (use HBB_ORACLE_PYTHON)
```

exit 2 via `oracle.rs:433-436`. Positive evidence cited from
`verification/h9-gates-rerun.md:63-64`: without `HBB_ORACLE_PYTHON` the
runner exits 2 with `need python >= 3.14, have 3.9.6 (use
HBB_ORACLE_PYTHON)` (system python3 on this machine is 3.9.6). Gate
threshold `>=3.14` matches the pinned 3.14.8 venv (task 321). No
BLOCKED-missing applies; no gate was invented.

## Task 324 — preflight-output snapshot table

| Path | Output | Exit | Source cite |
|---|---|---|---|
| exit 0 path (pin + python OK) | `525 passed, 6 skipped, 6 warnings in 88.76s`; `wrote .../prompt.json (9249 prompt chars)`, `provider.json (body keys: ['messages', 'model', 'timeout'])`, `tool.json (4 calls)` | 0 | `h9-gates-rerun.md:48-57`; expectation `h0-h1.md:11-13` (525/6) |
| exit 2 missing-pin (bare clone) | `pin tree missing: <clone>/.upstream-pin (No such file or directory (os error 2))` | 2 | `h9-gates-rerun.md:29-33`; source `oracle.rs:300-320,437-443` |
| version-mismatch (no `HBB_ORACLE_PYTHON`) | `need python >= 3.14, have 3.9.6 (use HBB_ORACLE_PYTHON)` | 2 | `h9-gates-rerun.md:63-64`; source `oracle.rs:328-345,433-436` |

## Task 325 — setup procedure doc (DEFERRED — all steps recorded, none run)

Ordered steps a runner follows (cites per step):

1. Fresh clone at the pinned base commit; confirm `git status --porcelain`
   empty (clean-checkout pattern, `h9-gates-rerun.md:15-18`).
2. Provision the scratch venv python 3.14.8 at
   `~/.hermes/cache/scratch/hbb-oracle-venv` (task 321; recipe reference
   `verification/oracle/README.md:10-11` → `references/oracle-env.md` in the
   `hbb-verification` skill).
3. Bootstrap the pin tree (gitignored, `/.upstream-pin/`, so a bare clone
   has none — `h9-gates-rerun.md:26-27,73-76`): symlink
   `.upstream-pin/a6d60ed -> <external>/.upstream-pin/a6d60ed`, read-only,
   matching `upstream_commit` in `upstream/PINNED` (short-dir prefix rule,
   `oracle.rs:311-314`; precedent `h9-gates-rerun.md:42-45`).
4. `HBB_ORACLE_PYTHON=<venv>/bin/python cargo run -q -p xtask -- oracle all`
   (both; `oracle/README.md:13-15`), or `oracle tests` (13 M1 files via
   pytest, raw log to `results/`) / `oracle capture` (prompt, provider, tool
   captures) separately (`oracle/README.md:22-26`).
5. `cargo run -q -p xtask -- redact` (raw `results/*.json` → redacted
   `verification/fixtures/*.json`; expected counts prompt 2 / tool 3 /
   provider 0, `h0-h1.md:17`) then `cargo run -q -p xtask -- oracle-scan`
   before any commit touching `verification/fixtures/` (`oracle/README.md:38-40`).
6. Rules (all `oracle/README.md:33-36`): never write into `.upstream-pin`
   (read-only); `HERMES_HOME` is per-run temp inside capture, never preset
   for pytest; dummy key in env only; no network anywhere.
   `HBB_FROZEN_CLOCK=<iso>` pins log timestamps for byte-identical reruns
   (`oracle/README.md:39-40`).

## Task 326 — unrunnable-setups BLOCKED list

| Setup | Verdict | Blocker / owner |
|---|---|---|
| No venv (system python 3.9.6 only) | BLOCKED | version-gate exit 2 (`oracle.rs:328-345`); owner: runner/Hermes lane — provision the 3.14.8 scratch venv (task 321) |
| No pin tree (bare clean clone) | BLOCKED | typed exit-2 preflight (`h9-gates-rerun.md:29-33,73-76`); owner: Hermes lane — no documented bootstrap command recreates `.upstream-pin` (named gap, manual read-only symlink is the current workaround) |
| No credentials (live provider turns, H3 tasks 31–38) | BLOCKED | no provisioned provider credentials; owner: Hermes (H3) — one-shot CLI path + credentials (`h14-rollup.md:57-61` deferred table) |

## Task 327 — xtask `scan-secrets` (DEFERRED)

Command: `cargo run -q -p xtask -- scan-secrets`. Not run here (RULES §0.1).
Branch-point clean cite: `verification/h14-rollup.md:122-134` (task 147, real
run at `f5c2503`): `secret scan: clean`, `EXIT_SECRETS=0`. Scanner scope:
tracked-`.env` check + `git grep -nEI` key patterns with named exclusions
(`crates/xtask/src/main.rs:126-179`; pattern record `h9-gates-rerun.md:97-101`).
Also clean on the h9 clean clone (`h9-gates-rerun.md:82-84,103`).

## Task 328 — xtask `scan-no-mock` (DEFERRED)

Command: `cargo run -q -p xtask -- scan-no-mock`. Not run here (RULES §0.1).
Branch-point clean cite: `verification/h14-rollup.md:107-120` (task 146, real
run at `f5c2503`): `no-mock scan: clean`, `EXIT_NO_MOCK=0`. Scanner scope:
`crates/**/*.rs` patterns `todo!\(|unimplemented!\(` and
`panic!("(not implemented|unimplemented|todo)` (`crates/xtask/src/main.rs:181-208`).
Also clean on the h9 clean clone (`h9-gates-rerun.md:85-86,103`).

## Task 329 — machine / date / pin header

Covered in the file header above: macOS arm64 (macOS 27.0.1); 2026-12-05;
pin `a6d60eda2aa6d0bf59189a79647ca8e35600a141` (Hermes Agent v0.23.6);
branch `agent/hermes/h32-harness` from `origin/main` at `383ed62`.

## Task 330 — rollup verdicts + gaps

| Task | Verdict |
|---|---|
| 321 venv-python pin | RECORDED — 3.14.8 scratch venv, check command deferred |
| 322 missing-pin-tree preflight | RECORDED — typed exit-2 error + `oracle.rs:pin_dir` source cite |
| 323 wrong-python-version preflight | RECORDED (gate exists: `preflight()`, `>=3.14`, exit 2 with live evidence) — not BLOCKED |
| 324 preflight-output snapshot | RECORDED — 3 known paths, each source-cited |
| 325 setup procedure | RECORDED — 6 ordered steps, all deferred-marked |
| 326 unrunnable setups | RECORDED — 3 BLOCKED rows with owners |
| 327 `scan-secrets` | DEFERRED with h14 branch-point clean cite |
| 328 `scan-no-mock` | DEFERRED with h14 branch-point clean cite |
| 329 header | RECORDED |
| 330 rollup | this table |

Gaps (nothing invented, carried from cited evidence):

- No documented bootstrap command for `.upstream-pin` in a fresh clone
  (`h9-gates-rerun.md:73-76,162-163`); manual read-only symlink is the
  current workaround (task 326, row 2).
- `docs` gate and `oracle-scan`/`redact` are cited from h0-h1/h9 evidence,
  not re-run here (deferred per RULES §0.1).
- H3 live runs (tasks 31–38) remain BLOCKED on runtime + credentials; H5/H8
  runtime gates await server merges (`h14-rollup.md:50-74` deferred table).
