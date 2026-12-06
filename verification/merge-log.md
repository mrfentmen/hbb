# Merge log

Date: 2026-12-05. Integrator: Buffy.

## Entry template (task 91)

Every merged PR gets one row:

| PR | Lane | Package/tasks | Merge commit | CI run | Changelog | Evidence |
|---:|---|---|---|---|---|---|

Minimum fields: PR number, lane, package/task IDs, merge commit SHA, CI
run/job result, `CHANGELOG.md` section, and the evidence file or open PR.
A row is written in the same session as the merge. Open PRs are recorded in
the queue tables, never in the merged rows.

## Per-week summary format (task 97)

```text
Week ending YYYY-MM-DD (main abcd123):
- merged: N PRs (list by PR, lane, boxes ticked)
- blocked: N PRs (UNSTABLE / CONFLICTING / own-PR / cut-lane)
- flake watch: failing job/test + run IDs
- gate: main green / red at commit
- next queue: lowest open PRs by lane
```

## Merged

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

## Archived — pre-import #11–#21 stack (snapshot 2026-12-06, commit `383ed62`)

Archived 2026-12-06. This table is the pre-import review stack, kept for
history. None of #11–#21 is an active merge candidate; #12–#18 landed
through their re-cut PRs and #21 targeted the removed `hb-cli` scaffold.
The live queue is in the triage sections at the end of this file.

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

## Triage — 2026-12-06 (Buffy, agent execution disabled)

Source: `gh pr view` mergeStateStatus + statusCheckRollup per open PR.
Buffy does not push `main` from this session; green+CLEAN lane PRs are
flagged for the maintainer. Own PRs (#185, #108) are never self-merged.

Green + CLEAN, ready for maintainer (lowest-open first): #108 (Buffy own,
flag only), #171, #179, #180, #181, #182, #184, #185 (Buffy own, flag
only), #186, #187, #188, #189, #190, #191, #192, #193, #195, #197, #199,
#201, #202, #203, #204, #205, #208, #209, #210, #211, #212.

UNSTABLE (checks FAILURE, owner fixes, no merge): #136, #137, #141, #142,
#151, #166, #168, #169, #174, #178, #183, #194, #196, #198, #200, #206,
#207.

CONFLICTING / DIRTY (owner rebases; Buffy never rebases another lane):
#163 (DIRTY, checks SUCCESS), Codex superseded #69, #71, #73, #75, #102,
#103 (all DIRTY; close after green re-cuts #136/#137 land), Lapis #74
(DIRTY + red; lane cut, left open, never merged).

Supersede watch: Vibe-2 re-cuts #136 (W0–W1, supersedes #102/#103) and
#137 (W2–W5, supersedes #69/#71/#73/#75) are both UNSTABLE; maintainer
closes the superseded Codex PRs only after the re-cut lands green.

Own-PR flags: #185 (`agent/buffy/m9-merge-queue`, CLEAN + all SUCCESS)
and #108 (`agent/buffy/b1-contract-tests`, CLEAN + SUCCESS) are green and
await maintainer merge; Buffy does not merge its own PRs.

### Re-run — #185 macOS wire flake and repo-gates fix (2026-12-06)

- Repo gates failed at `9cd6511` because `xtask docs` still expected 370
  Buffy boxes after the 2000-box expansion; fixed at `6495ade` and the
  gate now passes.
- Runs 47667970874 (`e5e8e67`) and 47668912456 (`6495ade`) failed
  `chat_request_and_response_cross_the_wire` on macOS only:
  `crates/hermes-providers/tests/wire.rs:67`, `Transport { provider:
  "alpha", message: "error sending request" }`; ubuntu passed both.
- Re-ran the failed jobs of 47668912456: macOS passed. #185 is CLEAN,
  all three checks SUCCESS at `6495ade`. Provider tests are unchanged
  from `main`, so this is a loopback-runner flake, not a lane regression;
  escalate if it recurs on a third PR.

## Wave record — #152–#177 (tasks 64, 92)

Twenty PRs merged into `main` in this wave. Each row has its changelog
entry in [`../CHANGELOG.md`](../CHANGELOG.md).

