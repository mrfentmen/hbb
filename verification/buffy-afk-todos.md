# Buffy AFK cycle 27 — ledger, open-PR census and test-row gate

State measured at `eecebf51e` (2026-12-15): strict completion **1.14%**
(207/18093), production **3.21%** (205/6383). Header read from
`CONVERSION-LEDGER.md`; counts recomputed with `jq` from
`tools/inventory.json` and `tools/port_status.json` and they match.
Skills active: ponytail, caveman, rust-best-practices. No local execution
(RULES §0.1).

## Open-PR census (2026-12-15)

Query: `gh pr list --state open --limit 1000 --json number,mergeStateStatus,statusCheckRollup`
read at 2026-12-15 00:23 UTC. It returned 771 open PRs; each one was
classified. GitHub resets mergeability to `UNKNOWN` when it recomputes, so a
later run of the same query can show `UNKNOWN` for every PR; the split below
is a snapshot of that read.

| Merge state | Count |
| --- | --- |
| DIRTY | 523 |
| UNSTABLE | 248 |

Grouped by the set of failing check names in each PR's rollup:

| Failing checks | DIRTY | UNSTABLE |
| --- | --- | --- |
| `rust (macos-latest)` + `rust (ubuntu-latest)` | 343 | 211 |
| `rust (ubuntu-latest)` only | 27 | 22 |
| `rust (macos-latest)` only | 31 | 7 |
| `repo gates` + both rust jobs | 8 | 3 |
| no failing check in the rollup | 114 | 5 |

- Of the 114 DIRTY PRs with no failing check, 90 have every check green
  (`SUCCESS` only): those are pure conflicts, and a rebase plus conflict
  resolution, as in the #1174/#1175 batch, is the repair. The other 24 are not
  proven green: 21 carry a neutral or cancelled conclusion and 3 have no runs,
  so re-read `gh pr checks <n>` before calling a rebase enough.
- The 5 UNSTABLE PRs with no failed conclusion are #543, #487, #451, #350 and
  #312; re-read `gh pr checks <n>` and rerun cancelled runs before treating
  them as red.
- A check name is a job name. The failing test or lint step inside it needs one
  job log per PR (`gh api repos/mrfentmen/hbb/actions/jobs/<id>/logs`).

## Test-row verdict (33 rows from #831/#855/#840)

