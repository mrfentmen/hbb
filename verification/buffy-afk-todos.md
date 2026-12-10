# Buffy AFK todos — Mergify queue + ledger to 100.00%

State at start (2026-12-10, origin/main fresh fetch): .mergify.yml on main still list-form `auto_merge_conditions` (4 conditions, no auto-eject); queue_rules default batch_size 10, squash, queue_conditions repo gates + ubuntu + no-macos-failure. 833 open PRs. Green MERGEABLE verified via gh: #1195 #1194 #1193 #1192 #1191 #1190 #1189 #1188 #1187 #1186 #1185 #1184 #1183 #1182 #1181 #1180 #1179 #1178 #1177 #1176 #1175 #1174 #1173 #1172 (ubuntu SUCCESS, repo gates SUCCESS, macos SUCCESS). #1196 RED (ubuntu+macos FAILURE) — never queue. No local execution (RULES §0.1); all verification via GitHub Actions. Rust skill loaded: rust-best-practices.

Progress: 0/20. Completed todo replaced by next real PR/queue/status item; list stays at 20.

- [ ] 1. Fix .mergify.yml: set merge_protections_settings.auto_merge_conditions to true on branch agent/buffy/mergify-auto-queue-v3; keep queue_rules batch_size 10, squash, queue_conditions (repo gates + ubuntu + no macos failure + not draft).
- [ ] 2. Open PR "Fix Mergify auto-queue v3" from agent/buffy/mergify-auto-queue-v3; body notes checks deferred to CI.
- [ ] 3. Merge Mergify config PR manually (squash, allowed for this PR only) when repo gates + ubuntu green and macos not FAILURE; watch Mergify Merge Queue check after.
- [ ] 4. Queue PR #1195 with gh pr comment --body '@mergifyio queue'; watch validation result.
- [ ] 5. Queue PR #1194 with '@mergifyio queue'.
- [ ] 6. Queue PR #1193 with '@mergifyio queue'.
- [ ] 7. Queue PR #1192 with '@mergifyio queue'.
- [ ] 8. Queue PR #1191 with '@mergifyio queue'.
- [ ] 9. Queue PR #1190 with '@mergifyio queue'.
- [ ] 10. Queue PR #1189 with '@mergifyio queue'.
- [ ] 11. Queue PR #1188 with '@mergifyio queue'.
- [ ] 12. Queue PR #1187 with '@mergifyio queue'.
- [ ] 13. Queue PR #1186 with '@mergifyio queue'.
- [ ] 14. Queue PR #1185 with '@mergifyio queue'.
- [ ] 15. Queue PR #1184 with '@mergifyio queue'.
- [ ] 16. Queue PR #1183 with '@mergifyio queue'.
- [ ] 17. Queue PR #1182 with '@mergifyio queue'.
- [ ] 18. Queue PR #1181 with '@mergifyio queue'.
- [ ] 19. Queue PR #1180 with '@mergifyio queue'.
- [ ] 20. After first Mergify batch lands on main: update tools/port_status.json only with evidence in verification/closure-evidence.md, apply overlay to tools/inventory.json on branch, open PR, merge when green, dispatch ledger-refresh.yml, merge generated ledger PR; record new % here.

## Cycle report 2026-12-10
- Todos: 0/20
- Rust skill: rust-best-practices (loaded; config + future Rust code)
- PRs queued/merged: none yet
- Rows done: unchanged (pre-queue)
- Ledger %: unknown until first post-merge refresh (last recorded 0.71% on 2026-12-09, stale)
- Blockers: #1196 red (ubuntu+macos FAILURE) — excluded; auto-queue not firing until todo 3 lands
- Next 5: fix mergify (1), open PR (2), merge when green (3), queue #1195 (4), queue #1194 (5)
