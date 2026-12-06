# Merge log

Date: 2026-12-05. Integrator: Buffy.

## Merged

### Merge train — 2026-12-06 (Buffy integrator, 38 merges)

Queue head to tail, one at a time, each `CLEAN` with three `SUCCESS` checks at
merge time. Own PRs #108/#185 were not merged. #209 was `DIRTY` at its turn
and skipped. `main` CI: green through `6f2c68d`; the `3b044eb` batch run is
the wave verdict.

| PR | Lane | Change | Merge commit |
|---:|---|---|---|
| #179 | Hermes | live-model smoke reads `HBB_LIVE_MODEL` | `eba0805` |
| #182 | Hermes | evidence tick wave (38, H14/H15) | `1c51a01` |
| #186 | Hermes | gateway replay ring 512 frames | `4e08401` |
| #187 | Hermes | H17 ACP runtime evidence | `6f2c68d` |
| #188 | Hermes | H16 cron runtime evidence | `dc024da` |
| #189 | Hermes | H32 harness hardening | `504380f` |
| #190 | Hermes | H19 second rollup | `3559074` |
| #191 | Hermes | H33 failure modes | `46f77c5` |
| #192 | Hermes | H13 cross-surface evidence | `d53e5fa` |
| #201 | Hermes | H23 fixture lifecycle | `da1d79e` |
| #202 | Hermes | H22 ACP probes | `84af26e` |
| #203 | Hermes | H20 gateway probes | `e8c9bf8` |
| #204 | Hermes | H21 cron probes | `1065b40` |
| #205 | Hermes | H34 fourth rollup | `0afb6de` |
| #210 | Hermes | H37 cron edge verification | `8497029` |
| #211 | Hermes | H36 gateway edge verification | `2cd17c2` |
| #212 | Hermes | H38 ACP edge verification | `821bf34` |
| #213 | Hermes | H39 fifth rollup | `52bc353` |
| #214 | Hermes | H43 ACP verification two | `d10137d` |
| #215 | Hermes | H42 cron verification two | `05bd6c7` |
| #216 | Hermes | H41 gateway verification two | `d8b61ab` |
| #218 | Hermes | H45 compatibility wave two | `bc8ece3` |
| #223 | Hermes | H48 ACP verification three | `dcf31f9` |
| #224 | Hermes | H46 gateway verification three | `c986afe` |
| #225 | Hermes | H47 cron verification three | `121ef14` |
| #171 | OpenCode-1 | O1X edit dry-run count_matches | `1e26623` |
| #180 | OpenCode-1 | O1X terminal/write error tables | `694410e` |
| #181 | OpenCode-2 | O20 Tool contract pins | `c6d8f99` |
| #183 | OpenCode-2 | O21 registry keying pins | `4792ac1` |
| #184 | OpenCode-2 | O22 validate-before-execute pins | `5f7d1e0` |
| #193 | OpenCode-2 | O26 skill schema pins | `d832e11` |
| #195 | Vibe-2 | W17 provider failure edges | `4d68c31` |
| #208 | Vibe-2 | W32 approval/dispatch wave two | `7efad59` |
| #217 | Vibe-2 | merge desk triage 2026-12-06 | `bd9c7fe` |
| #219 | OpenCode-2 | O2AP dialog pins 514–516 | `0eeb3e3` |
| #220 | OpenCode-1 | O1W terminal recording | `aade81c` |
| #221 | OpenCode-1 | O1X search filters | `b32f3c9` |
| #222 | OpenCode-1 | O1X todo export | `3b044eb` |

#### Train addendum — 6 more (2026-12-06)

| PR | Lane | Change | Merge commit |
|---:|---|---|---|
| #194 | OpenCode-2 | O24 MCP client contract pins 41–43 | `3a8ca15` |
| #196 | OpenCode-2 | O27 web-fetch schema pins 71–73 | `2bc80ea` |
| #197 | OpenCode-2 | O28 render contract pins 81–83 | `860c808` |
| #198 | OpenCode-2 | O25 Streamable HTTP pins 51–53 | `404f872` |
| #199 | OpenCode-2 | O28 CSI neutralization pins 84–86 | `49007ec` |
| #200 | OpenCode-2 | O24 list/call mapping pins 44–46 | `e46df33` |

