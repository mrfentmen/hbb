# H10 gateway hardening — tasks 101–110 (Hermes lane, taken 2026-12-07)

Static map only: every "pinned by" row names a committed test already on
`main`; checks are deferred to CI (RULES §0.1). Tasks 104/106 were first
pinned in `f91e0b9`/`7d783c6` as `tests/h10_hardening.rs`; PR #274
(`agent/hermes/gw-104-107`, merged to `main` as `208974d`) strengthened
both and added the 107 pin.

| Task | Verdict | Evidence |
|---|---|---|
| 101 malformed-frame fuzz | PINNED | `malformed_json_is_parse_error_32700` (`tests/server_core.rs`); the `-32700` probe in `tests/h25_probe_edges.rs` |
| 102 oversized payload before buffering | PINNED | `oversized_line_rejected_before_buffering` (`tests/server_core.rs`); `oversized_frame_is_rejected_on_wire_and_connection_recovers` (`tests/transport_edges.rs`, wire-level with `MAX_LINE`) |
| 103 unknown-method typed error | PINNED | `unknown_method_is_32601_with_contract_message` (`tests/server_core.rs`, exact contract text from `fixtures/gateway/unknown_method.json`); `-32601` probes in `h25_probe_edges.rs` and `server_core.rs` |
| 104 concurrent sessions isolated state | PINNED + STRENGTHENED | `concurrent_sessions_keep_isolated_turn_state` (`tests/h10_hardening.rs`) — four threads share one core, each minting a session and submitting; per-session event ids, no payload crossing, contiguous independent seq counters, per-session history holds only its own turn |
| 105 abrupt-disconnect cleanup | PINNED | `real_tcp_attach_handshake_prompt_and_disconnect_reap` (`tests/server_core.rs`) — `session_count == 0` after drop; `drop_client` fail-closes pending approvals (`src/server/mod.rs`) |
| 106 error-text leak audit | PINNED + EXTENDED | `error_text_leaks_no_paths_or_credentials` (`tests/h10_hardening.rs`) — nine error paths (parse, invalid request, unknown/missing session, unknown method, missing params on history/submit/respond/interrupt); token installed so a leak would surface. Audit finding: all server-generated texts are static; the only dynamic error texts echo client-supplied tokens (unknown method, unknown question id) per the frozen contract, never server paths or the bearer secret. |
| 107 auth-token expiry mid-session | NEW PIN | `ServerCore::rotate_token` (`src/server/mod.rs`) + per-frame bearer revalidation in the TCP transport (`src/server/tcp.rs`): a rotated/expired token denies the next frame with `-32001 unauthorized` before dispatch. Pinned by `rotated_token_denies_old_bearer_and_expiry_denies_all` (rotation + `None` expiry deny old/all) and wire test `expired_token_mid_session_denies_next_frame_and_reauth_resumes` (mid-session `-32001`, `close_on_disconnect: false` session survives, history intact under the new token). Auth is transport-level (no contract change: `handle_line` stays unauthenticated, as before). |
| 108 rapid reconnect no duplication | PINNED | `reconnect_replays_in_order_without_duplicates` and `capabilities_are_identical_after_reconnect` (`tests/h25_probe_edges.rs`); disconnect-reap test above |
| 109 protocol error catalog snapshot | PINNED | `code` constants in `src/server/mod.rs` (`-32700`, `-32600`, `-32601`, `4000`, `4001`, `4064`, `5035`) plus `fixtures/gateway/error.json` with provenance; `recorded_error_codes_are_probed_or_blocked` (`h25_probe_edges.rs`) ties fixture codes to probe verdicts |
| 110 publish hardening evidence | DONE | This file: rows 101–109 pinned with test names above; deferred checks listed below. Evidence published 2026-12-08; boxes ticked by lane owner in PR #275. |

Not run (agent execution disabled, RULES §0.1); CI runs all three:

```
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test -p hermes-gateway
```
