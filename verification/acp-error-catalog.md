# H12 task 129 — ACP error catalog snapshot

Date: 2026-12-06. Branch: `agent/hermes/acp-hardening`. Static snapshot of
every error the `crates/hermes-acp` server surface can emit, sourced from
code (lib.rs, server/mod.rs, server/permission.rs). No process run (RULES
§0.1). Frozen against PR #145 behavior; re-snapshot when the surface moves.

## JSON-RPC reserved codes (§5.1, `lib.rs` `error_code`)

| Code | Constant | Emitted when | Emitter |
|---|---|---|---|
| -32700 | `PARSE_ERROR` | line is not valid JSON | `Server::handle_line` |
| -32600 | `INVALID_REQUEST` | not an object; malformed envelope (missing `jsonrpc`, wrong version, fractional id, response-like message, neither method nor id); line over [`MAX_LINE`]; `session/*` before `initialize` | `handle_line`, `handle_message`, `handle_request` |
| -32601 | `METHOD_NOT_FOUND` | any method outside the dispatch table, including liveness probes `ping`/`health`/`healthcheck` (acp-contract.md:55-57) | `handle_request` fallthrough |
| -32602 | `INVALID_PARAMS` | params fail typed deserialization: `initialize`, `authenticate`, `session/new` (missing `cwd`), `session/load` (missing `sessionId`), `session/prompt` (missing/malformed), `session/request_permission` params | `handle_*` param gates |
| -32603 | `INTERNAL_ERROR` | defined in the enum; no current emitter on the server surface (reserved for the runtime slice) | — |

## Application error codes (`server/mod.rs` `app_error`)

| Code | Constant | Emitted when | Emitter |
|---|---|---|---|
| -32001 | `AUTH_FAILED` | `authenticate` with no advertised method match — today: always, because the capability table advertises no auth methods (fail-closed, RULES §7) | `handle_authenticate` |

## Error-shaped outcomes (not JSON-RPC errors)

| Shape | Emitted when | Emitter |
|---|---|---|
| `session/load` result `null` | unknown (or empty, or other-client) session id — frozen contract, acp-contract.md:39 | `handle_session_load` |
| `session/prompt` result `stop_reason: "refusal"` | prompt on an unknown/closed session | `handle_session_prompt` |
| `session/prompt` result `stop_reason: "cancelled"` | turn cancelled via the transport-owned `TurnContext` (task 77) | `prompt_turn` |
| Permission `Decision::Deny` | deny/deny_always echo, cancelled/dismissed outcome, unknown option id, no reply (EOF/error) | `permission::decide` |
| Permission `Decision::Timeout` | no answer within `PERMISSION_TIMEOUT_SECS` (60s); closed, never an allow | `permission::decide` |
| Tool-call bubble `status: "failed"` | every deny/timeout permission path (`terminal_tool_update`) | `permission::terminal_tool_update` |

## Invariants (asserted by tests)

- One response per request, in order; notifications never carry an `id`.
- No code inside the JSON-RPC reserved range is reused as an app code; the
  only app code (-32001) sits outside it.
- Every closed permission path denies; only an explicit offered allow
  option echoed back allows.
- Unknown methods (including `ping`) never answer with success.

## Provenance

- Source read: `crates/hermes-acp/src/lib.rs` (error_code, AcpError),
  `server/mod.rs` (dispatch gates, app_error), `server/permission.rs`
  (Decision). Test cross-refs: `task72*`, `task73*`, `task74*`,
  `unknown_method_*`, `malformed_envelope_*`, `oversized_line_*`,
  `task125_*`, permission.rs unit tests.
- Upstream anchors: acp-contract.md:36-57; permissions.py:12-51 at pin
  `a6d60ed`.

## H129 — 2026-12-08 (`agent/hermes/acp-127-129`)

Static re-snapshot, no process run (RULES §0.1). Source re-read:
`crates/hermes-acp/src/lib.rs` (`error_code`, `AcpError`),
`server/mod.rs` (dispatch gates, `app_error`, `prompt_turn`),
`server/turn.rs` (cancel contract). No new codes: the reserved
table (-32700…-32603), the one app code (-32001), and every
error-shaped outcome (load `null`, `refusal`, `cancelled`,
deny/timeout, `failed` bubble) are unchanged from the 2026-12-06
snapshot. New rows tie the H127/H128 tests to the shapes they pin:

| Shape / code | Test | Verdict |
|---|---|---|
| `session/cancel` notification (no `id`) → zero outbound | `h12c_hardening.rs::h127_cancel_during_streamed_update` | accepted and ignored on the sync surface; transport owns the flag |
| `session/prompt` result `stop_reason: "cancelled"` | same H127 test | pre-cancel streams nothing; mid-stream flip truncates 6 chunks to 2 at the poll; no error object |
| EOF with an open session (transport `read_line` → 0) | `h12c_hardening.rs::h128_client_disconnect_with_open_session` | prompt before the drop answers `end_turn`; EOF ends the loop, `Server` drops with the registry; join clean within 5s, no panic |

Provenance: `crates/hermes-acp/tests/h12c_hardening.rs` (new),
real localhost TCP for H128, no mocks/stubs.
