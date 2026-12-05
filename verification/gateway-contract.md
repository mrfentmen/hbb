# Gateway protocol contract — H4 (tasks 41–50)

Owner: Hermes lane. Branch: `agent/hermes/h4-gateway-contract2`.

## Verdict summary

| Family | Tasks | Verdict | Basis |
|---|---|---|---|
| Handshake + capabilities | 41, 46 | FROZEN | OpenRPC `gateway.capabilities` / `client.capabilities` / `ping` + `event_replay.py` epoch |
| Session create/resume/list/history | 42 | FROZEN | OpenRPC `session.*` + `CanonicalSessionListRow` |
| Prompt submit/stream/interrupt | 43 | FROZEN | OpenRPC `prompt.submit` / `session.interrupt` + seq stamping |
| Approval / clarify / server-request replies | 44 | FROZEN | OpenRPC `approval.*` / `clarify.lock` / `request.answer` + `_approval_request_payload` |
| Error codes + reconnect | 45, 49 | FROZEN | OpenRPC `session.events.since` + `rpc_dispatch.py` codes + replay ring |
| Rust-vs-upstream | 50 | DIVERGE by design | `crates/hermes-gateway` on main is parity imports only; no protocol surface |

No family is BLOCKED. Every value below is read from the pinned OpenRPC JSON
(`method` + schema name cited) or from the cited Python file:line. Nothing
invented; every literal in `fixtures/gateway/*.json` is synthetic.

## Provenance

- Pin: upstream Hermes Agent `a6d60eda2aa6d0bf59189a79647ca8e35600a141`
  (matches `verification/fixtures/PROVENANCE.md`).
- Machine-readable contract: `.upstream-pin/a6d60ed/apps/shared/src/gateway-contract.openrpc.json`
  — OpenRPC **1.3.2**, **265 methods**, **922 schemas**. Single source for this
  document and for `fixtures/gateway/*`.
- Python cites (all inside the pin, relative to it):
  - `apps/shared/src/tui_gateway/server.py:639` — `_approval_request_payload`:
    client-safe approval shape; `choices` defaults to `["once"]`, then
    `"session"` when `allow_session is not False` and not `smart_denied`,
    `"always"` when also `allow_permanent is not False`; every list ends with
    `"deny"`; `command`/`description`/`path`/`host`/`label`/`risk` are
    redacted before display.
  - `apps/shared/src/gateway/run.py:565` — `_redact_approval_command` wraps
    `apps/shared/src/agent/redact.py:925` `redact_approval_display(force=True)`
    (secret redaction + display sanitization; honors redaction even when
    `security.redact_secrets` is off).
  - `apps/shared/src/tui_gateway/event_replay.py:26-53` — `_REPLAY_EPOCH`
    (uuid4 hex, per server process), `_REPLAY_BUFFER_MAX = 512`,
    `_REPLAY_SESSIONS_MAX = 64`, `_REPLAY_BUFFER_BYTES_MAX = 4 MiB` per
    session, `_REPLAY_PROCESS_BYTES_MAX = 64 MiB`, `replay_epoch()`.
  - `apps/shared/src/tui_gateway/stream_segments.py:40-73` —
    `stamp_reply_frame` / `stamp_session_frame`: `message.start` gets
    `{turn_id, segment}`, `message.interim` seals a segment
    (`segment` then increments, `offset` resets), `message.delta` carries
    `{turn_id, segment, offset}`; non-reply frames pass through unchanged.
  - `apps/shared/src/gateway/local_viewer_events.py:126-174` — the stream
    publish path: `tool.progress`, `reasoning.available`, `moa.*` and
    `subagent.*` events flow through `turn._publish_execution` /
    `stream.publish(session_id, payload, event_type=…, execution=…)`.
  - `apps/shared/src/gateway/session_authority.py:1551` —
    `initialize_session_authority(runner, *, profile_id, instance_id,
    persistence, register)`; exclusive profile ownership before adapters/API.
  - `apps/shared/src/persistence/authority/runtime.py:533` —
    `begin_epoch(instance_id)`: authority epoch starts at 1, bumps on
    takeover; conflict raises `AuthorityRefusal('ownership_conflict',
    field='runtime_epoch')`.
  - `apps/shared/src/tui_gateway/rpc_dispatch.py:23` — unknown method →
    `_err(rid, -32601, _contracts.unknown_method_message(method))`.
  - `apps/shared/src/tui_gateway/contracts/registry.py:71-74` — the text both
    routes send: `unknown method: {method} — not available on this Hermes
    backend`.
  - `apps/shared/src/tui_gateway/rpc_dispatch.py:15` — retiring backend →
    `_err(req.get("id"), 5035, "backend is retiring; reconnect to continue")`.

