# Buffy AFK todos — cycle 4: every item is a PR, merge, or fix

State (2026-12-10, origin/main `5336e5b`): Mergify auto-queue live (#1197). Ledger **133/18093 = 0.74%** (prod 131/6383 = 2.05%). Rust skills: rust-best-practices (ports), rust-testing (#1216 fix). No local execution (RULES §0.1); CI/gh/git only.

Progress: 7/20. Completed item replaced by next real PR/merge/fix; list stays at 20.

- [x] 1. FIX PR #1216 task_461 de-flake — MERGED a1dfdf9, main CI green.
- [x] 2. MERGE PR #1216 via `@mergifyio queue` — speculative #1217 green, merged by Mergify.
- [x] 3. FIX diagnosis comment on PR #1196 (config_defaults.rs unclosed delimiter ~3866) — posted.
- [x] 4. FIX solo PR #1218 `hermes_cli.sizefmt` port (E0658 fixed on-branch) — MERGED 396e61c.
- [x] 5. FIX diagnosis comment on PR #1199 (process_registry compile fail) — posted.
- [x] 6. STATUS PR #1220 sizefmt overlay (1 row, evidence logged) — MERGED f180008.
- [x] 7. LEDGER PR #1222 (manual from `ci/ledger-refresh-48504460794`; Actions createPullRequest denied) — MERGED 5336e5b; ledger live 0.74%.
- [ ] 8. MERGE PR #1173 hermes_platform.resolver.known_dirs after vibe-lane task_700 pin bump (103->105 src) + rebase; CLEAN+green but pin-blocked.
- [ ] 9. FIX/REBASE PR #1188 hermes_platform.resolver.__init__: CONFLICTING vs main — vibe-lane rebase + pin bump; re-queue when MERGEABLE.
- [ ] 10. FIX/REBASE PR #1192 hermes_platform.host.__init__: CONFLICTING — same.
- [ ] 11. FIX/REBASE PR #1191 hermes_agent.compat.finder: CONFLICTING — same.
- [ ] 12. FIX/REBASE PR #1190 hermes_agent.compat.loaded_modules: CONFLICTING — same.
- [ ] 13. FIX/REBASE PR #1189 hermes_platform.resolver.windows_system: CONFLICTING — same.
- [ ] 14. FIX/REBASE PR #1187 hermes_platform.resolver.base: CONFLICTING — same.
- [ ] 15. FIX/REBASE PR #1186 hermes_agent.compat.paths: CONFLICTING — same.
- [ ] 16. FIX/REBASE PR #1185 hermes_agent.compat.moves: CONFLICTING (green) — vibe lane; queue when MERGEABLE + pin-checked.
- [ ] 17. FIX/REBASE PR #1184 hermes_agent.compat.required_names: CONFLICTING (green) — same.
- [ ] 18. FIX/REBASE PR #1183 hermes_platform.host.products: CONFLICTING (green) — same.
- [ ] 19. FIX/REBASE PR #1182 hermes_platform.host.runtime: CONFLICTING (green) — same.
- [ ] 20. FIX/REBASE PR #1181 hermes_platform.resolver.core: CONFLICTING (green) — same; then #1180/#1179/#1178 + next STATUS+LEDGER loop.

## Cycle report 2026-12-10 (cycle 4)
- Todos: 7/20 done
- Rust skills: rust-best-practices (sizefmt port) + rust-testing (#1216)
- PRs queued/merged this cycle: #1216 (a1dfdf9), #1218 (396e61c), #1220 (f180008), #1222 ledger (5336e5b) — all via Mergify queue, none manually merged
- Rows done: 132 -> 133 (hermes_cli.sizefmt); ledger 0.73% -> **0.74%**, prod 2.04% -> 2.05%
- Blockers: vibe batch #1188/#1192/#1191/#1190/#1189/#1187/#1186/#1185/#1184/#1183/#1182/#1181 CONFLICTING + task_700 pin drift (per-branch bumps, RULES §10); #1173 pin-blocked; #1196/#1199 red on vibe branches; Actions createPullRequest denied (manual ledger PR pattern, branch now carries inventory/port_status regen too)
- Next 5: #1173 post-bump queue (8), #1188 watch (9), #1192 watch (10), #1191 watch (11), #1190 watch (12); solo ports continue on next small hermes_cli missing rows (runtime_paths 13 lines, fs_utils 23, subcommands.console 14)
