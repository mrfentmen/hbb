# Import provenance

## Source

- Repository: `https://github.com/1deat0r/hermes-agent-rust`
- Commit: `09c3003d752259d860d6c975c53c11e7b8f71021`
- Commit date: 2026-09-23 (Pacific)
- License: MIT; original Hermes Agent copyright Nous Research
- Imported: 2026-12-05

Imported paths: `crates/**`, `tools/**`, `upstream/**`, `LICENSE`,
`Cargo.toml`, `Cargo.lock`, and the generated `CONVERSION-LEDGER.md`.
The source repository's own `PLAN.md`, `HANDOFF.md`, `GATES.md`, `docs/**`,
`AGENTS.md`, `.githooks/**`, and CI metadata were not imported; hbb keeps its
own product contract, rules, and evidence. Their behavior-relevant content is
summarized in `research/option-b/base-decision.md`.

## Changes made at import

- Removed the rejected `hb-*` client scaffold crates; the base crates replace
  them per `FILEMAP.md`.
- Retargeted the oracle from upstream `5d59366` to `a6d60ed` (see
  `research/option-b/retarget.md`).
- Added `rust-toolchain.toml`, `NOTICE`, `.github/` gates, and hbb evidence
  documents. These files do not exist in the base.
- No Rust source module was rewritten at import. Any later divergence must be
  recorded in the module and in `PLAN.md`.

## Exclusions

No code from Reformed, Ultra, Lumio, or any repository with an unclear license
is included. They remain behavioral references only.

## Oracle

The Python Hermes Agent tree is read only for tests and verification. It is
not vendored, imported, or required to build or run the Rust workspace.