#### Rulings — B37 adjudication (2026-12-06)

- **331 subsystem-build blockers.** Transcript recording is no longer a build
  blocker (O1W, #220). Index/cache/journal subsystems do not exist; BLOCKED,
  no stub.
- **332 contract-feature blockers.** Search filters unblocked (#221). Move-op
  and fallback contracts still absent; BLOCKED until a real contract lands.
- **335 O1G-164 arbitration.** Local execution semantics → OpenCode-1; registry
  and schema pinning → OpenCode-2. One behaviour test plus one schema pin, no
  duplicate branch.
- **337/338.** Blocked boxes stay open with named blockers; fixture-only
  evidence never ticks a runtime task.

#### Blocked in this wave

| PR | Lane | State | Reason |
|---:|---|---|---|
| #209 | Vibe-2 | DIRTY | W33 budget/interrupt conflicts after #208; owner rebases, integrator never does. |
| #206, #226 | Vibe-2, OpenCode-1 | DIRTY | Owner rebase required. |
| #207 | Vibe-2 | UNSTABLE | Failing check; owner fixes. |
| #108, #185 | Buffy | own-PR | Green; maintainer merges, integrator never self-merges. |
| #69/#71/#73/#75/#102/#103, #74 | Codex, Lapis | cut lane | Maintainer closes after green re-cuts or rejects them. |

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
- PR #152, Hermes cron hardening 111–120 (`7124bef`).
- PR #154, O2A registration/schema gate 104/105/108 (`f002303`).
- PR #155, O2E fixture no-Python audit 141–143 (`371d91a`).
- PR #156, O1Z terminal capability edges (`ab1f857`).
- PR #122, Buffy H9 matrix refresh post-#121 (maintainer-merged,
  `f6a33f5`; tasks 92–93 re-ticked, #104 evidence superseded).
- PR #158, H18 ledger + docs hardening 181–190 (`85e06a0`).
- PR #159, O2L golden error snapshots 217/219/220 (`62be46f`).
- PR #160, Hermes gateway server core 51–59 partial (`f00a5e1`).
- PR #161, O2H parity-rejection pins 171–173 (`c91b56f`).
- PR #162, Hermes ACP hardening 121–130 (`6e8ac8d`).
- PR #164, Hermes turn-handler bind (`d72e631`).
- PR #165, O1X exactness edges (`d2865e1`).
- PR #167, Hermes H14 rollup 141–150 (`07c0288`).
- PR #66, Rowan R1 offline (cut-lane closeout, `0fbbc48`).
- PR #170, O1X guard precedence (`8db1b89`).
- PR #172, O2B evidence citations 111–120 (`a20a826`).
- PR #173, Hermes redaction audit wave two 301–310 (`75a3b53`).
- PR #175, Hermes compat notes wave two 311–320 (`5e6a2c7`).
- PR #176, Hermes H3 live evidence 31–38 (`f00b9d3`).
- PR #177, Hermes H15 gateway runtime probes 151–160 minus 154
  (`383ed62`).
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

## Open pull requests — 2026-12-06 snapshot (commit `383ed62`, 32 open)

Audited 2026-12-06 against `origin/main` `383ed62`. All 32 branch names
match `agent/<name>/<package>-<slug>`. No cross-lane path edit found in
titles/owned-path map; conflicting Codex/Lapis lanes stay frozen for the
maintainer. CLEAN = maintainer merge queue; UNSTABLE = CI red, owner
fixes; CONFLICTING = rebase or supersede, Buffy never rebases another
lane. Vibe-2 #136 supersedes Codex #102/#103; #137 supersedes #69/#71/#73/#75.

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

## Path conflicts — current

- No active-lane path overlap: O1 owns local-tool files, O2 owns
  registry/schema/MCP, Hermes owns verification-only files, Vibe-2 owns
  loop/turn/event files, Buffy owns coordination files.
- Historical O1/O2 `lib.rs` overlap resolved by ownership map (O2 owns
  `lib.rs`); current O1/O2 PRs touch separate files.
- Codex/Lapis paths frozen (cut lanes); their 8 conflicting PRs (#69, #71,
  #73–#75, #102, #103, #74) stay open for maintainer close or Vibe-2
  re-cut (#136/#137).
- O2 #163 conflicts in `registry.rs`/`toolsets.rs` post-wave; owner rebases.

## Merge order from here (CLEAN first)

1. #186 gateway replay cap (fix, small, unblocks gateway lane).
2. #184 O22, #181 O20, #183 O21 (O2 pins, lowest-open first).
3. #171 O1X dry-run, #180 O1X errtables (O1 wave-3).
4. #179 live-model env, #182 evidence tick wave (Hermes, no-code).
5. #187 H17 ACP, #188 H16 cron, #189 H32 harness, #190 H19 rollup (Hermes).
6. #108 Buffy B12 drift tests (own-lane adjacent; needs rebase note).
7. #185 Buffy roster (own PR — maintainer merges, Buffy never merges own).
8. UNSTABLE queue after green: #136, #137, #141, #142, #151, #166, #168,
   #169, #174, #178, #191, #192, plus #183.

No lane waits by stubbing another lane's API. A stack whose lower PR has not
landed stays draft/blocked.

## Branch audit — 2026-12-06

All 32 open PR branch names follow `agent/<name>/<package>-<slug>` (checked
via `gh pr list`; zero BAD). Cut-lane branches (#66 Rowan merged closeout;
#74 Lapis; Codex #69–#103) keep valid names but frozen paths.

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
| #66 | Rowan | Lane cut/inactive; CLI paths frozen. MERGED `0fbbc48` as cut-lane closeout; file stays INACTIVE. |
| #69, #71, #73, #75 | Codex (superseded by red #137) | Conflict with merged #64/#72. Vibe-2 re-cut #137 is red (rust fail); code owners must fix, then maintainer closes the superseded four. |
| #102, #103 | Codex (superseded by red #136) | Conflict with merged #101. Vibe-2 re-cut #136 is red; same close-after-green rule. |
| #108 | Buffy B12 | Green CI but conflicts after #152–#177 wave. Buffy rebases on own branch (this PR). |
| #163 | OpenCode-2 | Green CI, conflicts in `registry.rs`/`toolsets.rs` after wave. Owner must rebase; Buffy never rebases another lane. |
| #171 | OpenCode-1 | Green CI, conflicts after #170 landed ahead. Owner must rebase. |
| #168, #169, #174 | OpenCode-1/2 | Red rust (both OS). Owners must fix. |
| #166, #151, #142, #141, #137, #136 | Vibe-2 | Red rust (both OS) 2026-12-06. Owners must fix. |
| #168, #169, #178 | Vibe-2 | Red rust (both OS) 2026-12-06. Owners must fix. |
| #174, #183 | OpenCode-2 | Red rust (both OS) 2026-12-06. Owners must fix. |
| #191, #192 | Hermes | CI IN_PROGRESS 2026-12-06 (H33 failure-modes, H13 cross-surface). Wait for gate; merge if green+CLEAN. |
| #193, #194 | OpenCode-2 | New pins (O26 skill schema 61–63, O24 MCP contract 41–43). Await gate; lowest-open-first, same-file batchable. |
| O2AP 511–513 | OpenCode-2 | BLOCKED, no backend (2026-12-06): no navigate/snapshot/click function — `Browser::execute` always `Err(Unavailable)` (`browser.rs:35-39`), no redaction code; only pinnable surface (typed `Unavailable`) already pinned in `tests/later_tools.rs:231-236` (open PR #196). No duplicate added per no-mock rule. Unlocks when a real browser backend lands. |
| #195 | Vibe-2 | New W17 provider-failure edges (171–180). Await gate; independent of #136/#137 re-cuts. |
| #74 | Lapis | Lane cut/inactive; red rust. Left open, not merged. |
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
