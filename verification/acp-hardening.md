# H12 — ACP hardening (tasks 121–130)

Date: 2026-12-06. Branch: `agent/hermes/acp-hardening` (from `origin/main`
`49d87e4`, PR #145 / #146 tip). Lane: Hermes. No process run (RULES §0.1):
every gate below is recorded as **deferred — agent execution disabled**;
CI or Buffy runs them.

## Per-task changes

Tests live in `crates/hermes-acp/src/server/mod.rs` (`#[cfg(test)]`) and
`crates/hermes-acp/tests/server_core.rs`. No production behavior changed:
each task pins already-merged #145 behavior as a named regression test,
except 126/129/130 which are evidence files.

- **121 capability renegotiation** — `task121_reinitialize_renegotiates_in_place_and_keeps_sessions`:
  a second `initialize` re-answers the same frozen capability table
  (`loadSession`, image prompt capability, fork/list/resume), keeps the
  negotiated `protocolVersion`, keeps live sessions, and the session still
  prompts (`end_turn`).
- **122 session/load with a missing session id** — `task122_session_load_missing_session_id_is_32602`:
  `{}` params ⇒ typed `-32602`; empty `sessionId` parses but is an unknown
  id ⇒ `null` result (frozen contract, acp-contract.md:39), never an error.
- **123 prompt submit after session close** — `task123_prompt_after_session_close_refuses`:
  `close_session` then `session/prompt` on the freed id ⇒
  `stop_reason: "refusal"`, registry stays empty.
- **124 tool-call notification ordering** — `task124_tool_call_notifications_stream_in_wire_order`:
  two interleaved tool calls (`t1` open, `t2` open, `t1` completed, `t2`
  failed) stream in exact yield order — `tool_call:t1`, `tool_call:t2`,
  `tool_call_update:t1`, `tool_call_update:t2` — then the response; no
  grouping or reorder by tool id.
- **125 permission-request timeout defaults to deny** —
  `task125_timeout_defaults_to_deny_terminal_failed`: `PermissionReply::Timeout`
  is not an allow, and its terminal tool-call bubble is `failed` (same rule
  as deny). Covers `permission.rs` `Decision::Timeout` end to end.
- **126 transcript credential audit** — `verification/acp-hardening-transcript-audit.md`.
  Verdict: no credential surface in the Rust crate; one bounded in-memory
  prompt-text exposure (notification payloads) with no persistence and no
  logging; upstream `session.py` persistence audited at the pin.
- **127 cancel during a streamed update** —
  `task127_cancel_during_tool_call_stream_stops_cleanly`: cancel flips
  between tool-call events; only the already-yielded `tool_call` +
  `tool_call_update` stream, the turn reports `cancelled`, nothing after
  the poll. Complements the existing `task77`/`SlowStream` cancel tests.
- **128 client disconnect with an open session** —
  `client_disconnect_with_open_session_ends_cleanly` (TCP): initialize →
  session/new → hard socket drop with the session open; the per-connection
  reader loop exits on EOF, the whole `Server` (registry entry included)
  drops with the connection, no wedged thread, clean join.
- **129 error catalog snapshot** — `verification/acp-error-catalog.md`:
  every error the ACP surface can emit, sourced from code (JSON-RPC
  reserved codes, the app-error code, stop reasons used as soft errors).
- **130 hardening evidence** — this file; rollup of 121–129 with the
  deferred gate commands.

## Commands (deferred — agent execution disabled, RULES §0.1)

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test -p hermes-acp
```

Static review performed instead: brace/paren balance on both edited files,
name-resolution check of every symbol the new tests use (all pre-existing
imports or fully-qualified `crate::types::*` paths), no test-name
collisions, and every assertion cross-checked against the #145 state
machine (unknown-session prompt ⇒ `refusal`; unknown session/load ⇒ `null`;
malformed params ⇒ `-32602`; second `initialize` re-answers).

## Verdicts

| Task | Surface | Verdict |
|---|---|---|
| 121 | capability renegotiation | TEST READY — execution deferred |
| 122 | session/load missing id | TEST READY — execution deferred |
| 123 | prompt after close | TEST READY — execution deferred |
| 124 | tool-call ordering | TEST READY — execution deferred |
| 125 | permission timeout ⇒ deny | TEST READY — execution deferred |
| 126 | transcript credential audit | CLEAN (static; see audit file) |
| 127 | cancel during streamed update | TEST READY — execution deferred |
| 128 | disconnect with open session | TEST READY — execution deferred |
| 129 | error catalog snapshot | SNAPSHOT PUBLISHED |
| 130 | hardening evidence | PUBLISHED (this file) |

## Gaps

- All gate commands deferred (RULES §0.1); a red CI run fixes at the cause.
- Live ACP session evidence (task 80 / H17 wave) still blocked on the
  hermes-agent turn-handler binding — unchanged by this PR.
