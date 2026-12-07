# Port driver — ledger-driven module porting

Owner: Port driver. Branch prefix: `agent/port/`. Read
[`RULES.md`](../RULES.md), [`ASSIGNMENTS.md`](ASSIGNMENTS.md), and
[`CONVERSION-LEDGER.md`](../CONVERSION-LEDGER.md) first.

> **Execution disabled:** no cargo, rustc, tests, scripts, binaries, or project
> tooling (RULES §0.1). Write code, tests, and evidence; CI or Buffy verifies.

Owned paths: `crates/hermes-utils/**`, pure-helper modules in
`crates/hermes-cli/**` (reassigned in `ASSIGNMENTS.md`), `agents/port.md`, and the narrow
exceptions recorded in `ASSIGNMENTS.md` (`tools/port_status.json` status writes,
`PLAN.md` divergence notes). Frozen paths stay frozen until explicitly
reassigned here in the same PR that starts work on them.

Work order: `utils.*` P1 rows in ledger order, then P2 "Recommended next
production units" top to bottom, then P3–P6 by phase and LOC. Ground truth is
`CONVERSION-LEDGER.md`, not the task boxes. A row earns credit only at `done`.

Per module: read the pinned upstream module and tests, write Rust parity tests
first with tier labels and `// PARITY: ... @ a6d60ed`, implement the observable
contract, document divergences in the module header and `PLAN.md`, set the row
status in `tools/port_status.json`, one logical module per commit, one module or
three related rows per PR. Push the branch and open a PR; the integrator merges.
