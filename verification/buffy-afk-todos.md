# Buffy AFK cycle 25 — status closure and queue drain

State (2026-12-14, origin/main after #1066): strict completion **1.00%**
(181/18093) on main; the cycle closes **12 production rows** to **1.07%
(193/18093)** once merged and the ledger regenerates. Production moves
**2.80% -> 2.99% (191/6383)**. The 33 test-row closures from #831/#855/#840
were reverted: those files re-implement the upstream logic inside the test
instead of calling production code, so they do not meet the parity gate. Skills active: ponytail, caveman,
rust-best-practices. No local execution (RULES §0.1).

Mergify notes: `undated_head` hold is cleared by `@mergifyio dequeue`, then a
fresh `@mergifyio queue`. A PR that shows `waiting_for: ["-conflict"]` must be
rebased first. A queued PR shows `Mergify Merge Queue | pending`; `skipping`
means not queued.

## Todos (20)

- [ ] 1. Overlay PR (this branch): queue it, read back Mergify `state` + `queue_rule_name`.
- [ ] 2. After overlay merges: `gh workflow run ledger-refresh.yml`, open the `ci/ledger-refresh-<run_id>` PR manually, queue it, read the new percentage.
- [ ] 3. PR #1094 `docx-edit`: read queue state; if `skipping`, requeue and quote the payload.
- [ ] 4. PR #1087 `timing-analysis`: read macOS result; if it fails only on the `hermes-batch` flake, rerun `--failed` and log the run ID.
- [ ] 5. PR #1074 `icij-offshore`: respawn a fixer to rebase and apply the 4 remaining test-side rustfmt hunks.
- [ ] 6. PR #897 `gateway.session_controls`: rebase onto main, resolve `src/lib.rs`, queue when CLEAN.
- [ ] 7. PR #895 `gateway.session_policy`: rebase onto main, resolve `src/lib.rs`, queue when CLEAN.
- [ ] 8. Open a follow-up for #831/#855/#840: rewrite those parity tests to call production APIs, then close the 33 test rows.
- [ ] 9. Port the missing API for `tests.terminal_backends.test_threaded_process_handle` (blocked in #855).
- [ ] 10. Port the missing API for `tests.terminal_backends.test_local_env_multiplex_scope` (blocked in #855).
- [ ] 11. Port the missing API for `tests.gateway.test_telegram_reply_quote` (blocked batch in #856).
- [ ] 12. Close `tests.cron.test_preflight_config` and `tests.cron.test_estop` once their APIs land (blocked in #840).
- [ ] 13. Triage 40 UNSTABLE PRs: classify the first failing step and list the fmt-only PRs.
- [ ] 14. Fixer wave A: 5 fmt-only PRs from todo 13, one subagent each, push with lease.
- [ ] 15. Fixer wave B: next 5 fmt-only PRs from todo 13, one subagent each, push with lease.
- [ ] 16. After each overlay: recompute `summary.status_counts`, `prod_status_counts`, and every package block with `jq`; require zero diff.
- [ ] 17. Post-merge scan: recount open PRs and CLEAN PRs on main.
- [ ] 18. Rerun `ledger-refresh.yml` after the next 10 merges and queue the branch PR.
- [ ] 19. Audit: run `freebuff-auditor` after the overlay and ledger PR merge; fix named gaps.
- [ ] 20. Worktree hygiene: remove `.worktrees/buffy/fix-*` after each PR merges.

## Cycle report 2026-12-14

- PRs merged by Mergify since cycle 24: #1168, #1153, #923, #856, #855, #840,
  #831, #821, #793, #764, #606, #1066, #1455.
- Rows closed in this overlay: 9 production (`scripts.discord-voice-doctor`,
  `optional-skills.productivity.memento-flashcards.scripts.memento_cards`,
  `gateway.session_persistence`, `cron.notepad`, `tools.connectors.display`,
  `agent.pet.state`, `agent.process_transport`,
  `optional-skills.research.osint-investigation.scripts.entity_resolution`,
  `skills.productivity.microsoft-office.scripts.docx_edit`), plus three rows in
a second overlay (`gateway.session_controls` #897, `gateway.session_policy`
#895, `optional-skills.research.osint-investigation.scripts.fetch_icij_offshore`
#1074).
  Test rows stay open: the #831/#855/#840 files test local copies, not the
  production modules.
- Evidence per row: Rust module + `lib.rs` declaration + parity test path,
  recorded in `tools/port_status.json` `retarget_note`.
- Blocked, not closed: 25 telegram test rows (#856, no platform API), 20
  terminal_backends rows and 20 cron rows (#855/#840, no matching API).