## 41. Handshake + capability message (FROZEN)

JSON-RPC over WebSocket. No `connect`/`hello`/`handshake` method exists in the
265-method list; the handshake is capability exchange, in this order:

1. Liveness: `ping` (OpenRPC) — params `{}` (schema `PingParams`,
   `additionalProperties: false`), result `{pong: true}` (`PingResult`,
   required `["pong"]`). "Answered on the WS reader thread even while every
   agent is mid-turn."
2. Server advertises: `gateway.capabilities` — params `{}` (`PingParams`),
   result `GatewayCapabilitiesResult` = `{per_session_exclusive_submit: bool}`
   (required). "What THIS build enforces (a client withholds a feature unless
   advertised)."
3. Client declares: `client.capabilities` — params
   `ClientCapabilitiesParams` `{client: CanonicalClientIdentity|null,
   server_requests: bool = false, desktop_local: bool = false}`; result
   `ClientCapabilitiesResult` = `{server_requests: string[] (required),
   declines_not_shown: bool = false, canonical_clarify_batch: bool = false,
   client_activity: bool = false}`. "Sent once per connection (after
   `gateway.ready`)"; `server_requests` returns the server→client request
   methods this backend may send.
4. Identity (attribution only, inside `client.capabilities.client`):
   `CanonicalClientIdentity` — `name` matches
   `[a-z0-9][a-z0-9._-]{0,63}`, `version` 1–64 printable ASCII without
   spaces, `kind` 1–32 characters (`desktop`, `webapp`, `tui`, `mobile`
   known; another is kept off the label, not refused).

Seq/epoch/replay identity: seq numbering belongs to a server process, not a
connection — `event_replay.py:26` mints `_REPLAY_EPOCH = uuid.uuid4().hex` at
import; `replay_epoch()` returns it (`event_replay.py:51-53`). Frames carry
the per-session seq stamped by the emit path; clients learn the epoch from
`session.events.since`'s result `epoch` (schema `SessionEventsSinceResult`,
required `["events","latest_seq","truncated","count","epoch","open_requests"]`).

Fixture: `fixtures/gateway/handshake.json`.

## 42. Session create / resume / list / history (FROZEN)

OpenRPC methods (34 `session.*` verbs; the four frozen here):

- `session.create` — "Mint a live session (agent builds after the reply); a DB
  row appears on the first prompt unless seeded." Params `SessionCreateParams`
  — all optional: `profile, cols, source, cwd, cwd_explicit, messages,
  parent_session_id, title, model, provider, reasoning_effort, fast,
  service_tier, close_on_disconnect, hidden, …`. Result
  `SessionCreateResult` required `[session_id, stored_session_id,
  message_count, messages, info]`; `info` is `SessionLiveInfo`.
- `session.resume` — "Attach to a stored session: reuse it if live here, else
  lazy / deferred / cold / eager rebuild." Params `SessionResumeParams`
  required `[session_id]`; toggles `lazy, defer_history, omit_messages,
  eager_build, close_on_disconnect, inline_images` (booleans, all optional).
  Result `SessionResumeResult` required `[session_id, message_count,
  messages, info]` plus optional `stored_session_id, resumed, session_key,
  messages_omitted, hydrating, running, turn_started_at, started_at, status,
  inflight (InflightTurn), queued (QueuedPrompt), …`.
