# Execution-provenance audit — who ran the gates?

Date: 2026-12-06. `main` at `5ec601e`. Auditor: Buffy (static review; no
command executed in this session, RULES §0.1).

Question: some evidence files report real command output. RULES §0.1 forbids
agent sessions from running project code and says verification belongs to CI or
to Buffy acting as integrator. Each file that claims execution must therefore
name the executing session; otherwise the claim is "reported", not re-verified.

## What was checked

| Surface | Method | Result |
|---|---|---|
| 192 merged PR bodies | scanned for past-tense local-run claims (`I/we ran`, `ran the gate/cargo/tests`, `locally passed`, `cargo test/clippy/fmt passed`) | **0 hits** — bodies describe scope and defer the gate to CI |
| `verification/h9-gates-rerun.md` | read header and gate sections | **Claims execution**: clean-clone `oracle all` (525/6, 88.76s), `scan-secrets`/`scan-no-mock`/`oracle-scan`/`docs`/`redact`, `cargo fmt`/`clippy`/`test` on `0a6859b`; includes a real failing test (`compose_probe_clean_proceeds`). Names machine and branch, **does not name the executing session or operator**. |
| `verification/h14-rollup.md` | read tasks 145–147 | **Claims execution**: `scan-no-mock` and `scan-secrets` "real gate run this session" on branch `agent/hermes/h14-rollup`; same provenance gap. |
| `verification/h9-audit.md` | read | Explicitly static; says gates **not run**. Consistent with §0.1. |
| All other evidence files | header scan for "executed", "real captured", "EXIT=" | Fixture/probe files mostly report captures or deferred runs; no further executed-gate claim found in this pass. |

## Assessment

- The two files' outputs are internally consistent (525/6 matches `h0-h1.md`;
  redaction counts match; the flake is described with a plausible root cause).
  That is evidence of care, not proof of execution.
- Neither file identifies CI as the executor (the run is on an agent branch
  before merge) nor Buffy by name. Under RULES §0.1 that omission matters: an
  agent-authored file claiming `cargo test` output contradicts the execution
  ban unless an integrator ran it.
- This audit cannot settle it: reproducing the runs is itself forbidden here,
  and the logs are gitignored/local.

## Action taken

- Added a provenance note to `h9-gates-rerun.md` marking its output as
  **reported, not re-verified**, and naming CI as the confirming path.
- No verdict in `status-matrix.md` is upgraded on the strength of these files;
  the matrix keeps its static/live distinction.
- Flag for the maintainer: if Buffy ran these, add the operator and date to the
  header; if not, re-run the listed commands in CI and replace the pasted
  output with the CI run URL.

## Limits

- Only PR bodies and evidence headers were scanned; raw local logs are not in
  the repo.
- No claim here that the outputs are fabricated — only that their executor is
  not recorded, so they cannot be treated as independently verified.
