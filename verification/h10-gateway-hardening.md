# H10 gateway hardening — tasks 101–110 (Hermes lane, taken by Buffy 2026-12-07)

Static map only: every "pinned by" row names a committed test already on
`main` (`f91e0b9`); checks are deferred to CI (RULES §0.1). The two rows with
no prior pin are added in this PR as `crates/hermes-gateway/tests/h10_hardening.rs`.

| Task | Verdict | Evidence |
|---|---|---|
| 101 malformed-frame fuzz | PINNED | `malformed_json_is_parse_error_32700` (`tests/server_core.rs`); the `-32700` probe in `tests/h25_probe_edges.rs` |
| 102 oversized payload before buffering | PINNED | `oversized_line_rejected_before_buffering` (`tests/server_core.rs`); `oversized_frame_is_rejected_on_wire_and_connection_recovers` (`tests/transport_edges.rs`, wire-level with `MAX_LINE`) |
| 103 unknown-method typed error | PINNED | `unknown_method_is_32601_with_contract_message` (`tests/server_core.rs`, exact contract text from `fixtures/gateway/unknown_method.json`); `-32601` probes in `h25_probe_edges.rs` and `server_core.rs` |
| 104 concurrent sessions isolated state | **NEW PIN** | `concurrent_sessions_keep_isolated_turn_state` (`tests/h10_hardening.rs`) — two sessions, per-session event ids, contiguous independent seq counters, no payload crossing |
| 105 abrupt-disconnect cleanup | PINNED | `real_tcp_attach_handshake_prompt_and_disconnect_reap` (`tests/server_core.rs`) — `session_count == 0` after drop; `drop_client` fail-closes pending approvals (`src/server/mod.rs`) |
| 106 error-text leak audit | **NEW PIN** | `error_text_leaks_no_paths_or_credentials` (`tests/h10_hardening.rs`) — parse error, invalid request, unknown session, unknown method, missing param; token installed so a leak would surface |
| 107 auth-token expiry mid-session | BLOCKED | `AuthConfig` carries only `token`; no expiry field, no contract row for expiry (`src/server/mod.rs`, `verification/gateway-contract.md`). Blocked on a contract change; do not invent expiry. |
| 108 rapid reconnect no duplication | PINNED | `reconnect_replays_in_order_without_duplicates` and `capabilities_are_identical_after_reconnect` (`tests/h25_probe_edges.rs`); disconnect-reap test above |
| 109 protocol error catalog snapshot | PINNED | `code` constants in `src/server/mod.rs` (`-32700`, `-32600`, `-32601`, `4000`, `4001`, `4064`, `5035`) plus `fixtures/gateway/error.json` with provenance; `recorded_error_codes_are_probed_or_blocked` (`h25_probe_edges.rs`) ties fixture codes to probe verdicts |
| 110 publish hardening evidence | THIS FILE | Row 107 stays blocked and is named, not ticked. |

Boxes stay unticked in `agents/hermes.md` until this PR merges; a merged
wave does not tick boxes it did not individually satisfy.

Not run (agent execution disabled): `cargo test -p hermes-gateway`.
