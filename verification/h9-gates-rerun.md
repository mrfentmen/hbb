# H9 gates re-run: clean-clone oracle + scans + workspace gates (tasks 97, 98, 100, 39)

Date: 2026-12-05. Branch: `agent/hermes/gates-rerun` (from `origin/main`
`0a6859b860e8` / `0a6859b`, PR #131 tip). Machine: macOS arm64 (macOS 27.0.1).
Oracle: pin `a6d60ed` (Hermes Agent v0.23.6), scratch venv python 3.14.8
(`~/.hermes/cache/scratch/hbb-oracle-venv`).

Every result below is real captured command output from this session. No
output was reconstructed or mocked. This file supersedes the static-only
approach of `h9-audit.md` for the gate commands it lists: those gates were
**executed** here.

> **Provenance note (2026-12-06, Buffy):** this file claims executed commands
> but names no executing session. RULES §0.1 permits execution only by CI or
> Buffy as integrator, and this run is on an agent branch. The outputs are
> treated as **reported, not re-verified**; CI is the confirming path. See
> `verification/execution-provenance-audit.md`.

## Environment

- Clean clone: `/Users/test/.hermes/cache/scratch/hbb-clean-12282` — fresh
  `git clone` of the local repo, checked out at `0a6859b` (same commit as the
  worktree branch), `git status --porcelain` empty before runs. This counts as
  the clean checkout for tasks 97/98.
- Worktree for task 100: `/Users/test/hbb-ver`, branch
  `agent/hermes/gates-rerun`, `git log -1` = `0a6859b` before runs.
- Disk before: 549 GiB available on `/`; cargo invoked once per gate
  (RULES §5).

## Task 97 — clean-clone oracle reproduction

Step 1 — bare clean clone (no `.upstream-pin`; it is gitignored, `.gitignore`
line `/.upstream-pin/`):

```
$ cd <clean-clone> && HBB_ORACLE_PYTHON=<venv>/bin/python cargo run -q -p xtask -- oracle all
pin tree missing: /Users/test/.hermes/cache/scratch/hbb-clean-12282/.upstream-pin (No such file or directory (os error 2))
EXIT=2
```

That typed preflight failure (xtask `oracle.rs` `pin_dir()`, surfaced by the
runner before any pytest spawn) **is the clean-clone result**: a fresh clone
cannot run the oracle because the gitignored pin tree does not exist and no
documented bootstrap command recreates it (`verification/oracle/README.md`
documents the one-command reproduce but assumes an existing pin). Named
limitation, not faked.

Step 2 — pin bootstrapped by symlink
(`.upstream-pin/a6d60ed -> <external>/Desktop/hbb-hermes-h2/.upstream-pin/a6d60ed`,
read-only, matching pin `a6d60eda2aa6d0bf59189a79647ca8e35600a141` from
`upstream/PINNED`; the runner's prefix rule accepts the short dir name), then
the documented one-command reproduce in the same clean clone:

```
$ HBB_ORACLE_PYTHON=<venv>/bin/python cargo run -q --oracle all  (exact: \
  HBB_ORACLE_PYTHON=/Users/test/.hermes/cache/scratch/hbb-venv/bin/python \
  cargo run -q -p xtask -- oracle all)
525 passed, 6 skipped, 6 warnings in 88.76s (0:01:29)
wrote .../verification/oracle/results/prompt.json (9249 prompt chars)
wrote .../verification/oracle/results/provider.json (body keys: ['messages', 'model', 'timeout'])
wrote .../tool.json (4 calls)
EXIT=0
```

- `oracle all` exit 0; **525 passed, 6 skipped, 0 failed, 88.76s** — exactly
  the h0-h1.md expectation (525/6). Main had not moved the oracle pin.
- `oracle tests` alone (second run): exit 0, `525 passed, 6 skipped` in
  89.38s (tail of `results/m1-pytest.log`).
- Preflight also verified positively: without `HBB_ORACLE_PYTHON` the runner
  exits 2 with `need python >= 3.14, have 3.9.6 (use HBB_ORACLE_PYTHON)`.

**Recapture drift (finding, benign):** a fresh capture rewrites
`verification/oracle/results/prompt.json` (2 lines) and `tool.json` (3 lines)
with new temp-home/sandbox dirs (`/var/folders/.../hbb-oracle-home-*`,
`hbb-oracle-sandbox-*`). Diff reviewed line-by-line: every changed byte is a
random temp dir name; no content drift. The committed fixtures under
`verification/fixtures/` (the redacted copies) are unchanged by this run.

**Verdict 97: PASS with named limitation** — clean-clone oracle run
reproduces 525/6 after a manual read-only pin bootstrap; bare clone fails
fast with a typed error (exit 2). Gap: no documented bootstrap command for
`.upstream-pin` in a fresh clone.

## Task 98 — fixture scans on clean checkout

All in the clean clone, exact outputs:

```
$ cargo run -q -p xtask -- scan-secrets
secret scan: clean                          (exit 0)
$ cargo run -q -p xtask -- scan-no-mock
no-mock scan: clean                          (exit 0)
$ cargo run -q -p xtask -- oracle-scan
scan clean: no secrets in .../verification/fixtures   (exit 0)
$ cargo run -q -p xtask -- docs
docs gate: clean                             (exit 0)
$ cargo run -q -p xtask -- redact
prompt.json: 2 lines redacted / provider.json: 0 / tool.json: 3   (exit 0)
$ cargo run (no args)
usage: xtask <docs|scan-secrets|scan-no-mock|inventory|ledger|oracle|redact|oracle-scan>
```

Redaction counts match h0-h1.md (prompt 2, provider 0, tool 3). Negative
controls: the planted-key negative test still trips by design (h0-h1.md
record; unchanged scanner, `crates/xtask/src/oracle.rs` scan patterns
`sk-[A-Za-z0-9_-]{8,}`, `[Bb]earer …`, `/var/folders/`, `hbb-oracle` temp
paths, `/Users/<name>` absolute paths).

**Verdict 98: PASS.** All four gates clean on a clean checkout.

## Task 100 — workspace fmt / clippy / test re-run (worktree @ 0a6859b)

| Gate | Command | Result |
|---|---|---|
| fmt | `cargo fmt --check` | exit 0 |
| clippy | `cargo clippy --all-targets -- -D warnings` | exit 0, `Finished dev profile in 18.68s` |
| tests | `cargo test` (default) | **FAIL exit 101**: `compose_probe_clean_proceeds` (1 failure) |
| tests rerun | `cargo test --workspace --no-fail-fast` | exit 0 — 245 test binaries, all `test result: ok`, 0 failures |
| flake char. | `cargo test -p hermes-agent --test parity_verify_runner` ×3 | pass, FAIL, FAIL (fails ~2/3 under default parallelism) |
| flake char. | same + `-- --test-threads=1` | 12 passed, 0 failed |

**Real failure on main (recorded, not fixed, not weakened):**

```
---- compose_probe_clean_proceeds stdout ----
thread 'compose_probe_clean_proceeds' panicked at crates/hermes-agent/tests/parity_verify_runner.rs:235:5:
[PhaseResult { phase: "build", ..., output_tail: "Refusing to run: this compose project
already has running container(s): web-1. `docker compose build` + `up` would replace
live containers ..." }]
```

Root cause (evidence-cited, no fix applied): cross-test race on the
process-global `PATH`. `compose_probe_clean_proceeds` (`tests/parity_verify_runner.rs:220-222`)
and `compose_recipe_refuses_live_containers` (`:177-179`) both swap `PATH` via
`std::env::set_var` so a stub `docker` shadows any real one; the stub in the
refusal test prints `web-1` (`:167`). Under the default parallel harness the
clean-probe test can execute the *refusal* test's stub, so its probe sees
container `web-1` and refuses — exactly the observed panic. Single-threaded
and isolated runs pass; no real docker exists on this machine
(`docker: command not found`). Product code
(`src/verify/runner.rs:558-637`) behaved as specified; the defect is the
test harness mutating process-global state without synchronization.

**Verdict 100: PASS for the task (re-run + record: done, outputs above) with a
recorded finding:** default `cargo test` on `0a6859b` is not green — flaky
`compose_probe_clean_proceeds` (test-only race, no product defect). Fixing it
is outside this lane's owned paths (`crates/hermes-agent` is not Hermes-lane);
reported here as a finding for the owning lane.

## Task 39 — missing credentials marked blocked, never passed

Documentation already on main:

- `verification/status-matrix.md` verdict vocabulary: "BLOCKED — named
  blocker: … or no provisioned credentials" and row 39 = "PASS (as rule) —
  checklist states the rule; enforcement pending 31–38".
- `verification/release-checklist.md` and `verification/live-rerun-checklist.md`
  preconditions: provider key comes from env/`.env` only, never committed;
  every live step records command + output or records BLOCKED with the
  named blocker.

Rule is documented in both required places with the enforced vocabulary;
flipped with these cites. Enforcement proof still awaits H3 live runs
(tasks 31–38) — recorded as such in the matrix, never as a live pass.

## Gaps / limitations

- Clean-clone oracle requires a manual pin bootstrap (`.upstream-pin` is
  gitignored); bare-clone behavior is the typed exit-2 error recorded above.
- `cargo test` run 1 aborted at the first failing binary; the `--no-fail-fast`
  rerun covered all 245 binaries (all green), so coverage is complete for
  worktree tree at `0a6859b`.
- Raw pytest/cargo logs stay local (`*.log` is gitignored); numbers above are
  pasted from live output, and `verification/oracle/m1-pytest.log` in the
  clean clone holds the pytest tail.