- `session.list` — "Human-facing stored sessions, most recent first
  (sub-agent / kanban sources denied)." Params `SessionListParams`
  `{profile?, title?, limit?, include_hidden}`; result
  `SessionListResult` required `["sessions"]`, rows typed
  `CanonicalSessionListRow` — required
  `[session_id, id, title, source, started_at, message_count, running]`,
  optional `model, resolved_id, root_title, preview, last_reply, cwd,
  git_branch, workspace, last_active_at, pinned` (all nullable).
- `session.history` — "The durable display transcript (ancestors included,
  row ids attached)." Params `SessionHistoryParams` required
  `[session_id]` (+ optional `profile`); result `SessionHistoryResult`
  required `[count, messages]`.

Session authority: `session_authority.py:1551`
`initialize_session_authority` runs after exclusive profile ownership; the
profile's runtime epoch comes from `persistence/authority/runtime.py:533`
`begin_epoch(instance_id)` (starts at 1; `AuthorityRefusal('ownership_conflict')`
on a held profile). `AdmissionStatus.authority_epoch` (integer, required)
echoes it on every prompt receipt.

Fixtures: `fixtures/gateway/session.json`.

## 43. Prompt submit / stream events / interrupt (FROZEN)

- `prompt.submit` (OpenRPC) — "Send a user turn to a live session; busy
  sessions queue / steer / redirect instead of refusing." Params
  `PromptSubmitParams` required `[session_id]`; `text` nullable; further
  optional `interrupted, queued, surface, voice_context, voice_turn,
  title_preview, truncate_before_user_ordinal, truncate_before_row_id,
  truncate_before_message_id, confirm_truncate`. Result
  `CanonicalSubmitResult` = anyOf `AdmissionStatus` |
  `CanonicalVoiceStopped`. `AdmissionStatus` required
  `[admission_id, ref, sequence, status, outcome, authority_epoch,
  execution_generation]` with `status ∈ {queued, started, unknown,
  terminal}`; `ref` is `CanonicalSessionRef`. `CanonicalVoiceStopped` is
  `{voice_stopped: true}` — a bare stop phrase while voice chat is on ends
  the chat and admits nothing.
- Stream events are server→client frames, not OpenRPC methods. Event types
  flow through the publish path of `local_viewer_events.py:126-174`
  (`tool.progress`, `reasoning.available`, `moa.reference`,
  `moa.aggregating`, `moa.phase`, `moa.progress`, `subagent.*`). Every reply
  frame is stamped by `stream_segments.py:59-73` `stamp_reply_frame` /
  `stamp_session_frame` with `{turn_id, segment[, offset]}`:
  `message.start` → `start()`, `message.interim` → `seal()`
  (segment increments, offset resets), `message.delta` → text offset cursor.
  This stamp is the dedupe/identity contract for reconnect (task 45).
- `session.interrupt` — "Stop the running turn (and streaming TTS); retires
  the crash-recovery marker." Params `SessionInterruptParams` required
  `[session_id]` (+ optional `expected_hosted_task_id`, `resume`); result
  `SessionInterruptResult` required `["status"]` (`InterruptStatus`) with
  optional `interrupted, turn_isolation`. Companion corrections:
  `session.steer` / `session.redirect` return `CanonicalCorrectionResult` =
  anyOf `CanonicalCorrectionAck` | `CanonicalVoiceStopped`.

Fixtures: `fixtures/gateway/prompt.json`, `fixtures/gateway/stream.json`.

## 44. Approval / clarify / server-request replies (FROZEN)

