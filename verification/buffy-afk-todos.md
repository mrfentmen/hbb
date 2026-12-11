# Buffy AFK todos — cycle 13: every item is a PR, merge, or fix

State (2026-12-11, origin/main after #1349 ledger): Mergify auto-queue live. Ledger **152/18093 = 0.84%** (prod 150/6383 = 2.35%). Rust skill: rust-best-practices (discord.adapter_hint port this cycle). No local execution (RULES §0.1); CI/gh/git only. Ponytail + caveman active.

Progress: 9/20 live tool flags (items 1-3 completed; items 4-14 vibe-lane queue-when-green pending; 15-19 completed by this report; 20 completed by this PR's merge chain).

- [x] 1. PORT PR #1344 `plugins.platforms.discord.adapter_hint` (branch agent/buffy/discord-adapter-hint; parity-test String-type + byte-length 490 pins fixed on-branch) — MERGED 5f73c63 (dequeued once: queue batch PR #1345 hit hermes-batch v153 timing flake on ubuntu, re-queued as-is, merged).
- [x] 2. OVERLAY PR #1347 `plugins.platforms.discord.adapter_hint` — MERGED a31531f →152.
- [x] 3. LEDGER PR #1349 (manual from `ci/ledger-refresh-48849117506`, run PR-create denied as known) — MERGED 5f22f67; verified from branch file 152/18093 = 0.84%, prod 150/6383 = 2.35%.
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
- [x] 16. SOLO SCAN pure leaves @ a6d60ed — winner: `plugins.platforms.slack.adapter_hint` (12 lines, single PLATFORM_HINT constant; cycle-14 port). Backup: `plugins.platforms.matrix.adapter_hint` (14 lines, \\u2014 escapes in source). Seam-blocked skipped (carried): matrix/discord send_targets (gateway send_targets seam), agent.redact_zhipu (agent.redact seam), hermes_cli.runtime_paths (pm.environments), base_image_sniff (image_routing), model_setup/plugin_host_http_auth, gateway.run_profile_scope.
- [x] 17. RECHECK PR #1199 `terminal_backends.process_registry` — rechecked 2026-12-11: MERGEABLE, updatedAt 2026-12-10T20:38:55Z stale; rust red unchanged (E0609/E0063 per 2026-12-10 diagnosis); vibe-lane fix pending, not queued.
- [x] 18. OVERLAY audit — no other on-main ports missing status rows found this cycle (discord hint was the only new merge; inventory totals 152/150 asserted from branch file).
- [x] 19. CYCLE-13 REPORT (this file) — PR + Mergify queue.
- [x] 20. RECHECK open PRs >#1349 — none queueable besides vibe batch + cycle chain (all solo PRs merged this cycle).

## Cycle report 2026-12-11 (cycle 13)
- Todos: 9/20 done (live flags; items 4-14 contingent on vibe lane)
- Rust skill: rust-best-practices (discord.adapter_hint port; scan/overlay/ledger otherwise)
- PRs queued/merged this cycle: #1344 port (5f73c63), #1347 overlay (a31531f), #1349 ledger (5f22f67) — all via Mergify queue, none manually merged.
- Rows done: 151 -> 152 (plugins.discord.adapter_hint new port); ledger 0.83% -> **0.84%** (152/18093), prod 149 -> 150 (2.33% -> 2.35%)
- On-branch fixes #1344: parity-test fragment array typed String vs &str (E0308) fixed to literal; hint byte-length pin 488 chars corrected to 490 bytes (two em-dashes; full-bytes test proved constant correct). Queue batch PR #1345 failed hermes-batch v153 timing flake (untouched crate, ubuntu) — dequeued CHECKS_FAILED, re-queued as-is, merged; macOS hermes-batch task_456/v153 flakes on PR runs cleared on rerun.
- Active blockers: vibe batch #1184-#1192 + #1181-#1183 UNKNOWN (stale since 2026-12-10, vibe lane cannot edit); #1196/#1199 MERGEABLE but rust red awaiting vibe compile fixes (rechecked unchanged this cycle); #1172/#1174/#1175 CONFLICTING stale; ledger workflow PR-create denied (manual PR pattern proven repeatedly)
- Next 5: (a) solo port `plugins.platforms.slack.adapter_hint` (12 lines, single PLATFORM_HINT constant, hermes-platforms slack module inline per discord/telegram precedent) + overlay/ledger loop; (b) solo port `plugins.platforms.matrix.adapter_hint` same shape if slack lands clean; (c) recheck #1196/#1199 for vibe fix commits, queue when green; (d) queue #1188/#1192 when MERGEABLE+green; (e) watch #1181-#1183 trio
