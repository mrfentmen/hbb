# Buffy AFK todos — cycle 6: every item is a PR, merge, or fix

State (2026-12-11, origin/main after #1292 ledger): Mergify auto-queue live. Ledger **145/18093 = 0.80%** (prod 143/6383 = 2.24%). Rust skill: rust-best-practices (checkpoints.refs port this cycle). No local execution (RULES §0.1); CI/gh/git only. Ponytail + caveman active.

Progress: 10/20 live tool flags (items 1-4, 15-18 completed; items 5-14 vibe-lane queue-when-green pending; 19-20 completed by this PR's merge chain).

- [x] 1. OVERLAY PR #1282 `gateway.hosted_room_task_input` — MERGED 5bc7581 (queue #1283); 143 done. Audit: `storage_limits` (#1259/#1262), `hermes_cli.fs_utils`, `hermes_cli.timefmt` rows already done on main — no-op.
- [x] 2. LEDGER PR #1284 (manual from `ci/ledger-refresh-48685532975`, run PR-create denied as known) — MERGED 5787291 (queue #1285); 143/18093 = 0.79%.
- [x] 3. RECHECK PR #1196 `hermes_cli.config_defaults` — still MERGEABLE but rust checks fail, unchanged since 2026-12-10 diagnosis (E0599/E0308); vibe-lane fix pending, not queued.
- [x] 4. RECHECK PR #1199 `terminal_backends.process_registry` — still MERGEABLE but rust checks fail, unchanged since 2026-12-10 diagnosis (E0609/E0063); vibe-lane fix pending, not queued.
- [ ] 5. QUEUE PR #1188 `hermes_platform.resolver.__init__` when MERGEABLE+green — vibe lane, mergeable UNKNOWN since 2026-12-10.
- [ ] 6. QUEUE PR #1192 `hermes_platform.host.__init__` when MERGEABLE+green — vibe lane UNKNOWN.
- [ ] 7. QUEUE PR #1191 `hermes_agent.compat.finder` when MERGEABLE+green — vibe lane UNKNOWN.
- [ ] 8. QUEUE PR #1190 `hermes_agent.compat.loaded_modules` when MERGEABLE+green — vibe lane UNKNOWN.
- [ ] 9. QUEUE PR #1189 `hermes_platform.resolver.windows_system` when MERGEABLE+green — vibe lane UNKNOWN.
- [ ] 10. QUEUE PR #1187 `hermes_platform.resolver.base` when MERGEABLE+green — vibe lane UNKNOWN.
- [ ] 11. QUEUE PR #1186 `hermes_agent.compat.paths` when MERGEABLE+green — vibe lane UNKNOWN.
- [ ] 12. QUEUE PR #1185 `hermes_agent.compat.moves` when MERGEABLE+green — vibe lane UNKNOWN.
- [ ] 13. QUEUE PR #1184 `hermes_agent.compat.required_names` when MERGEABLE+green — vibe lane UNKNOWN.
- [ ] 14. WATCH PRs #1181 `resolver.core`, #1182 `host.runtime`, #1183 `host.products` — queue each when MERGEABLE+green (vibe lane UNKNOWN).
- [x] 15. DIAGNOSE PRs #1172/#1174/#1175 CONFLICTING trio — rechecked 2026-12-11, still CONFLICTING and stale (2026-12-10T02-03Z); vibe-owned branches, solo mechanical rebase unsafe; blocker stands.
- [x] 16. SOLO SCAN pure leaves @ a6d60ed — winners: `agent.checkpoints.refs` (port), `cron.scheduler_delivery_origin` (port already on main, overlay). Seam-blocked skipped: `gateway.run_profile_scope` (`terminal_scope` seam), `agent.compression_automation` (bot_chain/prompt_cache seams), `hermes_cli.model_setup` + `plugin_host_http_auth` (unported `model_setup_flows_common`/`web_server` seams), `gateway.platforms.base_image_sniff` HEIC branch needs unported `agent.image_routing`. Next candidate noted: `agent.bedrock_service_tiers`.
- [x] 17. PORT PR #1287 `agent.checkpoints.refs` (branch agent/buffy/checkpoints-refs; fmt hunks aa18a33 from CI logs) — MERGED b173719 (queue #1289).
- [x] 18. OVERLAYS: PR #1286 `cron.scheduler_delivery_origin` (port on main since #309, row was missing) — MERGED 3fea9e8 →144 (queue #1288); PR #1290 `agent.checkpoints.refs` overlay — MERGED e9eded6 →145 (queue #1291).
- [x] 19. LEDGER PR #1292 (manual from `ci/ledger-refresh-48692896275`) — MERGED (queue #1293); verified from branch file 145/18093 = 0.80%, prod 143/6383 = 2.24%.
- [x] 20. CYCLE REPORT (this file, cycle 6) — PR + Mergify queue; recheck found no open PRs >#1199 besides solo chain (all merged).

## Cycle report 2026-12-11 (cycle 6)
- Todos: 10/20 done (live flags; items 5-14 contingent on vibe lane)
- Rust skill: rust-best-practices (checkpoints.refs port; scan/overlay/ledger otherwise)
- PRs queued/merged this resumed cycle: #1286 (3fea9e8), #1287 (b173719), #1290 (e9eded6), #1292 ledger (queue #1293) — all via Mergify queue, none manually merged. Earlier same-day solo merges (prior segment): #1280, #1282, #1284.
- Rows done: 143 -> 145 (cron.scheduler_delivery_origin overlay of on-main #309 port; agent.checkpoints.refs new port); ledger 0.79% -> **0.80%**, prod 2.21% -> 2.24%
- Active blockers: vibe batch #1184-#1192 + #1181-#1183 UNKNOWN (stale since 2026-12-10, vibe lane cannot edit); #1196/#1199 MERGEABLE but rust red awaiting vibe compile fixes (diagnoses posted, rechecked unchanged); #1172/#1174/#1175 CONFLICTING stale; ledger workflow PR-create denied (manual PR pattern proven repeatedly)
- Next 5: (a) solo port `agent.bedrock_service_tiers` (23 lines, pure tier/route table, hermes-providers) + overlay/ledger loop; (b) recheck #1196/#1199 for vibe fix commits, queue when green; (c) queue #1188/#1192 when MERGEABLE+green; (d) watch #1181-#1183 trio; (e) diagnose #1172/#1174/#1175 again if vibe pushes land
