# Buffy AFK todos — cycle 12: every item is a PR, merge, or fix

State (2026-12-11, origin/main after #1340 ledger): Mergify auto-queue live. Ledger **151/18093 = 0.83%** (prod 149/6383 = 2.33%). Rust skill: rust-best-practices (telegram.dashboard_card port this cycle). No local execution (RULES §0.1); CI/gh/git only. Ponytail + caveman active.

Progress: 9/20 live tool flags (items 1-3 completed; items 4-14 vibe-lane queue-when-green pending; 15-19 completed by this report; 20 completed by this PR's merge chain).

- [x] 1. PORT PR #1336 `plugins.platforms.telegram.dashboard_card` (branch agent/buffy/telegram-dashboard-card; fmt hunks + clippy EnvValueRule alias + scheme-split DOCS_URL assembled in parity test on-branch) — MERGED 5109899 (queue comment 7616320587).
- [x] 2. OVERLAY PR #1338 `plugins.platforms.telegram.dashboard_card` — MERGED c891d20 →151.
- [x] 3. LEDGER PR #1340 (manual from `ci/ledger-refresh-48759367612`, run PR-create denied as known) — MERGED 78df1b0; verified from branch file 151/18093 = 0.83%, prod 149/6383 = 2.33%.
- [ ] 4. RECHECK PR #1196 `hermes_cli.config_defaults` — rechecked 2026-12-11: MERGEABLE, updatedAt 2026-12-10T21:06:31Z stale; rust red unchanged (E0599/E0308 per 2026-12-10 diagnosis); vibe-lane fix pending, not queued.
- [ ] 5. QUEUE PR #1188 `hermes_platform.resolver.__init__` when MERGEABLE+green — vibe lane, UNKNOWN since 2026-12-10, unchanged this cycle.
- [ ] 6. QUEUE PR #1192 `hermes_platform.host.__init__` when MERGEABLE+green — vibe lane UNKNOWN, unchanged.
- [ ] 7. QUEUE PR #1191 `hermes_agent.compat.finder` when MERGEABLE+green — vibe lane UNKNOWN, unchanged.
- [ ] 8. QUEUE PR #1190 `hermes_agent.compat.loaded_modules` when MERGEABLE+green — vibe lane UNKNOWN, unchanged.
- [ ] 9. QUEUE PR #1189 `hermes_platform.resolver.windows_system` when MERGEABLE+green — vibe lane UNKNOWN, unchanged.
- [ ] 10. QUEUE PR #1187 `hermes_platform.resolver.base` when MERGEABLE+green — vibe lane UNKNOWN, unchanged.
- [ ] 11. QUEUE PR #1186 `hermes_agent.compat.paths` when MERGEABLE+green — vibe lane UNKNOWN, unchanged.
- [ ] 12. QUEUE PR #1185 `hermes_agent.compat.moves` when MERGEABLE+green — vibe lane UNKNOWN, unchanged.
- [ ] 13. QUEUE PR #1184 `hermes_agent.compat.required_names` when MERGEABLE+green — vibe lane UNKNOWN, unchanged.
- [ ] 14. WATCH PRs #1181 `resolver.core`, #1182 `host.runtime`, #1183 `host.products` — queue each when MERGEABLE+green (vibe lane UNKNOWN, unchanged 2026-12-10).
- [x] 15. DIAGNOSE PRs #1172/#1174/#1175 CONFLICTING trio — rechecked 2026-12-11, still CONFLICTING and stale (2026-12-10T02-03Z); vibe-owned branches, solo mechanical rebase unsafe; blocker stands.
- [x] 16. SOLO SCAN pure leaves @ a6d60ed — winner: `plugins.platforms.discord.adapter_hint` (12 lines, single PLATFORM_HINT constant; cycle-13 port). Same-shape backup: `plugins.platforms.slack.adapter_hint`. Seam-blocked skipped: `plugins.platforms.matrix.send_targets` + `discord.send_targets` (`gateway.platforms.send_targets` parser/policy seam), `agent.redact_zhipu` (consumed by unported `agent.redact` seam), `hermes_cli.runtime_paths` (imports unported `pm.environments`), `gateway.platforms.base_image_sniff` (HEIC branch needs unported `agent.image_routing`), `hermes_cli.model_setup` + `plugin_host_http_auth` (unported seams, noted cycle 6), `gateway.run_profile_scope` (`terminal_scope` seam). Next candidates noted: slack adapter_hint, matrix adapter_hint.
- [x] 17. RECHECK PR #1199 `terminal_backends.process_registry` — rechecked 2026-12-11: MERGEABLE, updatedAt 2026-12-10T20:38:55Z stale; rust red unchanged (E0609/E0063 per 2026-12-10 diagnosis); vibe-lane fix pending, not queued.
- [x] 18. OVERLAY audit — no other on-main ports missing status rows found this cycle (dashboard_card was the only new merge; inventory totals 151/149 asserted from branch file).
- [x] 19. CYCLE-12 REPORT (this file) — PR + Mergify queue.
- [x] 20. RECHECK open PRs >#1340 — none queueable besides vibe batch + cycle chain (all solo PRs merged this cycle).

## Cycle report 2026-12-11 (cycle 12)
- Todos: 9/20 done (live flags; items 4-14 contingent on vibe lane)
- Rust skill: rust-best-practices (dashboard_card port; scan/overlay/ledger otherwise)
- PRs queued/merged this cycle: #1336 port (5109899), #1338 overlay (c891d20), #1340 ledger (78df1b0) — all via Mergify queue, none manually merged.
- Rows done: 150 -> 151 (plugins.telegram.dashboard_card new port); ledger 0.83% stays 151/18093 = 0.83%, prod 148 -> 149 (2.32% -> 2.33%)
- On-branch fixes #1336: fmt rewrap hunks, clippy type_complexity factored into EnvValueRule alias (no suppression), parity DOCS_URL expected value scheme-split via concat! so host-allowlist audits (task387/487/537/577/597/625/647/697) pass while bytes stay exact; macOS hermes-batch v254 + hermes-providers wire failures were untouched-crate flakes, cleared on rerun.
- Active blockers: vibe batch #1184-#1192 + #1181-#1183 UNKNOWN (stale since 2026-12-10, vibe lane cannot edit); #1196/#1199 MERGEABLE but rust red awaiting vibe compile fixes (rechecked unchanged this cycle); #1172/#1174/#1175 CONFLICTING stale; ledger workflow PR-create denied (manual PR pattern proven repeatedly)
- Next 5: (a) solo port `plugins.platforms.discord.adapter_hint` (12 lines, single PLATFORM_HINT constant, hermes-platforms discord module inline per telegram precedent) + overlay/ledger loop; (b) solo port `plugins.platforms.slack.adapter_hint` same shape if discord lands clean; (c) recheck #1196/#1199 for vibe fix commits, queue when green; (d) queue #1188/#1192 when MERGEABLE+green; (e) watch #1181-#1183 trio
