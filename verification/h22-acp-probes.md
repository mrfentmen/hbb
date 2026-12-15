# H22 ACP probe hardening — init/session/prompt/permission probes (tasks 221–230)

Date: 2026-12-06. Lane: Hermes. Branch: `agent/hermes/h22-acp-probes`,
worktree `/Users/test/hbb-h22`, cut from `origin/main`. Machine: macOS
27.0.1, arm64. New files only: this doc +
`verification/probes/acp_probe_221_initialize.py`,
`acp_probe_222_session.py`, `acp_probe_223_prompt.py`,
`acp_probe_224_permission.py` (stdlib only, committed UNRUN — exact run
commands deferred below). No crate code touched. Nothing invented: every
expected value cites a fixture or a static construction site.

Sources read: `verification/fixtures/acp/*.json` (+`PROVENANCE.md`),
`verification/acp-contract.md`, `verification/acp-error-catalog.md`,
`crates/hermes-acp/src/server/mod.rs` (initialize table, session
registry, TurnStream fan-out, permission request, cancel, close),
`permission.rs` (decide/Timeout), `turn.rs` (TurnStream/TurnContext),
`crates/hermes-acp/tests/server_core.rs` + `fixtures.rs` (committed test
names cited as replay evidence, not rerun).

## Tasks 221–224 — probes (UNRUN, commands deferred)

| Task | Probe | What it pins | Deferred command |
|---|---|---|---|
| 221 | `acp_probe_221_initialize.py` | initialize capability table: protocolVersion echo 1, agentInfo `hermes-agent`, loadSession true, promptCapabilities.image true, sessionCapabilities fork/list/resume, authMethods [] (fail-closed; static site `server/mod.rs` handle_initialize; replay evidence `task72_initialize_negotiates_version_and_capabilities`) | `python3 verification/probes/acp_probe_221_initialize.py` |
| 222 | `acp_probe_222_session.py` | session/new carries cwd + mints sessionId; unknown-id load -> null result (`acp-contract.md:39`, `handle_session_load` Value::Null gate); missing sessionId -> -32602 (`acp-error-catalog.md`; replay evidence `task73_session_new_registers_and_load_resolves`, `task73_load_unknown_session_answers_null_result`, `task73_malformed_session_params_are_32602`, `task122_session_load_missing_session_id_is_32602`) | `python3 verification/probes/acp_probe_222_session.py` |
| 223 | `acp_probe_223_prompt.py` | session/update notifications precede the prompt response, same sessionId, stopReason in {end_turn, refusal, cancelled} (static fan-out `Server::prompt_turn`/TurnStream; replay evidence `task74_prompt_unknown_session_refuses`, `task74_prompt_streams_update_then_end_turn`, `task75_tool_events_fan_out_with_status_transitions`, `task124_tool_call_notifications_stream_in_wire_order`) | `python3 verification/probes/acp_probe_223_prompt.py` |
| 224 | `acp_probe_224_permission.py` | 5-option order allow_once/allow_session/allow_always/deny/deny_always; deny echo -> approval deny + bubble failed + command not executed; NoReply/cancelled -> Deny, Timeout distinct but closed (static gates `permission.rs` decide(); timeout path DOCUMENTED, not exercised — needs a 60s+ clock; replay evidence `task76_permission_request_envelope_and_fail_closed_decisions`, `task125_timeout_defaults_to_deny_terminal_failed`) | `python3 verification/probes/acp_probe_224_permission.py` |

Verdict for 221–224: PROBE-DEFINED (scripts committed UNRUN per brief;
fixture values verified by read, not by execution).

## Task 225 — coverage table (per method × probe/test/BLOCKED)

Methods in `crates/hermes-acp/src/lib.rs` METHODS order.

