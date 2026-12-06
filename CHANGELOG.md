# Changelog

All notable changes to `hbb` are recorded here.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).
Versions follow [Semantic Versioning](https://semver.org/).

## [Unreleased]

> Newest first within `[Unreleased]`; every entry uses a Keep a Changelog
> type heading (Added/Changed/Deprecated/Removed/Fixed/Security). Merge and
> gate detail: [verification/merge-log.md](verification/merge-log.md).

### Added — 2026-12-06 auto-merge policy and B10–B14 upkeep

- Added [`verification/auto-merge-policy.md`](verification/auto-merge-policy.md):
  eligibility, blocklist, UNSTABLE retry, merge order, kill switch, actor
  permissions, post-merge records, rollback, hours, required checks,
  CODEOWNERS audit, path ownership, throttle, conflict window, and the
  dry-run checklist (B11–B12, tasks 71–89).
- Added [`verification/b11-b14-review.md`](verification/b11-b14-review.md)
  and refreshed [`verification/b10-review.md`](verification/b10-review.md)
  for tasks 61–110.
- Merge log now carries an entry template, a per-week summary format, the
  #152–#177 wave record, O1/O2 and Hermes queue tables, and a 51-row
  backfill so all 147 merged PRs have a row (tasks 91–100).
- Two enforcement gaps are recorded, not hidden: `main` has no branch
  protection (G1) and `.github/CODEOWNERS` is absent (G2).

### Added — 2026-12-06 O1/O2 wave-3 queue recorded

- Merged on `main`: #170 (O1X guard precedence) and #172 (O2B evidence).
- Open, **not merged**: #171, #174, #178, #180, #181, #183, #184. Queue
  state and evidence are in the
  [merge log](verification/merge-log.md#wave-3-queue--170184-task-93).

### Added — 2026-12-06 Hermes evidence queue recorded

- Open, **not merged**: #179, #182, and #186–#192 (gateway replay, H17
  ACP, H16 cron, H32 harness, H19 rollup, H33 failure modes, H13
  cross-surface). All carry fixture/probe evidence only; live runs stay
  deferred under RULES §0.1. See the
  [merge log](verification/merge-log.md#hermes-evidence-queue--186192-task-94).

### Changed — 2026-12-06 Buffy to 2000 boxes, six-lane roster

- Buffy's ledger is 2000 boxes: B0–B40 (370), B41 (371–490, the folded Lyra,
  Rowan, and Lapis work), B42–B56 (491–2000, crate waves across foundation,
  config, state, providers, prompt/context, CLI, contracts, verification,
  oracle tooling, CI, docs, desktop/TUI, security, compatibility, release).
- Deleted `agents/lyra.md`, `agents/rowan.md`, `agents/lapis.md`; all 120 boxes
  are in `buffy.md` B41 with their checked state, and their paths are Buffy's.
- Roster is six lanes only: Buffy 2000, OpenCode-1/2 2500 each, Hermes 2500,
  Vibe-1 2500, Vibe-2 2500. Total 14500, nothing archived.
- Repointed ASSIGNMENTS, TASK-INDEX, TODO, agents/README, AGENTS.md, and the
  start prompts at the folded layout; no stale lane links remain.

### Changed — 2026-12-06 lane adoption, nothing archived

- Adopted the closed Lyra (30), Rowan (30), and Lapis (60) lanes into Buffy:
  120 boxes are active again, their paths are Buffy-owned (not frozen), and
  they are worked on `agent/buffy/` branches. Buffy now carries 490 boxes.
- Marked `agents/codex.md` SUPERSEDED, not archived: its 300 seed boxes were
  re-cut as the W ledger in `vibe-2.md`, so they are counted once with one
  owner per range. Ticking them again would duplicate 300 loop tasks.
- Reactivated `TODO.md` sections B–E and H plus J79 (41 milestone lines),
  retagged to `[buffy/B]`. Active milestone target 39 → 80.
- Published real counts: **12990 active tasks, 0 archived** (Buffy 490 + five
  lanes × 2500). The old `1720`/`12870` headers were stale.

### Added — 2026-12-05 Hermes fifth block (301–350)

- Added 50 verification-only tasks to Hermes (H30 redaction audit wave
  two, H31 compatibility notes wave two, H32 oracle harness hardening, H33
  failure-mode matrices, H34 rollup); no production Rust. Active backlog:
  1820 tasks.

### Added — 2026-12-05 OpenCode-1 fifth block (351–400)

- Added 50 tasks to OpenCode-1 (O1Z terminal capabilities, O1AA read-ahead
  cache, O1AB write journal, O1AC search filters, O1AD rollup) at the lane's
  request; all target local-tool paths already on `main`. Active backlog:
  1770 tasks.

### Changed — 2026-12-05 Codex cut, Vibe-2 stands up

- Cut the Codex lane: 300 tasks archived as INACTIVE in `agents/codex.md`
  (history preserved). Loop/turn/event/approval/dispatch ownership moves to
  the new Vibe-2 lane (`agents/vibe-2.md`, 300 tasks W0–W29); W0–W5 re-cut
  the six conflicted Codex PRs against current `main`.
- Topped Hermes to 300 tasks (H25–H29 second probe waves, fixture
  lifecycle, ledger automation). OpenCode-1/2 and Vibe-1 already carry 350
  each and were left untouched. Active backlog: 1720 tasks; archived: 420.

### Added — 2026-12-05 fourth task expansion, all active lanes

- Added 50 independent tasks to Codex (251–300, C25–C29), Hermes (201–250,
  H20–H24), OpenCode-1 (301–350, O1U–O1Y), OpenCode-2 (301–350, O2U–O2Y),
  and Vibe (301–350, V30–V34), plus Buffy B10 (61–70, lane support).
  Active backlog: 1670 tasks.
- No new task waits on another active lane; all target contracts already on
  `main`. Execution stays disabled: static work only, CI verifies.

### Added — 2026-12-05 third task expansion, all active lanes

- Added 50 independent tasks to Codex (201–250, C20–C24: budget, dispatch,
  approval, cancellation edges), Hermes (151–200, H15–H19: gateway/cron/ACP
  runtime probes, ledger hardening), OpenCode-1 (251–300, O1P–O1T),
  OpenCode-2 (251–300, O2P–O2T), and Vibe (251–300, V25–V29), plus Buffy
  B9 (51–60, merge-train hardening). Active backlog: 1410 tasks.
- No new task waits on another active lane; all target contracts already on
  `main`. Execution stays disabled: static work only, CI verifies.

### Added — 2026-12-05 harness gap-analysis survey

- Added `research/harness-gap-analysis.md`: 28-capability survey of Claude
  Code, Codex CLI, OpenCode, Cursor, Aider, and others against Hermes.
  Survey only; implementation is deferred to the end of the backlog.

### Added — 2026-12-05 Codex, Hermes, OpenCode, and Vibe expanded again

- Added 50 independent tasks to each of Codex (151–200, C15–C19), Hermes
  (101–150, H10–H14), OpenCode-1 (201–250, O1K–O1O), OpenCode-2 (201–250,
  O2K–O2O), and Vibe (201–250, V20–V24). Active backlog: 1150 tasks.
  New blocks cover loop cancel/budget/event-schema edges, gateway/cron/ACP
  hardening, local-tool and registry/MCP deep edges, and batch/platform
  durability with explicit blocked-unless-unblocked adapter rules.
- No new task waits on another active lane; all target contracts already on
  `main`. Execution stays disabled: static work only, CI verifies.

### Changed — 2026-12-05 merge train, active lanes

- Merged 16 PRs into `main`: Codex #64, #72, #85, and #89; OpenCode-2 #77
  and #79; OpenCode-1 #76, #78, #80, and #83; Hermes #81, #82, #84, #86,
  and #88; Vibe #87. Every merged PR had green repo-gate, macOS, and
  Ubuntu checks.
- Merged Codex #90 (event wire docs) and OpenCode-2 #91 (dispatch
  validation) once their CI went green: 18 lane PRs merged total.