| PR | Lane | Change | Merge commit |
|---:|---|---|---|
| #152 | Hermes | Cron hardening 111–120 | `7124bef` |
| #153 | Buffy | Tick O2A 101/103/106 | `4c1c814` |
| #154 | OpenCode-2 | O2A registration/schema gate 104/105/108 | `f002303` |
| #155 | OpenCode-2 | O2E fixture no-Python audit 141–143 | `371d91a` |
| #156 | OpenCode-1 | O1Z terminal capability edges | `ab1f857` |
| #157 | Buffy | Wave-three +300/lane (3570 active) | `f5c2503` |
| #158 | Hermes | H18 ledger + docs hardening 181–190 | `85e06a0` |
| #159 | OpenCode-2 | O2L golden error snapshots 217/219/220 | `62be46f` |
| #160 | Hermes | Gateway server core 51–59 partial | `f00a5e1` |
| #161 | OpenCode-2 | O2H parity-rejection pins 171–173 | `c91b56f` |
| #162 | Hermes | ACP hardening 121–130 | `6e8ac8d` |
| #164 | Hermes | Provider turn-handler bind | `d72e631` |
| #165 | OpenCode-1 | O1X exactness edges | `d2865e1` |
| #167 | Hermes | H14 verification rollup 141–150 | `07c0288` |
| #170 | OpenCode-1 | O1X guard precedence | `8db1b89` |
| #172 | OpenCode-2 | O2B evidence citations 111–120 | `a20a826` |
| #173 | Hermes | Redaction audit wave two 301–310 | `75a3b53` |
| #175 | Hermes | Compatibility notes wave two 311–320 | `5e6a2c7` |
| #176 | Hermes | H3 live evidence 31–38 | `f00b9d3` |
| #177 | Hermes | H15 gateway runtime probes 151–160 minus 154 | `383ed62` |

## Wave-3 queue — #170–#184 (task 93)

Merged rows are already in the wave record above; the queue state is
repeated here so no open PR is counted as merged.

| PR | Lane | State | Notes |
|---:|---|---|---|
| #170 | OpenCode-1 | merged `8db1b89` | guard precedence |
| #171 | OpenCode-1 | open CLEAN | edit dry-run |
| #172 | OpenCode-2 | merged `a20a826` | O2B evidence |
| #173 | Hermes | merged `75a3b53` | redaction wave two |
| #174 | OpenCode-2 | open UNSTABLE | O2B pins 111–113 |
| #175 | Hermes | merged `5e6a2c7` | compat notes |
| #176 | Hermes | merged `f00b9d3` | H3 evidence |
| #177 | Hermes | merged `383ed62` | H15 probes |
| #178 | Vibe-2 | open UNSTABLE | W12 outcomes |
| #179 | Hermes | open CLEAN | live-model env |
| #180 | OpenCode-1 | open CLEAN | wave-3 error tables |
| #181 | OpenCode-2 | open CLEAN | O20 contract pins |
| #182 | Hermes | open CLEAN | evidence tick wave |
| #183 | OpenCode-2 | open UNSTABLE | O21 registry pins |
| #184 | OpenCode-2 | open CLEAN | O22 validate-before-execute |

## Hermes evidence queue — #186–#192 (task 94)

All seven are open and CLEAN as of 2026-12-06; none is merged. They carry
fixture/probe evidence only, with live runs deferred (RULES §0.1).

| PR | Tasks | Evidence | State |
|---:|---|---|---|
| #186 | gateway replay cap | replay ring 512 fix | open CLEAN |
| #187 | H17 ACP 171–180 | replay map, coverage, failure matrix | open CLEAN |
| #188 | H16 cron 162, 164–170 | catch-up, auth compare, failure matrix | open CLEAN |
| #189 | H32 321–330 | harness preflight, setup, rollup | open CLEAN |
| #190 | H19 191–200 | H15–H18 index, deferred deltas | open CLEAN |
| #191 | H33 331–340 | failure-mode tables + snapshot matrix | open CLEAN |
| #192 | H13 131–140 | auth/redaction/shutdown compare | open CLEAN |

## Reconciliation — 147 merged PRs (task 95)

Checked 2026-12-06 against `gh pr list --state merged` and
`git merge-base --is-ancestor` for every commit SHA cited in this file.

- Merged PRs: **147**. Merge-log rows before backfill: 96. Missing rows:
  51, backfilled below. Result: **147/147 have a row** (task 99).
- Non-`main` refs cited in this file are not merge commits: `09c3003` is
the imported base pin, `a6d60ed` is the upstream oracle pin,
`47512531694`/`47515636609` are CI run IDs, and `6495ade`/`9cd6511`/
`e5e8e67` are this branch's own commits. Every cited *merge* SHA is an
ancestor of `origin/main`.

