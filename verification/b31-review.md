# B31 static review — verification upkeep (tasks 271–280)

Date: 2026-12-06. Lane: Buffy. Base: `main` `3b044eb`. No gate was executed
(RULES §0.1); every check below is a static read of committed files.

Sources: `verification/README.md`, `verification/fixtures/PROVENANCE.md` and
its per-family copies (`acp/`, `cron/`, `gateway/`),
`verification/oracle/README.md`, `crates/xtask/src/main.rs`,
`crates/xtask/src/oracle.rs`, `verification/week-one.md`,
`verification/status-matrix.md`, `verification/live-rerun-checklist.md`.

| Task | Check | Verdict | Evidence |
|---:|---|---|---|
| 271 | `verification/README.md` indexes every evidence file | **DRIFT** | 49 `verification/*.md` files, 12 index rows. 37 files are unlisted: all `h*` evidence, `acp-*`, `gateway-contract.md`, `cron-contract.md`, `live-*`, `b*-review.md`, `known-gaps.md`, `status-matrix.md`, `week-one.md`, this file. The index is a gate table, not a full index; the task asks for every file. |
| 272 | Fixture PROVENANCE lists sources for all fixtures | PASS | Four provenance files cover the tree: root (`prompt.json`, `provider.json`, `tool.json`), `acp/` (2 fixtures), `cron/` (8), `gateway/` (9). No fixture file sits outside a provenance family. |
| 273 | Oracle README matches xtask oracle commands | PASS | README's `oracle tests` / `oracle capture` / `oracle all` / `redact` / `oracle-scan` match the `main.rs` dispatch and `oracle.rs` subcommands; writes restricted to `verification/**` as stated. |
| 274 | `week-one.md` verdicts match the status matrix | **MISMATCH** | week-one marks 36 and 37 "PARTIAL PASS (static)"; the matrix marks both BLOCKED. week-one covers 31–38 only; the matrix also scores 39/40 PASS. One row must be rewritten, not both invented. |
| 275 | Redaction audits cover new fixtures each wave | PASS (static) | `redaction-wave2.md` exists for the wave-2 fixture families; root PROVENANCE states `oracle-scan` fails on any leak and runs before every fixture commit. Per-file scan output is deferred. |
| 276 | No-mock audits cover new lane code each wave | OPEN | `xtask scan-no-mock` is a path-glob gate, so coverage is automatic, but no wave-level no-mock evidence file exists for the O1/O2/Vibe merges in this train. Not claimed. |
| 277 | Live-rerun checklist stays honest | PASS | `live-rerun-checklist.md` and `week-one.md` both record the §0.1 blocker and mark commands deferred; no row claims an executed run. |
| 278 | Archive superseded verification docs with pointers | OPEN | Superseded docs (`compatibility-notes.md`, `h9-audit.md`) are still active with no archive pointer. Recording the gap, not a cleanup that would delete evidence. |
| 279 | Date-stamp verification refresh with the main commit | PASS (this commit) | `verification/README.md` carries the refresh date and `main` commit; this file cites `3b044eb`. |
| 280 | Static review matrix | PASS (this file) | Rows above. |

## Gaps opened by this review

**G4 — evidence index drift.** `verification/README.md` indexes 12 of 49
files. Fix is an index section listing every `verification/*.md` with its gate;
the 12-row gate table stays as the summary.

**G5 — week-one vs status-matrix vocabulary.** Rows 36/37 read "PARTIAL PASS
(static)" in `week-one.md` and "BLOCKED" in `status-matrix.md`. Pick one
vocabulary; the matrix's BLOCKED wording is the one the rollups cite.

**G6 — no archive pointers.** `compatibility-notes.md` (superseded by
`compatibility-notes-wave2.md`) and `h9-audit.md` carry no "superseded by"
header.

## Left open on purpose

271, 274, 276, 278 stay open: 271 and 274 are real drift, 276 has no evidence
file, 278 needs a pointer edit that belongs with a docs wave, not this PR.
