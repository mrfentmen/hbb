# Compatibility notes — wave two: server-real surfaces, adapter examples, deprecation state (tasks 311–320)

Date: 2026-12-05. Lane: Hermes (verification only). Branch:
`agent/hermes/compat-wave2`, based on `origin/main` at `07c0288` (merge of
PR #167). No crate code touched; `compatibility-notes.md` (wave one) left
unchanged — this is the wave-two file.

Standing rule (inherited from wave one): every claim below is grounded in
merged Rust on main, a committed fixture, or a frozen contract file, with the
citation inline. Anything not so grounded is `BLOCKED — <why>` (§315), never
invented (RULES: real evidence only).

## 311 — client-visible changes since wave one

### ACP clients — the ACP server now EXISTS (was contract-only)

Wave one described the upstream Python adapter (`acp_adapter/**` at pin
`a6d60ed`) because `crates/hermes-acp` did not exist (acp-contract.md:12-17).
It exists now: merged by PR #145 (commit `3c38d63`, "feat(acp): server core —
initialize, sessions, prompt streaming, permissions, cancel (tasks 72-77)").
PR #162 (ACP hardening, tasks 121–128) added regression tests only; the
non-test code of `crates/hermes-acp/src/server/mod.rs` is byte-identical
between `f5c2503` and `07c0288` (verified by diff of lines 1–987). What a
client now sees:

- **Initialize negotiation** (`server/mod.rs:259-290`): the server answers
  `InitializeResponse` with the negotiated `protocolVersion`,
  `agentInfo {name: "hermes-agent", version: <crate version>}`, the frozen
  capability table `agentCapabilities {loadSession: true,
  promptCapabilities {image: true}, sessionCapabilities {fork, list,
  resume}}`, and `authMethods: []` (acp-contract.md:36). `session/*` before
  `initialize` fails closed with -32600 (`handle_request` gate,
  `mod.rs:237-245`). A second `initialize` re-answers the same table,
  keeping the negotiated version and live sessions (task 121 test).
- **Prompt streaming via `session/update`** (`mod.rs:363-455`, `prompt_turn` at 393): a
  `session/prompt` turn fans out `session/update` notifications in wire
  order — agent message/thinking deltas, tool-call open + update with
  `pending → in_progress → completed|failed` status — then answers
  `PromptResponse {stopReason}`. Unknown session ⇒ `stopReason: "refusal"`
  (a result, not an error; acp-contract.md:43). Malformed params ⇒ -32602.
- **Fail-closed permission** (`server/permission.rs`): the server emits the
  agent→client `session/request_permission` request (`mod.rs:461-472`) and
  resolves it fail-closed (`permission.rs:70-96`): allow only when the
  client echoes an offered `allow_once|allow_session|allow_always` option
  id; deny/deny_always echo, cancelled/dismissed outcome, unknown option
  id, and no reply (EOF/error/disconnect) all deny. Timeout is its own
  verdict (`Decision::Timeout`, `PERMISSION_TIMEOUT_SECS = 60`,
  `mod.rs:74`) — closed, never an allow (RULES §7; acp-contract.md
  "Detail"). Every deny path ends the tool-call bubble `failed`
  (`permission.rs:100-114`).
- **-32601 on unknown and probe methods** (`mod.rs:252` dispatch
  fallthrough): `ping`, `health`, `healthcheck`, and every other
  undispatched method answer JSON-RPC -32601; the connection stays open
  (acp-contract.md:55-57).
- **16 MiB line cap** (`MAX_LINE`, `mod.rs:70`): lines over the cap are
  rejected before buffering with -32600 ("payload exceeds maximum line
  size").
- **Cancel semantics** (`mod.rs` module doc + task 77 tests): `session/cancel`
  is a notification; the transport flips its `TurnContext`, the turn handler
  checks it between yields, nothing streams after the flag, and the turn
  answers `stopReason: "cancelled"`. The state machine holds no cancel flag
  of its own — a threaded transport owns the wiring.
- **Envelope errors** (-32700 invalid JSON, -32600 malformed envelope,
  -32602 invalid params) exactly as catalogued in
  `verification/acp-error-catalog.md`; the only application error code is
  -32001 (`authenticate` always fails — the capability table advertises no
  auth methods, so every attempt fails closed).
- **Session ids are `sess-NNNNNNNN`** (`mod.rs` `next_session_id`) and the
  `models`/`modes` blocks in `session/new` responses are committed fixture
  values (`mod.rs` `fixture_models`/`fixture_modes`, marked
  `TODO(contract)` for the real model catalog). Clients must read
  `initialize`'s capability table, not assume catalog contents.

### Gateway clients — server core merged (#160): client-visible shapes

`crates/hermes-gateway/src/server/{mod,tcp}.rs` landed on main via PR #160
(commit `d222a01`, tasks 51–59 partial). Wave one said the Rust gateway had
"no server contract yet"; that is no longer true. Client-visible shapes:

- **Bearer auth REQUIRED via env token** (`server/tcp.rs`
  `handle_connection`): the first line of a TCP connection must be
  `Bearer <token>` (or the bare token) matching env `GATEWAY_TOKEN`;
  unset/empty token means every connection is rejected (fail-closed,
  `AuthConfig::from_env`/`authorize_bearer` at `server/mod.rs:227-263`; rejection frame at `tcp.rs:65`).
  Rejection frame: `{"jsonrpc":"2.0","error":{"code":-32001,
  "message":"unauthorized"},"id":null}`. Comparison is constant-time
  (RULES §8). After auth, the server emits a `gateway.ready` event frame
  carrying the replay epoch.
- **Frame cap 16 MiB** (`MAX_LINE`, `server/mod.rs:46`): oversized frames
  rejected before buffering (-32600, "frame exceeds maximum size; rejected
  before buffering").
- **`session.events.since` replay** (`server/mod.rs:763-803`): params
  `{session_id (required), last_seen?, ...}`; result carries
  `{events, latest_seq, truncated, count, epoch, open_requests}` replayed
  from a bounded per-session ring; `epoch` is per-process (upstream
  `_REPLAY_EPOCH` role) — an epoch change means the client resets its
  watermark and re-fetches.
- **4001 typed session-not-found** (`code::SESSION_NOT_FOUND`,
  `server/mod.rs:62`): unknown session id on `session.resume`,
  `session.history`, `prompt.submit`, `session.interrupt`,
  `approval.pending`, `approval.respond`, and `session.events.since`
  answers `{"code": 4001, "message": "session not found"}` — typed, never a
  hang or silent drop.
- Dispatched methods (`server/mod.rs:376-411`): `ping`,
  `gateway.capabilities` (`{"per_session_exclusive_submit": true}`),
  `client.capabilities`, `session.create`, `session.resume`, `session.list`,
  `session.history`, `prompt.submit`, `session.interrupt`,
  `approval.pending`, `approval.respond`, `clarify.lock`,
  `session.events.since`. Unknown method ⇒ -32601 with the contract's exact
  message (checked in §316). Params failing a method's requirements ⇒ 4000.
- Stream frames are `{"jsonrpc":"2.0","method":"event","params":{type,
  session_id, seq, payload}}` notifications; seq is per-session starting at
  1; reply frames carry `{turn_id, segment, offset}` stamps;
  `session.create` emits its `gateway.ready` frame.
- Disconnect (`tcp.rs` end of `handle_connection` + `ServerCore::drop_client`, `server/mod.rs:669`):
  pending approvals/clarify are denied (fail-closed) and
  `close_on_disconnect` sessions are torn down.

### Cron — JobRecord/next-fire now Rust-real; schema unchanged = no client-visible change

`crates/hermes-cron` merged via PR #138 (commit `1fdd6b0`, "feat(cron):
hermes-cron scheduling core — parse, next-fire, grace, ticker math"); the
hardening wave added `crates/hermes-cron/src/history.rs` (PR #152, commit
`bbc5142`: run-output keep 50, terminal ledger rows 1000, oldest-first
rotation). `JobRecord`
(`src/record.rs`) and `compute_next_run` (`src/next_fire.rs`) now implement
the frozen schema and zone math in Rust (job pin → profile zone → base
offset; interval = elapsed UTC; cron = job-zone wall clock with both-fold
probe; one-shot grace 120 s). The on-disk job schema is unchanged from
`verification/cron-contract.md` §61 (unknown keys survive serde round-trip
via `#[serde(flatten)]`, `record.rs`). **No client-visible change** — cron
is an internal scheduler surface with no external clients; compatibility
remains the on-disk schema + run-history format, which did not move.

## 312 — adapter-visible changes, with examples

All examples are copied verbatim from committed fixtures under
`verification/fixtures/` (synthetic values; per-file provenance inside each
fixture). These are the exact wire exchanges an adapter writer must handle.

### Example 1 — ACP `initialize` (`fixtures/acp/ide-client-session.json`, step "initialize")

Request:

```json
{
  "jsonrpc": "2.0",
  "id": 1,
  "method": "initialize",
  "params": {
    "protocolVersion": 1,
    "clientCapabilities": {},
    "clientInfo": {"name": "local-acp-probe", "version": "1"}
  }
}
```

Response:

```json
{
  "jsonrpc": "2.0",
  "id": 1,
  "result": {
    "protocolVersion": 1,
    "agentInfo": {"name": "hermes-agent", "version": "0.23.6"},
    "agentCapabilities": {
      "loadSession": true,
      "promptCapabilities": {"image": true},
      "sessionCapabilities": {"fork": {}, "list": {}, "resume": {}}
    },
    "authMethods": []
  }
}
```

Adapter note: the fixture's `agentInfo.version` is the upstream pin's
version (`0.23.6`); the Rust server echoes its own crate version. Field
shape is the contract.

### Example 2 — ACP `session/prompt` with update notifications (same fixture, step "session/prompt")

Request:

```json
{
  "jsonrpc": "2.0",
  "id": 3,
  "method": "session/prompt",
  "params": {
    "sessionId": "9f0c1e2a-7b34-4a41-9d55-0f2b6c8e1a77",
    "prompt": [
      {"type": "text", "text": "Describe this image."},
      {"type": "image", "data": "<BASE64>", "mimeType": "image/png"}
    ]
  }
}
```

Update notification (streams before the response):

```json
{
  "jsonrpc": "2.0",
  "method": "session/update",
  "params": {
    "sessionId": "9f0c1e2a-7b34-4a41-9d55-0f2b6c8e1a77",
    "update": {
      "sessionUpdate": "agent_message_chunk",
      "content": {"type": "text", "text": "Local fixture reply."}
    }
  }
}
```

Response:

```json
{
  "jsonrpc": "2.0",
  "id": 3,
  "result": {
    "stopReason": "end_turn",
    "usage": {"inputTokens": 10, "outputTokens": 5, "totalTokens": 15}
  }
}
```

Adapter rules now enforced by the merged Rust server: unknown session ⇒
`{"stopReason": "refusal"}` (never an error); tool-call updates stream in
yield order with the `pending → in_progress → completed|failed` states; a
cancelled turn answers `stopReason: "cancelled"`.

### Example 3 — ACP `session/request_permission` + deny default (`fixtures/acp/permission-denied.json`, step "permission-request")

Agent→client request:

```json
{
  "jsonrpc": "2.0",
  "id": 42,
  "method": "session/request_permission",
  "params": {
    "sessionId": "s1",
    "toolCall": {
      "sessionUpdate": "tool_call_update",
      "toolCallId": "perm-check-7",
      "title": "dangerous command: rm -rf /",
      "kind": "execute",
      "status": "pending",
      "content": [{"type": "content", "content": {"type": "text", "text": "dangerous command\n$ rm -rf /"}}],
      "rawInput": {"command": "rm -rf /", "description": "dangerous command"}
    },
    "options": [
      {"optionId": "allow_once", "kind": "allow_once", "name": "Allow once"},
      {"optionId": "allow_session", "kind": "allow_always", "name": "Allow for session"},
      {"optionId": "allow_always", "kind": "allow_always", "name": "Allow always"},
      {"optionId": "deny", "kind": "reject_once", "name": "Deny"},
      {"optionId": "deny_always", "kind": "reject_always", "name": "Deny always"}
    ]
  }
}
```

Client reply (deny):

```json
{
  "jsonrpc": "2.0",
  "id": 42,
  "result": {"outcome": {"outcome": "selected", "optionId": "deny", "kind": "reject_once"}}
}
```

Adapter rules, grounded in the committed fixture (`id: 42`, session `s1`,
tool call `perm-check-7`, command `rm -rf /` are the fixture's own values)
and the merged Rust server (`permission.rs:70-96`): only an echo of an
offered allow option id allows; a deny/`deny_always` choice, a
cancelled/dismissed outcome, an unknown option id, a missing reply
(EOF/error/disconnect), and the 60 s timeout (`Decision::Timeout`,
`PERMISSION_TIMEOUT_SECS = 60` in `server/mod.rs`) all close — timeout is a
distinct verdict from deny but never an allow. The tool-call bubble ends
`failed` on every deny path. Option ids and kinds are part of the
client-visible contract (wave one note, now enforced by `permission.rs`).

### Example 4 — Gateway `session.events.since` reconnect (`fixtures/gateway/` reconnect shape)

Request:

```json
{
  "jsonrpc": "2.0",
  "id": 49,
  "method": "session.events.since",
  "params": {
    "session_id": "sess_fixture0001",
    "last_seen": 4,
    "replay_epoch": "3f2a9c1e7b4d4e0f8a5b6c7d8e9f0a1b"
  }
}
```

Response:

```json
{
  "jsonrpc": "2.0",
  "id": 49,
  "result": {
    "events": [
      {"type": "tool.progress", "session_id": "sess_fixture0001", "seq": 5, "payload": {"tool_id": "call_fixture0001", "name": "terminal", "progress": 50.0, "total": null, "percent": 50.0, "message": "echo ok"}},
      {"type": "reasoning.available", "session_id": "sess_fixture0001", "seq": 6, "payload": {"text": "fixture reasoning preview"}}
    ],
    "latest_seq": 6,
    "truncated": false,
    "count": 2,
    "epoch": "3f2a9c1e7b4d4e0f8a5b6c7d8e9f0a1b",
    "open_requests": [
      {"id": "req_fixture0002", "method": "clarify", "params": {"session_id": "sess_fixture0001", "questions": [{"qid": "q1", "question": "fixture question one"}, {"qid": "q2", "question": "fixture question two"}]}}
    ]
  }
}
```

Adapter rules: an `epoch` different from the client's stored one means the
server restarted — reset the watermark and re-fetch full state (a stale
`last_seen` against a new epoch returns an empty page with
`truncated: false` forever; that trap is the committed fixture's
`reconnect_epoch_mismatch` step in `fixtures/gateway/error.json`, cited
by gateway-contract.md §45). `truncated: true` means the watermark fell below
the ring's eviction point — re-fetch, never guess the gap. `open_requests`
carries server→client requests still awaiting `request.answer`. Unknown
session id ⇒ `4001` typed error; malformed params ⇒ `4000`; the ring bound
is the server's `REPLAY_BUFFER_MAX` (1024 — see the §316 finding).

## 313 — deprecations and migration

**None exist.** Nothing on the ACP, gateway, or cron surfaces has been
deprecated — wave one's documented surfaces are all still served, and the
newly merged server code adds behavior without removing any. Standing rule
for this file: **a deprecation gets its migration path written here first**,
before the deprecation ships. No migration entries yet.

## 314 — compatibility table snapshot (2026-12-05)

Snapshot base: `origin/main` at `07c0288`. Surface SHAs: ACP server core
`3c38d63` (PR #145, tasks 72–77), gateway server core `d222a01` (PR #160,
tasks 51–59 partial), cron scheduling core `1fdd6b0`
(PR #138) + hardening `bbc5142` (PR #152).

| Surface | Wire-real now? | Contract frozen? | Adapter actions required |
|---|---|---|---|
| ACP (`crates/hermes-acp`) | YES — server core merged (`3c38d63`); transports drive `Server::handle_line` from `tests/server_core.rs` | YES — `verification/acp-contract.md` (task 71 surface) + `verification/acp-error-catalog.md` | Handle initialize negotiation; stream-ordered `session/update` before the prompt response; fail-closed permission option ids; -32601 on probes; `null` result on unknown `session/load`; `refusal`/`cancelled` stop reasons; 16 MiB line cap |
| Gateway (`crates/hermes-gateway/src/server/`) | YES — server core + TCP merged (`d222a01`); bearer handshake + frame loop live | YES — `verification/gateway-contract.md` (H4, frozen @ a6d60ed) | Send `Bearer <GATEWAY_TOKEN>` as the first line; tolerate `event` frames with per-session `seq`; implement `session.events.since` reconnect incl. epoch reset; handle typed 4001/4000/-32601 errors; expect approval/clarify server-requests and resolve or lose them fail-closed |
| Cron (`crates/hermes-cron`) | YES — scheduling core merged (`1fdd6b0`, PR #138) + history caps (`bbc5142`, PR #152) | YES — `verification/cron-contract.md` (H6) | None — no external clients; on-disk schema unchanged (round-trip safe, unknown keys preserved) |

## 315 — unverified claims, marked BLOCKED

- **Gateway live-attach behavior** — BLOCKED — the server core merged this
  wave (#160); no probe or real-client attach has been run against it (the
  H8 executable checks that need a live server, tasks 54/55/59 in the task
  matrix, remain open). Wire shapes above are code + fixture grounded, not
  live-captured.
- **Real ACP client session** — BLOCKED — task 80 (real-client evidence)
  needs a live ACP client process against the merged server
  (acp-contract.md "Verdicts": 78–80 blocked on the runtime + client).
- **ACP models/modes catalog contents** — BLOCKED — `fixture_models` /
  `fixture_modes` are committed placeholders (the merged server's own
  `TODO(contract)` comment); the real catalog comes with the model slice.
  Adapters must not hard-code `fixture-model`.
- **Gateway replay byte caps** — BLOCKED — upstream caps the replay ring in
  bytes (4 MiB/session, 64 MiB/process) and 512 frames; the merged server
  caps 1024 frames only (§316 finding 1). Byte-bound eviction behavior does
  not exist in the merged code, so no claim is made about it.
- **Gateway `close_on_disconnect` teardown against a real client** —
  BLOCKED — implemented in `ServerCore::drop_client` and unit-tested, but
  no live-connection probe has run (same live-attach blocker).
- **Cron live job fire** — BLOCKED — the live-run evidence task for the
  cron surface remains open (its own lane task; the merged crate computes
  schedules but no live scheduler process has been probed end to end).
- **Cron leap-day (Feb 29) next-fire values** — BLOCKED/TBD —
  `fixtures/cron/leap-day.json` holds `TBD` for every case; upstream pins
  no Feb-29 expectation and none was invented.
- **ACP `protocolVersion` wire value and `authMethods` contents** —
  BLOCKED/TBD — the fixture's own provenance marks the SDK-side value and
  auth-method list as TBD; the Rust server echoes the client's version and
  advertises `[]`, so no claim is made beyond that.

## 316 — notes vs frozen contracts (cross-check)

Cross-checked every claim in this file against
`verification/acp-contract.md`, `verification/gateway-contract.md`,
`verification/cron-contract.md`, and RULES §7. Matches:

- **ACP unknown `session/load` = `null` result** — contract
  (acp-contract.md:39 "unknown id -> None") vs merged server
  (`handle_session_load` answers a `null` result for unknown ids; task 73
  test + task 122 test assert exactly this). MATCH.
- **Permission timeout = deny (fail-closed)** — RULES §7 ("Approvals and
  clarify default to deny. EOF, empty input, timeout, interrupt, and
  dismissal deny") and acp-contract.md ("deny is the default outcome")
  vs `permission.rs`: timeout is `Decision::Timeout` — distinct from deny
  (mirroring the upstream "timed out without user response" wording) but
  `is_allow()` is false and the bubble ends `failed`. MATCH with the
  documented nuance (timeout ≠ deny verdict, same closed outcome), which is
  what both sources describe.
- **Gateway unknown method = -32601 exact text** — gateway-contract.md §45
  table + §59 ("unknown method: {method} — not available on this Hermes
  backend") vs merged `ServerCore::dispatch` fallthrough, which emits that
  exact string. MATCH.
- **ACP liveness probes answered -32601, connection kept** —
  acp-contract.md:55-57 vs merged dispatch fallthrough (`ping`/`health`/
  `healthcheck` land in the same -32601 arm; no close). MATCH.
- **16 MiB line cap both servers** — both `MAX_LINE` consts are 16 MiB and
  both reject before buffering. MATCH (adapter-visible: same cap on both
  surfaces).
- **Gateway `session.events.since` result shape** — contract §45
  (`events, latest_seq, truncated, count, epoch, open_requests`) vs merged
  `session_events_since` result keys. MATCH.
- **ACP unknown-session prompt = refusal result** — acp-contract.md:43 vs
  merged `handle_session_prompt`. MATCH.
- **Cron on-disk schema + next-fire math** — cron-contract.md §61/§62 vs
  `record.rs`/`next_fire.rs` (zone resolution order, interval-as-elapsed-UTC,
  one-shot grace 120 s). MATCH.
- **Cron history caps** — cron-contract.md §65 (run-output keep 50, ledger
  terminal rows 1000) vs merged `history.rs` consts. MATCH.

**Mismatches found (recorded as findings, not papered over):**

1. **Gateway replay ring bound: 1024 frames vs contract's 512 + byte caps.**
   gateway-contract.md §45 documents upstream's ring at 512 frames /
   4 MiB per session / 64 MiB process (`event_replay.py` consts); the merged
   server declares `REPLAY_BUFFER_MAX = 1024` frames with FIFO eviction and
   no byte caps (its own doc comment calls the upstream bound 512). This is
   a live deviation from the frozen contract's stated bound — an adapter
   sized for 512 retained frames must not assume `truncated` fires at the
   same watermark. FINDING; the contract text or the constant should be
   reconciled by the gateway lane (this file does not decide which side
   moves).
2. **Gateway `latest_seq` semantics off-by-context.** The contract's replay
   section describes `latest_seq` as the session's highest emitted seq; the
   merged server returns `session.next_seq` (the next seq to be assigned),
   which equals highest-assigned only before any wrap/eviction edge cases.
   Cosmetic today (seq starts at 1 and is monotonic), but adapters treating
   `latest_seq` as "last assigned" vs "next to assign" will diverge once
   eviction rewrites history. FINDING; flag for the gateway lane to pin the
   exact semantics in the contract.
3. **Gateway method name casing differs from the contract's dot-names.**
   The contract (and fixtures) use `session.events.since`, `prompt.submit`,
   `session.create`; the merged dispatcher matches those exact strings —
   MATCH — but its session ids are `sess_%08d` / admission ids
   `adm_%08d` where fixtures use `sess_fixtureNNNN` / `adm_fixtureNNNN`.
   Value formatting only (fixtures are synthetic); no adapter impact beyond
   not pattern-matching on the literal fixture ids. NOTE, not a violation.
4. **ACP `session/load` for a *known* id returns a `NewSessionResponse`
   shape.** acp-contract.md:39 documents `LoadSessionResponse | None`; the
   merged server reuses its `NewSessionResponse` (session_id + models +
   modes) for the known-id branch. Field sets overlap but the contract's
   named type differs. FINDING (minor); the ACP lane should either widen
   the contract line or the server should emit a distinct load payload.
   Blocked from deciding here (needs task 80's real-client evidence to know
   which clients depend on which fields).

## Follow-ups recorded 2026-12-06 (task 248)

| Finding | Follow-up | State |
|---|---|---|
| Replay ring 1024 vs contract 512 + byte caps | Gateway lane reconciles constant or contract; #186 open | OPEN |
| `latest_seq` means next-to-assign, not highest emitted | Pin exact semantics in the gateway contract | OPEN |
| Fixture ids `sess_fixtureNNNN` vs `sess_%08d` | Note only; adapters must not match fixture ids | CLOSED, no action |
| ACP known-id `session/load` returns `NewSessionResponse` | Widen contract line or emit distinct load payload after task 80 live client | OPEN, blocked on gap 2 |

These are recorded findings, not passes. No contract text was changed here.

## 317 — no-mock audit (notes tooling)

Real gate output, recorded 2026-12-05 in worktree
`/Users/test/hbb-compat` at `07c0288`:

```
$ cargo run -q -p xtask -- scan-no-mock
no-mock scan: clean
```

Exit 0. (Scanner scope: `crates/**/*.rs` per `verification/h14-rollup.md`
task 146. This lane added no Rust; the scan covers the whole workspace.)

## 318 — secret scan

Real gate output, recorded 2026-12-05, same worktree/commit:

```
$ cargo run -q -p xtask -- scan-secrets
secret scan: clean
```

Exit 0. No secrets touched or committed (RULES §3).

## 319 — second compatibility rollup

Per-surface state at 2026-12-05, `origin/main` @ `07c0288`:

| Surface | Wave-one state | Wave-two state | Gap |
|---|---|---|---|
| ACP | contract-only (no `crates/hermes-acp`) | server core merged (`3c38d63`); wire behavior exists and is tested; error catalog snapshot merged | real-client session (task 80) still open; model catalog placeholder |
| Gateway | contract frozen; Rust side "no server contract yet" | server core + TCP merged (`d222a01`): bearer auth, frame cap, session methods, replay ring, 4001/4000/-32601 typed errors | live-attach probe + byte-bounded replay (finding 1); `latest_seq` semantics (finding 2) |
| Cron | schema/next-fire contract frozen, no Rust | scheduling core merged (`1fdd6b0`) + history caps; schema unchanged | live job-fire evidence; leap-day TBD |
| Deprecations | none | none (rule: migration path lands here first) | — |

Open gaps that gate "every surface has a real-client or real-job test"
(inherited from h14-rollup.md): ACP task 80, gateway live-attach probes,
cron live-fire evidence. Until those run, the wave-two claims above are
code/fixture grounded, not live-captured — that distinction is the file's
headline caveat.

## 320 — changelog entry (PROPOSED — Buffy owns CHANGELOG.md)

`CHANGELOG.md` is Buffy-owned; not edited. Proposed entry for
`## [Unreleased]` → `### Added`:

```markdown
- Compatibility notes wave two (verification/compatibility-notes-wave2.md):
  per-surface client-visible changes now that the ACP server core (PR #145)
  and gateway server core (PR #160) are merged — initialize negotiation,
  `session/update` prompt streaming, fail-closed permissions, -32601
  probes, 16 MiB caps, cancel semantics; gateway bearer auth (env token),
  16 MiB frame cap, `session.events.since` replay, 4001 session-not-found;
  cron core merged with on-disk schema unchanged (no client-visible
  change). Includes adapter wire examples from committed fixtures,
  deprecation state (none; migration path lands here first), a dated
  compatibility table, BLOCKED claims, contract cross-check findings
  (gateway replay bound 1024 vs contract 512; ACP load payload type), and
  the second compatibility rollup.
```

## Provenance (this file)

- Sources read at `origin/main` @ `07c0288` (this worktree's HEAD):
  `verification/compatibility-notes.md`, `verification/acp-contract.md`,
  `verification/gateway-contract.md`, `verification/cron-contract.md`,
  `verification/h14-rollup.md` (merged via PR #167),
  `verification/acp-hardening.md`, `verification/acp-error-catalog.md`,
  `verification/h11-cron-hardening.md`, merged code
  `crates/hermes-acp/src/server/{mod,permission,turn}.rs`,
  `crates/hermes-cron/src/{record,next_fire,history,grace,ticker}.rs`,
  `crates/hermes-gateway/src/server/{mod,tcp}.rs` (identical to PR #160's
  branch tip `d222a01`, verified by diff), fixtures
  `verification/fixtures/{acp,gateway,cron}/*`.
- PR #160's branch was read via `git fetch origin agent/hermes/gw-server-core`
  + `git show FETCH_HEAD:crates/hermes-gateway/src/server/mod.rs` before it
  merged; the merged main copy is byte-identical, so all citations hold.
- JSON examples: copied from committed fixtures; where re-typed above, the
  committed fixture remains the source of truth (flagged inline).
- Gates: §317/§318 scans real and clean. No Rust changes → no cargo test.
- Branch `agent/hermes/compat-wave2` off `07c0288`; PR opened, not merged
  (RULES §10).
