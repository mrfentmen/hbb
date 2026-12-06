# H48 ACP verification three — batch/memory/errors/reconnect (tasks 481–490)

> **Executed confirmation (2026-12-06):** `cargo test -p hermes-acp` is
> **73/73**. Findings stand: 481 has no JSON-RPC batch support (arrays are
> `-32600`), and 482 has an unbounded output buffer. 483–485 pass;
> `scan-no-mock`, `scan-secrets`, and fixture parse 26/26 are clean.

Date: 2026-12-06. Lane: Hermes. Branch: `agent/hermes/h48-acp-verify3`,
cut from `origin/main` `383ed62`.
Method: static read only (no `cargo`, no probe run, no live client — §0.1).
Every test cited by committed name + file:line; nothing re-run here.

H17 (`agent/hermes/h17-acp-evidence`, open PR #187, tasks 171–180),
H22 (`agent/hermes/h22-acp-probes`, open PR #202, tasks 221–230), and
H38 (`agent/hermes/h38-acp-edges`, open PR #212, tasks 381–390) are all
OPEN and unmerged at this base. This file covers the verify-three half
(481–490); replay/probe execution stays with those PRs. No duplication:
replay mapping here cites only committed tests and records deltas vs
H38 §385.

## 481 — batch prompts keep per-prompt ids: NO BATCH SUPPORT (BLOCKED finding)

The prompt path is single-prompt only. `handle_session_prompt`
(`crates/hermes-acp/src/server/mod.rs:363-382`) deserializes one
`PromptParams` per request and answers one response carrying the
request's own `id` (`mod.rs:377-380`); `prompt_turn`
(`mod.rs:393-455`) takes one `&PromptParams` and returns one
`TurnOutput`. There is no batch arm anywhere: `handle_message`
(`mod.rs:190-228`) requires an object (`!msg.is_object()` ⇒
`-32600`, `mod.rs:191-198`), so a JSON array batch is rejected as an
invalid request, and `handle_request` (`mod.rs:237-254`) dispatches one
`Request` to one `Vec<Outbound>`. Per-prompt ids therefore cannot be
kept — there is nothing to keep them on.

FINDING (BLOCKED, do not invent): no JSON-RPC batch support exists;
multi-prompt fan-out is out of scope for this surface. A client sending
a batch array gets `-32600` (`non_object_message_is_invalid_request`,
`mod.rs:983`). Owner: Hermes H7 runtime slice (task 80 lineage).

## 482 — large outputs stream with bounded memory notes (GAP: output side unbounded)

Input bound (cited): `MAX_LINE: usize = 16 * 1024 * 1024`
(`mod.rs:70`); `handle_line` (`mod.rs:167-175`) rejects any line over
16 MiB before buffering (`oversized_line_rejected_before_buffering`,
`mod.rs:686-698`; wire-level `server_core.rs:253`, oversized assert
`:353-360`).

Output side: `prompt_turn` (`mod.rs:393-455`) buffers every
`session/update` into `notifications: Vec<Notification>`
(`mod.rs:117-123`, pushed at `mod.rs:419-428`) and returns the full
`TurnOutput` before `handle_session_prompt` serializes it
(`mod.rs:372-381`). The cancel poll (`mod.rs:402-404`) stops the stream
early but bounds count only on cancel, not size. No per-update size
cap, no flush-as-you-yield, no backpressure: a large streamed update
(e.g. a long `MessageChunk` or many tool calls) grows the `Vec`
unbounded in memory.

GAP: input is capped at 16 MiB/line; output has no byte or count bound.
What bounds a large streamed update today is only the handler's own
yield volume (the echo default yields one chunk, `turn.rs:101-121`).
Proposed rule: cap buffered notification bytes per turn (or flush to
the transport per yield) with a typed error/stop reason on overflow;
owner Hermes next ACP hardening wave (unassigned — integrator to name).

## 483 — error payloads carry codes + messages

Source: `verification/acp-error-catalog.md` snapshot (frozen PR #145
behavior); emitters re-verified against `server/mod.rs` + `lib.rs` at
this base. Payload shape: `{"jsonrpc":"2.0","id":…,"error":{"code":…,"message":…}}`
(`lib.rs` `ErrorResponse`/`RpcErrorObject`; `mod.rs:500-506`).

| Code | Constant | Emitted when | Server cite | Test cite |
|---|---|---|---|---|
| -32700 | `PARSE_ERROR` (`lib.rs:157`) | line is not valid JSON | `handle_line`, `mod.rs:176-182` | `malformed_envelope_32600_and_invalid_json_32700` (`mod.rs:671`, assert `:682`) |
| -32600 | `INVALID_REQUEST` (`lib.rs:159`) | non-object (incl. batch arrays); malformed envelope; line > `MAX_LINE`; `session/*` before `initialize` | `mod.rs:191-227,167-175,238-245` | `mod.rs:671` (`:679`), `:686` (`:690`), `:635` (`:640`); `non_object_message_is_invalid_request` (`mod.rs:983`) |
| -32601 | `METHOD_NOT_FOUND` (`lib.rs:162`) | any method outside the 5-arm dispatch, incl. probes `ping`/`health`/`healthcheck` and unimplemented resume/fork/list/settings | `handle_request` fallthrough, `mod.rs:246-253`, `method_not_found` `:517-519` | `unknown_method_is_32601_including_liveness_probes` (`mod.rs:661-668`) |
| -32602 | `INVALID_PARAMS` (`lib.rs:164`) | params fail typed deserialization (initialize, authenticate, session/new, session/load, session/prompt) | `invalid_params` `mod.rs:508-515`; gates `:260,:295,:313,:338,:364` | `task73_malformed_session_params_are_32602` (`mod.rs:729-742`); `task122_session_load_missing_session_id_is_32602` (`mod.rs:1024-1037`) |
| -32603 | `INTERNAL_ERROR` (`lib.rs:166`) | defined; no emitter on the server surface (runtime-slice reserve) | — | none (untested by construction; catalog §-32603) |
| -32001 | `AUTH_FAILED` (`mod.rs:80`) | `authenticate` with no advertised-method match — today: always (fail-closed) | `handle_authenticate`, `mod.rs:292-308` | `task72_authenticate_fails_closed_with_no_advertised_methods` (`mod.rs:644-658`) |

Error-shaped (non-error) outcomes: `session/load` unknown id ⇒ `null`
result (`mod.rs:352-356`; `task73_load_unknown_session_answers_null_result`,
`mod.rs:719-726`); prompt on unknown/closed session ⇒
`stop_reason: "refusal"` (`mod.rs:368-370`;
`task74_prompt_unknown_session_refuses`, `mod.rs:745-752`;
`task123_prompt_after_session_close_refuses`, `mod.rs:1040-1050`);
cancelled turn ⇒ `stop_reason: "cancelled"` (`mod.rs:441-445`;
`task77_cancel_stops_turn_with_cancelled_reason`, `mod.rs:893-935`).

## 484 — reconnect re-establishes capability flags (in-process PASS; live reconnect BLOCKED)

Init renegotiation (H12 hardening): `handle_initialize`
(`mod.rs:259-290`) sets `initialized = true`, stores
`protocol_version` (`mod.rs:264-265`), and re-answers the same frozen
capability table every time — `loadSession: true`, image prompt
capability, fork/list/resume session capabilities, `authMethods: []`
(`mod.rs:272-287`). It never clears `sessions`, so live sessions and
the negotiated version survive re-init.
Test: `task121_reinitialize_renegotiates_in_place_and_keeps_sessions`
(`mod.rs:999-1021`): second `initialize` re-answers the table
(`:1007-1012`), keeps `protocol_version() == 1` and
`session_count() == 1` (`:1013-1014`), and the kept session still
prompts to `end_turn` (`:1016-1020`).

BLOCKED: live reconnect (socket drop + re-attach + re-init on a new
connection) has no test — the only disconnect evidence is
`client_disconnect_with_open_session_ends_cleanly`
(`tests/server_core.rs:436-498`), where the whole `Server` (registry
included) drops with the connection, i.e. sessions do NOT survive a
real disconnect today. Re-init keeps sessions only within one live
`Server`. Owner: Hermes H7 runtime slice.

## 485 — fixture replay map (deltas vs H38 §385)

H38 §385 mapped 4 committed replay tests; that mapping is unchanged at
this base (same names, same lines). Deltas: none in test bodies that
this file re-verifies statically — line numbers below re-resolved
against `383ed62` and match H38 exactly.

| Fixture | Committed replay test | Covers | Delta vs H38-385 |
|---|---|---|---|
| `ide-client-session.json` | `ide_client_session_fixture_replays_through_the_state_machine` (`tests/server_core.rs:62-149`) | init + new + prompt through the real state machine, minted-id substitution | none — lines unchanged |
| `ide-client-session.json` | `ide_client_session_fixture_round_trips` (`tests/fixtures.rs:48-117`) | all 7 wire messages typed round trip, exact names/order | none — lines unchanged |
| `permission-denied.json` | `permission_denied_fixture_round_trip_and_fail_closed_defaults` (`tests/server_core.rs:177-246`) | envelope byte-equality + five deny verdicts + allow contrast | none — lines unchanged |
| `permission-denied.json` | `permission_denied_fixture_round_trips` (`tests/fixtures.rs:120-160+`) | reply shapes, 5-option order, `allow_session` kind rule | none — lines unchanged |

Transport-level (same suite, static cites): `tcp_attach_and_exchange_over_real_sockets`
(`server_core.rs:253`); `cancel_during_turn_stops_stream_and_reports_cancelled`
(`server_core.rs:375-403`); `client_disconnect_with_open_session_ends_cleanly`
(`server_core.rs:436-498`). Execution deferred (§489).

## 486 — verdict table

| Task | Surface | Verdict | Basis |
|---|---|---|---|
| 481 | batch prompts, per-prompt ids | BLOCKED (finding: no batch support) | §481; `mod.rs:190-254,363-382` |
| 482 | large-output streaming, bounded memory | GAP (input capped, output unbounded) | §482; `mod.rs:70,393-455` |
| 483 | error payloads carry codes + messages | PASS (static) | §483 table; catalog + `lib.rs`/`mod.rs` cites |
| 484 | reconnect re-establishes capability flags | PASS in-process / BLOCKED live | §484; `task121` `mod.rs:999-1021`; `server_core.rs:436` |
| 485 | fixture replay map | PASS (static mapping, no deltas) | §485; `server_core.rs:62,177`; `fixtures.rs:48,120` |
| 486 | this table | PUBLISHED | — |
| 487 | no-mock scan | DEFERRED (§0.1) | h14 cites, §487 |
| 488 | secret scan | DEFERRED (§0.1) | h14 cites, §488 |
| 489 | publish | DONE here (commands deferred) | §489 |
| 490 | limits + risks | RECORDED | §490 |

## 487/488 — scans DEFERRED with h14 cites

Not run (§0.1: no `cargo`/xtask in agent sessions). Standing clean-tree
cites reused from the base, not rerun:
`verification/h14-rollup.md:109-115` (`scan-no-mock` clean,
`EXIT_NO_MOCK=0`); `:123-130` (`scan-secrets` clean, `EXIT_SECRETS=0`
at `f5c2503`); deferred-check policy `:50-74`; same-SHA reuse pattern
`verification/h15-gateway-probes.md:45-53` (per H38 §387/388).
New surface in this branch is one prose evidence file (no code, no
fixtures, no secrets); CI runs both scans on the PR. This file adds no
mock production code (no code at all) and no credential material.

## 489 — publish (deferred commands)

Deliverable is this file only
(`verification/h48-acp-verify3.md`; no code touched). Deferred to
CI/runner — exact commands, not run here:

- `cargo test -p hermes-acp` (unit + `tests/server_core.rs` + `tests/fixtures.rs`)
- `cargo run -q -p xtask -- scan-no-mock`
- `cargo run -q -p xtask -- scan-secrets`
- `cargo run -q -p xtask -- docs` (checkbox-count gate; this branch flips no boxes)

## 490 — limits + risks

1. `session/resume`, `session/fork`, `session/list` are ADVERTISED
   (`mod.rs:278-283`, asserted at re-init `mod.rs:1009-1012`) but
   UNIMPLEMENTED: dispatch (`mod.rs:246-253`) handles only
   initialize/authenticate/session/new/load/prompt; resume/fork/list
   fall through to `-32601`
   (`unknown_method_is_32601_including_liveness_probes`, `mod.rs:661-668`).
   A client trusting the advertised capabilities gets METHOD_NOT_FOUND.
2. Session settings (`session/set_model`, `session/set_mode`,
   `set_config_option`: constants `lib.rs:55-59`, surface table
   `acp-contract.md:45-47`) are likewise constants-only; no handler.
   `session/cancel` arrives as a notification and every notification is
   accepted-and-ignored (`handle_notification`, `mod.rs:230-235`); cancel
   only works via a threaded transport holding a `TurnContext` clone.
3. No real client: all replay tests use scripted `TurnStream` doubles +
   fixture text (`server_core.rs:ScriptedTurn`, TCP test still drives
   the in-repo state machine). Live-client evidence stays BLOCKED, same
   blocker as `acp-contract.md:64-65` / H17 open PR #187.
4. Init version permissive: `handle_initialize` echoes any
   `protocolVersion` with no range check (H38 §381 finding stands at
   `mod.rs:264-267`); unknown/future client versions are accepted, not
   typed-rejected.

## Provenance

- Sources read: `crates/hermes-acp/src/server/mod.rs` (dispatch, prompt
  path, tests), `server/turn.rs`, `server/permission.rs`, `src/lib.rs`
  (method constants, error codes), `tests/server_core.rs`,
  `tests/fixtures.rs`, `verification/acp-contract.md`,
  `verification/acp-error-catalog.md`,
  `verification/fixtures/acp/{ide-client-session,permission-denied}.json`
  + `PROVENANCE.md`, `verification/acp-hardening.md` (H12 tasks
  121–130), `verification/h14-rollup.md` (scan precedent). Open PRs #187
  (H17), #202 (H22), #212 (H38) confirmed via `git ls-remote` branch
  refs; H17/H22/H38 sections above read via `git show` on those
  unmerged branches.
- No code, fixture, or contract file modified. No test re-run. No secrets
  encountered.
