# Buffy AFK todos — cycle 3: every item is a PR, merge, or fix

State (2026-12-10, origin/main `4f64db8`): Mergify auto-queue live (#1197). Ledger **132/18093 = 0.73%**. Rust skills: rust-best-practices (general), rust-testing (task_461 fix). No local execution (RULES §0.1); CI/gh/git only. 831 open PRs.

Progress: 3/20. Completed item replaced by next real PR/merge/fix; list stays at 20.

- [x] 1. FIX PR #1216 `agent/buffy/fix-task461-flake`: de-flake task_461 budget race (cooperative cancel-token hold; assertions unchanged) — opened.
- [ ] 2. MERGE PR #1216 via `@mergifyio queue` when repo gates + ubuntu green (macos tolerated); watch Mergify validation.
- [ ] 3. FIX diagnosis PR comment on #1196: unclosed delimiter in `crates/hermes-cli/src/config_defaults.rs` ~line 3866 (run 48485269557) — post exact fix location for vibe lane; do not edit its branch.
- [ ] 4. MERGE/fix cycle: re-queue PR #1173 after vibe-lane task_700 pin bump (103->105 src) + rebase onto main; solo speculative #1215 FAILED ubuntu this cycle (dequeue CHECKS_FAILED 2026-12-10T07:38Z).
- [ ] 5. FIX PR #1188 hermes_platform.resolver.__init__: CONFLICTING against main 4f64db8 — vibe-lane rebase + pin bump needed; Buffy re-queues when MERGEABLE CLEAN.
- [ ] 6. FIX PR #1192 hermes_platform.host.__init__: CONFLICTING — same rebase+pin treatment.
- [ ] 7. FIX PR #1191 hermes_agent.compat.finder: CONFLICTING — same.
- [ ] 8. FIX PR #1190 hermes_agent.compat.loaded_modules: CONFLICTING — same.
- [ ] 9. FIX PR #1189 hermes_platform.resolver.windows_system: CONFLICTING — same.
- [ ] 10. FIX PR #1187 hermes_platform.resolver.base: CONFLICTING — same.
- [ ] 11. FIX PR #1186 hermes_agent.compat.paths: CONFLICTING — same.
- [ ] 12. MERGE PR #1185 hermes_agent.compat.moves: queue when green+MERGEABLE (check src-test pin impact in diff first).
- [ ] 13. MERGE PR #1184 hermes_agent.compat.required_names: queue when green+MERGEABLE.
- [ ] 14. MERGE PR #1183 hermes_platform.host.products: queue when green+MERGEABLE.
- [ ] 15. MERGE PR #1182 hermes_platform.host.runtime: queue when green+MERGEABLE.
- [ ] 16. MERGE PR #1181 hermes_platform.resolver.core: queue when green+MERGEABLE.
- [ ] 17. MERGE PR #1180 hermes_platform.resolver.git: queue when green+MERGEABLE.
- [ ] 18. MERGE PR #1179 hermes_platform.resolver.app: queue when green+MERGEABLE.
- [ ] 19. MERGE PR #1178 hermes_platform.host.summary: queue when green+MERGEABLE.
- [ ] 20. STATUS+LEDGER loop PR: after next queue batch lands on main, evidence-only overlay PR (port_status/inventory/closure-evidence) -> merge -> ledger-refresh dispatch -> ledger PR #next merge; record new % here.

## Cycle report 2026-12-10 (cycle 3, in progress)
- Todos: 1/20 done (item 1 opened; 2-20 open)
- Rust skills: rust-best-practices + rust-testing (this fix)
- PRs queued/merged this cycle: #1173 queued -> speculative #1215 FAILED ubuntu (task_700 105 vs 103) -> dequeued CHECKS_FAILED; #1216 fix PR opened
- Rows done: 132 unchanged; ledger 132/18093 = 0.73%
- Blockers: vibe batch #1188/#1192/#1191/#1190/#1189/#1187/#1186 CONFLICTING + task_700 pin drift (per-branch bumps needed); #1196 syntax-broken on its branch (unclosed delimiter, run 48485269557); macos v153/task_461-class flakes (task_461 fixed in #1216 pending CI)
- Next 5: merge #1216 (2), post #1196 fix comment (3), re-queue #1173 post-bump (4), #1188 rebase watch (5), #1192 rebase watch (6)
