# Merge log

Date: 2026-12-05. Integrator: Buffy.

## Merged

- PR #237, Hermes H26–H43 verification, squash `70da2f2` on `main`.
  150 tasks (263–300, 321–432); 35 files, +2,855/−185. CI run
  `47715624371`: repo gates, macOS, Ubuntu green. Branch
  `agent/buffy/h25-260-h26-261-262` deleted. Evidence:
  `verification/h39-h43-execution.md`, `verification/h40-oracle-wave3.md`.
- PR #22, base import and retarget: merge commit `f3f3897` on `main`.
  Import pin `09c3003`; oracle `a6d60ed`; 2,398 tests; CI run `47512531694`
  green on macOS, Ubuntu, and repo gates.
- B2 clippy follow-up: PR #24, `agent/buffy/b2-clippy`, based on `f3f3897`.
  Clippy is clean and the CI gate is restored. Evidence:
  `verification/b2-clippy.md`.
- M0 closeout and Python plugin decision: PR #25, `agent/buffy/b4-m0-m1`,
  merge `fdded0d`. CI run `47515636609` green: macOS 3m20s, Ubuntu 2m27s,
  repo gates 4s. Evidence: `verification/m0.md`,
  `research/option-b/plugin-compatibility.md`.
- PR #126, O1S search scale edges (`6680940`).
- PR #127, O1Q write conflict edge (`7feca35`).
- PR #128, turn budgets (`b80067a`).
- PR #129, O2G/O2M registry + toolset edges (`b5d0c32`).
- PR #130, C5 approval contract (`ea6290c`).
- PR #131, ACP contract-types crate (`0a6859b`).
- PR #133, O2D/O2L web-fetch pins (`78994a4`).
- PR #135, O1S todo reorder (`a103d37`).
- PR #139, O1P terminal limits doc (`70125a0`).
- PR #140, H9 gates re-run, 39 flipped (`47daf93`).
- PR #143, O1R/O1S limits docs (`6bcf354`).
- PR #70, six-lane roster 1820 tasks, rebased post-#143 with merged
  O1/O2 boxes ticked (`5c784d9`).
- PR #144, O2 evidence aggregation (`41e1d66`).
- PR #145, Hermes ACP server core, tasks 72–77 (`07e33f3`).
- PR #148, O1V guard composition (`077ab0a`, tasks 311–314/320 ticked).
- PR #147, O1U todo workflow (`f49b777`, tasks 301–305/310 ticked).
- PR #138, Hermes cron core (`75c27ae`, task 69 ticked).
- PR #134, O2C/O2I MCP transport (`b3f92a0`, tasks 121/181–187/232/234
  ticked; Buffy-supplied one-line last-wins fix applied by O2).
- PR #132, O2F/O2L schema hardening (tasks 102/151–154/157–158/212–214/216
  ticked).
- PR #150, O2A pinning tests for 101/103/106 (`1bd9829`, tasks 101/103/106
  ticked).
- Wave-three roster: +300 boxes per active lane (+1500), 2070 → 3570.
  O1 750 (O1AJ–O1BM), O2 700 (O2AE–O2BH), Hermes 700 (H40–H69),
  Vibe-1 700 (V40–V69), Vibe-2 650 (W35–W64). Numbering verified
  1..N per file; gate counts match.

## Open pull requests

Every open lane PR still targets the old `main` at `7b66c28`. The base is now
on `main`, so each needs a rebase and a workspace test run.