- `approval.pending` (OpenRPC) — "Replay the approvals still waiting on this
  session (reconnect / polling)." Params `ApprovalPendingParams` required
  `[session_id]`; result `ApprovalPendingResult` required `["approvals"]`,
  rows typed `PendingApproval`: nullable `request_id, command, description,
  pattern_key, pattern_keys, allow_permanent, allow_session, smart_denied,
  choices, tool_name` (additionalProperties true — key set owned by the
  approval tool).
- `approval.received` (OpenRPC) — "Tell the backend the card is on screen, so
  its timeout clock starts."
- `approval.respond` (OpenRPC) — params `ApprovalRespondParams` required
  `[session_id]`; `choice` ∈ the offered approval choices (once / session /
  always / deny); `all: bool` resolves every pending approval, `request_id`
  a specific one, neither the oldest; `reason` is why the user denied an
  `access`/`network` card (command approvals ignore it). Result
  `ApprovalRespondResult`.
- Client-safe approval shape: `server.py:639`
  `_approval_request_payload` — `choices` precomputed; default
  `["once"]`, + `"session"` when `allow_session is not False` and not
  `smart_denied`, + `"always"` when `allow_permanent is not False`;
  always ends with `"deny"`. `command, description, path, host, label,
  risk` redacted via `gateway/run.py:565` `_redact_approval_command`
  → `agent/redact.py:925` `redact_approval_display(force=True)`.
- Fail-closed: the deny default is structural — `"deny"` is always in the
  choice list, and dismissal/timeout denies (repo RULES.md §7 agrees:
  approvals and clarify default to deny).
- `clarify.lock` (OpenRPC) — "Lock one answer of a batch clarify request
  (editable until every question is locked)." Params `ClarifyLockParams`
  required `[request_id, question_id]`, `answer` defaults `""`; result
  `ClarifyLockResult` required `["status"]` (`ClarifyLockStatus`) +
  optional `remaining: string[]` — qids still unanswered; the lock that
  empties it resolves the request; `expired` means the wait already ended
  (timeout/cancel), not an error.
- Server→client request answers: `request.answer` (OpenRPC) — "Answer an open
  server→client request from a client that never received the frame." Params
  `RequestAnswerParams` required `[id, result]` (`result` is a free-form
  object). Reconnect snapshots expose still-open requests as
  `OpenRequestEntry[]` in `SessionEventsSinceResult.open_requests`
  (built by `server.py:652` `_open_requests`).

Fixtures: `fixtures/gateway/approval.json`, `fixtures/gateway/clarify.json`.

## 45. Error codes + reconnect (FROZEN)

Error shapes (OpenRPC schemas):

- `ErrorPayload` — "Every `_emit("error", …)` site sets exactly `message`."
  `{message: string}` (required, additionalProperties false).
- `ErrorSurface` — advisory error detail `{layer, code, retryable}` required,
  plus optional `provider, model, resets_at (epoch seconds), usage_limit
  (UsageLimit)`; additionalProperties true.

Typed JSON-RPC error codes observed in the dispatch path
(`rpc_dispatch.py:10-45`):

| Code | Meaning | Site |
|---|---|---|
| `-32601` | unknown method | `rpc_dispatch.py:23` |
| `4000` | params failed the contract's schema validation | `rpc_dispatch.py:27-28` |
| `4064` | profile/config backend unavailable | `rpc_dispatch.py:33-40` |
| `5035` | backend retiring; reconnect | `rpc_dispatch.py:15` |

Reconnect protocol:

1. Client reconnects with a watermark `(last_seen seq, replay_epoch)`.
2. `session.events.since` (OpenRPC) params `SessionEventsSinceParams`
   `{session_id (required), profile?, last_seen?: int, replay_epoch?: string}`;
   result `SessionEventsSinceResult` required
   `[events, latest_seq, truncated, count, epoch, open_requests]`.