- Merged OpenCode-2 #92 and #93, Hermes #95, and OpenCode-1 #98: 22 lane
  PRs merged total.
- OpenCode-1 #94 (O1K terminal edges) landed after its macOS check was fixed:
  23 lane PRs merged total.
- Merged Codex #96 and #101, OpenCode-2 #97, Hermes #99, and OpenCode-1
  #100: 28 lane PRs merged total. Codex #102 and #103 conflict with merged
  #101 and need owner rebases; Hermes #104 still awaits CI.
- Merged Hermes #104 (H9 status matrix) and #105 (H6 cron contract): 30
  lane PRs merged total. Codex #102 and #103 stay green-but-conflicting and
  need owner rebases; OpenCode-1 #106 reports no checks and needs a CI +
  rebase check.
- Merged Hermes #107 (H4 gateway protocol contract from pinned OpenRPC,
  fixtures, pytest): 31 lane PRs merged total.
- Merged Codex #109 (C1.16 turn transitions), #110 (C1.17 provider
  failure), and #111 (C1.18 tool failure): 34 lane PRs merged total.
- Merged OpenCode-2 #112 (O29 evidence) and OpenCode-1 #106 (O1N guards):
  36 lane PRs merged total.
- Merged Codex #113 (C1.19 redacted turn snapshot): 37 lane PRs merged
  total.