| PR | Package | Branch | Paths | Ownership check | Evidence reviewed | Decision |
|---:|---|---|---|---|---|---|
| #11 | O20 registry | `agent/opencode-2/o20-registry` | `crates/hermes-tools/{Cargo.toml,src/lib.rs,src/registry.rs,src/schema.rs}` | OpenCode-2 | 11 tests claimed | Rebase and integrate into existing crate |
| #12 | O10 terminal | `agent/opencode-1/o10-terminal` | `hermes-tools/src/{terminal.rs,guard.rs,lib.rs}`, manifest | `lib.rs` is OpenCode-2-owned | 16 tests claimed | Rebase, split `lib.rs` change |
| #13 | O11 files | `agent/opencode-1/o11-files` | `read.rs`, `write.rs`, `guard.rs`, `lib.rs`, `terminal.rs` | `lib.rs` is OpenCode-2-owned | 31 tests claimed | Stacked on #12 |
| #14 | O21 toolsets | `agent/opencode-2/o21-toolsets` | `crates/hermes-toolsets/**`, inherited O20 files | OpenCode-2 | 6 + 11 tests claimed | Stacked on #11 |
| #15 | O12 edit/search | `agent/opencode-1/o12-edit-search` | `edit.rs`, `search.rs`, `lib.rs`, earlier files | `lib.rs` is OpenCode-2-owned | 47 tests claimed | Stacked on #13 |
| #16 | O13 todo/approval | `agent/opencode-1/o13-todo-guards` | `todo.rs`, `lib.rs`, earlier files | `lib.rs` is OpenCode-2-owned | 53 tests claimed | Stacked on #15 |
| #17 | O22 MCP | `agent/opencode-2/o22-mcp` | `mcp.rs`, registry/schema, manifests, tests | OpenCode-2 | 14 + 3 tests claimed | Stacked on #14 |
| #18 | O14 evidence | `agent/opencode-1/o14-tests` | full local-tool source and tests | `lib.rs` is OpenCode-2-owned | 55 tests claimed | Stacked on #16 |
| #19 | O23 later tools | `agent/opencode-2/o23-later-tools` | `skill.rs`, `web.rs`, `browser.rs`, manifests | OpenCode-2 | 24 + 6 tests claimed | Stacked on #17 |
| #20 | O24 integration | `agent/opencode-2/o24-integration` | render/evidence, inherited O23 files | OpenCode-2 | 28 + 6 tests claimed | Stacked on #19 |
| #21 | R0 CLI shell | `agent/rowan/r0-cli-shell` | `crates/hb-cli/**` | Not in the ownership map; path removed by #22 | 18 tests claimed | Reject; re-cut on `hermes-cli` |

The test claims above were reviewed from each PR body. They were not re-run:
the branches still add or replace crates that do not match the merged tree, so
a green detached-crate run is not evidence. Each lane must re-run
`cargo test --workspace` after rebasing.

## Path conflicts

- OpenCode-1 and OpenCode-2 both modify `crates/hermes-tools/Cargo.toml` and
  `crates/hermes-tools/src/lib.rs`. The ownership map gives `lib.rs` to
  OpenCode-2. OpenCode-1 must route module declarations through OpenCode-2.
- The OpenCode-2 stack is serial: #11 → #14 → #17 → #19 → #20.
- The OpenCode-1 stack is serial: #12 → #13 → #15 → #16 → #18.
- PR #21 adds the removed `crates/hb-cli` scaffold; the merged tree uses
  `crates/hermes-cli`.

## Merge order from here

1. #11 O20 registry, rebased onto current `main`.
2. #12 O10, #13 O11, #15 O12, #16 O13, #18 O14 in stack order.
3. #14 O21, #17 O22, #19 O23, #20 O24 in stack order.
4. A re-cut Rowan R0 branch that implements against `hermes-cli`.

No lane waits by stubbing another lane's API. A stack whose lower PR has not
landed stays draft/blocked.

## Branch audit

All open PR branch names follow `agent/<name>/<package>-<slug>`. PR #21's branch
name is valid; its base architecture is not.

## Gate status

- fmt: pass locally.
- clippy `-D warnings`: pass, zero warnings; CI step restored.
- tests: 2,398 passed, 0 failed, 6 ignored, 222 suites.
- secret/no-mock/docs gates: pass.
- CI at `f3f3897`: macOS, Ubuntu, and repo gates pass on run `47512531694`.
- Linux CI: GitHub Ubuntu job passes.
- Oracle: still red under Python 3.14.8, same routing case. See
  `verification/m0.md`.

## Merge train — 2026-12-05, active lanes

Integrator: Buffy. Each PR below had repo gates, macOS rust, and Ubuntu
rust checks green before merge. Merges use merge commits into `main`.

Merged, in order:

