# H19 second verification rollup — H15–H18 index, deferred deltas, matrix (tasks 191–200)

Date: 2026-12-06. Lane: Hermes. Branch: `agent/hermes/h19-rollup` (from
`origin/main` at `383ed62`, PR #177 tip). Machine: macOS 27.0.1, arm64.
Static index only: no gate, probe, or oracle command executed in this
session; new surfaces are cited from their merged commits or their open
PRs, never re-run. One new file (`verification/h19-rollup.md`); no crate,
agent, or CHANGELOG edits.

Sources read: `verification/h14-rollup.md` (H0–H13 pattern, followed here),
`verification/h15-gateway-probes.md` (merged via PR #177),
`verification/h16-cron-evidence.md` (OPEN PR #188, branch
`agent/hermes/h16-cron-evidence`),
`verification/h17-acp-evidence.md` (OPEN PR #187, branch
`agent/hermes/h17-acp-evidence`),
`verification/h18-ledger-audit.md` (merged),
`verification/week-one.md` (merged via PR #176),
`verification/status-matrix.md`, `verification/known-gaps.md`,
`verification/parse_all_fixtures.py` (cited, not run),
`verification/fixtures/*/PROVENANCE.md`, and `agents/hermes.md` (checkbox
counts by grep, not by hand).

Open-PR rule (binding for this file): PRs #187 and #188 are NOT merged.
Every H16/H17 row below is evidence-in-PR with flips explicitly deferred
to merge — nothing from those branches is recorded as merged.

## Task 191 — H15–H18 rollup table

One row per package; verdict follows the evidence, citing file + line.

| Package | Evidence files | Verdict | One-line basis |
|---|---|---|---|
| H15 gateway probes (151–160) | h15-gateway-probes.md, probes/out/*.out (5), probes/probe_*.py + gw_probe_server.py | PASS (5/6; 154 excluded) | real 127.0.0.1 TCP probes vs fixture-shape contract server; 151/152/153/155/156 PASS, 154 not run (h15:23-28) |
| H16 cron runtime (161–170) | h16-cron-evidence.md — EVIDENCE-IN-PR #188 ONLY (branch `agent/hermes/h16-cron-evidence`, blob `f1a18210…`, NOT on main) | PARTIAL-STATIC, merge-deferred | 162/164/165-partial/166/169/170 static DONE; 161+163 BLOCKED (no firing runtime / no seam); 167/168 DEFERRED; flip on #188 merge |
| H17 ACP runtime (171–180) | h17-acp-evidence.md — EVIDENCE-IN-PR #187 ONLY (branch `agent/hermes/h17-acp-evidence`, blob `e90e9fe9…`, NOT on main) | PARTIAL-STATIC, merge-deferred | 171/173/174/175/179 PASS-static; 172 PARTIAL (7/14 methods, 6 BLOCKED unimplemented); 176 published; 177/178 DEFERRED; flip on #187 merge |
| H18 ledger + docs (181–190) | h18-ledger-audit.md, parse_all_fixtures.py | PASS (with named gaps) | ledger recount 68/105/17,920 agrees + 10/10 spot rows match; 20/20 parse; oracle 525/6 in 133.88s; PROVENANCE date gaps (acp, gateway); 105 partial rows blocked (h18:246-255) |

## Task 192 — reconciliation H0–H14 vs H15–H18

What changed since h14 (`f5c2503`); what is superseded.

- h14 §142 H10–H12 BLOCKED rows ("PRs #160/#152/#162 in flight") are
  SUPERSEDED as blockers: all three merged 2026-12-06 (#152 cron
  hardening, #160 gateway server core, #162 ACP hardening). Evidence is on
  main (`verification/h11-cron-hardening.md`,
  `crates/hermes-gateway/src/server/`, `acp-hardening*.md` +
  `acp-error-catalog.md`). Lane checkboxes still unticked (task 199) —
  evidence merged, ticks pending (tick wave PR #182 open, Hermes-owned
  boxes not in its scope).
- h14 H5 BLOCKED ("no H5 server with request logging") is SUPERSEDED:
  PR #160 merged the server core (frames, sessions, replay, auth, tasks
  51–59 partial) with real-TCP tests (`tests/server_core.rs`). H15 probes
  still assert CONTRACT shapes via a standalone fixture server
  (`gw_probe_server.py`, stdlib only), not the merged Rust binary —
  probing that binary directly is the named follow-up (h15:13-17). H5
  verdict moves BLOCKED → PARTIAL on main; full pass needs the probe-vs-
  Rust-binary delta closed.
- h14 H13 BLOCKED (depends on H10–H12 outputs) is now UNBLOCKED as a
  dependency but still has no cross-surface evidence file — H13 stays
  open, its precondition (H10–H12 merged) now met.
- h14 H6 task-69 BLOCKED (no cron firing run) is CONFIRMED still blocked:
  H16 task 161 records the same blocker (pure scheduling math, no
  dispatch/I/O) with owner CI/Buffy. No contradiction.
- h14 H7 task-80 open (real-session evidence) is NARROWED by H17
  (evidence-in-PR): replay map + 7/14 method coverage + error paths are
  statically mapped to committed tests; resume/fork/list/set_model/
  set_mode/set_config_option remain unimplemented (`-32601`) — 80 stays
  open, its deficit now itemized (flip on #187 merge).
- h14 H3 31–38 BLOCKED is CONFIRMED with finer grain by week-one.md
  (merged PR #176): 36/37 PARTIAL-static, rest BLOCKED under RULES §0.1;
  plus a new delta — the real provider turn handler merged (`a1f3182`)
  after week-one, so 33/34's "no tool executor bound" blocker needs
  re-verification against current main (recorded in task 193, not assumed).
- h14 tasks 145/183 fixture counts (20 JSON) are EXTENDED, not replaced:
  same 20 files on main (prefixes re-verified in h17-§175 for ACP);
  task 195 inventories only the NEW surfaces (probes/out, h16/h17/h18
  files).
- h14 H9 PASS (gates on clean clone) stands; task 194 re-cites it BLOCKED
  for re-execution here (see §194).

### H10–H13 status after the three merges

For the record (main @ `383ed62`): H10 gateway hardening, H11 cron
hardening, H12 ACP hardening evidence is merged; H13 cross-surface has no
dedicated file. Checkbox ticks for H10–H12 are still 0/10 each (task 199)
— merged evidence ≠ ticked boxes.

## Task 193 — deferred checks: deltas since h14

h14 §143 (`h14-rollup.md:50-74`) remains the base table and is NOT
duplicated here. Only deltas — new, changed, or superseded rows:

| Check (delta vs h14 table) | File | Owner lane | Unblock condition |
|---|---|---|---|
| H5 server runtime tests (was: "merge of PR #160") — SUPERSEDED, merged | h15:13-17 | Hermes (H5/H10) | probe the merged Rust binary directly over TCP (contract shapes already probed) |
| H10–H12 evidence (was: PRs #160/#152/#162 in flight) — SUPERSEDED, merged | main tree (see §192) | Hermes | checkbox ticks only |
| H13 cross-surface file (was: blocked on H10–H12) — precondition MET, file still absent | (no file) | Hermes (H13) | author the auth/redaction/shutdown comparison + failure-mode matrix |
| H15 task 154 approval latency (NEW) | h15:28 | Hermes (H15) + live approval path | live approval round trip + real client timer |
| H15 §44 approval/clarify round trip, §46 version negotiation, §48 pytest execution (NEW static-only) | h15:30-44 | Hermes (H4/H5)/CI | approval wiring merged; version field pinned; CI runs `test_gateway_fixtures.py` |
| H16 161 real fire, 163 health seam (CONFIRM h14 H6-69 row, narrowed) | h16 §§161/163 (PR #188) | CI/Buffy | scheduler/dispatch runtime merged, one recorded run |
| H16 167/168 scans (NEW deferred pair) | h16 §167-style | CI/Buffy | merge #188, then recorded runs |
| H17 172 six unimplemented methods (NEW itemized: resume/fork/list/set_model/set_mode/set_config_option) | h17 §172,176 (PR #187) | Hermes H7 runtime slice (task-80 lineage) | handler implementation + tests |
| H17 177/178 scans (NEW deferred pair) | h17 §177 (PR #187) | CI/Buffy | merge #187, then recorded runs |
| H17 174 redaction-scanner run (NEW deferred) | h17 §174 (PR #187) | CI | `redaction-audit.py` run over fixtures |
| H18 PROVENANCE dates (NEW: acp + gateway files dateless) | h18:66-75, task 195 | Buffy (fixture docs) | one date line per file |
| H18 105 partial rows + retarget-stale done rows (NEW class) | h18:201-218 | Coordinator (regen) / lane (re-certify at `a6d60ed`) | ledger regen + line-by-line re-cert |
| H18 named venv `hbb-venv` absent on machines (NEW env note) | h18:190-194,257-260 | Buffy/docs | pin the live venv name (`hbb-oracle-venv`) in the work order |
| 33/34 executor blocker vs merged turn handler (RE-VERIFY, was: blocked in week-one.md) | week-one.md:26-27 + main `a1f3182` | Hermes (H3) | static re-check that `run_turn` binding now reaches approval decisions |
| H2 task-29 runtime comparison (UNCHANGED from h14) | h2.md:95-100 | Hermes (H2) | agent execution + `hermes-cli` one-shot path |
| M1 live provider turn + disposable-DB session (UNCHANGED from h14) | m1-status.md | Hermes (M1) | provider credentials + session write path |

## Task 194 — clean-clone oracle: BLOCKED (not executed)

No clean-clone run this session. Cited result, unchanged from
`verification/h9-gates-rerun.md` (merged via PR #140):

- Bare clean clone (no gitignored `.upstream-pin`): typed preflight
  failure `pin tree missing … (No such file or directory (os error 2))`,
  `EXIT=2` (h9-gates-rerun.md:29-33).
- After read-only pin bootstrap: `525 passed, 6 skipped, 6 warnings`,
  `EXIT=0` (h9-gates-rerun.md:48-57) — matches h0-h1.md's 525/6. H18's
  independent rerun (different worktree, 133.88 s) reproduced the same
  525/6 (h18:174-188).
- Verdict: BLOCKED for re-execution here (needs a fresh clone + ~90–150 s
  run); last-known PASS with the named limitation (fresh clones need a
  manual pin bootstrap; no documented bootstrap command). Owner: CI/Buffy.

## Task 195 — fixture inventory for the new surfaces

Base 20 JSON fixtures unchanged (h14 §145; h18 §184: 85 cases total).
New surfaces only — counts recorded statically via `git ls-files` /
`git hash-object` (read-only plumbing over tracked blobs; no project code
executed):

| New surface | Files | SHA-256 (git blob hash, full) |
|---|---|---|
| `probes/out/` (H15 raw outputs) | 5 `.out` | `62198a02…` (151 handshake), `228d7afb…` (152 session), `8672c83e…` (153 prompt), `83960cb5…` (155 unknown_method), `518ef290…` (156 reconnect) |
| `probes/` scripts (H15 harness) | 7 (`probe_151/152/153/155/156.py`, `gw_probe_server.py`, `redaction-audit.py`) | server `ef6a388d…`; probes `2851ba80…` (151), `49632763…` (152), `53f64ae9…` (153), `a5e371a4…` (155), `502068ac…` (156) |
| H16 evidence (IN PR #188, not on main) | 1 (`h16-cron-evidence.md`) | blob `f1a18210b8a2b04a5e7648146fe2e2f19dedbf65` on branch `agent/hermes/h16-cron-evidence` |
| H17 evidence (IN PR #187, not on main) | 1 (`h17-acp-evidence.md`) | blob `e90e9fe98452eb0a61fd6e1fe40f7d285613f1aa` on branch `agent/hermes/h17-acp-evidence` |
| H18 script + audit (on main) | 2 (`parse_all_fixtures.py`, `h18-ledger-audit.md`) | cited, not re-hashed (merged content; h18 §183 ran it EXIT=0) |

(Full 40-char hashes: `git hash-object` output recorded in the session;
table shows 8-char prefixes for readability. H16/H17 hashes are blob SHAs
via `git rev-parse <branch>:<path>` — they identify PR content, not main.)

PROVENANCE freshness re-check (static grep): `fixtures/cron` and root
`fixtures/` carry `2026-12-05` + pin `a6d60ed…`; `fixtures/acp` and
`fixtures/gateway` carry the pin but NO date — confirms h18 task-182 gaps
still open (owner: Buffy).

## Task 196/197 — xtask scans: DEFERRED

Both recorded DEFERRED per the H19 work order; nothing executed here.
Branch-point clean cites from h14 (same-tree runs at `f5c2503`):

```
cargo run -q -p xtask -- scan-no-mock   # DEFERRED — clean at branch point (h14-rollup.md:111-115, EXIT_NO_MOCK=0)
cargo run -q -p xtask -- scan-secrets   # DEFERRED — clean at branch point (h14-rollup.md:126-130, EXIT_SECRETS=0)
```

Scope note: h14's scanner scope is `crates/**/*.rs` mock/secret patterns
(h14:117,127); this PR adds a single `.md` file, outside scanner scope —
the DEFERRED runs belong to CI/Buffy at merge. H16/H17 record their own
167/168/177/178 DEFERRED pairs against the same branch-point cites.

## Task 198 — changelog entry (PROPOSED — Buffy-owned)

`CHANGELOG.md` untouched (Buffy-owned per `agents/ASSIGNMENTS.md:227`).
Proposed bullet for `## [Unreleased]` → `### Added (verification)`:

```markdown
- Verification: H19 second rollup — H15–H18 evidence index
  (verification/h19-rollup.md) with per-package verdicts (H15 PASS 5/6,
  H16/H17 partial-static evidence-in-PR #188/#187 with flips deferred,
  H18 PASS with gaps), H0–H14 reconciliation (H10–H12/H5 blockers
  superseded by merges #152/#160/#162), deferred-check deltas over h14
  §143, clean-clone oracle citation (BLOCKED for re-run), new-surface
  fixture inventory (probes/out + scripts, SHA-256), deferred scan cites,
  and the 700-task static review matrix.
```

Existing H18 draft lives in-file at `h18-ledger-audit.md:219-238`.

## Task 199 — static review matrix (all 700 tasks)

Computed from `agents/hermes.md` on this branch @ `383ed62` by grep (not
by hand): 70 blocks × 10 tasks, **74 checked / 626 unchecked** — unchanged
from h14's count at `f5c2503` (merges #152/#160/#162/#176/#177 added
evidence, not ticks; tick wave PR #182 is open and out of lane scope).

| Block | Tasks | Checked | Unchecked | Status |
|---|---|---|---|---|
| H0 | 1–10 | 10 | 0 | complete |
| H1 | 11–20 | 10 | 0 | complete |
| H2 | 21–30 | 10 | 0 | complete |
| H3 | 31–40 | 2 | 8 | in progress (31–35 + 37–38 blocked; 36/37 partial-static per week-one.md) |
| H4 | 41–50 | 10 | 0 | complete |
| H5 | 51–60 | 0 | 10 | open (server core MERGED #160; evidence not ticked) |
| H6 | 61–70 | 10 | 0 | complete |
| H7 | 71–80 | 9 | 1 | in progress (80 open; H17 itemizes the deficit in PR #187) |
| H8 | 81–90 | 3 | 7 | in progress (84–90 blocked on runtimes/targets) |
| H9 | 91–100 | 10 | 0 | complete |
| H10 | 101–110 | 0 | 10 | open (gateway hardening; server precondition since merged) |
| H11 | 111–120 | 0 | 10 | open (evidence MERGED #152; not ticked) |
| H12 | 121–130 | 0 | 10 | open (evidence MERGED #162; not ticked) |
| H13 | 131–140 | 0 | 10 | open (precondition met; no cross-surface file yet) |
| H14 | 141–150 | 0 | 10 | open (this file's predecessor; merged, not ticked) |
| H15 | 151–160 | 0 | 10 | open (evidence MERGED #177; not ticked) |
| H16 | 161–170 | 0 | 10 | open (evidence in PR #188) |
| H17 | 171–180 | 0 | 10 | open (evidence in PR #187) |
| H18 | 181–190 | 0 | 10 | open (evidence merged; not ticked) |
| H19 | 191–200 | 0 | 10 | open (this PR) |
| H20–H69 | 201–700 | 0 | 500 | open (backlog, not started) |

Derivation (reproducible):

```bash
git show HEAD:agents/hermes.md | grep -c '^- \[x\]'   # 74
git show HEAD:agents/hermes.md | grep -c '^- \[ \]'    # 626
# per-block: awk over '^## H<nn> ' headers, count '^- \[[x ]\]' until next header
```

Note: the lane prompt for task 199 says "all 250 tasks"; the lane file
now carries **700 tasks** (70 blocks; wave expansion), so the matrix
covers all 700.

## Task 200 — package acceptance matrix H15–H18

Acceptance per `agents/hermes.md` H19 preamble criteria (the lane's own
task text, §§H15–H18 quoted verbatim in method): each package's evidence
published with per-task verdicts and every unprobed path marked blocked.

| Package | Criterion (lane file) | Verdict | Basis |
|---|---|---|---|
| H15 gateway probes | probes vs fixture server + matrix published (151–153, 155–157, 160) | MET (minus 154) | h15: 5/6 PASS, 154 excluded by brief; contract-only-vs-probed table §157 |
| H15 scans | no-mock + secret audits for probe code (158–159) | NOT MET (deferred, cited) | branch-point clean cites only (h15:45-54); real runs belong to CI |
| H16 cron evidence | real fire cycle + catch-up + auth compare + cleanup + failure matrix + rollup (161–166, 169–170) | NOT MET (static subset; 161/163 BLOCKED, rest static) | h16 §§161–166,169–170 in PR #188; firing runtime absent |
| H16 scans | no-mock + secret audits (167–168) | NOT MET (deferred) | DEFERRED to CI/Buffy at #188 merge |
| H17 ACP evidence | replay map + coverage + error paths + redaction + freshness + BLOCKED list + failure matrix + rollup (171–176, 179–180) | MET-STATIC (evidence-in-PR) | h17 §§171–176,179–180 in PR #187; 6 methods honestly BLOCKED |
| H17 scans | no-mock + secret audits (177–178) | NOT MET (deferred) | DEFERRED to CI at #187 merge |
| H18 ledger + docs | reconcile + provenance + parse gate + counts + policy + links + oracle + stale rows + changelog + rollup (181–190) | MET (with 2 PROVENANCE date gaps + 105-row blocked class) | h18 per-task table (h18:244-255); gaps named, not fixed |

Package acceptance "every shipped surface has a real-client or real-job
test": still not met lane-wide — approval round trip (154), cron firing
(161), and six ACP methods (172) have no runtime evidence; gateway
probes assert the contract, not the merged Rust binary.

## Gaps

- H16/H17 verdicts in this file describe PR content (#188/#187 OPEN),
  not main. If either PR changes before merge, its rows here go stale —
  re-resolve blob SHAs in §195 against the merged commit.
- The per-file `file:line` cites point at the pinned layout; re-resolve
  against the tree before treating any as load-bearing (provenance rule).
- CHANGELOG.md untouched (Buffy); entry proposed in Task 198 above.
- `cargo fmt`/`clippy`/`test` Rust gates: not run — no Rust changes in
  this branch (one `.md` file). xtask scans DEFERRED per work order (§196).