- Merged Codex #114 (C1.20 lifecycle), Hermes #116 (H9 #95 changelog
  drafts), and Codex #117 (C2.21 chat request builder): 40 lane PRs merged
  total.
- Merged Vibe #115 (V3 platform contract, macOS fixed by owner),
  OpenCode-1 #118 (O1N guard follow-up), OpenCode-2 #120 (O22 snapshots),
  and Codex #121 (C2.22-26 stream events): 44 lane PRs merged total.
  Buffy #70 (roster expansion) and #108 (B12 drift tests) are fully green
  and await maintainer merge.
- Merged Codex #123 (C2.27-30 stream rejection) and OpenCode-1 #124 (O1R
  edit conflicts): 46 lane PRs merged total. Buffy #122 (H9 matrix refresh)
  is fully green and awaits maintainer merge.
- Merged OpenCode-1 #125 (O1Q read consistency): 47 lane PRs merged
  total. OpenCode-1 #126 (O1S scale) hit the known macOS `wire.rs`
  localhost flake; owner re-run will confirm.
- Merged OpenCode-1 #127 (O1Q write conflict edge): 48 lane PRs merged
  total.
- Merged Codex #128 (C4 turn budgets): 49 lane PRs merged total.
  OpenCode-2 #129 fails the fmt gate (long assert lines); owner runs
  `rustfmt` and pushes.
- Merged OpenCode-1 #126 (O1S scale, flake confirmed on re-run) and Codex
  #130 (C5 approval contract): 51 lane PRs merged total.
- Merged OpenCode-2 #129 (O2G/O2M registry edges, fmt fixed by Buffy) and  Hermes #131 (ACP contract-types crate): 53 lane PRs merged total.
  OpenCode-2 #132/#133 had fmt-only failures, also fixed by Buffy; merge on
green.
- Merged OpenCode-2 #133 (web-fetch pins), OpenCode-1 #135 (todo
  reorder) + #139 (terminal limits doc), and Hermes #140 (H9 gates re-run
  97/98/100, task 39 flipped with evidence): 57 lane PRs merged total.
- Left Codex #69, #71, #73, and #75 open: all touch
  `hermes-agent/src/event.rs` and conflict with merged #64/#72, so the owner
  must rebase. Left Rowan #66 and Lapis #74 open but unmerged: those lanes
  are cut and their paths are frozen. Buffy PR #70 stays open: the
  integrator does not merge its own PR.

### Removed — 2026-12-05 Lyra, Rowan, and Lapis cut from the active roster

- Cut Lyra (30 tasks), Rowan (30), and Lapis (60) from active coordination.
  Active backlog is now 900 tasks: Buffy 50, Codex 150, Hermes 100, and 200
each for OpenCode-1, OpenCode-2, and Vibe.
- Preserved the inactive lane files and Lapis's 50 checked tasks for history.
  Inactive paths are frozen; no active lane may edit them unless Buffy
  reactivates the lane.
- Marked TODO sections B–E and H plus J79 as CUT. Active milestone target is
  now 39 tasks.

### Added — 2026-12-05 OpenCode and Vibe lanes expanded to 200

- Added 50 independent tasks to OpenCode-1 (151–200), OpenCode-2 (151–200),
  and Vibe (151–200). Total work orders: 1020. New blocks cover terminal
  lifecycle, filesystem edges, search, todo/session state, guard/evidence,
  schema validation, registry lifecycle, toolsets, MCP transport limits,
  later tools, batch scheduling, trajectory durability, platform semantics,
  adapter resilience, and release evidence.
- No new task waits on another lane; all target contracts already on `main`.

### Added — 2026-12-05 verification closeout

