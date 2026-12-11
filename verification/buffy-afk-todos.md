# Buffy AFK todos — cycle 14: every item is a PR, merge, or fix

State (2026-12-11, origin/main after #1358 ledger): Ledger **153/18093 = 0.85%** (prod 151/6383 = 2.37%). Rust skill: rust-best-practices (matrix.adapter_hint next port). No local execution (RULES §0.1); CI/gh/git only. Ponytail + caveman active.

Progress: 9/20 live tool flags (items 1-3 completed; items 4-14 vibe-lane queue-when-green pending; 15-20 completed by this report).

- [x] 1. PORT PR #1353 `plugins.platforms.slack.adapter_hint` — MERGED d1de0d3 via Mergify queue (dequeued once: queue batch PR #1354 CHECKS_FAILED rust-macos from hermes-batch v153 + hermes-providers wire flakes in untouched crates; re-queued as-is, merged; PR tests green both OSes after rerun).
- [x] 2. OVERLAY PR #1356 `plugins.platforms.slack.adapter_hint` — MERGED c35a1c10 via Mergify queue → 153 rows.
- [x] 3. LEDGER PR #1358 (manual from `ci/ledger-refresh-48866521599`, run PR-create denied as known) — MERGED cb6be1b8 via Mergify queue; verified from branch file 153/18093 = 0.85%, prod 151/6383 = 2.37%; diff ledger-only (CONVERSION-LEDGER.md, 5+/5-).
- [ ] 4. RECHECK PR #1196 `hermes_cli.config_defaults` — fresh 2026-12-11: MERGEABLE, updatedAt 2026-12-10T21:06:31Z stale; rust red both OS (E0599/E0308 unchanged); vibe-lane fix pending, not queued.
- [ ] 5. QUEUE PR #1188 `hermes_platform.resolver.__init__` when MERGEABLE+green — fresh: CONFLICTING, not queued.
- [ ] 6. QUEUE PR #1192 `hermes_platform.host.__init__` when MERGEABLE+green — fresh: CONFLICTING, not queued.
- [ ] 7. QUEUE PR #1191 `hermes_agent.compat.finder` when MERGEABLE+green — fresh: CONFLICTING, not queued.
- [ ] 8. QUEUE PR #1190 `hermes_agent.compat.loaded_modules` when MERGEABLE+green — fresh: CONFLICTING, not queued.
- [ ] 9. QUEUE PR #1189 `hermes_platform.resolver.windows_system` when MERGEABLE+green — fresh: CONFLICTING, not queued.
- [ ] 10. QUEUE PR #1187 `hermes_platform.resolver.base` when MERGEABLE+green — fresh: CONFLICTING, not queued.
- [ ] 11. QUEUE PR #1186 `hermes_agent.compat.paths` when MERGEABLE+green — fresh: CONFLICTING, not queued.
- [ ] 12. QUEUE PR #1185 `hermes_agent.compat.moves` when MERGEABLE+green — fresh: CONFLICTING, not queued.
- [ ] 13. QUEUE PR #1184 `hermes_agent.compat.required_names` when MERGEABLE+green — fresh: CONFLICTING, not queued.
- [ ] 14. WATCH PRs #1181 `resolver.core`, #1182 `host.runtime`, #1183 `host.products` — all fresh CONFLICTING, not queued.
- [x] 15. RECHECK PR #1199 `terminal_backends.process_registry` — fresh: MERGEABLE, updatedAt 2026-12-10T20:38:55Z stale; rust red both OS (E0609/E0063 unchanged); not queued.
- [x] 16. DIAGNOSE #1172/#1174/#1175 CONFLICTING trio — still CONFLICTING stale (2026-12-10T02:41-03:11Z); vibe-owned branches, solo mechanical rebase unsafe; blocker stands.
- [x] 17. SOLO SCAN @ a6d60ed — cycle-15 winner: `plugins.platforms.matrix.adapter_hint` (inventory: 14 lines, missing, no seam; pure constant like telegram/discord/slack; source contains \u2014 escapes → generate Rust bytes from upstream literals and pin utf8 byte length, not char count). Not vendored under upstream/ in tree; bytes derived at port time. Seam-blocked, not ported: matrix/discord send_targets, agent.redact_zhipu, hermes_cli.runtime_paths, gateway.platforms.base_image_sniff, hermes_cli.model_setup + plugin_host_http_auth, gateway.run_profile_scope.
- [x] 18. OVERLAY audit — port_status done rows 153 = ledger 153; all three hint rows done (telegram/discord/slack); no other on-main port missing a row.
- [x] 19. CYCLE-14 REPORT (this file) — PR + Mergify queue.
- [x] 20. RECHECK open PRs > #1358 — none (ledger wave only); no queueables besides vibe batch.

## Cycle report 2026-12-11 (cycle 14)
- Todos: 9/20 done (live flags; items 4-14 contingent on vibe lane)
- Rust skill: rust-best-practices (scan/report; slack port landed at handoff)
- PRs merged this cycle: #1353 port (d1de0d3), #1356 overlay (c35a1c10), #1358 ledger (cb6be1b8) — all via Mergify queue, none manually merged. Queue flake: #1353 dequeued once (batch #1354 CHECKS_FAILED rust-macos, hermes-batch v153 + hermes-providers wire on untouched crates), re-queued as-is, merged.
- Rows done: 152 → 153 (slack.adapter_hint); ledger 0.84% → **0.85%** (153/18093), prod 150 → 151 (2.37%).
- Fresh rechecks: #1196/#1199 MERGEABLE but rust red both OS, unchanged since 2026-12-10; #1184-#1192 + #1181-#1183 regressed UNKNOWN → CONFLICTING; #1172/#1174/#1175 CONFLICTING.
- Active blockers: vibe batch all CONFLICTING (vibe lane owns branches, no solo rebase); #1196/#1199 rust red awaiting vibe compile fixes; ledger workflow PR-create denied (manual PR pattern proven).
- Next 5: (a) port `plugins.platforms.matrix.adapter_hint` (14 lines, inline module per discord/slack precedent, utf8 byte-length pins); (b) overlay + ledger loop to 154; (c) recheck #1196/#1199 for vibe fix commits, queue when green; (d) recheck #1184-#1192/#1181-#1183 conflicts, queue when MERGEABLE+green; (e) watch #1172/#1174/#1175.