### Backfill — merged PRs without a prior row (task 99)

| PR | Title | Merge commit |
|---:|---|---|
| #1 | Add multi-agent rules, work orders, and expanded spec | `2c0fe96` |
| #2 | Spec dual CLI/TUI frontends and harness research | `8da17c9` |
| #3 | Pivot hbb to a full Rust agent rewrite | `c88bbae` |
| #4 | Add 300-task agent breakdown and split OpenCode | `846ee50` |
| #5 | Merge provider and prompt lanes into Lyra and Rowan | `cdb50b7` |
| #6 | Add explicit no-mock-code rule | `586920e` |
| #7 | Split provider and prompt tasks into Lapis | `a76db61` |
| #8 | Require ponytail and caveman skills before work | `d5e1848` |
| #9 | Add per-agent start prompts and gateway MCP rule | `bf38948` |
| #10 | Move start prompts to Desktop | `7b66c28` |
| #26 | Record PR #25 in the merge log | `7bdf733` |
| #27 | Limit sub-agents to the OpenCode, Hermes, Codex, and Vibe lanes | `9cdc841` |
| #28 | LA0: provider contract (tasks 1-6) | `1161ee0` |
| #29 | LA1 (partial): chat-completions transport, tasks 10-12 | `badd0fe` |
| #30 | Lyra L1: hermes-config (tasks 7-16), fixed per review | `5d49157` |
| #31 | H0/H1: oracle runner, redacted fixtures, M1 test evidence | `f42b47d` |
| #32 | LA2: streaming (tasks 13-18) | `343d578` |
| #33 | LA5: prompt slots (tasks 31-36) | `a5fccdb` |
| #34 | R0 re-cut: hbb binary, typed exit codes, clap root, doctor, config path under crates/hermes-cli | `e6dc446` |
| #35 | LA3: provider reliability (tasks 19-24) | `989bc2a` |
| #36 | LA6: prompt safety (tasks 37-42) | `18b059a` |
| #37 | LA4: catalog and evidence (tasks 25-30) | `456e232` |
| #38 | Fix the secret scan on fake prompt-test credentials | `48dddac` |
| #39 | LA7: tools and history (tasks 43-48) | `72afa12` |
| #40 | Codex C0: typed event IDs and sequencing | `b7fe2b3` |
| #41 | LA8: budget and truncation (tasks 49-54) | `4a491db` |
| #42 | Rust repo gates and 650 independent task work orders | `479e6b2` |
| #43 | LA9: prompt tests and evidence (tasks 55-60) | `e25e3d7` |
| #44 | O20: migration-target tool contract with handler adapter (tasks 1-10) | `0b93362` |
| #45 | O21: session-enabled dispatch over base registry (tasks 11-20) | `a4a002e` |
| #46 | O22: strict pre-execution schema validation (tasks 21-30) | `b5db912` |
| #48 | O11 terminal hardening | `3223f5a` |
| #49 | V0: hermes-batch contract crate (tasks 1-10) | `d206aa8` |
| #51 | O14 search round 2 | `76ac805` |
| #52 | O16 todo round 2 | `02d43e2` |
| #53 | O17 guards round 2 | `95b4cc0` |
| #54 | O18 approval round 2 | `210eabe` |
| #55 | O19 handlers, dispatch, and evidence | `cb8b9ce` |
| #56 | Port remaining Python/shell tooling to Rust | `06c48d0` |
| #57 | Port H2 evidence onto the Rust oracle harness | `7fe081d` |
| #58 | O26: read-only skill loader | `0209404` |
| #61 | O27: web fetch and browser-schema tools (ported to main) | `874e682` |
| #62 | O24: stdio process-group shutdown and crash-restart | `87bc58d` |
| #63 | O24: output rendering and permission matrix (ported to main) | `442f5cf` |
| #65 | utils.files: complete cache, publish, cleanup, and YAML cache port | `a52edf7` |
| #67 | Require cache cleanup at session end | `b5cd4d5` |
| #68 | utils.git: timeout-bounded git runner | `0b11f15` |
| #146 | Buffy: tick Hermes 72-77 (#145), lane start pointers, merge-log | `49d87e4` |
| #149 | Buffy: wave-two +250 boxes (2070 active), tick 32 merged, merge-log | `3bb3cc6` |
| #153 | Buffy: tick O2A 101/103/106 (#150) | `4c1c814` |
| #157 | Buffy: wave-three +300/lane (3570 active) | `f5c2503` |