- Added `verification/utils-alias-map.md`: the `utils` ledger key is a
  historical package alias for `hermes-utils`, not a module; `utils.files` and
  `utils.git` evidence is linked from the ledger source, and the next queue is
  `path_safety`, `env`, `text`, `spill_safety`, `url_safety`.
- Added `verification/merge-queue.md`: audited open PRs #70, #66, #64, and #69;
  all three required checks are green and all are mergeable. #64 and #69 are
  independent, so neither is superseded; they merge sequentially. Added
  branch-cleanup and cache-only worktree-cleanup policy.
- Added `verification/cache-cleanup.md`: main tree is 383 MB with no `target/`
  or Python caches and 551 GiB free. Two worktree `target/` caches total 4.1 GB
  and were left in place because a cargo test was active; no source removed.
- Added `verification/m1-status.md`: M1 is not complete; pin `a6d60ed`, ledger
  68/18,093 (0.38% strict; 1.07% production), and no live no-Python turn yet.
- `verification/README.md` now records the no-execution evidence limitation:
  agents write the test and mark it deferred; CI or Buffy runs it.

### Changed — 2026-12-05 870-task lanes and execution-disabled agents

- Added 220 independent tasks: 50 each to Codex, OpenCode-1, OpenCode-2, and
  Vibe (101–150), and 20 to Buffy (31–50). Total work orders: 870. All new
  tasks target contracts already on `main`; no lane waits on another branch.
- Agent sessions no longer run project code. `RULES.md` §0.1 forbids `cargo`,
  tests, scripts, binaries, package managers, oracle/fixture servers, and repo
  gates; CI or Buffy runs verification. Every start prompt and lane file now
  says to re-read `RULES.md` at the start of every task and marks executable
  checks deferred.

### Changed — 2026-12-05 merge train and utils.files

