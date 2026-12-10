# Buffy AFK todos — cycle 5: every item is a PR, merge, or fix

State (2026-12-10, origin/main `3cf450b`): Mergify auto-queue live. Ledger **136/18093 = 0.75%** (prod 134/6383 = 2.10%). Rust skill: rust-best-practices (all ports this cycle). No local execution (RULES §0.1); CI/gh/git only.

Progress: 7/20 live tool flags (rows 1-4, 15-16, 19 completed). Completed cycle-4 items replaced below by next real PRs; list stays at 20.

- [x] 1. MERGE PR #1226 `hermes_cli.fs_utils` via `@mergifyio queue` — MERGED 7c307b0 (parent-dir EACCES retry fix on-branch).
- [x] 2. STATUS PR #1228 fs_utils overlay (evidence logged) — MERGED ce20a9a.
- [x] 3. LEDGER PR #1230 (manual from `ci/ledger-refresh-48512467326`) — MERGED 6cb7d42; ledger 134/18093 = 0.74%.
- [x] 4. PORT solo PR #1231 `hermes_cli.config_key_notices` — MERGED 71ddc3a.
- [ ] 5. MERGE PR #1173 hermes_platform.resolver.known_dirs after vibe-lane task_700 pin bump (103->105 src) + rebase; CLEAN+green but pin-blocked (vibe lane, cannot edit).
- [ ] 6. FIX/REBASE PR #1188 hermes_platform.resolver.__init__: CONFLICTING vs main — vibe-lane rebase + pin bump; re-queue when MERGEABLE.
- [ ] 7. FIX/REBASE PR #1192 hermes_platform.host.__init__: CONFLICTING — same.
- [ ] 8. FIX/REBASE PR #1191 hermes_agent.compat.finder: CONFLICTING — same.
- [ ] 9. FIX/REBASE PR #1190 hermes_agent.compat.loaded_modules: CONFLICTING — same.
- [ ] 10. FIX/REBASE PR #1189 hermes_platform.resolver.windows_system: CONFLICTING — same.
- [ ] 11. FIX/REBASE PR #1187 hermes_platform.resolver.base: CONFLICTING — same.
- [ ] 12. FIX/REBASE PR #1186 hermes_agent.compat.paths: CONFLICTING — same.
- [ ] 13. FIX/REBASE PR #1185 hermes_agent.compat.moves: CONFLICTING (green) — vibe lane; queue when MERGEABLE + pin-checked.
- [ ] 14. FIX/REBASE PR #1184 hermes_agent.compat.required_names: CONFLICTING (green) — same.
- [x] 15. STATUS PR #1234 config_key_notices overlay — MERGED 418fc94.
- [x] 16. PORT solo PR #1238 `hermes_cli.cli_tui_wrap` (fmt + E0061 width-arg fixes on-branch) — MERGED a5d0183.
- [ ] 17. FIX recheck PR #1196 hermes_cli.config_defaults: MERGEABLE, rust fail stays red (stray backslash token + mismatched delimiter, run 48485269557; diagnosis posted) — vibe fix pending; queue when green.
- [ ] 18. FIX recheck PR #1199 terminal_backends.process_registry: MERGEABLE, rust fail stays red (Format step only, run 48489930813; diagnosis posted) — vibe fmt fix pending; queue when green.
- [x] 19. STATUS+LEDGER loops: PR #1240 cli_tui_wrap overlay MERGED c4dc7b6; ledger PR #1242 MERGED 3cf450b; ledger live 136/18093 = 0.75%, prod 2.10%.
- [ ] 20. FIX next solo port on branch agent/buffy/<slug>: next small hermes_cli missing row with real Rust surface (skip __init__/argparse/shim rows: runtime_paths re-export shim, subcommands.console argparse, npm_engine needs missing _old_updater Rust home); PR titled exact inventory key, checks deferred to CI; then STATUS+LEDGER loop; then #1183/#1182/#1181 watch (vibe lane).

## Cycle report 2026-12-10 (cycle 5)
- Todos: 7/20 done (live flags)
- Rust skill: rust-best-practices (fs_utils, config_key_notices, cli_tui_wrap ports; status/ledger PRs)
- PRs queued/merged this resumed cycle: #1231 (71ddc3a), #1234 (418fc94), #1236 ledger (0d95afe), #1238 (a5d0183), #1240 (c4dc7b6), #1242 ledger (3cf450b) — all via Mergify queue, none manually merged. Prior-cycle merges (pre-compaction): #1226, #1228, #1230.
- Rows done: 133 -> 136 (fs_utils, config_key_notices, cli_tui_wrap); ledger 0.74% -> **0.75%**, prod 2.05% -> 2.10%
- Active blockers: vibe batch #1173 pin-blocked + #1188/#1192/#1191/#1190/#1189/#1187/#1186/#1185/#1184/#1183/#1182/#1181 CONFLICTING (vibe lane, cannot edit); #1196 syntax + #1199 fmt red awaiting vibe pushes (diagnoses posted); Actions createPullRequest denied for ledger (manual PR pattern proven x3); small hermes_cli rows exhausted of pure-surface candidates (remaining small rows are shims/argparse/init)
- Next 5: (20) solo port next real-surface hermes_cli row, (5) #1173 post-bump queue watch, (17) #1196 recheck post-fix, (18) #1199 recheck post-fmt, (6) #1188 watch for MERGEABLE