3. Epoch identity: `_REPLAY_EPOCH = uuid.uuid4().hex` per server process
   (`event_replay.py:26`). If the returned `epoch` differs from the client's,
   the server restarted and seq numbering reset — the client must reset its
   watermark and refetch full state; `last_seen=97` against a new epoch
   would otherwise return `[]` with `truncated=false` forever
   (`event_replay.py:24-25` comment states this failure mode).
4. Replay buffer: per-session ring of at most `_REPLAY_BUFFER_MAX = 512`
   frames, at most `_REPLAY_BUFFER_BYTES_MAX = 4 MiB` serialized, at most
   `_REPLAY_SESSIONS_MAX = 64` sessions, process-wide
   `_REPLAY_PROCESS_BYTES_MAX = 64 MiB` (`event_replay.py:29-37`). Frames are
   frozen to JSON bytes at retain time; `truncated: true` reports that the
   watermark fell below `evicted_through` and replay is partial.
5. Gap detection: frames carry the per-session seq (stamped at emit; reply
   frames additionally carry `{turn_id, segment, offset}` from
   `stream_segments.py:59-73`). A client seeing `latest_seq` above its
   watermark with `truncated=false` fills the hole from the replay ring;
   a hole wider than the ring (`truncated=true`) forces a full refetch.

## 46. Protocol version negotiation (FROZEN — what the contract has)

The OpenRPC JSON has **no method or field named `version`**, no protocol
version field in any handshake schema, and no `initialize`-style negotiation
method (grep of all 265 method names: `version` → 0, `init` → 0, `hello` → 0,
`handshake` → 0). The upstream mechanism is **capability exchange, not version
negotiation**:

- `gateway.capabilities` advertises what this build enforces;
  `ClientCapabilitiesParams.client` (`CanonicalClientIdentity`) carries
  `name`/`version`/`kind` — but its description says "Attribution only".
- The OpenRPC document itself is the version: `openrpc: 1.3.2`, and the
  generated TS twin `gateway-contract.generated.ts` ships beside it in
  `apps/shared/src/`.

Rust-side implication: negotiate by advertising/withholding capabilities, not
by protocol version strings. If upstream later adds a version field, it must
come from this OpenRPC JSON (`components.schemas`), and this section is where
the claim gets re-checked. Marked FROZEN for "capability exchange is the whole
mechanism" and FROZEN-TBD for any future version field — none exists at pin
a6d60ed.

## 47. Golden JSON fixtures

`fixtures/gateway/` — one file per message family, synthetic values only:

| File | Family | Values extracted from |
|---|---|---|
| `handshake.json` | ping + capabilities exchange | `ping`, `gateway.capabilities`, `client.capabilities` methods; `PingParams/PingResult/GatewayCapabilitiesResult/ClientCapabilitiesParams/ClientCapabilitiesResult/CanonicalClientIdentity` schemas |
| `session.json` | create/resume/list/history | `session.create/resume/list/history` methods; `SessionCreateParams/Result`, `SessionResumeParams/Result`, `SessionListParams/Result`, `SessionHistoryParams/Result`, `CanonicalSessionListRow` schemas |
| `prompt.json` | submit + admission receipt + interrupt | `prompt.submit`, `session.interrupt`; `PromptSubmitParams`, `AdmissionStatus`, `CanonicalVoiceStopped`, `SessionInterruptParams/Result` schemas |
| `stream.json` | server→client stream frames | `local_viewer_events.py:126-174` publish path; `stream_segments.py:59-73` stamp shapes |
| `approval.json` | approval card + decision | `approval.pending/received/respond`; `ApprovalPendingParams/Result`, `PendingApproval`, `ApprovalRespondParams` schemas; `server.py:639` choices default |
| `clarify.json` | clarify lock + request.answer | `clarify.lock`, `request.answer`; `ClarifyLockParams/Result`, `RequestAnswerParams` schemas |
| `error.json` | typed errors + reconnect replay | `ErrorPayload`, `ErrorSurface`, `SessionEventsSinceParams/Result` schemas; `rpc_dispatch.py` codes; `event_replay.py:26-53` constants |
| `unknown_method.json` | -32601 rejection (negative case) | `rpc_dispatch.py:23`, `contracts/registry.py:71-74` |