The 33 rows come from 28 `parity_tb_*.rs` files (#831: 25, #855: 3) plus 5
`crates/hermes-cron/tests/*.rs` files (#840). They stay **missing**. All 33 are
`port_status: missing` in `tools/inventory.json` and absent from
`tools/port_status.json`, so the two files agree.

Why the parity gate rejects them:

- 26 of those 28 `parity_tb_*.rs` files never import `hermes_tools`. (The tree
  now holds 53 such files; scoping this bullet to the 28 from those PRs keeps
  the count true.) They define their own helpers and test those helpers
  (`parity_tb_find_shell.rs` defines `find_shell`/`find_bash`;
  `parity_tb_local_temp_dir.rs` defines `temp_root`; `parity_tb_docker_cgroup_limits.rs`
  defines the cgroup probe).
- The 2 files from that set that do import the crate do not close their rows
  either:
  `parity_tb_process_registry_env_spawn_cwd.rs` states that Rust has no
  `ProcessRegistry::spawn_via_env` seam, and `parity_tb_local_env_relative_cwd.rs`
  covers only the `Sandbox`/`TerminalConfig` cwd contract.
- The 5 `tests.cron` files call real `hermes_cron` APIs, but each covers one
  slice of a larger upstream test module (`test_timezone.rs` covers one-shot
  parse only; `test_delivery_queue.rs` covers DST ordering only).

## Todos (20)

- [ ] 1. Rebase the 114 pure-conflict DIRTY PRs from the census: one branch each, resolve conflicts, push with lease.
- [ ] 2. Sample job logs for the 343 DIRTY and 211 UNSTABLE PRs whose two rust jobs fail; split them into fmt, clippy and test causes with the step name.
- [ ] 3. Split the 27 DIRTY and 22 UNSTABLE PRs that fail only `rust (ubuntu-latest)` by failing step from their job logs.
- [ ] 4. Split the 31 DIRTY and 7 UNSTABLE PRs that fail only `rust (macos-latest)` by failing step; check each for a known flake before touching code.
- [ ] 5. Triage the 8 DIRTY and 3 UNSTABLE PRs whose `repo gates` job fails first; these are usually inventory or doc checks.
- [ ] 6. Re-read `gh pr checks` for the 5 UNSTABLE PRs with no failing conclusion; rerun cancelled runs, queue them if green.
- [ ] 7. Fixer wave: 5 fmt-only PRs from todos 2–4, one subagent each, push with lease.
- [ ] 8. Fixer wave: the next 5 fmt-only PRs from todos 2–4, one subagent each, push with lease.
- [ ] 9. Scan merged module PRs since `512043a4`; list rows with module + declaration + parity test evidence.
- [ ] 10. Open the next status overlay PR for every row proven in todo 9; recompute `summary.status_counts`, `prod_status_counts`, and all package blocks with `jq`.
- [ ] 11. Merge the overlay, then run `gh workflow run ledger-refresh.yml --ref main` and read the run id.
- [ ] 12. Open the ledger branch PR by hand when the workflow fails at `gh pr create`; queue it and read the new header.
- [ ] 13. Cross-check the new header counts against `jq` inventory and `port_status` totals before reporting.
- [ ] 14. Test-row gate: audit the 3 `parity_tb_*` files that do import `hermes_tools` (`local_env_relative_cwd`, `process_registry_env_spawn_cwd`, `routed_home_identity`) and close only proven rows.
- [ ] 15. Reject or promote the 5 `tests.cron` single-slice files after reading their upstream modules in full.
- [ ] 16. Give `hermes_cli.config_defaults` a parity test that references the module, or record why the row stays missing.
- [ ] 17. Read the ejected-run triage (48932280396, 48930680568, 48931462584, 48929830356) and assign or close.
- [ ] 18. Ledger refresh after the next overlay; keep the done-LOC table consistent with the merged lines.
- [ ] 19. Refresh the census table in this file after the next merge batch, stating the query and the count.
- [ ] 20. Audit the cycle: confirm every merge, every status row, and every count traces to a `gh` or `jq` command.

## Cycle 27 report

- The 12 red PRs are merged: #1175 `512043a45`, #1174 `904070ad3`,
  #1172 `d6f9acb11`, #1104 `2d1b40316`, #927 `828f8e015`, #920 `57838a286`,
  #917 `9c751d526`, #885 `92cc02857`, #876 `b1c6f00a4`, #853 `43c3cd860`,
  #825 `5c7b111fa`, #1077 `2e3fe8052`.
- The 11 DIRTY PRs were all green on checks; each repair was a rebase and
  conflict resolution. #1077's only failure was the `hermes-batch` macOS flake
  `v254_cancel_keeps_partial_results_done_items_keep_usage` at
  `crates/hermes-batch/tests/hardening_scheduling_edges.rs:672` (left
  `Cancelled`, right `Done`); the rerun passed.
- #1501 closed 10 rows with module + declaration + parity test evidence.
  #1509 closed `hermes_platform.host.gpu_adapters` (5 in-file tests) and
  `hermes_platform.resolver.availability` (14 in-file tests, PARITY headers).
- Counts: see the state block above; `jq` cross-check this turn gave done 207,
  production 205, modules 18093/6383, summary 207/105/17781 and 205/105/6073,
  package sums 207/105/17781, `port_status` 312 keys / 207 done / 105 partial,
  0 orphans, done sets equal.
- #1196 `hermes_cli.config_defaults` merged but its row stays missing: no
  parity test references the module. #798's 21 `tests.tools` rows stay missing
  because those files document partial scope.
