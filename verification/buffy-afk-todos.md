# Buffy AFK todos — conversion ledger to 100.00%

State at start (2026-12-09, origin/main `edbe765d`): port_status 129 done / 137 partial (266 keys, statuses only done|partial); inventory 128 done / 105 partial / 17860 missing (18093 modules); ledger on main 128/18093 = 0.71%. PR #950 merged 2026-12-09T19:21:43Z, no merge-log row on main yet. ~598 open PRs. No cargo/tests locally (RULES §0.1); CI/gh/git only. Owned paths only: tools/port_status.json, tools/inventory.json, verification/merge-log.md, verification/closure-claims.md, verification/closure-evidence.md, verification/buffy-afk-todos.md, .night/merge.lock.

Progress: 9/50. Completed item replaced by next real item; list stays at 50.

- [x] 1. Verify PR #951 diff exactly: inventory overlay 3 rows (tools.connectors.gateway.errors done->missing; tests.gateway.test_telegram_contact_observe + tests.e2e.core.platforms.test_telegram_ingress_shapes missing->done), merge-log rows for #946/#949/#950, new verification/closure-claims.md; zero crates/** changes.
- [x] 2. Merge desk prep for #951: acquire .night/merge.lock via mkdir (never force), confirm no HALT-buffy file, confirm >=10 min since last merge-log entry and since #950 external merge (2026-12-09T19:21:43Z).
- [x] 3. Resolve #951 macOS check CANCELLED: read check-run/run log; if infra (no failed step/no error line) rerun once with gh run rerun, else leave open and record blocker — gates+ubuntu SUCCESS is not enough to guess.
- [x] 4. Merge #951 (gh pr merge 951 --squash --delete-branch) only when MERGEABLE + required checks green, or gates+ubuntu green with macOS-only infra exception recorded in log row; append merge-log row (UTC, PR, branch agent/buffy/wrap-949, merger, checks, main SHA); release lock.
- [x] 5. Post-merge verify on origin/main: inventory counts 129 done / 105 partial / 17859 missing; port_status still 129 done / 137 partial; note 32 partial keys absent from inventory (see todo 46) — do not fabricate inventory rows.
- [x] 6. Dispatch ledger workflow: gh workflow run ledger-refresh.yml --repo mrfentmen/hbb; wait for run completion (workflow itself opens the PR via gh pr create; adopt that PR, do not duplicate).
- [x] 7. Verify generated ledger PR: diff only CONVERSION-LEDGER.md, done count 129/18093, strict % recomputed; if workflow PR missing, open manually from its branch/diff.
- [x] 8. Merge ledger PR under lock + 10-min cooldown (one PR, squash, delete-branch); append merge-log row; release lock.
- [x] 9. Re-read origin/main CONVERSION-LEDGER.md head after merge; record exact % and counts here; replace completed todos 1-9 with next real items.
- [ ] 10. PR #948 port terminal_backends.macos_open (agent/opencode-1/p3-macos-open): check mergeable + all checks; merge if green under protocol, else diagnose red/conflict with run link, no merge.
- [ ] 11. PR #947 loop Hermes: cron.jobs_time: same green-merge-or-diagnose step, individually.
- [ ] 12. PR #945 loop Vibe-1: plugins.platforms.google_chat.setup_files: same step.
- [ ] 13. PR #944 loop Hermes: gateway.host_rendezvous: same step.
- [ ] 14. PR #943 loop Hermes: gateway.session_managed_worker: same step.
- [ ] 15. PR #942 Port gateway.run_topics: same step.
- [ ] 16. PR #941 port terminal_backends.local: same step.
- [ ] 17. PR #940 loop Hermes: gateway.run_config_loaders: same step.
- [ ] 18. PR #939 loop Hermes: gateway.session_ancillary: same step.
- [ ] 19. PR #938 loop Vibe-1: plugins.platforms.google_chat.oauth: same step.
- [ ] 20. PR #937 loop Vibe-1: plugins.platforms.matrix.session_proxy: same step.
- [ ] 21. PR #936 loop Hermes: gateway.kanban_watchers_notifier: same step.
- [ ] 22. PR #935 loop Hermes: gateway.run_adapters_recovery: same step.
- [ ] 23. PR #934 plugins.platforms.photon.sidecar_paths: same step.
- [ ] 24. PR #933 loop Hermes: gateway.run_profile_reconcile: same step.
- [ ] 25. PR #932 loop Vibe-1: plugins.platforms.telegram.standalone: same step.
- [ ] 26. PR #931 loop Hermes: gateway.slash_commands_status: same step.
- [ ] 27. PR #930 loop Hermes: gateway.run_turn_hygiene: same step.
- [ ] 28. PR #929/#928 plugins.platforms.discord.adapter_thread_titles (duplicate titles, different branches): merge at most the green MERGEABLE one; diagnose/close-as-duplicate the other only with evidence, never both blindly.
- [ ] 29. PR #927 loop Hermes: gateway.run_runtime: same green-merge-or-diagnose step.
- [ ] 30. Closure evidence batch: held candidates tests.agent.test_credential_pool + tests.agent.test_ssl_verify (C5; test_ssl_verify also ledger 4680 in O2) — pin-drift/function-count check vs pinned upstream; write verdicts to verification/closure-evidence.md, promote port_status only if proven.
- [ ] 31. Closure batch: held C2 candidates tests.tools.test_tool_result_storage, test_schema_sanitizer, test_registry, test_read_extract — same evidence-or-keep-open treatment, one line per row.
- [ ] 32. Closure batch: tests.tools.test_fal_common (D1 hold) — diff b9aa928 coverage claim against a6d60ed pinned test file; close only with equivalent Rust test path.
- [ ] 33. Closure batch: tests.plugins.model_providers.test_opencode_go_profile (E2 hold #34) — verify parity_opencode_zen.rs covers prod lines 18-147 + test lines 19-157 at a6d60ed.
- [ ] 34. Closure batch: tests.hermes_cli lifecycle HOLD (K2) — find pin/mock-tier evidence or keep-open with reason in closure-evidence.md.
- [ ] 35. Closure batch: M3 ledger 8255-8354 five HOLD cross-lane mentions — re-grep origin/main crates/, resolve each to real carrier or keep-open.
- [ ] 36. Closure batch: M4 two HOLD tests.tui_gateway near-misses — wrong-path/partial-TOCTOU verdicts with git grep proof on origin/main.
- [ ] 37. Stale-prod audit continuation offset 50: hermes_cli.subcommands.config and next same-stem rows (108 remain of 158 after E5) — inventory-missing vs port_status-done proof per row.
- [ ] 38. Stale-row audit: next 50 non-ts inventory-missing rows with same-stem Rust paths — git grep origin/main proof, list in closure-evidence.md, no status change without proof.
- [ ] 39. __init__ facade audit continuation after D4/E4 ends: next 100 __init__ rows — real Rust module path per row or keep-open; never close on re-export assumption.
- [ ] 40. Partial audit batch A (agent.* partials, e.g. agent.auxiliary_client, bounded_response, credential_pool, errors, file_safety, interrupt_compat, kanban_stop, markdown_tables, monitoring.*, portal_tags): seam documented per row in PLAN.md/Rust doc; promote none without closure evidence.
- [ ] 41. Partial audit batch B (hermes_cli.* partials incl. dashboard_auth.* 11 rows, main, lifecycle, build_info): same evidence rule.
- [ ] 42. Partial audit batch C (gateway.* + plugins.model-providers.*.__init__ + providers.__init__/base partials): facade rows need real Rust module path, others seam evidence.
- [ ] 43. Partial audit batch D (tools.* partials ~25 rows incl. registry, session_search_tool, schema_sanitizer, todo_tool): same evidence rule.
- [ ] 44. ts:apps.desktop.* rows: confirm still open on main; record blocker — no closure without signed scope decision (never auto-close).
- [ ] 45. tools.connectors.gateway.errors follow-up: confirm post-#951 state missing in inventory + port_status, zero Rust carrier (parse_gateway_error/render_connection_recover/SIDE_AGENT_HINT grep on origin/main); stays missing until real port lands.
- [ ] 46. Audit 32 port_status keys absent from inventory (utils, hermes_state_ids/portability/schema/search, gateway.platforms.qqbot.*, tools.mcp_*/budget_config/env_probe/interrupt/threat_patterns etc., plugins.*.__init__): git grep origin/main per key; report as non-overlayable until upstream pin contains them — do not invent inventory entries.
- [ ] 47. After any closure batch merges: re-run loop steps — overlay port_status->inventory if diff exists, dispatch ledger-refresh.yml, merge generated ledger PR after cooldown.
- [ ] 48. Merge-desk sweep PRs #926 down to #900 (gateway.run_platform_reconcile, hosted_rooms, a2a.protocol, session_persistence, slack/discord ports, run_turn_*): one at a time, green+MERGEABLE only, cooldown+lock each.
- [ ] 49. Red-PR diagnosis batch: for oldest red open PRs collect failing run logs, classify infra vs code; rerun once only for infra (no failed step/error line), else record exact blocker per PR in merge-log.md notes — no force merge, no suppression fixes.
- [ ] 50. Cycle report appended here: todos x/50, rows done, rows remaining, ledger %, open/green/blocked PR counts, last merged PR, next 5 todos; then replace done items with next real items and continue loop.

## Cycle report 2026-12-09T20:22Z
- Todos done: 9/50 (items 1-9 complete; items rewritten below)
- Rows done: 129; remaining: 17964 (105 partial in inventory + 17859 missing); 32 partial port_status keys absent from inventory
- Ledger: 129/18093 = 0.71% (was 128); prod 127/6383 = 1.99%
- PRs: 597 open; green MERGEABLE now: #953 (after rebase, pending checks); macOS-cancelled: #948 #947; red: #945 #944 #943 #942
- Last merged: #952 8d069e32 (2026-12-09T20:22:23Z); before: #951 2c68e758; backfilled in #951 log: #949 #946 #950
- Blocker: ledger-refresh workflow cannot create PRs (Actions permission) — branch pushed, PR opened manually (#952). Next run same pattern.
- Next 5: merge #953 after cooldown; rerun-once #948 macOS; rerun/diagnose #947; diagnose #945 red; closure batch credential_pool/ssl_verify evidence.