All literals synthetic (`sess_…`, `adm_…`, `req_…` ids, fixed timestamps,
`echo ok` commands). No real paths, tokens, or hostnames. A
`session_id`-shaped value is an id, not a secret; nothing secret-shaped
appears (checked by scan).

## 48. Compatibility test

`verification/oracle/test_gateway_fixtures.py` — pytest, no project execution
(§0.1). It loads the pinned OpenRPC JSON from `.upstream-pin/a6d60ed/…`
(absolute main-checkout path or repo-relative, whichever exists), loads each
`fixtures/gateway/*.json`, and asserts:

1. every request `method` exists in the OpenRPC method list;
2. required fields of the cited params/result schemas are present in the
   fixture's params/results;
3. enum-typed fields (`AdmissionStatus.status`) hold allowed values;
4. `unknown_method.json` asserts the `-32601` shape.

The test is **NOT executed** (agent execution disabled). Recorded command,
deferred:

```
deferred — agent execution disabled: HBB_ORACLE_PYTHON=<venv>/bin/python -m pytest verification/oracle/test_gateway_fixtures.py -v
```

## 49. Unknown message type rejection (FROZEN)

Rule (from `rpc_dispatch.py:22-23` + `contracts/registry.py:71-74`): a method
not in the registry gets a typed JSON-RPC error, never a hang or silent drop:

```json
{"jsonrpc": "2.0", "id": 7,
 "error": {"code": -32601,
           "message": "unknown method: <method> — not available on this Hermes backend"}}
```

The text deliberately does not reveal whether the method exists elsewhere
("A JSON-RPC client sends no version, so a missing method says only what the
backend knows: this backend does not serve it"). Notes:

- Params that fail a registered method's contract schema are a different
  typed error: `4000` with the validation problem (`rpc_dispatch.py:27-28`).
- Legacy fallback: methods the session authority answers `-32601` for may
  still be served by the WS legacy route (`ws_legacy_fallback.py:1-9`) —
  the -32601 is per route, checked after both routes decline.
- Negative fixture: `fixtures/gateway/unknown_method.json` holds the exact
  frame above with a synthetic method name.

## 50. Rust-vs-upstream comparison

Rust side on main (`crates/hermes-gateway/src/` = `builtin_hooks.rs`,
`cgroup_cleanup.rs`, `code_skew.rs`, `cwd_placeholder.rs`, `lib.rs`,
`platform_http_limits.rs`, `qqbot/`, `readiness.rs`, `rich_sent_store.rs`,
`session_stall.rs`): **parity imports only — zero gateway protocol surface.**
No `openrpc`/`gateway-contract` reference exists in the crate; no listener,
no JSON-RPC dispatch, no session/approval/prompt methods, no capability
report.

Verdict: **DIVERGE by design at this stage.** Upstream serves the contract in
`tui_gateway` + `gateway`; the Rust crate has none of it yet. H5 (tasks
51–60) builds the listener/dispatch against this frozen contract. There is
nothing to compare method-by-method yet; the contract doc above is the
comparison baseline H5 will be checked against. Fixture families where Rust
has no counterpart: all eight.

## Gap ledger

- No BLOCKED families.
- Version negotiation (46): no version field exists upstream; mechanism is
  capability exchange. Re-check this section against a future pin before H5
  claims protocol-version support.
- Test 48 recorded as deferred, not run (§0.1). CI/Buffy runs it.
- `fixtures/gateway/` values are schema-derived, not captured from a running
  server (§0.1 forbids running it). Marked as derived, not captured, in
  `fixtures/gateway/PROVENANCE.md`.
