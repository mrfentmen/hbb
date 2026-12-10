# Buffy AFK todos — Mergify queue + ledger to 100.00%

State (2026-12-10): Mergify fix #1197 MERGED (2a1b484); main .mergify.yml now `auto_merge_conditions: true`, queue batch 10 squash. First Mergify batch merged #1195 #1194 #1193 (speculative 48488057846 failed exit101 on combined tree; retry succeeded; #1192+ dequeued CONFLICT_WITH_BASE_BRANCH). Status overlay branch agent/buffy/status-mergify-batch1: port_status 129->132 done, inventory summary stale 68->132 (modules already 129). Ledger on main still 129/18093=0.71% until ledger-refresh PR merges. #1196 red excluded. No local execution (RULES §0.1); CI/gh/git only. Rust skill: rust-best-practices.

Progress: 3/20. Completed items replaced by next real PR/queue/status items; list stays at 20.

- [x] 1. Fix .mergify.yml auto_merge_conditions to true on agent/buffy/mergify-auto-queue-v3.
- [x] 2. Opened PR #1197 "Fix Mergify auto-queue v3".
- [x] 3. Merged #1197 manually (allowed config PR only) when repo gates + ubuntu + macos green; verified main carries auto_merge_conditions: true.
- [x] 4. Queued #1195 via '@mergifyio queue'; MERGED by Mergify (9d8c5d2).
- [x] 5. Queued #1194; MERGED (b816d17).
- [x] 6. Queued #1193; MERGED (5319044).
- [ ] 7. Open status PR from agent/buffy/status-mergify-batch1 (port_status +3 done, inventory overlay + summary fix 68->132, closure-evidence rows); merge when CI green via Mergify queue.
- [ ] 8. Dispatch ledger-refresh.yml after status PR merges; adopt generated CONVERSION-LEDGER PR (or open manually from pushed branch), merge after cooldown; record new % (expect 132/18093=0.73%).
- [ ] 9. Queue PR #1188 hermes_platform.resolver.__init__ (already queued 2026-12-10; awaiting Mergify validation) — watch merge, then add status row with evidence.
- [ ] 10. Queue PR #1173 hermes_platform.resolver.known_dirs (already queued; 376-line parity module) — watch merge, then status row.
- [ ] 11. Diagnose/rebase conflicted dequeued PRs #1192 #1191 #1190 (CONFLICT_WITH_BASE_BRANCH after batch1 landed): check mergeable state, queue only when green+MERGEABLE again.
- [ ] 12. Queue PR #1189 hermes_platform.resolver.windows_system when green+MERGEABLE on current main.
- [ ] 13. Queue PR #1187 hermes_platform.resolver.base when green+MERGEABLE.
- [ ] 14. Queue PR #1186 hermes_agent.compat.paths when green+MERGEABLE.
- [ ] 15. Queue PR #1185 hermes_agent.compat.moves when green+MERGEABLE.
- [ ] 16. Queue PR #1184 hermes_agent.compat.required_names when green+MERGEABLE.
- [ ] 17. Queue PR #1183 hermes_platform.host.products when green+MERGEABLE.
- [ ] 18. Queue PR #1182 hermes_platform.host.runtime when green+MERGEABLE.
- [ ] 19. Queue PR #1181 hermes_platform.resolver.core when green+MERGEABLE.
- [ ] 20. Queue PR #1180 hermes_platform.resolver.git when green+MERGEABLE; after each Mergify batch lands, repeat status overlay + ledger-refresh loop toward 100.00%.

## Cycle report 2026-12-10
- Todos: 6/20 done (1-6 complete; 7-20 open)
- Rust skill: rust-best-practices
- PRs queued: #1195 #1194 #1193 #1192 #1191 #1190 #1189 #1188 #1187 #1186 #1185 #1184 #1183 #1182 #1181 #1180 #1179 #1178 #1177 #1176 (batch/comments); merged via Mergify: #1195 #1194 #1193; manually merged config: #1197
- Rows done: port_status 132 (was 129); inventory modules 132 done; ledger % pending refresh (main still 0.71%)
- Active blockers: #1192/#1191/#1190/#1189/#1187/#1186/#1185 CONFLICTING after batch1 (need rebase/recheck); #1196 red (ubuntu+macos FAILURE) excluded; speculative batch1 first attempt failed exit101 (task_456/task_700 tests on combined tree), retry clean
- Next 5: open status PR (7), merge it (7), ledger-refresh dispatch (8), watch #1188 (9), watch #1173 (10)