| Method | Probe | Committed test (cited, not rerun) | Status |
|---|---|---|---|
| initialize | 221 | `task72_initialize_negotiates_version_and_capabilities`, `ide_client_session_fixture_replays_through_the_state_machine` | COVERED |
| authenticate | 221 (authMethods [] fail-closed) | `task72_authenticate_fails_closed_with_no_advertised_methods` | COVERED |
| session/new | 222 | `task73_session_new_registers_and_load_resolves` | COVERED |
| session/load | 222 (null-result + -32602) | `task73_load_unknown_session_answers_null_result`, `task73_malformed_session_params_are_32602`, `task122_session_load_missing_session_id_is_32602` | COVERED |
| session/prompt | 223 | `task74_prompt_unknown_session_refuses`, `task74_prompt_streams_update_then_end_turn`, `task123_prompt_after_session_close_refuses` | COVERED |
| session/update (out) | 223 | `task75_tool_events_fan_out_with_status_transitions`, `task124_tool_call_notifications_stream_in_wire_order` | COVERED |
| session/request_permission (out) + deny-default | 224 | `task76_permission_request_envelope_and_fail_closed_decisions`, `task125_timeout_defaults_to_deny_terminal_failed`, `permission_denied_fixture_round_trip_and_fail_closed_defaults` | COVERED |
| session/cancel | — (transport-owned TurnContext) | `task77_cancel_stops_turn_with_cancelled_reason`, `task127_cancel_during_tool_call_stream_stops_cleanly`, `cancel_during_turn_stops_stream_and_reports_cancelled` | COVERED (no probe; cancel needs a live turn clock) |
| session/close | — | `task77_close_frees_registry_and_load_answers_null` | COVERED (no probe; registry introspection only) |
| session/resume | none | none | BLOCKED (task 226) |
| session/fork | none | none | BLOCKED (task 226) |
| session/list | none | none | BLOCKED (task 226) |
| session/set_model | none | none | BLOCKED (task 226) |
| session/set_mode | none | none | BLOCKED (task 226) |
| set_config_option | none | none | BLOCKED (task 226) |

## Task 226 — unprobed BLOCKED list

No handler exists on the dispatch surface (`server/mod.rs`
handle_request matches only initialize/authenticate/session-new/
session-load/session-prompt; all else falls through to -32601):

- `session/resume` — no handler; BLOCKED on the resume slice.
- `session/fork` — no handler; BLOCKED on the fork slice.
- `session/list` — no handler; BLOCKED on the list slice.
- session settings (`session/set_model`, `session/set_mode`,
  `set_config_option`) — no handlers; BLOCKED on the settings slice.
- Real-client session evidence (live ACP client process against the
  server) — BLOCKED, same standing condition as H7 task 80
  (`acp-contract.md:65`, `h14-rollup.md` task 143 row).

## Tasks 227/228 — scans DEFERRED

Both deferred per brief; no scan output is claimed here. Standing
clean-tree cites reused from the branch point, not rerun:
`verification/h14-rollup.md:211-216` (`scan-no-mock` clean,
`EXIT_NO_MOCK=0`; `scan-secrets` clean, `EXIT_SECRETS=0` at `f5c2503`).
The four new scripts are stdlib-only probe harnesses under
`verification/probes/` carrying no credential material (fixture
session ids only), so they add no mock-production-code or secret
surface; recorded reruns attach when the probes are first executed.

## Task 229 — header

This file is the H22 header: branch, worktree, base, machine, file
inventory, and source list are stated at the top; per-task verdicts
above.

## Task 230 — rollup

4/4 probes defined and committed UNRUN (221–224); coverage table shows
9/15 methods covered by probe+test, 6/15 BLOCKED with the handler gap
named (dispatch fallthrough to -32601, not a probe gap); scans
deferred with h14 cites (227/228); header + rollup present (229/230).
Nothing invented: all expected values trace to the fixtures or the
static sites named above. Follow-up: run the four deferred commands,
then fill the 226 BLOCKED rows when the resume/fork/list/settings
slices land.
