# Buffy AFK todos — Mergify queue + ledger to 100.00%

State (2026-12-10, origin/main `855b897`): Mergify `auto_merge_conditions: true` live (#1197). Merged via queue: #1195 #1194 #1193 (batch1), #1204 status overlay, #1209 ledger, #1211 rollup docs sync. Ledger on main: **132/18093 = 0.73%** (prod 130/6383 = 2.04%). port_status 132 done / 137 partial; inventory modules 132/105/17856. No local execution (RULES §0.1); CI/gh/git only. Rust skill: rust-best-practices.

Progress: 10/20. Completed items replaced by next real PR/queue/status items; list stays at 20.

- [x] 1. Fix .mergify.yml auto_merge_conditions to true (PR #1197, merged 2a1b484).
- [x] 2. Opened PR #1197 "Fix Mergify auto-queue v3".
- [x] 3. Merged #1197 manually (config PR only) when repo gates + ubuntu + macos green; verified on main.
- [x] 4. Queued #1195; MERGED by Mergify (9d8c5d2).
- [x] 5. Queued #1194; MERGED (b816d17).
- [x] 6. Queued #1193; MERGED (5319044).
- [x] 7. Status overlay PR #1204 opened, queued, MERGED by Mergify (584c138): port_status 129->132, inventory overlay + summary fix, closure-evidence rows.
- [x] 8. Ledger loop done: ledger-refresh run 48492710842 pushed branch, PR #1209 opened manually (Actions createPullRequest denied), MERGED (da50488); ledger 0.73% live on main.
- [x] 9. Queued #1188 hermes_platform.resolver.__init__ — dequeued CONFLICT_WITH_BASE_BRANCH after batch1; now MERGEABLE state UNKNOWN recompute. Blocker: needs rollup pin bump on its vibe branch.
- [x] 10. Queued #1173 hermes_platform.resolver.known_dirs — solo speculative #1207 FAILED ubuntu (task_700 pin: live 105 vs pin 103, its +2 src tests). Blocker: pin bump on vibe branch.
- [x] 11. Diagnosed dequeued PRs #1192 #1191 #1190 (CONFLICT_WITH_BASE_BRANCH post-batch1); state UNKNOWN recomputing on main 855b897.
- [x] 12. Solo fix PR #1211 hermes_platforms rollup pins (docs table 49/609/98 -> 56/689/103) opened, queued, MERGED (855b897).
- [ ] 13. Re-queue #1188 when MERGEABLE CLEAN and after vibe-lane pin bump (src 105) lands on its branch; then status row + evidence.
- [ ] 14. Re-queue #1173 when MERGEABLE CLEAN and pin bump lands; then status row + evidence.
- [ ] 15. Queue #1189 hermes_platform.resolver.windows_system when green+MERGEABLE; expect same pin-bump need (+src tests) — check diff first.
- [ ] 16. Queue #1187 hermes_platform.resolver.base when green+MERGEABLE; same pin check.
- [ ] 17. Queue #1186 hermes_agent.compat.paths when green+MERGEABLE; same pin check.
- [ ] 18. Queue #1185 hermes_agent.compat.moves when green+MERGEABLE; same pin check.
- [ ] 19. Queue #1184 hermes_agent.compat.required_names when green+MERGEABLE; same pin check.
- [ ] 20. After next Mergify batch lands: evidence-only status overlay -> inventory -> ledger-refresh loop; record new % here. Repeat toward 100.00%.

## Cycle report 2026-12-10 (cycle 2)
- Todos: 12/20 done (1-12 complete below; 13-20 open)
- Rust skill: rust-best-practices
- PRs queued: #1195-#1176 batch comments; #1204, #1209, #1211, #1188, #1173 explicit. Merged via Mergify: #1195 #1194 #1193 #1204 #1209 #1211. Manual (config only): #1197.
- Rows done: 132 (was 129); remaining 17961 (105 partial inventory + 17856 missing)
- Ledger: 132/18093 = 0.73%; prod 130/6383 = 2.04% (live on main @da50488, carried by #1211)
- Active blockers: (a) task_700 src-pin drift blocks every queued PR adding src tests (#1188/#1173 solo speculative FAILED ubuntu 105 vs 103) — fix must land on each vibe-lane branch, other agents' branches untouchable (RULES §10); (b) #1192/#1191/#1190 conflict-recheck UNKNOWN; (c) #1196 red (ubuntu+macos FAILURE) excluded; (d) macos task_461 timing flake on main @5319044 (ubuntu green; queue gate tolerates macos non-failure... ubuntu is the gate); (e) Actions cannot create PRs (ledger workflow) — manual open pattern works.
- Next 5: recheck #1188/#1173 mergeable (13/14), pin-bump outcome on vibe branches, queue #1189 (15), #1187 (16), #1186 (17)
