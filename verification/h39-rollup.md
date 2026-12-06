# H39 fifth verification rollup — H35–H38 index, reconciliation, matrices (tasks 391–400)

> **Executed correction (2026-12-06):** H35 now has an executed evidence
> file and the H35–H38 rows below are superseded by
> `verification/h39-h43-execution.md` plus the addendum at the end of this
> file. Lane after tasks 383–432: **299 checked / 401 unchecked**.

Date: 2026-12-06. Lane: Hermes. Branch: `agent/hermes/h39-rollup` (from
`origin/main` at `383ed62`). Machine: macOS arm64 (macOS 27.0.1).
Static index only: no gate, probe, or oracle command executed in this
session; new surfaces cited from their open PR branches, never re-run.
One new file (`verification/h39-rollup.md`); no crate, agent, or
CHANGELOG edits.

Sources read: `verification/h14-rollup.md` (H0–H9 pattern),
`verification/h19-rollup.md` (H15–H18 pattern, OPEN PR #190, branch
`agent/hermes/h19-rollup` — cited as branch state, not merged),
`verification/h34-rollup.md` (H30–H33 pattern, OPEN PR #205, branch
`agent/hermes/h34-rollup` — cited as branch state, not merged),
`verification/h36-gateway-edges.md` (OPEN PR #211, branch
`agent/hermes/h36-gw-edges`), `verification/h37-cron-edges.md` (OPEN PR
#210, branch `agent/hermes/h37-cron-edges`),
`verification/h38-acp-edges.md` (OPEN PR #212, branch
`agent/hermes/h38-acp-edges`), `verification/h9-gates-rerun.md`,
`verification/status-matrix.md`, `verification/known-gaps.md`,
`verification/changelog-drafts.md`, fixture PROVENANCE files, and
`agents/hermes.md` (read-only; checkbox counts by grep, not by hand).

Open-PR rule (binding): PRs #190, #205, #210, #211, #212 are NOT merged
(all state OPEN, verified via `gh pr view` 2026-12-06; heads
`agent/hermes/h19-rollup`, `agent/hermes/h34-rollup`,
`agent/hermes/h37-cron-edges`, `agent/hermes/h36-gw-edges`,
`agent/hermes/h38-acp-edges`). Every affected row is evidence-in-PR
with flips explicitly deferred — nothing from those branches is
recorded as merged.

## Task 391 — H35–H38 rollup table

One row per package; verdict follows the evidence, citing file + line
(branch files cited as `pr-<n>:path:line`).

| Package | Evidence files | Verdict | One-line basis |
|---|---|---|---|
| H35 oracle compat wave (351–360) | (none — no file, no PR) | NOTHING-TO-ROLLUP | pin still `a6d60ed…` on main (all 4 PROVENANCE files); no newer pin; tasks 351–360 need a pin delta that does not exist (§391 detail) |
| H36 gateway edges (361–370) | h36-gateway-edges.md — EVIDENCE-IN-PR #211 ONLY (branch `agent/hermes/h36-gw-edges`, NOT on main) | STATIC-RECORDED, merge-deferred | version GAP-by-design (§361); 4001/4000 wired-untested (§362/365); interrupt PARTIAL (§363); echo-deny PASS + binding follow-up (§364); 367/368 DEFERRED; replay-cap #186 OPEN (§370); flip on #211 merge |
| H37 cron edges (371–380) | h37-cron-edges.md — EVIDENCE-IN-PR #210 ONLY (branch `agent/hermes/h37-cron-edges`, NOT on main) | STATIC-RECORDED, merge-deferred | 5 malformed → `InvalidSchedule` static (§371); DST fold fixture-mapped (§372); skip/queue pinned, replace named non-option (§373); classify boundaries + 9 fixture cases (§374); 375 BLOCKED; 377/378 DEFERRED; flip on #210 merge |
| H38 ACP edges (381–390) | h38-acp-edges.md — EVIDENCE-IN-PR #212 ONLY (branch `agent/hermes/h38-acp-edges`, NOT on main) | STATIC-RECORDED, merge-deferred | init PERMISSIVE finding (§381); close PASS (§382); cancel PASS (§383); 5 deny verdicts PASS (§384); replay map static (§385); 387/388 DEFERRED; advertised-but-unimplemented list (§390); flip on #212 merge |

H35 detail (why nothing-to-rollup): tasks 351–360 are the oracle
compat wave — record pass/fail on the newest pinned module set (351),
diff fixture inventory against the previous pin (352), version-skew
note (353), redaction over new fields (354), compat table snapshot
(355), secret/no-mock audits (356/357), publish (358), limits (359),
changelog (360). Every task takes a pin delta as input. On main @
`383ed62` the pin is unchanged: `fixtures/PROVENANCE.md`,
`fixtures/acp/PROVENANCE.md`, `fixtures/cron/PROVENANCE.md`, and
`fixtures/gateway/PROVENANCE.md` all still pin upstream Hermes Agent
`a6d60ed…` (`09c3003d…` appears only as the older base); `git log`
on `verification/fixtures/` shows no fixture change since the freeze
commits. No new pin → no new inputs → no evidence file, no PR, no
rows beyond this record. If upstream re-pins, H35 unblocks as a whole.

H36 detail (branch-only): 361 GAP-by-design (contract §46 frozen: no
version field; `grep version` over server/ → 0); 362 CODE WIRED, TEST
GAP (4001 at mod.rs:452-453 + 6 more sites, zero test hits);
363 PARTIAL (idle `:167` + disconnect-reap `:315` tested,
running-interrupt unwitnessed — synchronous echo handler); 364 PASS
for echo (`EchoTurnHandler` mod.rs:164-167 takes no provider handle)
+ real-binding follow-up; 365 error table (−32700/−32600/−32601
tested; 4000/4001 wired-untested; −32602 N/A; 4064/5035
contract-only); 366 snapshot table; 367/368 DEFERRED with h14 cites;
369 deferred probe/pytest/scan commands; 370 six limits (replay-cap
diverge, 4000/4001 silence, running-interrupt, approval round trip,
version pass-through, static-only).

H37 detail (branch-only): 371 five malformed inputs →
`CronError::InvalidSchedule` (error.rs:17-25, parse.rs sites, tests.rs
cites); 372 DST fold (`candidates` tz.rs:42-103, 4 next-fire cases +
interval-elapsed 6-start case); 373 skip/queue/replace (TTL 300/skew
60/headroom 3/floor 30m/tick 60s; replace named non-option per
contract:184-227); 374 classify (`|late| ≤ 300` on_time, `≤ grace`
late, else catch_up; 9 fixture cases + boundary tests); 375 BLOCKED
(needs cron runtime; owner CI/Buffy); 376 edge table (18 rows);
377/378 DEFERRED with h14 cites; 379 deferred commands; 380 six
limits (leap-day TBD, no live fire, drift thread later, replace
divergence, Rust-stricter parse, naive-stamp UTC fallback).

H38 detail (branch-only): 381 PERMISSIVE finding (init echoes unknown
`protocolVersion`, mod.rs:265-267; no reject path; tests assert echo
only); 382 PASS static (close = `sessions.remove`, mod.rs:486-488;
tests mod.rs:962/1040, server_core.rs:436); 383 PASS static
(transport-owned cancel, `prompt_turn` polls `ctx.cancelled()`;
tests mod.rs:893/1138, turn.rs:235, server_core.rs:375); 384 PASS
static (5 fail-closed verdicts, permission.rs:70-95, fixture steps,
tests permission.rs:158-215); 385 replay map static (4 test cites,
execution deferred); 386 edge table; 387/388 DEFERRED with h14 cites;
389 deferred commands; 390 four risks (advertised-but-unimplemented,
settings constants-only, no real client, threaded-cancel race).

## Task 392 — reconciliation H0–H34 vs H35–H38

What changed since h34 (@ `383ed62`, branch state); what is
superseded. h34 §342 stands unless noted below.

- H35 contributes nothing (§391): no h34 row is superseded, extended,
  or confirmed by it — the pin, fixture bytes, and oracle counts it
  would diff are byte-identical to what h34 §345 inventoried.
- h34 §342 "H32/H33 evidence-in-PR" rows are UNCHANGED in kind, new in
  members: H36/H37/H38 join H16/H17/H19/H32/H33 as evidence-in-PR
  (all OPEN: #211/#210/#212 alongside #188/#187/#190/#189/#191).
  Nothing from any of them is double-counted as main evidence.
- h34 H31 §316 finding "replay 1024-vs-512" CONFIRMED still open by
  h36 §370: `REPLAY_BUFFER_MAX = 1024` (mod.rs:51) vs frozen
  contract §45 `_REPLAY_BUFFER_MAX = 512` DIVERGE stands; fix lives
  only on PR #186 (`73c192d`, merge-base false = UNMERGED). NEW
  precision vs h34: the module doc still claims 512 semantics
  (mod.rs:20-22), and the FixtureServer keeps 512, so a conformance
  run stays BLOCKED on #186 (or a 1024-aware probe).
- NEW gaps vs h34, from h36's error table (§362/365): typed `4000`
  (CONTRACT_VIOLATION, 10 dispatch sites) and `4001`
  (SESSION_NOT_FOUND, 7 sites) are CODE WIRED with ZERO committed
  tests asserting either. h34's deferred tables never named these;
  a dispatch regression there is silent until CI or a new test.
  Owner: Hermes gateway lane (one-line `session.resume` unknown-sid
  → `4001` test closes the 4001 half).
- NEW gap vs h34, from h36 §361: there is no protocol-version field
  anywhere (contract §46 frozen, zero Rust hits) — unknown versions
  are accepted and ignored, and any future upstream version field
  silently passes through. Re-check §46 per pin (contract's own rule).
- NEW gap vs h34, from h36 §363: running-turn interrupt is
  unwitnessed (synchronous echo handler makes `running == true`
  unobservable); risk transfers to the TurnHandler-binding PR (needs
  a blocking handler + concurrent interrupt test). Narrower than
  h34's standing "Rust-binary probe open" line.
- NEW gaps vs h34, from h38 §381 + §390 as an itemized list (h34 §342
  knew H17's six unimplemented methods only as a PR-cited deficit;
  h38 pins them to committed lines on main): (1) init PERMISSIVE —
  unknown `protocolVersion` echoed, no typed reject, hardening owner
  unassigned; (2) `session/resume`, `session/fork`, `session/list`
  ADVERTISED in `agentCapabilities` (mod.rs:278-283) but
  UNIMPLEMENTED — dispatch (mod.rs:246-253) falls through to
  `-32601`, so a trusting client gets METHOD_NOT_FOUND; (3) session
  settings methods (`set_model`/`set_mode`/`set_config_option`)
  constants-only (`lib.rs:54-59`), no handler; `session/cancel`
  arrives as a notification and every notification is
  accepted-and-ignored (mod.rs:231-235) — cancel works only via a
  threaded transport holding a `TurnContext` clone; (4) real-client
  session still H17's scope (PR #187 OPEN), threaded-cancel race
  H22's (PR #202 OPEN).
- h34 H6 task-69 BLOCKED (no cron firing run) CONFIRMED still
  blocked: h37 §375 re-records the same BLOCKED row (owner CI/Buffy)
  and §380 item 2 scopes one-shot/ledger/backstop as
  scheduler/ledger-package scenarios. No contradiction.
- h34 H7 task-80 open (real-session evidence) NARROWED further: h38
  maps 4 replay tests statically (§385) but execution is deferred,
  and §390 items 3–4 name the live-client + threaded-race halves.
  Still open.
- h34 H3 31–38 BLOCKED CONFIRMED: h37 §380 (no live fire) + h38 §390
  (no real client) re-record the same blocker. No live run anywhere
  in H35–H38.
- h34 H9 PASS (gates on clean clone) stands; task 394 re-cites it
  BLOCKED for re-execution here.
- h34 tasks 345/195 fixture counts (20 JSON, 85 cases) EXTENDED, not
  replaced: same 20 files on main (task 395 re-walks); H35–H38 add
  zero fixtures — three prose files only, all branch-only.
- H30/H31/H32/H33/H34 checkbox ticks remain evidence-in-PR or open
  (task 399) — merged evidence ≠ ticked boxes, same rule as h34.

## Task 393 — deferred checks: deltas since h14 + h19 + h34

h14 §143, h19 §193, and h34 §343 remain the base tables and are NOT
duplicated. Only deltas — new, changed, or superseded rows:

| Check (delta vs prior tables) | File | Owner lane | Unblock condition |
|---|---|---|---|
| H36 367/368 scans (NEW deferred pair) | h36 §§367–368 (PR #211) | CI/Buffy | merge #211, then recorded runs |
| H37 377/378 scans (NEW deferred pair) | h37 §§377–378 (PR #210) | CI/Buffy | merge #210, then recorded runs |
| H38 387/388 scans (NEW deferred pair) | h38 §§387–388 (PR #212) | CI/Buffy | merge #212, then recorded runs |
| H37 375 cron live-fire evidence (NEW BLOCKED row, owner named) | h37 §375 (PR #210) | CI/Buffy | cron runtime + `cargo test -p hermes-cron` on clean checkout |
| H38 381 init version-reject (NEW hardening proposal) | h38 §381 (PR #212) | Hermes ACP lane (unassigned — integrator to name) | typed-reject rule + test for unknown `protocolVersion` |
| H38 390.1–2 advertised-but-unimplemented (NEW itemized) | h38 §390 (PR #212) | Hermes ACP lane | resume/fork/list + settings handlers, or stop advertising |
| H36 4000/4001 tests (NEW test gap) | h36 §§362/365 (PR #211) | Hermes gateway lane | one `4001` test + one `4000` test in `server_core.rs` |
| H36 running-interrupt witness (NEW, narrowed) | h36 §363 (PR #211) | Hermes gateway lane (TurnHandler binding) | blocking handler + concurrent interrupt test |
| H31/H36 replay-cap fix (UNCHANGED: PR #186 still OPEN) | PR #186 `agent/hermes/gw-replay-cap` | Hermes gateway lane | merge #186 (ring 512 to match contract §45) |
| Tick-wave flips (UNCHANGED: PR #182 still OPEN) | PR #182 `agent/hermes/evidence-tick-wave` | Hermes/Buffy (agents/ owned) | merge #182; boxes stay as task 399 on main until then |
| H35 wave (NOT APPLICABLE — no pin change) | (no file) | Hermes H35 slice | upstream re-pin producing a fixture delta |
| H2 task-29 runtime comparison (UNCHANGED) | h2.md:95-100 | Hermes (H2) | agent execution + `hermes-cli` one-shot path |
| M1 live provider turn + disposable-DB session (UNCHANGED) | m1-status.md | Hermes (M1) | provider credentials + session write path |
| H18 PROVENANCE dates (UNCHANGED from h19/h34 — still open) | h18:66-75 | Buffy (fixture docs) | one date line per file (acp + gateway) |

## Task 394 — clean-clone oracle: BLOCKED (not executed)

No clean-clone run this session (static index; owner CI/Buffy).
Cited result, unchanged from `verification/h9-gates-rerun.md`
(merged via PR #140):

- Bare clean clone (no gitignored `.upstream-pin`): typed preflight
  failure `pin tree missing: …/.upstream-pin (No such file or
  directory (os error 2))`, `EXIT=2` (h9-gates-rerun.md:29-33).
- After read-only pin bootstrap: `525 passed, 6 skipped, 6 warnings
  in 88.76s`, `EXIT=0` (h9-gates-rerun.md:48-57) — matches h0-h1.md
  525/6.
- Verdict: PASS with named limitation — fresh clones need a manual
  pin bootstrap; gap recorded (h9-gates-rerun.md:73-76,162-163).
- H32 task 326 + H37 task 375 re-record the same BLOCKED row with
  the same owner; no new blocker.

## Task 395 — fixture inventory for new surfaces

Walked on this worktree (`383ed62`), 2026-12-06. Committed 20 JSON
fixtures unchanged since h18 task-184 (same file list; H35–H38 add
zero fixtures — the two wave files of H30/H31 audited existing
fixtures, and H36/H37/H38 are prose-only edge files).

| Surface | Files on main | Count |
|---|---|---|
| `fixtures/` root (prompt/provider/tool) | 3 JSON + PROVENANCE.md | 3 cases (parts/messages/calls shape) |
| `fixtures/acp/` | 2 JSON + PROVENANCE.md | 5 steps entries |
| `fixtures/cron/` | 7 JSON + local-job.sh + local-job.command.txt + PROVENANCE.md | 50 cases |
| `fixtures/gateway/` | 8 JSON + PROVENANCE.md | 30 (cases + frames) |
| **Total fixtures** | | **20 JSON, 85 cases** |
| H36 scope file (evidence-in-PR, NOT on main) | h36-gateway-edges.md (#211) | 206 lines |
| H37 scope file (evidence-in-PR, NOT on main) | h37-cron-edges.md (#210) | 210 lines |
| H38 scope file (evidence-in-PR, NOT on main) | h38-acp-edges.md (#212) | 198 lines |
| H35 scope files | (none) | 0 |
| H39 scope file | h39-rollup.md (this file) | 1 (this PR) |

New prose total: 614 lines across 3 branch-only files (206 + 210 +
198). No fixture bytes changed under H35–H38; no new probe scripts,
no new outputs (H37 §375 / H38 §389 commands all deferred).

## Task 396 — no-mock audit: DEFERRED

Not run here (static index; docs-only PR, zero new Rust). Standing
cites:

- Last real run on this tree's content: `cargo run -q -p xtask --
  scan-no-mock` → `no-mock scan: clean`, `EXIT_NO_MOCK=0`
  (h14-rollup.md:208-217 @ `f5c2503`; identical tree content to the
  H30/H31 bases `07c0288`).
- Also clean on the h9 clean clone (h9-gates-rerun.md:85-86,103) and
  re-cited clean in H31 §317 (real run 2026-12-05 @ `07c0288`).
- Scanner scope: `crates/**/*.rs` patterns `todo!\(|unimplemented!\(`
  and `panic!"(not implemented|unimplemented|todo)` (`main.rs:181-208`).
- This file adds zero Rust, so no new scan surface. Rerun belongs to
  CI/Buffy at merge time. Same DEFERRED shape as H32 §328, H33
  §337/338, H36 §367, H37 §377, H38 §387.

## Task 397 — secret scan: DEFERRED

Not run here (no secrets touched or committed). Standing cites:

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

## Task 398 — changelog entry: PROPOSED (in-file, Buffy owns CHANGELOG.md)

`CHANGELOG.md` untouched (Buffy-owned). Proposed entry for
`## [Unreleased]` → `### Added`:

```markdown
- Fifth verification rollup (verification/h39-rollup.md, tasks 391–400):
  H35–H38 evidence index (H35 nothing-to-rollup, pin unchanged at
  a6d60ed; H36 gateway + H37 cron + H38 ACP edges as evidence-in-PR
  #211/#210/#212), H0–H34 reconciliation (replay-cap diverge stands;
  4000/4001 wired-untested, init-permissive, and
  advertised-but-unimplemented as NEW gaps), deferred-check deltas,
  clean-clone BLOCKED cite, new-surface inventory (614 prose lines,
  zero fixtures), DEFERRED scans with branch-point clean cites, and
  H0–H39 static + acceptance matrices.
```

H36/H37/H38 package entries live in their own edge files (§§369/379
publish notes); this entry covers only the rollup layer.

## Task 399 — static review matrix (all blocks H0–H39; lane carries 700)

Computed from `agents/hermes.md` on this worktree (@ `383ed62`) by
grep, not by hand: **74 checked / 626 unchecked** (lane total 700).

| Block | Tasks | Checked | Unchecked | Status |
|---|---|---|---|---|
| H0 | 1–10 | 10 | 0 | complete |
| H1 | 11–20 | 10 | 0 | complete |
| H2 | 21–30 | 10 | 0 | complete |
| H3 | 31–40 | 2 | 8 | in progress (31–38 blocked: live runtime + credentials) |
| H4 | 41–50 | 10 | 0 | complete |
| H5 | 51–60 | 0 | 10 | open (server merged #160; probes static; ticks pending) |
| H6 | 61–70 | 10 | 0 | complete |
| H7 | 71–80 | 9 | 1 | in progress (80 open: real-session evidence) |
| H8 | 81–90 | 3 | 7 | in progress (84–90 blocked on runtimes) |
| H9 | 91–100 | 10 | 0 | complete |
| H10 | 101–110 | 0 | 10 | open (evidence merged; ticks pending) |
| H11 | 111–120 | 0 | 10 | open (evidence merged; ticks pending) |
| H12 | 121–130 | 0 | 10 | open (evidence merged; ticks pending) |
| H13 | 131–140 | 0 | 10 | open (precondition met; no evidence file) |
| H14 | 141–150 | 0 | 10 | open on main (evidence merged #167; ticks evidence-in-PR #182) |
| H15 | 151–160 | 0 | 10 | open on main (evidence merged #177; 9/10 ticks evidence-in-PR #182, 154 stays open) |
| H16 | 161–170 | 0 | 10 | open (evidence-in-PR #188) |
| H17 | 171–180 | 0 | 10 | open (evidence-in-PR #187) |
| H18 | 181–190 | 0 | 10 | open on main (evidence merged; ticks evidence-in-PR #182) |
| H19 | 191–200 | 0 | 10 | open (rollup evidence-in-PR #190) |
| H20–H29 | 201–300 | 0 | 100 | open (backlog/probe waves, not started) |
| H30 | 301–310 | 0 | 10 | open on main (evidence merged #173; ticks evidence-in-PR #182) |
| H31 | 311–320 | 0 | 10 | open on main (evidence merged #175; ticks evidence-in-PR #182) |
| H32 | 321–330 | 0 | 10 | open (evidence-in-PR #189) |
| H33 | 331–340 | 0 | 10 | open (evidence-in-PR #191) |
| H34 | 341–350 | 0 | 10 | open (rollup evidence-in-PR #205) |
| H35 | 351–360 | 0 | 10 | open (nothing-to-rollup: no pin change; unblocks on re-pin) |
| H36 | 361–370 | 0 | 10 | open (edge evidence-in-PR #211) |
| H37 | 371–380 | 0 | 10 | open (edge evidence-in-PR #210) |
| H38 | 381–390 | 0 | 10 | open (edge evidence-in-PR #212) |
| H39 | 391–400 | 0 | 10 | open (this PR) |
| H40–H69 | 401–700 | 0 | 300 | open (lane backlog) |

Derivation (reproducible):

```bash
grep -c '^- \[x\]' agents/hermes.md   # 74
grep -c '^- \[ \]' agents/hermes.md   # 626
# per-block: split on '^## H<nn> ' headers, count '^- \[[x ]\]' to next header
```

Note: the lane prompt for task 399 says "all 400 tasks"; the lane
file now carries **700 tasks** (70 blocks; wave expansion, same note
as h34 §349). Matrix covers H0–H39 in rows, all 700 in totals. Tick
wave PR #182 (OPEN) would move 74 → 124 on merge (50 flips: 38 +
H14 + H15∖154 + H18 + H30 + H31); not counted here.

## Task 400 — package acceptance matrix

Acceptance per `agents/hermes.md` H14 preamble: "the oracle is
reproducible, fixtures are clean, and every shipped surface has a
real-client or real-job test."

| Package | Acceptance criterion | Verdict | Basis |
|---|---|---|---|
| H0 oracle harness | one documented command; tests run + recorded | MET | h0-h1.md:11-13 — `oracle all` exit 0, 525/6 |
| H1 fixtures/redaction | capture w/o HTTP, redact, scan clean | MET | h0-h1.md:14-20; fixtures/PROVENANCE.md |
| H2 rust-vs-oracle | first-differing-field report, no side patched | MET | h2.md:10-21,30 |
| H3 live evidence | real provider turns recorded | NOT MET (2/10) | 31–38 blocked: no runtime, no credentials (§392) |
| H4 gateway contract | protocol frozen + golden fixtures + compat test | MET (contract half) | gateway-contract.md:7-16; 8 fixtures; test 48 execution deferred |
| H5 gateway server | listener/sessions/reconnect tests | PARTIAL | server core merged (#160); contract-shape probes only (H15); Rust-binary probe open |
| H6 cron | schema frozen, real job fires | PARTIAL | contract FROZEN; core merged; live-fire blocked (§392) |
| H7 ACP | method surface + client fixture tests | PARTIAL | surface frozen + server merged; task 80 open (§392) |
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
| H34 fourth rollup | H30–H33 index + reconciliation + matrices | EVIDENCE-IN-PR (#205) | flip on merge |
| H35 oracle compat | pin-delta diff + redaction + table + audits | NOT APPLICABLE (no pin change) | pin still `a6d60ed…`; unblocks on re-pin (§391) |
| H36 gateway edges | version/resume/interrupt/deny/errors | EVIDENCE-IN-PR (#211) | flip on merge |
| H37 cron edges | malformed/DST/overlap/classify | EVIDENCE-IN-PR (#210) | flip on merge |
| H38 ACP edges | version/close/cancel/deny/replay | EVIDENCE-IN-PR (#212) | flip on merge |
| H39 fifth rollup | this file: index + reconciliation + matrices | PUBLISHED (this PR) | boxes flip by integrator after merge |

Headline acceptance ("every shipped surface has a real-client or
real-job test"): NOT MET yet — gateway live-attach, ACP task 80, cron
live-fire remain the open thirds (H31 §315, H33 §336, H36 §370, H37
§375, H38 §390). Nothing invented; every PASS above names its merged
evidence, every deferral names its PR.

## Gaps

- H36/H37/H38 verdicts describe PR content (#211/#210/#212 OPEN),
  not main. If any PR changes before merge, its rows here go stale —
  re-resolve cites against the merged commit.
- The per-file `file:line` cites point at the pinned layout;
  re-resolve against the tree before treating any as load-bearing
  (provenance rule).
- CHANGELOG.md untouched (Buffy); entry proposed in Task 398 above.
- `cargo fmt`/`clippy`/`test` Rust gates: not run in this branch's
  original static session. The executed correction below ran the
  affected suites and scans.

## Executed correction (2026-12-06)

This section supersedes the static H35 row and every DEFERRED/test-gap
claim above. Machine: macOS 27.0.1 arm64; pin `a6d60ed`; oracle venv
Python 3.14.8 / pytest 9.2.0.

| Package | Original row | Executed result |
|---|---|---|
| H35 oracle compat (351–360) | NOT APPLICABLE (no file) | **MET**: `h35-oracle-compat.md` executed; 525/6, 26 JSON / 111 cases, scans clean |
| H36 gateway edges (361–370) | evidence-in-PR | **MET**: gateway `server_core` 19/19; typed 4000/4001 tests; replay cap 512 asserted |
| H37 cron edges (371–380) | evidence-in-PR | **MET**: 57/57 from a clean checkout; edge fixture cases pass |
| H38 ACP edges (381–390) | evidence-in-PR | **MET**: 72/72; 383/384/385 pass; 381 permissive-version finding stands |

Task-level corrections:

- **391** H35–H38 rollup is real, not a missing file.
- **392** reconciliation: replace the static H35 row with the MET row
  above; H36–H38 are executed.
- **393** deferred owner table stands; clean-clone oracle is no longer
  blocked when the 329M pin is copied into the clone.
- **394** clean clone **PASS**: clone at `1f69000` (status clean), copied
  `.upstream-pin/a6d60ed`, `oracle tests` 525 passed, 6 skipped, exit 0.
  A bare clone without the pin still exits 2 with the typed missing-pin
  error.
- **395** fixture inventory 26 JSON / 111 cases; parse 26/26, exit 0.
- **396/397** `scan-no-mock` and `scan-secrets` both exit 0; `oracle-scan`
  and the 28-file redaction audit also exit 0.
- **398** changelog entry added (not a proposal).
- **399** matrix covers all 700 rows; after this block the lane is
  **299 checked / 401 unchecked**, with **267 checked in tasks 1–400**
  (401–700 has 32, of which 431–432 are H43). Per block: H38 10/10, H39 10/10, H40
  10/10, H41 10/10, H42 10/10, H43 2/10.
- **400** acceptance matrix stands, but headline acceptance is still
  **NOT MET**: gateway live-attach, ACP task 80, and cron live-fire are
  open. H35 is MET, not "not applicable".