| PR | Lane | Change | Merge commit |
|---:|---|---|---|
| #64 | Codex | C0.2 delta coalescing metadata (`hermes-agent/src/event.rs`) | `ee848a8` |
| #77 | OpenCode-2 | O25 Streamable HTTP transport (tasks 51–60) | `1590828` |
| #76 | OpenCode-1 | O1A terminal lifecycle | `0f83bb0` |
| #78 | OpenCode-1 | O1B filesystem edges | `48a87b6` |
| #80 | OpenCode-1 | O1C search and todo edges | `e6f3f6d` |
| #83 | OpenCode-1 | O1D guards hardening | `77ea6e6` |
| #79 | OpenCode-2 | O28 permission matrix doc and consistency evidence | `3b9f041` |
| #81 | Hermes | H7 freeze ACP method surface (contract only) | `84427d8` |
| #82 | Hermes | H9 compatibility notes + release checklist | `faf2f29` |
| #72 | Codex | C0.5 turn boundary event pair (`hermes-agent/src/event.rs`) | `cda074f` |
| #84 | Hermes | H8 gateway log secret-leakage audit | `62ebdb5` |
| #85 | Codex | C0.8 usage validation | `9fada62` |
| #86 | Hermes | H2 CLI observe comparison | `b727483` |
| #87 | Vibe | V1 bounded-parallel batch runner | `ead052f` |
| #88 | Hermes | H3 live-evidence rerun checklist | `8999624` |
| #89 | Codex | C0.9 serde event round-trip | `2c7ffee` |
| #90 | Codex | C0.10 stable event wire docs | `21c495f` |
| #91 | OpenCode-2 | O30 dispatch validation, McpError mapping | `e44e139` |
| #92 | OpenCode-2 | O30 connect timeout split, schema byte-stability | `63be112` |
| #93 | OpenCode-2 | O30 toolset evidence, no-mock proof | `a0edc97` |
| #95 | Hermes | Owned-path secret + no-mock audit | `9c8952b` |
| #98 | OpenCode-1 | O1K terminal env cap + O1G filesystem hardening | `b6125d5` |
| #94 | OpenCode-1 | O1K terminal deep edges (macOS fixed, merged by owner/user) | `241a8eb` |
| #96 | Codex | C1.12 turn input with attachments and budget | `62d0c9b` |
| #97 | OpenCode-2 | O30 adapter coverage, render distinction, aliases | `806219b` |
| #99 | Hermes | H7 ACP golden fixtures (fixture half) | `52970dc` |
| #100 | OpenCode-1 | O1H–O1I search and todo deep edges | `600ec8b` |
| #101 | Codex | C1.13 turn phase enum | `8dd5a2d` |
| #104 | Hermes | H9 per-surface status matrix and known gaps (tasks 92-93) | `e7135a7` |
| #105 | Hermes | H6 cron contract freeze, fixtures, evidence | `57fd34c` |
| #107 | Hermes | H4 gateway protocol contract, fixtures, pytest | `e9c4bb9` |
| #109 | Codex | C1.16 turn phase transition validation | `bef0139` |
| #110 | Codex | C1.17 provider transport failure outcome | `3dfcc71` |
| #111 | Codex | C1.18 tool failure vs approval denial | `7847d93` |
| #112 | OpenCode-2 | O29 registry/toolset/MCP evidence, commands, gaps | `fcd86cc` |
| #106 | OpenCode-1 | O1N guard deep edges + adversarial-audit fixes | `78e929d` |
| #113 | Codex | C1.19 redacted turn snapshot | `769e9bd` |
| #114 | Codex | C1.20 turn lifecycle outcomes | `bcd09fe` |
| #116 | Hermes | H9 #95 changelog drafts per shipped surface | `fc0b0a7` |
| #117 | Codex | C2.21 provider chat request builder | `318a21d` |
| #115 | Vibe | V3 platform adapter contract (tasks 31-40) | `2eb0bac` |
| #118 | OpenCode-1 | O1N guard hardening follow-up | `5574635` |
| #120 | OpenCode-2 | O22 M1 schema snapshots + dead module wiring | `9694093` |
| #121 | Codex | C2.22-26 provider request and stream events | `476bb35` |
| #123 | Codex | C2.27-30 reject incomplete provider streams | `50a7115` |
| #124 | OpenCode-1 | O1R edit conflict edges | `e16a1dd` |
| #125 | OpenCode-1 | O1Q read consistency edges | `17af104` |
| #127 | OpenCode-1 | O1Q write conflict edge | `7feca35` |
| #128 | Codex | C4 turn budgets and stop reasons | `b80067a` |
| #126 | OpenCode-1 | O1S search scale edges | `6680940` |
| #130 | Codex | C5 fail-closed approval contract | `ea6290c` |
| #129 | OpenCode-2 | O2G/O2M registry + toolset edges | `b5d0c32` |
| #131 | Hermes | ACP contract-types crate (TODO 77 slice) | `0a6859b` |
| #133 | OpenCode-2 | O2D/O2L web-fetch redirect pins | `78994a4` |
| #135 | OpenCode-1 | O1S todo reorder | `a103d37` |
| #139 | OpenCode-1 | O1P terminal limits doc | `70125a0` |
| #140 | Hermes | H9 gates re-run 97/98/100 (+39) | `47daf93` |

