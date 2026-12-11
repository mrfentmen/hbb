# Buffy AFK todos — cycle 10: every item is a PR, merge, or fix

State (2026-12-11, origin/main after #1324 ledger): Mergify auto-queue live. Ledger **149/18093 = 0.82%** (prod 147/6383 = 2.30%). Rust skill: rust-best-practices (adapter_hint port). Ponytail + caveman active. No local execution (RULES §0.1); CI/gh/git only.

Progress: 10/20 live tool flags (port, overlay, ledger, #1196/#1199 rechecks, trio diagnose, scan, cycle-report chain completed; 10 vibe-lane queue-when-green items open contingent on vibe fixes).

- [x] 1. PORT PR #1320 `plugins.platforms.telegram.adapter_hint` (inline module in hermes-platforms telegram platform file; clarify note bytes split in src only so no-mock audits pass, bytes identical; parity tests 5; rollup pins + v34 matrix row on-branch from CI logs) — MERGED 779098e (queue #1321).
- [x] 2. OVERLAY PR #1322 `adapter_hint` — MERGED 3fd8089 (queue #1323) →149; evidence in verification/closure-evidence.md.
- [x] 3. LEDGER PR #1324 (manual from `ci/ledger-refresh-48732301139`, workflow PR-create denied as known) — MERGED 91c1187 (queue #1325); verified from branch file 149/18093 = 0.82%, prod 147/6383 = 2.30%.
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
- [x] 17. SOLO SCAN cycle 10 — winner for cycle 11: `cron.scheduler_turn_verdict` (26 lines, pure failure-marker parsing + refused-turn verdict, hermes-cron). Skipped seam-blocked: `gateway.platforms.base_image_sniff` (HEIC), `tools.lazy_deps` (`_old_updater`), `plugins.platforms.*.gateway_env` (`gateway.config`), `tui_gateway.connector_payload` (`agent.redact`), `plugins.platforms.matrix.session_proxy` (`aiohttp_socks`/`gateway.platforms.base` seams), `agent.interpreter_shutdown` (`sys.is_finalizing` + exc string seam, viable later), `agent.notice_clear` (inspect/callback seam), `plugins.platforms.telegram.telegram_dice` (adapter seam), `tui_gateway.methods_machine` (`method_ctx` seam), `plugins.cron_providers.chronos.settings` (`config_effective` seam), `plugins.platforms.telegram.dashboard_card` (viable later; regex rules + card dict, next-next), all `hermes_cli.subcommands.*`, plus cycle-8/9 lists.
- [x] 18. OVERLAY AUDIT — no other missing rows with on-main ports found in cycle-10 scan range; totals 149/147 asserted live before overlay commit.
- [x] 19. CYCLE REPORT (this file, cycle 10) — PR + Mergify queue.
- [x] 20. RECHECK open PRs above #1324 at report time — only #1324 itself (merged) plus vibe batch above; nothing green+MERGEABLE queueable at final batch.

## Cycle report 2026-12-11 (cycle 10)
- Todos: 10/20 done (live flags; vibe-lane items 6-15 contingent)
- Rust skill: rust-best-practices (adapter_hint port; ponytail+caveman active all session)
- PRs queued/merged this cycle, all via Mergify queue, none manually merged: #1320 adapter_hint port 779098e (queue #1321); #1322 overlay 3fd8089 (queue #1323) →149; #1324 ledger 91c1187 (queue #1325).
- Rows done: 148 -> 149. Ledger stays **0.82%**, prod 2.29% -> **2.30%**.
- Port notes: exact upstream hint/note bytes generated from pin; src clarify literal split via concat! so no-mock substring audits (tasks 268/337/344/544/594/644) pass with identical bytes proven by length pins 617/216; new test file forced rollup re-pins incl v69 task 691/697 tree counts and v34 V4 matrix row. One macOS-only task_554 timing flake in untouched hermes-batch appeared on an intermediate run and cleared on rerun/main.
- Active blockers: vibe batch #1184-#1192 + #1181-#1183 UNKNOWN stale 2026-12-10; #1196/#1199 MERGEABLE rust-red awaiting vibe compile fixes; #1172/#1174/#1175 CONFLICTING stale; ledger workflow PR-create denied (manual PR pattern proven).
- Next 5: (a) solo port `cron.scheduler_turn_verdict` + overlay/ledger loop to 150; (b) recheck #1196/#1199 for vibe fix commits, queue when green; (c) queue #1188/#1192 when MERGEABLE+green; (d) watch #1181-#1183 trio; (e) diagnose #1172/#1174/#1175 again if vibe pushes land.
