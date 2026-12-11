# Buffy AFK todos — cycle 8: every item is a PR, merge, or fix

State (2026-12-11, origin/main after #1308 ledger): Mergify auto-queue live. Ledger **147/18093 = 0.81%** (prod 145/6383 = 2.27%). Rust skill: rust-best-practices (tui_gateway._env port this cycle). No local execution (RULES §0.1); CI/gh/git only. Ponytail + caveman active.

Progress: 10/20 live tool flags (items 1-4, 15-18 completed; items 5-14 vibe-lane queue-when-green pending; 19-20 completed by this PR's merge chain).

- [x] 1. PORT PR #1304 `tui_gateway._env` (branch agent/buffy/tui-gateway-env; fmt hunks from CI logs) — MERGED 47998ee (queue #1305).
- [x] 2. OVERLAY PR #1306 `tui_gateway._env` — MERGED 2560113 (queue #1307) →147; tui_gateway pkg done 0→1, missing 131→130 asserted live.
- [x] 3. LEDGER PR #1308 (manual from `ci/ledger-refresh-48709470543`, run PR-create denied as known) — MERGED b7fc550 (queue #1309); verified from branch file 147/18093 = 0.81%, prod 145/6383 = 2.27%.
- [x] 4. RECHECK PR #1196 `hermes_cli.config_defaults` — still MERGEABLE stale 2026-12-10T21:06Z, rust checks fail both OSes (unchanged since 2026-12-10 diagnoses E0599/E0308); vibe-lane fix pending, not queued.
- [x] 15. DIAGNOSE PRs #1172/#1174/#1175 CONFLICTING trio — rechecked 2026-12-11 cycle 8, still CONFLICTING stale (2026-12-10T02-03Z); vibe-owned branches, solo mechanical rebase unsafe; blocker stands.
- [x] 16. SOLO SCAN @ live main — winner: `plugins.platforms.telegram.telegram_intake` (18 lines, pure effective-message identity predicate, hermes-platforms). Seam-blocked skipped: cycle-6 list plus `approval.detection.variation_selectors`, `hermes_cli.dashboard_auth.plugin_activation`, `gateway.platforms.api_server_config_guard`, `agent.auxiliary_key_rotation`, subcommand parsers (argparse seam) `hermes_cli.subcommands.*`. Next candidate noted: telegram_intake.
- [x] 17. RECHECK PR #1199 `terminal_backends.process_registry` — still MERGEABLE stale 2026-12-10T20:38Z, rust checks fail both OSes (E0609/E0063 diagnoses stand); vibe fix pending, not queued.
- [x] 18. OVERLAY audit: no other on-main ports found missing rows this cycle (bedrock/_env rows live); totals 147 done / 145 prod asserted pre-commit.
- [x] 19. LEDGER PR #1308 — see item 3 (merged b7fc550, queue #1309).
- [x] 20. CYCLE REPORT (this file, cycle 8) — PR + Mergify queue; recheck found no open PRs above #1199 besides solo chain (all merged) as of final batch.

Items 5-14 open (unchanged vibe lane, rechecked cycle 8 final batch):
- [ ] 5. QUEUE PR #1188 `hermes_platform.resolver.__init__` when MERGEABLE+green — UNKNOWN stale 2026-12-10T06:53Z.
- [ ] 6. QUEUE PR #1192 `hermes_platform.host.__init__` when MERGEABLE+green — UNKNOWN stale.
- [ ] 7. QUEUE PR #1191 `hermes_agent.compat.finder` when MERGEABLE+green — UNKNOWN stale.
- [ ] 8. QUEUE PR #1190 `hermes_agent.compat.loaded_modules` when MERGEABLE+green — UNKNOWN stale.
- [ ] 9. QUEUE PR #1189 `hermes_platform.resolver.windows_system` when MERGEABLE+green — UNKNOWN stale.
- [ ] 10. QUEUE PR #1187 `hermes_platform.resolver.base` when MERGEABLE+green — UNKNOWN stale.
- [ ] 11. QUEUE PR #1186 `hermes_agent.compat.paths` when MERGEABLE+green — UNKNOWN stale.
- [ ] 12. QUEUE PR #1185 `hermes_agent.compat.moves` when MERGEABLE+green — UNKNOWN stale.
- [ ] 13. QUEUE PR #1184 `hermes_agent.compat.required_names` when MERGEABLE+green — UNKNOWN stale.
- [ ] 14. WATCH PRs #1181 `resolver.core`, #1182 `host.runtime`, #1183 `host.products` — UNKNOWN stale; queue each when MERGEABLE+green.

## Cycle report 2026-12-11 (cycle 8)
- Todos: 10/20 done (live flags; items 5-14 contingent on vibe lane)
- Rust skill: rust-best-practices (tui_gateway._env port; scan/overlay/ledger otherwise)
- PRs queued/merged this cycle: #1304 tui_gateway._env port (47998ee, queue #1305; fmt fix on-branch), #1306 overlay (2560113, queue #1307), #1308 ledger (b7fc550, queue #1309) — all via Mergify queue, none manually merged. Prior cycle close: #1302 cycle-7 report merged 24486aa (queue #1303).
- Rows done: 146 -> 147 (tui_gateway._env new port); ledger 0.81% stays 0.81% (147/18093), prod 2.26% -> 2.27% (145/6383)
- Active blockers: vibe batch #1184-#1192 + #1181-#1183 UNKNOWN (stale since 2026-12-10, vibe lane cannot edit); #1196/#1199 MERGEABLE but rust red both OSes awaiting vibe compile fixes (diagnoses posted, rechecked unchanged cycle 8); #1172/#1174/#1175 CONFLICTING stale; ledger workflow PR-create denied (manual PR pattern proven repeatedly)
- Next 5: (a) solo port `plugins.platforms.telegram.telegram_intake` (18 lines, pure identity predicate, hermes-platforms) + overlay/ledger loop; (b) recheck #1196/#1199 for vibe fix commits, queue when green; (c) queue #1188/#1192 when MERGEABLE+green; (d) watch #1181-#1183 trio; (e) diagnose #1172/#1174/#1175 again if vibe pushes land
