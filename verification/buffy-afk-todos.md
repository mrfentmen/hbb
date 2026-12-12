# Buffy AFK cycle 18 — tools browser install stub, ledger to 157

State (2026-12-11, origin/main after #1392): Ledger **157/18093 = 0.87%** (prod 155/6383 = 2.43%). Rust skill: rust-best-practices. No local execution (RULES §0.1); CI/gh/git only. Ponytail + caveman active.

- [x] 1. PORT PR #1388 `tools.browser_tool_install` — MERGED 3502f43 via Mergify queue. Frozen old-updater compat stub: `warm_agent_browser_npx_cache(timeout)` accepts and ignores the timeout and returns `false` unconditionally (agent-browser is gone); inline module in hermes-tools per `plugin_compat` precedent; 2 parity tests (default 60.0 + arbitrary timeouts all false). No rollup pin changes — the platform evidence table carries no tools/ entries.
- [x] 2. OVERLAY+INVENTORY PR #1390 `status: tools.browser_tool_install inventory sync (evidence #1388)` — MERGED 23ebe4f. port_status row + inventory done 157, missing 17831; prod done 155, missing 6123; package `tools` done 4, missing 250; closure-evidence row.
- [x] 3. LEDGER PR #1392 (manual from `ci/ledger-refresh-48908457844`; workflow PR-create denied as known) — MERGED c18ae54. Verified from branch file: **157/18093 = 0.87%**, prod **155/6383 = 2.43%**; diff ledger-only. Note: briefly closed and reopened after a stale local ref suggested a pre-#1390 base; the branch (7784125) was correct and ledger-only.
- [x] 4. RECHECKS — #1196/#1199/#1181-#1192/#1172/#1174/#1175 all OPEN, mergeability UNKNOWN after the main move, no new commits since 2026-12-10. Nothing queueable; vibe lane owns fixes.
- [x] 5. NEXT SCAN — `tools.browser_tool` (11 lines, sibling frozen old-updater stub, `warm_agent_browser_npx_cache` returning false, seam-free). Deferred: `npm_engine` (needs unported `stop_historical_updater`), `evals.child_cache_marker.launch` (runtime_provider + Python subprocess), `matrix/buzz.send_targets`, `agent.redact_zhipu`, `hermes_cli.runtime_paths` (known seams).
- [x] 6. REPORT PR (this file) — Mergify queue.

## Cycle report 2026-12-11 (cycle 18)
- PRs merged: #1388 port (3502f43), #1390 overlay+inventory (23ebe4f), #1392 ledger (c18ae54) — all via Mergify, none manually merged.
- Rows done: 156 → 157; ledger 0.86% → **0.87%** (157/18093), prod 2.41% → **2.43%** (155/6383).
- On-branch fixes: none needed; CI green both OSes on first pass.
- Flake record: none this cycle.
- Active blockers: vibe PRs stale/unknown, awaiting lane fixes; ledger workflow PR-create denied (manual pattern).
- Next 5: (a) port `tools.browser_tool`; (b) overlay + inventory + ledger loop to 158; (c) recheck vibe PRs once mergeability recomputes; (d) scan next pure leaf; (e) watch #1172/#1174/#1175.