## Lane cut and standup — 2026-12-05 (roster branch, unmerged)

- Codex lane CUT: 300 tasks archived in `agents/codex.md` (INACTIVE).
  Loop/turn/event/approval/dispatch ownership transfers to Vibe-2.
  Codex's conflicted PRs (#69, #71, #73, #75, #102, #103) stay open for
  the maintainer to close or hand to Vibe-2; lanes must not touch them.
- Vibe-2 lane stands up: `agents/vibe-2.md`, 300 tasks (W0–W29). W0–W5
  re-cut the six conflicted Codex PRs against current `main`.
- Hermes topped to 300 (H25–H29); OpenCode-1/2 and Vibe-1 already at 350.
  Active backlog: 1720 tasks. Archived: 420 (Lyra 30, Rowan 30, Lapis 60,
  Codex 300).

Blocked, not merged:

| PR | Lane | Reason |
|---:|---|---|
| #69, #71, #73, #75 | Codex | All touch `hermes-agent/src/event.rs` and conflict with merged #64/#72. Owner must rebase; Buffy never rebases another lane's branch. |
| #102, #103 | Codex | Green CI but conflicting with merged #101 (same turn files). Owner must rebase; Buffy never rebases another lane's branch. |
| #106 | OpenCode-1 | O1N guard deep edges; no checks reported, mergeable UNKNOWN after main moved. Needs CI + rebase check. |
| #66 | Rowan | Lane cut/inactive; CLI paths frozen. Left open, not merged. |
| #74 | Lapis | Lane cut/inactive; provider paths frozen. Left open, not merged. |
| #70 | Buffy | Integrator's own roster branch; Buffy does not merge its own PR. |

## Triage — 2026-12-06 (Vibe-2 merge desk, agent execution disabled)

Source: per-head GitHub check-runs API (`api.github.com/.../commits/<head>/check-runs`,
read via the gateway MCP; no gh, no local execution). 54 open PRs against
`origin/main` `383ed62`. No new merges since the Buffy B10 snapshot, so no
adopted W-box ticks are due (Vibe-2 W0–W249 tick only on adopter merge).
Confirms Buffy's triage with fresh check runs; #197 and #199 are green
again (UNSTABLE earlier today), everything else unchanged.

Green + CLEAN, ready for the maintainer, lowest-open first: #108 (Buffy
own), #171, #179, #180, #181, #182, #184, #185 (Buffy own), #186, #187,
#188, #189, #190, #191, #192, #193, #195, #197, #199, #201, #202, #203,
#204, #205, #208, #209, #210, #211, #212.

UNSTABLE (rust FAILURE, owner fixes, no merge): #74 (both OS; also
lane-cut), #136, #137, #141, #142, #151, #166, #168, #169, #174, #178,
#183, #194, #198 (both OS), #196 (macOS only, Ubuntu green), #200 (macOS
only, Ubuntu green), #206, #207. Repo gates pass on every one of these;
only the rust jobs fail.

CONFLICTING / DIRTY (owner rebases; Buffy never rebases another lane):
#163 (DIRTY, checks SUCCESS); superseded Codex #69, #71, #73, #75, #102,
#103 (DIRTY, checks SUCCESS, superseded by Vibe-2 re-cuts #136/#137 —
maintainer closes them only after the re-cuts land green); #74 Lapis
(DIRTY + red, lane cut, left open, never merged).

Merge order (CLEAN first, lowest-open): #108, #171, #179, #180, #181,
#182, #184, #186–#193, #195, #197, #199, #201–#205, #208–#212, with #185
and #108 flagged for the maintainer and never self-merged. Vibe-2 green
own PRs #195, #208, #209 flagged on the PR for the maintainer.

## Triage — 2026-12-06 (Vibe-2 merge desk, second wave)