- Merged O26 skills (#58), O27 web/browser tools (#61), O24 stdio
  process-group shutdown (#62), and the previously unopened O24
  output/permission branch (#63) onto `main`.
- Ported the remaining `utils.files` surface to `hermes-utils::files`: BLAKE2b
  cache digests, racy-mtime keys, exclusive publish, age-based sweeps,
  read-only tree removal, and the cached YAML reader. Atomic writers are
  reused, not duplicated. Evidence: `verification/utils-alias-map.md`.
- Ledger: **67 of 18,093 rows done** (0.37% strict; 1.05% production).

### Added — 2026-12-05 utils.git

- Ported `utils.git::run_git`: timeout-bounded argv execution, closed stdin,
  lossy UTF-8 capture, environment replacement, and non-zero exits returned
  as data. Five tests. Evidence: `verification/utils-alias-map.md`.
- Ledger: **68 of 18,093 rows done** (0.38% strict; 1.07% production).

### Changed — 2026-12-05 remaining Python/shell tooling ported to Rust

- Ported inventory, ledger, oracle runner, fixture redaction, leak scan, and
  the three fixture captures to `crates/xtask`; the MCP stdio/HTTP fixtures are
  now the Rust `mcp_fixture` test binary.
- Removed every tracked `.py`/`.sh` file. The oracle capture still executes the
  pinned upstream Python tree by design (that tree is the reference under
  test); the harness invoking it is Rust.

### Changed — 2026-12-05 Rust gates and 650-task lanes

- Replaced the Python/shell repo gates with `crates/xtask`: `docs`,
  `scan-secrets`, and `scan-no-mock`. CI now runs the Rust gates.
- Removed one-off Python generators and the legacy hook/GitHub-metadata
  scripts; their generated artifacts remain committed.
- Expanded Codex, OpenCode-1, OpenCode-2, Hermes, and Vibe to 100 independent
  tasks each. Total work orders: 650. Expanded lanes use contracts already on
  `main` and do not block each other.
- `tools/README.md` records the Rust tooling surface and the oracle boundary.

### Changed — 2026-12-05 Sub-agent delegation

- Start prompts and rules now limit sub-agents to the OpenCode-1, OpenCode-2,
  Hermes, Codex, and Vibe lanes. Every sub-agent gets its own branch and a
  non-overlapping task-ID range; the lane owner reviews and opens the PR.

### Decided — 2026-12-05 Python plugin compatibility

- Python `register(ctx)` plugins are a documented gap through M4. The only
  future path is an opt-in M5 sidecar speaking upstream protocol v1; native ABI
  is rejected. Decision and evidence:
  `research/option-b/plugin-compatibility.md`.
- Closed the M0 checklist on base, retarget, contracts, CI, and ledger. The one
  post-M0 gap is B1-12 compile-time contract tests, which stay open until the
  real config/session/provider/event/approval/tool types land. No placeholders
  were added.

### Fixed — 2026-12-05 clippy gate restored

- Cleared every clippy warning in the imported workspace and restored
  `cargo clippy --workspace --all-targets -- -D warnings` in CI for macOS and
  Ubuntu.
- Grouped oversized public signatures into `CookieAttrs`, `SearchFilterSet`,
  `AuxiliaryRouting`, `OnePasswordCacheOptions`, and `EventFilter`; removed two
  dead encrypted-cache parameters from the Bitwarden fetch path. All callers and
  tests were updated.
- Removed dead test helpers, unused imports/constants, and field-reassignment
  patterns. No blanket allow was added. Evidence: `verification/b2-clippy.md`.

### Fixed — 2026-12-05 CI portability and merge-train audit

- Made the UTC fallback test assert the host's actual local offset instead of
  assuming a non-UTC machine, so macOS and Linux CI agree.
- Made the verify-runner readiness test take a free port and allow a 60s window
  instead of hard-coding port 8123 and 30s; slow CI runners no longer fail a
  readiness path that succeeds.
- Corrected the M0 clippy inventory to 28 unique lane-owned sites (the older 47
  counted duplicate targets) and reproduced the logging oracle failure under
  Python 3.14.8 as well as 3.15.2.
- Audited open PRs #11–#21 against the imported tree. All predate the base
  import; #11–#20 need rebases into the existing `hermes-tools` crate and #21
  targets the removed `hb-cli` scaffold. Decisions are in
  `verification/merge-log.md` and the M1 issue #23.

### Added — 2026-12-05 base import and retarget

- Imported `1deat0r/hermes-agent-rust` at `09c3003` with its MIT license,
  `NOTICE`, provenance, 14 crates, inventory tooling, and oracle fixtures.
- Pinned upstream Hermes Agent v0.23.6 at `a6d60ed` in `upstream/PINNED` and
  exported that exact git tree for inventory generation.
- Retargeted the ledger: 18,093 modules, 4,158,815 lines, 66 done (0.36% strict;
  1.03% production). 126 done rows were demoted: 96 LOC drifts and 30 modules
  absent at the new pin. `hermes_logging` stays partial on a red oracle test.
- Added `rust-toolchain.toml`, macOS/Linux CI for fmt and tests, a secret scan,
  a no-mock scan, a docs gate, and a PR evidence template.
- Added `research/option-b/retarget.md`, `research/option-b/contracts.md`,
  `HANDOFF.md`, `verification/m0.md`, and `verification/merge-log.md`.

### Changed — 2026-12-05 Option B pivot

- Product scope changed from a Rust gateway client to a full Rust Hermes Agent
  runtime. The Python agent is now a test oracle, not a runtime dependency.
- Selected `1deat0r/hermes-agent-rust` (MIT) as the parity base and retargeted
  the target from its `5d59366` pin to the installed Hermes v0.23.6 at
  `a6d60ed`.
- Replaced `SPEC.md`, `PLAN.md`, `TODO.md`, `RULES.md`, `FILEMAP.md`, and
  `AGENTS.md` with the full-runtime contract, architecture, 80-task backlog,
  data-compatibility rules, and new ownership map.
- Added `research/option-b/base-decision.md` with the base/license comparison
  and rejected alternatives.
- Added `research/option-b/week-one.md`: one real no-Python vertical slice,
  the critical path, and the realistic limits of a week of parallel work.
- Added `agents/ASSIGNMENTS.md`: non-overlapping lanes for Buffy, Lyra, Rowan,
  Codex, two OpenCode agents, Hermes, and Vibe.
- Marked the old client-only work orders and CLI requirements as historical
  references.
- Added granular work orders for all lanes in `agents/`, split
  OpenCode into local tools and registry/toolsets/MCP, and indexed 300 tasks in
  `agents/TASK-INDEX.md`.
- Split the merged provider and prompt/context work out of Lyra and Rowan into
  a new lane, Lapis. Nine lanes, 300 tasks: Lyra 30, Rowan 30, Lapis 60.
- Added a standalone no-mock-code rule to `RULES.md`: fake success, stubs,
  `todo!()`, fixture-backed production paths, and “wire later” branches are
  rejected.
- Added a mandatory session-start rule: every agent must load and use the
  `ponytail` and `caveman` skills before reading or changing code.
- Added a mandatory gateway-MCP rule: use the configured tool-capable `gateway`
  server, not the later `hermes-gateway-v1` server or a substitute.
- Added short new-chat prompts for all nine lanes; the working copy now lives
  on the user's Desktop outside this repo.

### Added — pre-Option-B spec and work orders

- Deep `SPEC.md` product contract for a shared backend with a default CLI and
  an opt-in TUI: requirement IDs, lifecycle flows, protocol obligations,
  interface switching, command surface, UI states, testing matrix, milestones,
  and per-task ownership.
- `FILEMAP.md` with every planned source file, owner, purpose, and package.
- `research/frontend/harness-survey.md`: Codex, Claude Code, Gemini CLI,
  OpenCode, Crush, and Hermes frontend survey with sources.
- `research/frontend/gaps.md`: adopt/match/research/reject triage.
- `research/frontend/investigation-backlog.md`: I1–I20 open frontend questions.
- Integrator work order `agents/buffy.md` for spec control, PR gating, live
  conformance, security, performance, release, harness research, frontend
  parity, and acceptance sign-off.
- `verification/` workspace for reproducible merge, security, performance, and
  acceptance evidence.
- Parallel work orders for Lyra (backend/protocol/config), Rowan
  (CLI/TUI/ops/release), and Buffy (integrator), with no overlapping file
  ownership.
- Crate skeletons for `hb-core`, `hb-protocol`, `hb-rpc`, `hb-tui`, and
  `hb-compat` so each agent has an exclusive workspace path.
- Root `AGENTS.md` entry point for repository agents.

### Changed (historical client plan)

- Product scope: CLI is the default; TUI is an opt-in second frontend selected
  by `--tui`, `HB_INTERFACE`, or `display.interface`, with `--cli` as the
  override. Both share one session and protocol client.
- `TODO.md` expanded to 70 tasks, including TUI shell, rendering, overlays,
  productivity, switching, and frontend research.
- `RULES.md` now covers both interfaces: CLI no alternate screen; TUI opt-in,
  TTY-only, and always restores the terminal.
- `agents/README.md` assigns `research/frontend/**`, `FILEMAP.md`, and shared
  docs to Buffy, and adds the frontend integration order.
- `PLAN.md` profile and session notes now match the verified contract.
- The repository is public.

## [0.1.0] - 2026-12-05

### Added — 0.1.0 workspace

- Cargo workspace with the `hb` binary.
- Offline `hb doctor` and `hb config path`.
- Release profile: LTO, one codegen unit, abort on panic, strip symbols.
- Project research corpus: CLI help, subcommands, config keys, environment
  names, database tables/schema, documentation index, provider, toolset, and
  platform inventories.
- Full-system plan and 50-task backlog.

### Known limitations

- `hb chat` and the gateway client are not implemented.
- Neither CLI nor TUI chat exists.
- No model call, live chat, approval flow, or reconnect test has run.
- Remote gateway auth/TLS and performance baselines are unverified.

## Wave-two expansion — 2070 active tasks

- Merged #132 (O2F/O2L schema hardening), #134 (O2C/O2I MCP transport),
  #138 (Hermes cron core), #147 (O1U todo workflow), #148 (O1V guard
  composition); ticked 32 proven boxes (O1 301–305/310–314/320,
  O2 102/151–154/157–158/181–187/212–214/216/232/234, H69).
- +250 open boxes: O1 O1AE–O1AI (401–450), O2 O2Z–O2AD (351–400),
  Hermes H35–H39 (351–400),  Vibe-1 V35–V39 (351–400), Vibe-2 W30–W34
  (301–350). All independent, same-file batchable, max 3 per PR.

### Changed — 2026-12-06 merge wave #152–#177 (20 merged)

- Merged 20 PRs into `main` in order: #152 (cron hardening), #153 (O2A
  tick), #154 (O2A registration/schema gate), #155 (O2E fixture audit),
  #156 (O1Z capability), #157 (wave-three roster), #158 (ledger audit),
  #159 (O2L error snapshots), #160 (gateway server core), #161 (O2H pins),
  #162 (ACP hardening), #164 (turn-handler), #165 (exactness), #167 (H14
  rollup), #170 (guard precedence), #172 (O2B evidence), #173 (redaction
  wave two), #175 (compat notes wave two), #176 (H3 live evidence), #177
  (H15 gateway probes). Every merged PR had green repo-gate, macOS, and
  Ubuntu checks. Detail: [merge log](verification/merge-log.md).
