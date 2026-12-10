# Buffy AFK todos — cycle 4: every item is a PR, merge, or fix

State (2026-12-10, origin/main `396e61c`): Mergify auto-queue live (#1197). Ledger 132/18093 = 0.73% (sizefmt overlay pending in this PR -> 133). Rust skills: rust-best-practices (ports), rust-testing (#1216 fix). No local execution (RULES §0.1); CI/gh/git only.

Progress: 5/20. Completed item replaced by next real PR/merge/fix; list stays at 20.

- [x] 1. FIX PR #1216 `agent/buffy/fix-task461-flake`: de-flake task_461 budget race — MERGED a1dfdf9 via Mergify.
- [x] 2. MERGE PR #1216 via `@mergifyio queue` — speculative #1217 green, merged by Mergify.
- [x] 3. FIX diagnosis comment on PR #1196 (config_defaults.rs unclosed delimiter ~3866, run 48485269557) — posted by vibe lane pending.
- [x] 4. FIX solo PR #1218 `hermes_cli.sizefmt`: port format_bytes + parity tests (E0658 fixed on-branch) — MERGED 396e61c via Mergify.
- [x] 5. FIX diagnosis comment on PR #1199 terminal_backends.process_registry (compile fail run 48489930813) — posted.
- [ ] 6. STATUS PR (this branch `agent/buffy/status-sizefmt`): 1-row evidence overlay (port_status/inventory/closure-evidence for #1218) — MERGE via `@mergifyio queue` when green.
- [ ] 7. LEDGER PR loop: after item 6 merges, dispatch `ledger-refresh.yml`, open ledger PR from `ci/ledger-refresh-<run>` branch manually (Actions createPullRequest denied), MERGE via queue; record new % (expect 133/18093 = 0.73%→0.74% rounding check).
- [ ] 8. MERGE PR #1173 hermes_platform.resolver.known_dirs after vibe-lane task_700 pin bump (103->105 src) + rebase onto main; CLEAN+green but pin-blocked (solo speculative #1215 FAILED ubuntu).
- [ ] 9. FIX/REBASE PR #1188 hermes_platform.resolver.__init__: CONFLICTING vs main — vibe-lane rebase + pin bump; Buffy re-queues when MERGEABLE.
- [ ] 10. FIX/REBASE PR #1192 hermes_platform.host.__init__: CONFLICTING — same treatment.
- [ ] 11. FIX/REBASE PR #1191 hermes_agent.compat.finder: CONFLICTING — same.
- [ ] 12. FIX/REBASE PR #1190 hermes_agent.compat.loaded_modules: CONFLICTING — same.
- [ ] 13. FIX/REBASE PR #1189 hermes_platform.resolver.windows_system: CONFLICTING — same.
- [ ] 14. FIX/REBASE PR #1187 hermes_platform.resolver.base: CONFLICTING — same.
- [ ] 15. FIX/REBASE PR #1186 hermes_agent.compat.paths: CONFLICTING — same.
- [ ] 16. FIX/REBASE PR #1185 hermes_agent.compat.moves: CONFLICTING (checks green) — vibe lane; queue when MERGEABLE + pin-checked.
- [ ] 17. FIX/REBASE PR #1184 hermes_agent.compat.required_names: CONFLICTING (green) — same.
- [ ] 18. FIX/REBASE PR #1183 hermes_platform.host.products: CONFLICTING (green) — same.
- [ ] 19. FIX/REBASE PR #1182 hermes_platform.host.runtime: CONFLICTING (green) — same.
- [ ] 20. FIX/REBASE PR #1181 hermes_platform.resolver.core: CONFLICTING (green) — same; then #1180/#1179/#1178 next cycle.

## Cycle report 2026-12-10 (cycle 4, in progress)
- Todos: 5/20 done
- Rust skills: rust-best-practices (sizefmt port) + rust-testing (#1216)
- PRs queued/merged this cycle: #1216 queued->merged a1dfdf9; #1218 opened->CI green->queued->merged 396e61c; #1196 + #1199 diagnosis comments posted
- Rows done: 132 -> 133 (hermes_cli.sizefmt) after status PR merges; ledger regen pending
- Blockers: vibe batch #1188/#1192/#1191/#1190/#1189/#1187/#1186/#1185/#1184/#1183/#1182/#1181 CONFLICTING + task_700 pin drift (per-branch bumps needed, RULES §10); #1173 pin-blocked; #1196/#1199 red on vibe branches; Actions createPullRequest denied (manual ledger PR pattern)
- Next 5: merge status PR (6), ledger loop (7), re-queue #1173 post-bump (8), #1188 watch (9), #1192 watch (10)
