# H3 sessions on a disposable DB (task 35) + transcript shape and usage counts (task 36)

Date: 2026-12-06. Machine: `tests-MBP.lan` (macOS 27.0.1, arm64). Worktree:
`/Users/test/hbb-live`, branch `agent/hermes/live-evidence`, base
`origin/main` @ `07c0288`. §0.1 (RULES.md:38-67) applies: the probe test is
written but not executed; no run happened this session.

## Task 35 — create/list/resume on a disposable DB

### Blocked for execution; the runnable probe is committed

- CLI: no session command exists — `hermes-cli/src/dispatch.rs:10-26` has
  only no-args (chat "not implemented yet"), `doctor`, and
  `config path`. Session lifecycle is reachable only through the library
  API, so the evidence path is an `#[ignore]`d integration test.
- Probe added this session:
  `crates/hermes-state/tests/live_session_disposable_db.rs` — real SQLite
  through `SessionDB` against a `tempfile` DB (no test doubles; the
  production `state.db` is never touched). It creates a session, appends two
  messages, reopens the same path (the resume path), and asserts the
  reopened row lists the same id/title and both messages.
- The exact command, deferred per §0.1 (recorded by §0.1's own protocol):

  ```
  cd /Users/test/hbb-live && cargo test -p hermes-state \
    --test live_session_disposable_db live_disposable_db_sessions \
    -- --ignored --nocapture
  ```

  Expected output on success (from the test body):
  `created=<id> listed=<n> resume_messages=2 … disposable-db session
  lifecycle ok`, where `<id>` is the created session id and `<n>` ≥ 1.
- When run, record stdout + date + machine + SHA in this file. The live
  DB stays untouched by construction: the path is
  `tempfile::tempdir().join("state.db")` (test lines 14-16); the production
  guard `ensure_test_isolation` (crates/hermes-state/src/state.rs:70-95)
  additionally refuses any test that resolves to the real
  `~/.hermes/state.db`.

Static verification of the exercised API (all cites checked at `07c0288`):

- `SessionDB::open(Some(path), false)` — writable open, schema init,
  WAL + pragmas (crates/hermes-state/src/state.rs:353-383, 501-528).
- `create_session(id, "probe", &NewSession{ … })` — transcript-critical
  write (crates/hermes-state/src/crud.rs:438-450) upserting the sessions row
  (crud.rs:312-433).
- List: `list_sessions_rich` (crates/hermes-state/src/rich.rs:433) /
  `list_gateway_sessions` (rich.rs:230); the probe uses
  `get_session` + `resolve_session_id` (crud.rs:454-486) as the minimal
  real list/read path.
- Resume: `SessionDB::open` on the same path (fresh process state) +
  `get_messages` (crud.rs:1120-1189); `reopen_session`
  (crud.rs:504-509) exists for an ended session.
- Messages: `append_message` (crud.rs:873-966) with `MessageInput`
  (crud.rs:44-66).

## Task 36 — transcript shape + usage counts

### Shape (static, schema + API cited; counts deferred to the task-31/35 runs)

Sessions table — the transcript-relevant columns
(crates/hermes-state/src/common_constants.rs:45-106): `id` (TEXT PK),
`source`, `model`, `system_prompt`/`system_prompt_hash`, `parent_session_id`,
`started_at`/`ended_at`/`end_reason`, `message_count`, `tool_call_count`,
token totals `input_tokens`, `output_tokens`, `cache_read_tokens`,
`cache_write_tokens`, `reasoning_tokens`, cost columns
(`estimated_cost_usd`, `actual_cost_usd`, `cost_status`, `cost_source`,
`pricing_version`, `billing_provider/base_url/mode`), `api_call_count`,
`title`, `archived`/`pinned`/`hidden`.

Messages table (common_constants.rs:108-135): `id` (AUTOINCREMENT PK, the
insertion order `get_messages` sorts by), `session_id` (FK), `role`,
`content`, `tool_call_id`, `tool_calls`, `tool_name`,
`effect_disposition`, `timestamp` (REAL), `token_count`, `finish_reason`,
`reasoning`, `reasoning_content`, `reasoning_details`,
`codex_reasoning_items`, `codex_message_items`, `platform_message_id`,
`observed`, `_compressed_summary`, `active`, `compacted`, `api_content`,
`display_kind`, `display_metadata`, `display_identity`, `display_order`.

Per-model usage rollup: `session_model_usage`
(common_constants.rs:137-157), PK
`(session_id, model, billing_provider, billing_base_url, billing_mode,
task)`; written by `update_token_counts` with a `TokenDelta`
(crates/hermes-state/src/token.rs:75-93: input/output/cache-read/
cache-write/reasoning tokens, costs, `api_call_count`) —
crates/hermes-state/src/token.rs:941-964.

Usage event → these columns: `AgentEvent::Usage { turn_id, input_tokens,
output_tokens }` (crates/hermes-agent/src/event.rs:86-90, event name
`"usage"` at event.rs:141) is emitted per streamed usage frame by
`run_turn` (turn_handler.rs:290-301); `turn.record_usage` feeds the turn
budget (turn_handler.rs:292). The DB-side recording call for a live session
is `update_token_counts` above — the binding of the two (event stream →
`update_token_counts` inside one process) is not wired on main; both sides
are cited real code.

Real numbers (token counts, message rows for the task-31 live turn) are
deferred with the run; record them here from the task-31 log and a
`SELECT` dump of the disposable DB when the runner executes the commands.