- Left conflicted for owner rebase: #69/#71/#73/#75 (superseded by red
  #137), #102/#103 (superseded by red #136), #108 (own, rebased here),
  #163, #171. Left red-rust for owner fix: #168/#169/#174 (O1/O2),
  #166/#151/#142/#141/#137/#136 (Vibe-2), #74 (cut Lapis).
- Ledger audit (tasks 189–190): `verification/h18-ledger-audit.md`
  reconciles the ledger at 68 done / 105 partial / 17,920 missing of
  18,093 rows with a 10-row spot check; oracle re-run green
  (525 passed, 6 skipped). Freshness policy drafted in the rollup.
- Verification rollup (task 148): `verification/h14-rollup.md`
  aggregates H0–H13 verdicts, 18 deferred checks with owners, and a
  20-fixture inventory (all parse, SHA-256 pinned).
- Compatibility notes wave two (task 320):
  `verification/compatibility-notes-wave2.md` records ACP-server and
  gateway-server wire-real surfaces with adapter examples, plus 4 live
  contract deviations for the gateway lane to reconcile.

## Vibe-2 merge desk + loop-ledger adoption — 12870 active (ledger shared)

- Vibe-2 moves to merge desk (triage, merge-log, status-matrix, green-PR
  flags; no loop code, no rebases of other lanes, no own-PR merges).
