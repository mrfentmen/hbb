# Buffy AFK todos — cycle 9: every item is a PR, merge, or fix

State (2026-12-11, origin/main after #1316 ledger): Mergify auto-queue live. Ledger **148/18093 = 0.82%** (prod 146/6383 = 2.29%). Rust skill: rust-best-practices (telegram_intake port). Ponytail + caveman active. No local execution (RULES §0.1); CI/gh/git only.

Progress: 10/20 live tool flags (port, overlay, ledger, #1196/#1199 rechecks, trio diagnose, scan, cycle-report chain completed; 10 vibe-lane queue-when-green items open contingent on vibe fixes).

- [x] 1. PORT PR #1312 `plugins.platforms.telegram.telegram_intake` (inline module in hermes-platforms telegram platform file, ptr-eq identity view, parity tests; rollup_v34/v69 pins bumped on-branch from CI logs) — MERGED 8f6a238 (queue #1313).
- [x] 2. OVERLAY PR #1314 `telegram_intake` — MERGED 51583b4 (queue #1315) →148; evidence in verification/closure-evidence.md.
- [x] 3. LEDGER PR #1316 (manual from `ci/ledger-refresh-48721326734`, run 48721326734 workflow PR-create denied as known) — MERGED 9d6b5fc (queue #1317); verified from branch file 148/18093 = 0.82%, prod 146/6383 = 2.29%.
- [x] 4. RECHECK PR #1196 `hermes_cli.config_defaults` — MERGEABLE, stale 2026-12-10T21:06Z, rust red both OSes (E0599/E0308 stand); not queued.
- [x] 5. RECHECK PR #1199 `terminal_backends.process_registry` — MERGEABLE, stale 2026-12-10T20:38Z, rust red both OSes (E0609/E0063 stand); not queued.
- [ ] 6. QUEUE PR #1188 `hermes_platform.resolver.__init__` when MERGEABLE+green — vibe lane UNKNOWN stale 2026-12-10T06:53Z.
- [ ] 7. QUEUE PR #1192 `hermes_platform.host.__init__` when MERGEABLE+green — vibe lane UNKNOWN stale.
- [ ] 8. QUEUE PR #1191 `hermes_agent.compat.finder` when MERGEABLE+green — vibe lane UNKNOWN stale.
- [ ] 9. QUEUE PR #1190 `hermes_agent.compat.loaded_modules` when MERGEABLE+green — vibe lane UNKNOWN stale.
- [ ] 10. QUEUE PR #1189 `hermes_platform.resolver.windows_system` when MERGEABLE+green — vibe lane UNKNOWN stale.
- [ ] 11. QUEUE PR #1187 `hermes_platform.resolver.base` when MERGEABLE+green — vibe lane UNKNOWN stale.
- [ ] 12. QUEUE PR #1186 `hermes_agent.compat.paths` when MERGEABLE+green — vibe lane UNKNOWN stale.
- [ ] 13. QUEUE PR #1185 `hermes_agent.compat.moves` when MERGEABLE+green — vibe lane UNKNOWN stale.
- [ ] 14. QUEUE PR #1184 `hermes_agent.compat.required_names` when MERGEABLE+green — vibe lane UNKNOWN stale.
- [ ] 15. WATCH PRs #1181/#1182/#1183 vibe trio — UNKNOWN stale 2026-12-10, queue each when MERGEABLE+green.
- [x] 16. DIAGNOSE PRs #1172/#1174/#1175 CONFLICTING trio — rechecked 2026-12-11, still CONFLICTING stale 2026-12-10T02-03Z, vibe-owned; blocker stands.
- [x] 17. SOLO SCAN cycle 9 — winner for cycle 10: `plugins.platforms.telegram.adapter_hint` (22 lines, pure PLATFORM_HINT constant + tool-notes map, hermes-platforms). Skipped seam-blocked: `gateway.platforms.base_image_sniff` (HEIC/agent.image_routing), `tools.lazy_deps` (`_old_updater` seam), `plugins.platforms.*.gateway_env` (`gateway.config`/`platform_env` seams), `tui_gateway.connector_payload` (`agent.redact` seam), `hermes_cli.shared_profile_warning` (`process_identity` seam), `tools.computer_use_tool` (registry seam), all `hermes_cli.subcommands.*` (argparse seam), `approval.detection.variation_selectors`, `hermes_cli.dashboard_auth.plugin_activation`, `gateway.platforms.api_server_config_guard`, `agent.auxiliary_key_rotation`, `model_setup`, `plugin_host_http_auth`.
- [x] 18. OVERLAY AUDIT — no other missing rows with on-main ports found in cycle-9 scan range; totals 148/146 asserted live before overlay commit.
- [x] 19. CYCLE REPORT (this file, cycle 9) — PR + Mergify queue.
- [x] 20. RECHECK open PRs above #1316 at report time — only #1316 itself (merged) plus vibe batch above; nothing green+MERGEABLE queueable at final batch.

## Cycle report 2026-12-11 (cycle 9)
- Todos: 10/20 done (live flags; vibe-lane items 6-15 contingent)
- Rust skill: rust-best-practices (telegram_intake port; ponytail+caveman active all session)
- PRs queued/merged this cycle, all via Mergify queue, none manually merged: #1312 telegram_intake port 8f6a238 (queue #1313); #1314 overlay 51583b4 (queue #1315) →148; #1316 ledger 9d6b5fc (queue #1317); #1310/#1308 were cycle-8 tail (already reported cycle 8).
- Rows done: 147 -> 148. Ledger 0.81% -> **0.82%**, prod 2.27% -> **2.29%**.
- Port notes: identity (`is`) expressed via reference view + prov-eq over message refs; upstream allowlist-union test is adapter-level (seam), so parity tests are contract-derived and pin identity semantics honestly. Rollup pins bumped per #1173 precedent (new test file).
- Active blockers: vibe batch #1184-#1192 + #1181-#1183 UNKNOWN stale 2026-12-10; #1196/#1199 MERGEABLE rust-red awaiting vibe compile fixes; #1172/#1174/#1175 CONFLICTING stale; ledger workflow PR-create denied (manual PR pattern proven).
- Next 5: (a) solo port `plugins.platforms.telegram.adapter_hint` + overlay/ledger loop to 149; (b) recheck #1196/#1199 for vibe fix commits, queue when green; (c) queue #1188/#1192 when MERGEABLE+green; (d) watch #1181-#1183 trio; (e) diagnose #1172/#1174/#1175 again if vibe pushes land.
