# H34 fourth verification rollup — H30–H33 index, reconciliation, matrices (tasks 341–350)

> **Executed confirmation (2026-12-06):**
> `verification/h33-h38-execution.md` supersedes every DEFERRED and
> test-gap verdict below with real run output.

Date: 2026-12-06. Lane: Hermes. Branch: `agent/hermes/h34-rollup` (from
`origin/main` at `383ed62`). Machine: macOS arm64 (macOS 27.0.1).
Static index only: no gate, probe, or oracle command executed in this
session (RULES §0.1); new surfaces cited from merged commits or open PR
branches, never re-run. One new file (`verification/h34-rollup.md`); no
crate, agent, or CHANGELOG edits.

Sources read: `verification/h14-rollup.md` (H0–H9 pattern),
`verification/h19-rollup.md` (H15–H18 pattern, OPEN PR #190, branch
`agent/hermes/h19-rollup` — cited as branch state, not merged),
`verification/redaction-wave2.md` (H30, merged via PR #173),
`verification/compatibility-notes-wave2.md` (H31, merged via PR #175),
`verification/h18-ledger-audit.md`, `verification/h32-harness.md` (OPEN
PR #189, branch `agent/hermes/h32-harness` — not merged),
`verification/h33-failure-modes.md` (OPEN PR #191, branch
`agent/hermes/h33-failure-modes` — not merged),
`verification/h9-gates-rerun.md`, `verification/status-matrix.md`,
`verification/known-gaps.md`, `verification/changelog-drafts.md`, and
`agents/hermes.md` (read-only; checkbox counts by grep, not by hand).

Open-PR rule (binding): PRs #182 (tick wave), #187, #188, #189, #190,
#191 are NOT merged. Every affected row is evidence-in-PR with flips
explicitly deferred — nothing from those branches is recorded as merged.

## Task 341 — H30–H33 rollup table

One row per package; verdict follows the evidence, citing file + line.

| Package | Evidence files | Verdict | One-line basis |
|---|---|---|---|
| H30 redaction wave two (301–310) | redaction-wave2.md (merged PR #173), probes/redaction-audit.py | PASS | 22 files scanned, all hard classes 0; 3 synthetic soft hits (session.json ×2, ide-client-session ×1); 20/20 parse re-run; no re-redaction needed (wave2:305-310) |
| H31 compatibility wave two (311–320) | compatibility-notes-wave2.md (merged PR #175) | PASS (with findings + BLOCKEDs) | server-real client shapes for ACP/gateway/cron; 8 BLOCKED claims (§315); 4 contract cross-check findings incl. replay 1024-vs-512 (§316); scans real-clean (§317/318); changelog PROPOSED (§320) |
| H32 oracle harness (321–330) | h32-harness.md — EVIDENCE-IN-PR #189 ONLY (branch `agent/hermes/h32-harness`, NOT on main) | STATIC-RECORDED, merge-deferred | venv pin 3.14.8 + preflight map + 6-step setup + 3 BLOCKED rows recorded; 327/328 scans DEFERRED with h14 branch-point clean cites; flip on #189 merge |
| H33 failure modes (331–340) | h33-failure-modes.md — EVIDENCE-IN-PR #191 ONLY (branch `agent/hermes/h33-failure-modes`, NOT on main) | STATIC-RECORDED, merge-deferred | gateway 6-mode table; cron/ACP deltas over H16 §169 / H17 §179; oracle precedent; snapshot matrix; 8-item BLOCKED list; 337/338 DEFERRED; flip on #191 merge |

H30 detail (merged): task 301–304 per-surface re-audits CLEAN (gateway 8
JSON, cron 7 JSON + 2 scripts, ACP 2 JSON, probes script); 305 matrix
 Totals 0/0/0/0/2 synth/1 synth/0; 306 no leaking fixtures, zero
BLOCKED-until-re-redacted; 307/308 no-mock + secret scans via h14
branch-point real runs + static `git grep` equivalents + redaction-audit.py
run (22 files, exit 0); 309 machine/date/pin header (macOS arm64,
2026-12-06, pin `a6d60ed`).

H31 detail (merged): 311 client-visible changes (ACP server exists, gateway
server core merged, cron core merged); 312 adapter wire examples from
committed fixtures; 313 deprecations none (rule: migration path lands here
first); 314 dated compatibility table; 315 eight BLOCKED claims (gateway
live-attach, ACP real-client, catalog contents, replay byte caps, teardown
probe, cron live-fire, leap-day TBD, protocolVersion/authMethods TBD);
316 nine MATCH cross-checks + 4 findings (replay bound, latest_seq, id
format note, ACP load payload type).

## Task 342 — reconciliation H0–H29 vs H30–H33

What changed since h14 (`f5c2503`) and h19 (branch state @ `383ed62`).

- h14 §142 H10–H12 BLOCKED rows ("PRs #160/#152/#162 in flight") are
  SUPERSEDED as blockers: all three merged 2026-12-06. Evidence on main
  (`h11-cron-hardening.md`, `acp-hardening*.md` + `acp-error-catalog.md`,
  `crates/hermes-gateway/src/server/`). Lane checkboxes still 0/10 each
  (task 349) — evidence merged, ticks pending (tick wave PR #182 OPEN).
- h14 H5 BLOCKED ("no H5 server") is SUPERSEDED: PR #160 merged the server
  core; H15 probes assert contract shapes via standalone fixture server.
  H5 verdict moves BLOCKED → PARTIAL (same as h19 §192); direct probe of
  the merged Rust binary remains the follow-up.
- h14 H13 BLOCKED (depends on H10–H12) precondition now MET (all three
  merged) but no cross-surface evidence file exists — H13 stays open, its
  blocker now the missing comparison file, not the missing inputs. H33
  snapshot matrix (evidence-in-PR #191) is the closest partial input.
- h14 H6 task-69 BLOCKED (no cron firing run) CONFIRMED still blocked:
  H31 §315 (cron live-fire BLOCKED) + H33 §336 item 4 (no dispatch/IO)
  record the same blocker. No contradiction.
- h14 H7 task-80 open (real-session evidence) NARROWED further: H31 §315
  (real ACP client BLOCKED) + H33 §336 items 5–6 (live-client + 6
  unimplemented methods + wire timeout + SDK TBDs). Deficit itemized,
  still open.
- h14 H3 31–38 BLOCKED CONFIRMED: H33 §336 item 1 re-records live
  429/timeout/cancel + latency as blocked; week-one.md (merged PR #176)
  36/37 PARTIAL-static stands. No live run anywhere in H30–H33.
- h14 H9 PASS (gates on clean clone) stands; task 344 re-cites it BLOCKED
  for re-execution here.
- h14 tasks 145/183 fixture counts (20 JSON) EXTENDED, not replaced: same
  20 files on main (task 345 re-walks); new surfaces are probes/out (5),
  the two wave files, and the two evidence-in-PR files.
- h19 (OPEN PR #190) deltas are ADOPTED as branch-state inputs, not merged
  facts: H16/H17 PARTIAL-STATIC rows stay merge-deferred (#187/#188 OPEN);
  H18 PASS with PROVENANCE date gaps stands (merged). Nothing in h19 is
  double-counted as main evidence.
- H30/H31 checkbox ticks (301–320) are evidence-in-PR #182 (tick wave,
  flips 141–160/181–190/301–320 + task 38): merged evidence, unticked
  boxes on main. Flips deferred to #182 merge (task 349).

## Task 343 — deferred checks: deltas since h14 + h19

h14 §143 and h19 §193 remain the base tables and are NOT duplicated. Only
deltas — new, changed, or superseded rows:

| Check (delta vs h14/h19 tables) | File | Owner lane | Unblock condition |
|---|---|---|---|
| Tick-wave flips 141–160/181–190/301–320 + 38 (NEW evidence-in-PR) | PR #182 `agent/hermes/evidence-tick-wave` | Hermes/Buffy (agents/ owned) | merge #182; boxes stay 0/10 on main until then |
| H30 307/308 xtask scans (WAS deferred pair; NOW real-run on merged tree) | redaction-wave2.md:131-164, compat-wave2 §317/318 | Hermes/CI | done — `scan-no-mock` + `scan-secrets` exit 0 at `07c0288`; CI re-runs at merge |
| H32 327/328 scans (NEW deferred pair) | h32 (PR #189) §§327–328 | CI/Buffy | merge #189, then recorded runs |
| H33 337/338 scans (NEW deferred pair) | h33 (PR #191) §337/338 | CI/Buffy | merge #191, then recorded runs |
| H31 §315 eight BLOCKED claims (NEW itemized) | compat-wave2.md:357-387 | Hermes H5/H7/cron lanes | live-attach probe; real ACP client; model catalog; byte-cap reconcile; leap-day upstream |
| H31 §316 findings 1/2/4 (NEW contract-vs-code deltas) | compat-wave2.md:389-462 | Gateway/ACP lanes | reconcile replay bound (1024 vs 512), latest_seq semantics, load payload type |
| H31 replay 512-frame follow-up (CHANGED: fix PR #186 OPEN) | PR #186 `agent/hermes/gw-replay-cap` | Hermes gateway lane | merge #186 (ring 512 to match contract §45) |
| H32 pin-bootstrap gap (CONFIRMS h14 H9 limitation) | h32 §§326/330, h9-gates-rerun.md:73-76 | Hermes lane / Buffy docs | documented bootstrap command for `.upstream-pin` |
| H18 PROVENANCE dates (UNCHANGED from h19 — still open) | h18:66-75 | Buffy (fixture docs) | one date line per file (acp + gateway) |
| H2 task-29 runtime comparison (UNCHANGED) | h2.md:95-100 | Hermes (H2) | agent execution + `hermes-cli` one-shot path |
| M1 live provider turn + disposable-DB session (UNCHANGED) | m1-status.md | Hermes (M1) | provider credentials + session write path |

## Task 344 — clean-clone oracle: BLOCKED (not executed)

No clean-clone run this session (RULES §0.1). Cited result, unchanged
from `verification/h9-gates-rerun.md` (merged via PR #140):

- Bare clean clone (no gitignored `.upstream-pin`): typed preflight
  failure `pin tree missing: …/.upstream-pin (No such file or directory
  (os error 2))`, `EXIT=2` (h9-gates-rerun.md:29-33).
- After read-only pin bootstrap: `525 passed, 6 skipped, 6 warnings in
  88.76s`, `EXIT=0` (h9-gates-rerun.md:48-57) — matches h0-h1.md 525/6.
- Verdict: PASS with named limitation — fresh clones need a manual pin
  bootstrap; gap recorded (h9-gates-rerun.md:73-76,162-163).
- Owner: CI/Buffy (bootstrap doc + clean-clone runner). H32 task 326
  re-records the same BLOCKED row with the same owner; no new blocker.

## Task 345 — fixture inventory for new surfaces

Walked on this worktree (`383ed62`), 2026-12-06. Committed 20 JSON
fixtures unchanged since h18 task-184 (same file list; no new fixtures
in H30–H33 — both waves audit existing fixtures, both evidence-in-PR
packages add zero fixtures).

| Surface | Files on main | Count |
|---|---|---|
| `fixtures/` root (prompt/provider/tool) | 3 JSON + PROVENANCE.md | 3 cases (parts/messages/calls shape) |
| `fixtures/acp/` | 2 JSON + PROVENANCE.md | 5 steps entries |
| `fixtures/cron/` | 7 JSON + local-job.sh + local-job.command.txt + PROVENANCE.md | 50 cases |
| `fixtures/gateway/` | 8 JSON + PROVENANCE.md | 30 (cases + frames) |
| **Total fixtures** | | **20 JSON, 85 cases** |
| `probes/` scripts (H15 + H30 tooling) | gw_probe_server.py, probe_151/152/153/155/156 (5), redaction-audit.py | 7 scripts |
| `probes/out/` (H15 evidence) | probe_151_handshake, 152_session, 153_prompt, 155_unknown_method, 156_reconnect (.out) | 5 outputs |
| H30/H31 scope files (merged) | redaction-wave2.md, compatibility-notes-wave2.md | 2 |
| H32/H33 scope files (evidence-in-PR, NOT on main) | h32-harness.md (#189), h33-failure-modes.md (#191) | 2 (branch-only) |
| H34 scope file | h34-rollup.md (this file) | 1 (this PR) |

SHA-256 re-verification: wave-two session re-computed all 17 wave-two
fixture hashes identical to the h18 table (redaction-wave2.md:30-33).
No fixture bytes changed under H30–H33.

## Task 346 — no-mock audit: DEFERRED

Not run here (RULES §0.1; docs-only PR, zero new Rust). Standing cites:

- Last real run on this tree's content: `cargo run -q -p xtask --
  scan-no-mock` → `no-mock scan: clean`, `EXIT_NO_MOCK=0`
  (h14-rollup.md:208-217 @ `f5c2503`; identical tree content to H30/H31
  bases `07c0288`).
- Also clean on the h9 clean clone (h9-gates-rerun.md:85-86,103) and
  re-cited clean in H31 §317 (real run 2026-12-05 @ `07c0288`).
- Scanner scope: `crates/**/*.rs` patterns `todo!\(|unimplemented!\(`
  and `panic!("(not implemented|unimplemented|todo)` (`main.rs:181-208`).
- This file adds zero Rust, so no new scan surface. Rerun belongs to
  CI/Buffy at merge time. Same DEFERRED shape as H32 §328, H33 §337/338.

## Task 347 — secret scan: DEFERRED

Not run here (RULES §0.1; no secrets touched or committed, RULES §3).
Standing cites:

- Last real run on this tree's content: `cargo run -q -p xtask --
  scan-secrets` → `secret scan: clean`, `EXIT_SECRETS=0`
  (h14-rollup.md:214-216 @ `f5c2503`).
- Also clean on the h9 clean clone (h9-gates-rerun.md:82-84,103) and
  re-cited clean in H31 §318 (real run 2026-12-05 @ `07c0288`).
- Fixture-focused scan: `python3 verification/probes/redaction-audit.py`
  → all hard classes clean, 22 files, EXIT=0 (redaction-wave2.md:21-35,
  real run this wave's session).
- Scanner scope: tracked-`.env` check + `git grep -nEI` key patterns
  (PEM, AKIA, ghp_, gho_, xox, sk-) with named exclusions
  (`main.rs:126-179`). Rerun belongs to CI/Buffy at merge time.

## Task 348 — changelog entry: PROPOSED (in-file, Buffy owns CHANGELOG.md)

`CHANGELOG.md` untouched (Buffy-owned). Proposed entry for
`## [Unreleased]` → `### Added`:

```markdown
- Fourth verification rollup (verification/h34-rollup.md, tasks 341–350):
  H30–H33 evidence index (redaction wave two CLEAN, compat wave two with
  findings + BLOCKEDs, H32 harness + H33 failure modes as evidence-in-PR
  #189/#191), H0–H29 reconciliation (H10–H12/H5 blockers superseded by
  merges; H13 precondition met; ticks deferred to #182), deferred-check
  deltas, clean-clone BLOCKED cite, fixture inventory (20 JSON / 85
  cases / probes 5 out + 7 scripts), DEFERRED scans with branch-point
  clean cites, and H0–H34 static + acceptance matrices.
```

H30/H31 package entries already proposed in their wave files
(redaction-wave2 task 310 rollup; compat-wave2 §320); this entry covers
only the rollup layer.

## Task 349 — static review matrix (all blocks H0–H34; lane carries 700)

Computed from `agents/hermes.md` on this worktree (@ `383ed62`) by grep,
not by hand: **74 checked / 626 unchecked** (lane total 700).

| Block | Tasks | Checked | Unchecked | Status |
|---|---|---|---|---|
| H0 | 1–10 | 10 | 0 | complete |
| H1 | 11–20 | 10 | 0 | complete |
| H2 | 21–30 | 10 | 0 | complete |
| H3 | 31–40 | 2 | 8 | in progress (31–38 blocked: live runtime + credentials) |
| H4 | 41–50 | 10 | 0 | complete |
| H5 | 51–60 | 0 | 10 | open (server merged #160; probes static; ticks in #182 scope? no — H5 unticked) |
| H6 | 61–70 | 10 | 0 | complete |
| H7 | 71–80 | 9 | 1 | in progress (80 open: real-session evidence) |
| H8 | 81–90 | 3 | 7 | in progress (84–90 blocked on runtimes) |
| H9 | 91–100 | 10 | 0 | complete |
| H10 | 101–110 | 0 | 10 | open (evidence merged; ticks pending, not in #182) |
| H11 | 111–120 | 0 | 10 | open (evidence merged; ticks pending, not in #182) |
| H12 | 121–130 | 0 | 10 | open (evidence merged; ticks pending, not in #182) |
| H13 | 131–140 | 0 | 10 | open (precondition met; no evidence file) |
| H14 | 141–150 | 0 | 10 | open on main (evidence merged #167; ticks evidence-in-PR #182) |
| H15 | 151–160 | 0 | 10 | open on main (evidence merged #177; 9/10 ticks evidence-in-PR #182, 154 stays open) |
| H16 | 161–170 | 0 | 10 | open (evidence-in-PR #188) |
| H17 | 171–180 | 0 | 10 | open (evidence-in-PR #187) |
| H18 | 181–190 | 0 | 10 | open on main (evidence merged #158; ticks evidence-in-PR #182) |
| H19 | 191–200 | 0 | 10 | open (rollup evidence-in-PR #190) |
| H20–H29 | 201–300 | 0 | 100 | open (backlog, not started) |
| H30 | 301–310 | 0 | 10 | open on main (evidence merged #173; ticks evidence-in-PR #182) |
| H31 | 311–320 | 0 | 10 | open on main (evidence merged #175; ticks evidence-in-PR #182) |
| H32 | 321–330 | 0 | 10 | open (evidence-in-PR #189) |
| H33 | 331–340 | 0 | 10 | open (evidence-in-PR #191) |
| H34 | 341–350 | 0 | 10 | open (this PR) |
| H35–H69 | 351–700 | 0 | 350 | open (lane backlog) |

Derivation (reproducible):

```bash
grep -c '^- \[x\]' agents/hermes.md   # 74
grep -c '^- \[ \]' agents/hermes.md   # 626
# per-block: split on '^## H<nn> ' headers, count '^- \[[x ]\]' to next header
```

Note: h14 said "all 200 tasks"; the lane file now carries 700
(wave-three expansion). Matrix covers H0–H34 in rows, all 700 in totals.
Tick wave PR #182 (OPEN) would move 74 → 124 on merge (50 flips: 38 +
H14 + H15∖154 + H18 + H30 + H31); not counted here.

## Task 350 — package acceptance matrix

Acceptance per `agents/hermes.md` H14 preamble: "the oracle is
reproducible, fixtures are clean, and every shipped surface has a
real-client or real-job test."

| Package | Acceptance criterion | Verdict | Basis |
|---|---|---|---|
| H0 oracle harness | one documented command; tests run + recorded | MET | h0-h1.md:11-13 — `oracle all` exit 0, 525/6 |
| H1 fixtures/redaction | capture w/o HTTP, redact, scan clean | MET | h0-h1.md:14-20; fixtures/PROVENANCE.md |
| H2 rust-vs-oracle | first-differing-field report, no side patched | MET | h2.md:10-21,30 |
| H3 live evidence | real provider turns recorded | NOT MET (2/10) | 31–38 blocked: no runtime, no credentials (§342) |
| H4 gateway contract | protocol frozen + golden fixtures + compat test | MET (contract half) | gateway-contract.md:7-16; 8 fixtures; test 48 execution deferred |
| H5 gateway server | listener/sessions/reconnect tests | PARTIAL | server core merged (#160); contract-shape probes only (H15); Rust-binary probe open |
| H6 cron | schema frozen, real job fires | PARTIAL | contract FROZEN; core merged; live-fire blocked (§342) |
| H7 ACP | method surface + client fixture tests | PARTIAL | surface frozen + server merged; task 80 open (§342) |
| H8 security/perf | log audits + measured perf | PARTIAL (3/10) | 81–83 CLEAN; 84–90 blocked on runtimes |
| H9 release evidence | gates run on clean clone; matrix + gaps published | MET | h9-gates-rerun.md:73,103,138 — 97/98/100 PASS; one recorded test-only flake |
| H10 gateway hardening | frames/auth/latency/cleanup measured | NOT TICKED (evidence merged) | server-core + hardening merged; boxes 0/10, ticks pending |
| H11 cron hardening | overlap/catch-up/TZ/history-caps/persistence | NOT TICKED (evidence merged) | h11-cron-hardening.md merged; boxes 0/10 |
| H12 ACP hardening | renegotiation/cancel/disconnect/transcript/catalog | NOT TICKED (evidence merged) | acp-hardening*.md + catalog merged; boxes 0/10 |
| H13 cross-surface | auth/redaction/shutdown compare + failure matrix | NOT MET | precondition met; no evidence file; H33 matrix partial input (PR) |
| H14 rollup | evidence index + deferred inventory + matrices | MET (evidence) / TICKS DEFERRED | h14-rollup.md merged #167; ticks evidence-in-PR #182 |
| H15 gateway probes | real-TCP contract-shape probes recorded | MET 9/10 (evidence) / TICKS DEFERRED | h15 merged #177 (154 excluded); ticks evidence-in-PR #182 |
| H16 cron runtime | firing/auth/compare/failure evidence | EVIDENCE-IN-PR (#188) | flip on merge |
| H17 ACP runtime | replay/coverage/failure evidence | EVIDENCE-IN-PR (#187) | flip on merge |
| H18 ledger/docs | ledger recount + PROVENANCE + parse gate | MET (evidence) / TICKS DEFERRED | h18-ledger-audit.md merged; 2 date gaps named; ticks in #182 |
| H19 second rollup | H15–H18 index + deltas + matrix | EVIDENCE-IN-PR (#190) | flip on merge |
| H20–H29 | probe waves + ledger automation + rollups | NOT STARTED | backlog (0/100) |
| H30 redaction wave two | re-audit + matrix + scans + rollup | MET (evidence) / TICKS DEFERRED | redaction-wave2.md merged #173; ticks in #182 |
| H31 compat wave two | notes + table + BLOCKEDs + cross-check + scans | MET (evidence) / TICKS DEFERRED | compat-wave2.md merged #175; ticks in #182 |
| H32 harness | preflight map + setup doc + rollup | EVIDENCE-IN-PR (#189) | flip on merge |
| H33 failure modes | per-surface tables + snapshot matrix | EVIDENCE-IN-PR (#191) | flip on merge |
| H34 fourth rollup | this file: index + reconciliation + matrices | PUBLISHED (this PR) | boxes flip by integrator after merge |

Headline acceptance ("every shipped surface has a real-client or
real-job test"): NOT MET yet — gateway live-attach, ACP task 80, cron
live-fire remain the open thirds (H31 §315, H33 §336). Nothing invented;
every PASS above names its merged evidence, every deferral names its PR.