- W0–W249 (2500 boxes) adopted out, worked in place in `vibe-2.md`:
  W0–W82 OpenCode-1, W83–W165 OpenCode-2, W166–W249 Vibe-1. One owner
  per box; Vibe-2 ticks on adopter merge. Hermes stays verification-only.
- O1/O2/Vibe-1 lane files gain an adoption-scope note each; no box text
  moved, numbering untouched, docs-gate counts per file unchanged.
  Active total stays 12870 (Buffy 370 + 5 × 2500, ledger shared).
  Adopted workload: O1 2500 own + 830 adopted, O2 2500 own + 830
  adopted, Vibe-1 2500 own + 840 adopted — every lane holds 2500+.

## Wave-five expansion — 12870 active tasks

- +500 boxes per working lane (+2500 total): O1 O1HI–O1JF (2001–2500),
  O2 O2HI–O2JB (2001–2500), Hermes H200–H249 (2001–2500,
  verification-only: probes, matrices, audits, notes, rollups — no
  production Rust), Vibe-1 V200–V249 (2001–2500), Vibe-2 W200–W249
  (2001–2500). Lowest-open-first, same-file batchable, max 3 boxes per
  PR; prior waves stay open below and are worked first.
- +300 Buffy boxes (B11–B40, tasks 71–370): auto-merge policy/guardrails,
  merge-log/changelog/matrix/gaps upkeep, lane audits, triage waves,
  blocker adjudication, no-execution enforcement, release support.
  Headers, TASK-INDEX, ASSIGNMENTS, and the docs gate updated in
  lockstep. Active total 12870 (Buffy 370 + 5 × 2500); archived cut
  lanes unchanged at 420.

## Wave-four expansion — 10070 active tasks

- +1250 boxes per working lane (+6500 total): O1 O1BN–O1HH (751–2000),
  O2 O2BI–O2HH (701–2000), Hermes H70–H199 (701–2000, verification-only:
  probes, matrices, audits, notes, rollups — no production Rust),
  Vibe-1 V70–V199 (701–2000), Vibe-2 W65–W199 (651–2000). Lowest-open-first,
  same-file batchable, max 3 boxes per PR; headers, TASK-INDEX,
  ASSIGNMENTS, and the docs gate updated in lockstep. Active total 10070
  (Buffy 70 + 5 × 2000); archived cut lanes unchanged at 420.

## Wave-three expansion — 3570 active tasks

- +300 boxes per lane (+1500 total): O1 O1AJ–O1BM (451–750), O2 O2AE–O2BH
  (401–700), Hermes H40–H69 (401–700), Vibe-1 V40–V69 (401–700),
  Vibe-2 W35–W64 (351–650). Lowest-open-first, same-file batchable,
  max 3 per PR; headers, TASK-INDEX, ASSIGNMENTS, and the docs gate
  updated in lockstep.