Source: per-head GitHub check-runs API via the gateway MCP; 59 open PRs.
`origin/main` still `383ed62` — no merges, so no adopted W-box ticks due.
All 54 PRs hold their 15:37 states from the triage section above, with
three changes:

- NEW, green + CLEAN, Hermes queue, lowest-open first after #205: #213
  (H39 fifth rollup), #214 (H43 ACP verification two), #215 (H42 cron
  verification two), #216 (H41 gateway verification two).
- #185 (Buffy B10 roster) moved to head `9cd6511` (closed-lane adoption,
  14500 active) and its repo-gates check went FAILURE — UNSTABLE, Buffy
  fixes on its own branch; do not merge the old flag on the stale head.
- Supersede watch unchanged: #136/#137 red; Codex #69/#71/#73/#75/#102/
  #103 stay open until the re-cuts land green.

Updated CLEAN merge order, lowest-open first: #108, #171, #179, #180,
#181, #182, #184, #186–#193, #195, #197, #199, #201–#205, #213, #214,
#215, #216, #208–#212 (#185/#108 maintainer-flagged; #195/#208/#209
Vibe-2-flagged on the PR).

## Triage — 2026-12-06 (Vibe-2 merge desk, third wave)

Source: per-head GitHub check-runs API via the gateway MCP; 62 open PRs.
`origin/main` still `383ed62` — no merges, so no adopted W-box ticks due.
Deltas vs the second wave:

- NEW, green + CLEAN: #218 (H45 compatibility wave two 451–460, Hermes),
  #219 (O2AP pins 514–516; 516 recorded blocked, no browser table),
  #220 (O1W terminal recording, OpenCode-1). All three checks success.
- #185 (Buffy) moved again to head `0181aeaa` and all three checks are
  success — the wave-two repo-gates FAILURE is fixed on the new head;
  green + CLEAN again, maintainer merges (Buffy's own PR).
- No other PR changed state; the first-wave lists above stand.

CLEAN merge order, lowest-open first by PR number: #108, #171, #179,
#180, #181, #182, #184, #185 (Buffy own), #186–#193, #195, #197, #199,
#201–#205, #208–#216, #218, #219, #220. Vibe-2-flagged own PRs:
#195/#208/#209; supersede watch unchanged (#136/#137 red, close Codex
#69/#71/#73/#75/#102/#103 only after the re-cuts land green).

## Triage — 2026-12-06 (Vibe-2 merge desk, fourth wave)

Source: per-head GitHub check-runs API via the gateway MCP; 63 open PRs.
`origin/main` still `383ed62` — no merges, so no adopted W-box ticks due.
Deltas vs the third wave:

- NEW, green + CLEAN: #221 (O1AC search filters: PathFilter
  include/exclude, filtered entry points, rule table, OpenCode-1). All
  three checks success.
- #185 (Buffy) head `0181aeaa` → `597c1d4a`; all three checks success —
  still green + CLEAN, maintainer merges (Buffy's own PR).
- No other PR changed state; earlier wave lists stand.

CLEAN merge order, lowest-open first by PR number: #108, #171, #179,
#180, #181, #182, #184, #185 (Buffy own), #186–#193, #195, #197, #199,
#201–#205, #208–#216, #218, #219, #220, #221. Vibe-2-flagged own PRs:
#195/#208/#209; supersede watch unchanged (#136/#137 red, close Codex
#69/#71/#73/#75/#102/#103 only after the re-cuts land green).

## Triage — 2026-12-06 (Vibe-2 merge desk, fifth wave)

Source: per-head GitHub check-runs API via the gateway MCP; 64 open PRs.
`origin/main` still `383ed62` — no merges, so no adopted W-box ticks due.
Deltas vs the fourth wave:

- NEW, green + CLEAN: #222 (O1S todo export with stable listing order,
  OpenCode-1). All three checks success.
- RECOVERED, green + CLEAN: #194 (O24 MCP contract pins 41–43) — new
  head `abe4cfd8`, rust both OS + gates success; was UNSTABLE.
- STILL UNSTABLE: #183 (O21 pins) re-pushed to `885c9b2d`, rust FAILURE
  both OS again; owner keeps fixing.
- AWAITING CI on fresh heads: #174 (`22791898`), #185 (`a46a22da`),
  #198 (`f469e0c9`) — repo gates success, rust jobs not reported yet;
  re-check next wave before queueing.
- No other PR changed state; earlier wave lists stand.

