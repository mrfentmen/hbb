# Buffy AFK cycle 25 — ledger verification and test-row gate

State (2026-12-14, origin/main `61065dc1`): strict completion **1.14%**
(207/18093), production **3.21%** (205/6383). Header read from
`CONVERSION-LEDGER.md`; counts recomputed with `jq` from
`tools/inventory.json` and `tools/port_status.json` and they match.
Skills active: ponytail, caveman, rust-best-practices. No local execution
(RULES §0.1).

## Test-row verdict (33 rows from #831/#855/#840)

The 33 rows stay **missing**. All 33 are `port_status: missing` in
`tools/inventory.json` and absent from `tools/port_status.json`, so the two
files agree.

Why the parity gate rejects them:

- 26 of 28 `crates/hermes-tools/tests/parity_tb_*.rs` files never import
  `hermes_tools`. They define their own helpers and test those helpers
  (`parity_tb_find_shell.rs` defines `find_shell`/`find_bash`;
  `parity_tb_local_temp_dir.rs` defines `temp_root`; `parity_tb_docker_cgroup_limits.rs`
  defines the cgroup probe).
- The 2 files that do import the crate do not close their rows either:
  `parity_tb_process_registry_env_spawn_cwd.rs` states that Rust has no
  `ProcessRegistry::spawn_via_env` seam, and `parity_tb_local_env_relative_cwd.rs`
  covers only the `Sandbox`/`TerminalConfig` cwd contract.
- The 5 `tests.cron` files call real `hermes_cron` APIs, but each covers one
  slice of a larger upstream test module (`test_timezone.rs` covers one-shot
  parse only; `test_delivery_queue.rs` covers DST ordering only).

## Todos (20)

- [ ] 1. PR #1087 `timing-analysis`: read ubuntu job 151990794356 after run 49384221920 ends; fix the failing check and push.
- [ ] 2. Recheck 771 UNKNOWN-mergeable PRs after GitHub finishes recomputing; queue every CLEAN result.
- [ ] 3. Triage the 11 DIRTY PRs: rebase each on main, resolve `lib.rs` conflicts, push with lease.
- [ ] 4. Triage the 8 UNSTABLE PRs by first failing step; list fmt-only, clippy-only, test-only groups.
- [ ] 5. Fixer wave: 5 fmt-only PRs from todo 4, one subagent each, push with lease.
- [ ] 6. Fixer wave: next 5 fmt-only PRs from todo 4, one subagent each, push with lease.
- [ ] 7. After #1087 merges, verify `optional-skills.research.osint-investigation.scripts.timing_analysis` (module + lib.rs: test path) and add it to the next overlay.
- [ ] 8. Scan merged module PRs since `ed12cf3fb`; list rows with module + `lib.rs` + parity test evidence.
- [ ] 9. Open the next status overlay PR for every row proven in todo 8; recompute `summary.status_counts`, `prod_status_counts`, and all package blocks with `jq`.
- [ ] 10. Merge the overlay, then run `gh workflow run ledger-refresh.yml --ref main` and read the run id.
- [ ] 11. Open the ledger branch PR by hand when the workflow fails at `gh pr create`; queue it and read the new header.
- [ ] 12. Cross-check the new header counts against `jq` inventory and `port_status` totals before reporting.
- [ ] 13. Clean the 32 orphan `partial` keys in `tools/port_status.json` that have no inventory module, or record why each stays.
- [ ] 14. Test-row gate: audit the 3 `parity_tb_*` files that do import `hermes_tools` (`local_env_relative_cwd`, `process_registry_env_spawn_cwd`, `routed_home_identity`) and close only proven rows.
- [ ] 15. Reject or promote the 5 `tests.cron` single-slice files after reading their upstream modules in full.
- [ ] 16. PR #1077 `custom-template`: read macOS run 49260526418 after the rerun; fix or close with evidence.
- [ ] 17. Read the ejected-run triage (48932280396, 48930680568, 48931462584, 48929830356) and assign or close.
- [ ] 18. Ledger refresh after the next overlay; keep the done-LOC table consistent with the merged lines.
- [ ] 19. Refresh the open-PR counts and queue states in this file after each merge batch.
- [ ] 20. Audit the cycle: confirm every merge, every status row, and every count traces to a `gh` or `jq` command.

## Cycle 25 report

- Status overlays merged: #1460 (9 rows), #1468 (3 rows), #1477 (1 row),
  #1486 (1 row + 32 stale keys dropped). Ledger PRs merged: #1466 (190),
  #1470 (193), #1479 (194), #1488 (195). Header on main: 1.08%
  (195/18093), production 3.02% (193/6383).
- Module PRs merged: #1094 `docx_edit`, #1074 `fetch_icij_offshore`,
  #1066 `entity_resolution`, besides the 13 merged earlier in the day.
- `jq` cross-checks: inventory done 195, production done 193, total modules
  18093, `port_status` keys 300 / done 195 / partial 105, summary
  195/105/17793 and 193/105/6085, package sums 195/105/17793. Ledger table
  matches all six numbers; done-key sets are equal; orphan keys are 0.
- Cycle 26: #1132 merged and its reddit row closed (lib.rs:80, parity_reddit).
  #1196 merged but `hermes_cli.config_defaults` stays missing because no
  parity test references the module. #798 merged; its 21 `tests.tools` rows
  stay missing because the files document partial scope. 32 stale
  `port_status` keys (renamed packages, old `hermes_state_*`, `utils` alias)
  were deleted.
- Open red queue at census: GitHub reported all 783 open PRs UNKNOWN, so no
  per-PR failing check was available then; #1077 failed macOS and #1086 listed
  no failing check earlier in the day.

## Cycle 27 report

- Rebased the 11 DIRTY PRs onto main and queued them. Merged: #1104, #927,
  #1077, #1172, #920, #917, #885, #876, #853, #825. #1174 hit the known
  `hermes-batch` flake (`wave4_batch.rs:741`, Done vs Cancelled); the rerun
  passed and the PR now waits in the Mergify queue. #1175 is rebased and green
  and also waits in the queue. Their two rows stay `missing` until merged.
- #1501 closed 10 rows with module + declaration + parity test evidence.
  #1503 regenerated the ledger once after that overlay.
- `jq` cross-check on main: done 207, production 205, modules 18093/6383,
  summary 207/105/17781 and 205/105/6073, package sums 207/105/17781,
  `port_status` 312 keys / 207 done / 105 partial, 0 orphans, done sets equal.
  Ledger header 1.14% (207/18093), production 3.21% (205/6383).
- #1174 `host.gpu_adapters` and #1175 `resolver.availability` rebased and
  merged; overlay #1509 closed their two rows (in-file parity tests, 5 and
  14 cases); ledger #1511 regenerated once.