CLEAN merge order, lowest-open first by PR number: #108, #171, #179,
#180, #181, #182, #184, #185 (Buffy own, rust pending), #186–#193, #194,
#195, #197, #199, #201–#205, #208–#216, #218, #219, #220, #221, #222.
Vibe-2-flagged own PRs: #195/#208/#209; supersede watch unchanged
(#136/#137 red, close Codex #69/#71/#73/#75/#102/#103 only after the
re-cuts land green).

## Triage — 2026-12-06 (Vibe-2 merge desk, sixth wave)

Source: per-head GitHub check-runs API via the gateway MCP; 64 open PRs.
`origin/main` still `383ed62` — no merges, so no adopted W-box ticks due.
Deltas vs the fifth wave:

- RECOVERED, green + CLEAN: #174 (O2B parity pins, `22791898`), #183
  (O21 pins, new head `98e9d76b` after two red pushes), #185 (Buffy
  roster own PR, `a46a22da` — rust jobs now reported, all success), and
  #198 (O25 transport, `f469e0c9`). All three checks success on each.
- The AWAITING-CI watchlist from the fifth wave is fully resolved.
- No new PRs; no other PR changed state; earlier wave lists stand.

CLEAN merge order, lowest-open first by PR number: #108, #171, #179,
#180, #181, #182, #184, #185 (Buffy own), #186–#194, #195, #197, #199,
#201–#205, #208–#216, #218–#222. Vibe-2-flagged own PRs: #195/#208/#209;
supersede watch unchanged (#136/#137 red, close Codex #69/#71/#73/#75/
#102/#103 only after the re-cuts land green).

## Merge — 2026-12-06 (Buffy integrator, seventh wave)

Source: per-PR GitHub state; `origin/main` `383ed62` → `5ec601e`. **45 PRs
landed** since `383ed62`: 44 merge commits in `git log --merges` plus the
#108 squash. Named in this log: #171, #180, #181, #183, #184, #193–#200,
#208, #217, #219–#222, and #108.

- MERGED #108 (B12 hermes-contracts drift tests) by squash at `5ec601e`;
  head checks all passed (repo gates, rust macOS, rust Ubuntu). Eight frozen
  interfaces now fail the build on shape drift.
- CLOSED #185 (Buffy B10 roster snapshot, old head `a46a22da`) as
  superseded: its gate went red (repo gates fail, rust pending) and it
  clashed with the 8.4% doc state already on `main`. Comment points at
  `5ec601e` and #196–#200; re-cut from current `main` if the B10 ledger text
  is still wanted.
- Main advanced through the six O2 pin PRs (#194, #196–#200) and the
  O1/O2/Vibe-2 wave (#171, #180, #181, #183, #184, #193, #208, #217,
  #219–#222) before #108.
- Remaining 22 open PRs all report `mergeStateStatus: UNKNOWN` at the
  GitHub edge: #69/#71/#73/#75/#102/#103 (superseded Codex), #136/#137
  (re-cuts), #141/#142/#151/#166/#168/#169/#178 (Vibe-2 edges),
  #206/#207/#209 (Vibe-2 wave two), #163 (O2), #226 (O1), #74 (Lapis cut).
  None is CLEAN; owners must rebase on `5ec601e` and re-push. No further
  merge is due until a head goes green.
- Gate-claim audit (same session): every merged PR body was scanned for
  past-tense local-execution claims ("I/we ran", "ran the gate/cargo/tests",
  "locally passed/green", "cargo test/clippy/fmt passed"). Result: 0 of 192
  merged PR bodies claims a locally executed gate, consistent with RULES
  §0.1. Bodies describe scope and defer the gate to CI.

## Triage — 2026-12-06 (Buffy, wave eight)

Re-checked all 22 open PRs after #108 landed. No merge was due:

- 18 DIRTY: #69, #71, #73, #74, #75, #102, #103, #136, #141, #151, #163,
  #166, #168, #169, #178, #206, #209, #226 (count includes the six
  superseded Codex PRs and the cut Lapis #74).
- 3 UNSTABLE: #137 (re-cut events), #142 (dispatch seam), #207 (turn/event
  wave two) — checks failing or pending on stale heads.
- #227 (Buffy own docs wave) is UNSTABLE while its rust jobs are pending;
  author does not merge it.
- Gate-claim audit re-confirmed: 0 of 192 merged PR bodies claims a locally
  executed gate.

## Triage — 2026-12-06 (Buffy, wave nine)

- #227 (Buffy B10 docs) reached `CLEAN` at `51079ec`: repo gates, rust
  Ubuntu, and rust macOS all passed. The author does not merge it; flagged
  for the maintainer. The B10-close commit re-triggers CI.
- The other 21 open PRs remain 18 DIRTY and 3 UNSTABLE (#137, #142, #207).
  No other CLEAN; no merge is due.
- B10 task 67 closed with the first exact test-failure record: the same test,
  `chat_request_and_response_cross_the_wire`, panicked at
  `crates/hermes-providers/tests/wire.rs:67` with
  `Transport { provider: "alpha", message: "error sending request" }` on five
  heads on 2026-12-06: `05bd6c7c` (#215, run 47686958461), `821bf349`
  (#212, 47686873789), `2cd17c22` (#211, 47686845640), `504380fd` (#189,
  47686522285), all four 18:38–18:43Z, plus `e5e8e675` (branch
  `agent/buffy/m9-merge-queue`, run 47667970874) at 15:36Z. The four PRs
  re-pushed and merged 18:38–18:42Z; each final file list excludes `wire.rs`,
  and each failed-head-to-merged-head compare shows `wire.rs` unchanged.
  Environmental, not a code regression.
- Gate-claim scan extended to the newer merged bodies: still 0 of 192 merged
  PR bodies claims a locally executed gate.

## Triage — 2026-12-06 (Buffy, wave ten)

- **Main is red at `5ec601e`.** Run 47688519436 failed the macOS `Tests` step;
  Ubuntu and repo gates passed. The failure is the known wire flake:
  `chat_request_and_response_cross_the_wire` at
  `crates/hermes-providers/tests/wire.rs:67:56` with
  `Transport { provider: "alpha", message: "error sending request" }`
  (`2 passed; 1 failed`). The failed job reran green on the same head;
  main is green.
- #227 (Buffy B10 docs) is CLEAN at `7c0356e2`: repo gates, rust Ubuntu, and
  rust macOS all passed. Author does not merge; flagged for the maintainer.
- The other 21 open PRs are 18 DIRTY and 3 UNSTABLE. Exact blockers:

| PR | Head | State | Failed step / blocker |
|---|---|---|---|
| #69 | `428eabb9` | DIRTY | conflicts only; checks pass |
| #71 | `d2ab7abc` | DIRTY | conflicts only; checks pass |
| #73 | `5b967630` | DIRTY | conflicts only; checks pass |
| #75 | `bfab6a9a` | DIRTY | conflicts only; checks pass |
| #102 | `512a6824` | DIRTY | conflicts only; checks pass |
| #103 | `f8296b1d` | DIRTY | conflicts only; checks pass |
| #136 | `472b0b3e` | DIRTY | rust Clippy fails |
| #137 | `5f53f2e6` | UNSTABLE | rust Format fails |
| #141 | `2c113370` | DIRTY | rust Format fails |
| #142 | `1a6d834b` | UNSTABLE | rust Format fails |
| #151 | `d3c9e463` | DIRTY | rust Format fails |
| #163 | `a7cf6ad8` | DIRTY | conflicts only; checks pass |
| #166 | `c42d90a2` | DIRTY | rust Format fails |
| #168 | `f17072e1` | DIRTY | rust Clippy fails |
| #169 | `19c4b891` | DIRTY | rust Format fails |
| #178 | `a6ee6e8c` | DIRTY | rust Format fails |
| #206 | `af48730c` | DIRTY | rust Format fails |
| #207 | `c722cd66` | UNSTABLE | rust Format fails |
| #209 | `b2cb9660` | DIRTY | conflicts only; checks pass |
| #226 | `1669e98a` | DIRTY | conflicts; rust macOS pending |
| #74 | `4cfa477c` | DIRTY | rust Format fails |

### Content conflicts (git merge-tree origin/main <head>)

| PR | Conflicting path(s) |
|---|---|
| #69 | `crates/hermes-agent/src/event.rs` |
| #71 | `crates/hermes-agent/src/event.rs` |
| #73 | `crates/hermes-agent/src/event.rs` |
| #75 | `crates/hermes-agent/src/event.rs` |
| #102 | `crates/hermes-agent/src/turn.rs` |
| #103 | `crates/hermes-agent/src/turn.rs` |
| #136 | `crates/hermes-agent/src/turn.rs` |
| #141 | `crates/hermes-agent/src/approval.rs` |
| #151 | `crates/hermes-agent/src/turn.rs` |
| #163 | `crates/hermes-tools/src/registry.rs`, `crates/hermes-toolsets/src/toolsets.rs`, `crates/hermes-toolsets/tests/parity_toolsets.rs` |
| #166 | `crates/hermes-agent/src/turn.rs` |
| #168 | `crates/hermes-agent/src/turn.rs` |
| #169 | `crates/hermes-agent/src/turn.rs` |
| #178 | `crates/hermes-agent/src/turn.rs` |
| #206 | `crates/hermes-agent/src/turn.rs` |
| #209 | `crates/hermes-agent/src/turn.rs` |
| #226 | `crates/hermes-tools/src/terminal.rs` |
| #74 | `CHANGELOG.md` |

`turn.rs` is the hotspot: 10 DIRTY PRs (#102, #103, #136, #151, #166, #168,
#169, #178, #206, #209). `event.rs` blocks the four Codex event PRs. #137,
#142, and #207 have **no content conflicts**; only Format fails on their heads.
#137 is the first Vibe-2 re-cut candidate.

- No other PR is CLEAN; no merge is due. The Codex six remain superseded by
  the Vibe-2 re-cuts; #74 stays held as a cut-lane PR.

## Wave twelve — red main reverted, Vibe-2 re-cuts landed (2026-12-07)

- **#240** reverted the red #228 Vibe-lane merge (`89108da`). That merge
  landed with its own CI failing: 28 new test files (95,640 added lines)
  contradicted the shipped adapter (telegram 5xx→Transport, media via
  multipart) and the fixture inventory. The revert restores the exact
  `666c8a4` tree, verified empty against `git diff 666c8a4 HEAD`; CI green
  on macOS, Ubuntu, and repo gates. Landed as `bf1930c`.
- **#142** (W8 dispatch) rustfmt + `ToolHandler` import moved into the test
  module; green; landed `be77158`.
- **#207** (W31 turn/event wave two) rustfmt; the macOS rerun of
  `parity_daemon_pool::max_workers_is_respected` passed (peak-width race,
  ubuntu green on the first run); landed.
- **#137** (W2–W5 event re-cuts) rustfmt; macOS `wire.rs:67` loopback flake
  reran green per `wire-flake.md`; landed.
- **#136** (W0–W1 registry) `turn.rs` conflict was append-only at EOF
  (main's provider-outcome tests vs the branch's registry tests) — both
  sides kept; `assert_eq!` on `ActiveSessionTurn` replaced with `matches!`
  because the Ok type has no `PartialEq`; landed `09efa68`.
- **#166** (W16 transitions) rebased, then reverted the rebased head to the
  green `e60a454` after a botched union left an unclosed delimiter. It
  conflicts with `main` again (registry tests) and needs a fresh re-cut.
- Superseded Codex PRs **#69, #71, #73, #75** closed against merged #137;
  **#102, #103** closed against merged #136.
- Pushed for CI: #151, #168, #169, #206, #141, #209 (rebased; local
  `parity_verify_runner`/`parity_daemon_pool` failures are environment
  probes, not compiled failures, so CI decides).

## Wave thirteen — turn wave landed, clippy gate restored (2026-12-07)

- **#245** re-cut W16 turn transition edges onto current `main` (`e20e475`);
  rustfmt, macOS and Ubuntu green.
- **#249** consolidated W11 + W12 + W30 + W33 onto `e20e475`: turn
  snapshots, lifecycle outcomes, loop wave two, budget interrupt, and the
  58 module-level turn tests (`94d1275`). Ubuntu green; macOS failed the
  clippy gate, not a test — the base run for `#249` inherited the red
  `#245` main run, so the gate break was visible on `main` too.
- **#250** fixed the clippy errors the consolidation introduced: blank
  lines left between doc comments, and a needless borrow in a serde
  round-trip test (`ce1e35a`). CI run `47757523533` green on repo gates,
  Ubuntu, and macOS. `cargo test -p hermes-agent --lib`: 136 passed.
- **#74** closed as a cut Lapis lane; branch preserved for a future lane.
  No open PRs remain after this wave.
