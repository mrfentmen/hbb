# H38 ACP edge verification — version/close/cancel/deny/replay (tasks 381–390)

> **Executed confirmation (2026-12-06):**
> `verification/h33-h38-execution.md` supersedes every DEFERRED and
> test-gap verdict below with real run output for 381–382;
> `verification/h39-h43-execution.md` does the same for 383–390. Task 381
> remains a permissive-version finding; tasks 382–385 pass 72/72.

Date: 2026-12-06. Lane: Hermes. Branch: `agent/hermes/h38-acp-edges`,
worktree `/Users/test/hbb-h38`, cut from `origin/main` `383ed62`.
Method: static read only (no `cargo`, no probe run, no live client — §0.1).
Every test cited by committed name + file:line; nothing re-run here.

H17 (`verification/h17-acp-evidence.md`, open PR #187,
`agent/hermes/h17-acp-evidence`, tasks 171–180 replay map/coverage/failure
matrix) and H22 (`verification/h22-acp-probes.md` + 4 probe scripts, open PR
#202, `agent/hermes/h22-acp-probes`, tasks 221–230 init/session/prompt/
permission probes) are both OPEN and unmerged at this base. This file
covers the edge half (381–390); replay/probe execution stays with those
PRs. No duplication: replay mapping here cites only committed tests.

## 381 — initialize echoes unknown client versions (PERMISSIVE finding)

`handle_initialize` (`crates/hermes-acp/src/server/mod.rs:259-290`)
deserializes `InitializeParams` and echoes `parsed.protocol_version`
straight back (`mod.rs:265-267`); no range check, no known-version set,
no rejection path exists anywhere on the init path. `protocol_version`
is a bare `u32` with the value still TBD against `acp.PROTOCOL_VERSION`
(`types.rs:59-67`, `types.rs:112`). Re-initialize renegotiates in place
with the same echo and keeps sessions (`mod.rs:999-1021`).

Committed tests assert the echo, never a rejection:
`task72_initialize_negotiates_version_and_capabilities` (`mod.rs:610-632`,
asserts `protocolVersion == 1` and `protocol_version() == 1`);
`task121_reinitialize_renegotiates_in_place_and_keeps_sessions`
(`mod.rs:999-1021`).

FINDING: unknown/future client versions are accepted and echoed, not
typed-rejected. No `-32602` or version-mismatch code exists for this.
BLOCKED hardening owner: Hermes lane, next ACP hardening wave
(unassigned — integrator to name). Proposed rule: reject unknown
`protocolVersion` with a typed error; contract anchor
`verification/acp-contract.md:36` + fixture `protocolVersion: 1`
(`ide-client-session.json:12,21`).

## 382 — session close releases resources, no leak

Close is `sessions.remove` (`mod.rs:486-488`): idempotent, unknown ids
are no-ops, cancellation state is transport-owned so the map entry is
everything the state machine holds (`mod.rs:483-485`). Registry is one
`HashMap` per `Server` (`mod.rs:137-139`), one `Server` per client
connection, introspected by `session_count` (`mod.rs:156-159`).

Committed tests (static cites, not re-run):
`task77_close_frees_registry_and_load_answers_null` (`mod.rs:962-980`:
close → `session_count() == 0`, double-close + unknown id no-op, load
after close answers `null`); `task123_prompt_after_session_close_refuses`
(`mod.rs:1040-1050`: prompt after close → `stopReason: "refusal"`,
count stays 0); `client_disconnect_with_open_session_ends_cleanly`
(`tests/server_core.rs:436-498`: EOF ends the per-connection loop, whole
`Server` + registry drops with the connection, racing prompt still
answers). Load-miss → `null` result is the frozen contract behavior
(`mod.rs:337-357`, `acp-contract.md:39`, `acp-error-catalog.md:28`).
Verdict: PASS (static). No leak path found on the close path.

## 383 — cancel-mid-prompt stops streaming

Cancel is transport-owned by design (`mod.rs:22-29`, `turn.rs:12-15`): the
transport flips the `TurnContext` it passed to the handler; the
synchronous `handle_message` loop cannot interleave a cancel with its own
prompt. `prompt_turn` (`mod.rs:393-455`) polls `ctx.cancelled()` before
each yield (`mod.rs:402-404`) and reports `stop_reason: "cancelled"`
(`mod.rs:432-445`). Flag is `Rc<Cell<bool>>`, clone shares it
(`turn.rs:47-70`); handlers MUST poll between yields (`turn.rs:76-79`).

Committed tests: `task77_cancel_stops_turn_with_cancelled_reason`
(`mod.rs:893-935`: pre-cancelled → zero notifications + `cancelled`;
mid-stream flip via `CancelAwareTurn` → exactly 2 notifications +
`cancelled`); `handler_polling_between_yields_sees_the_cancel`
(`turn.rs:235-243`: second chunk never streams);
`task127_cancel_during_tool_call_stream_stops_cleanly`
(`mod.rs:1138-1187`: cancel mid-tool-stream → only `tool_call` +
`tool_call_update(in_progress)` stream, no half-open call lingers,
`cancelled`); integration
`cancel_during_turn_stops_stream_and_reports_cancelled`
(`tests/server_core.rs:375-403`: `SlowStream` flips after 2 chunks → 2
notifications + `stopReason: "cancelled"`). Verdict: PASS (static).

## 384 — permission-denied defaults: five fail-closed verdicts

Mapping is 1:1 with the upstream adapter (`permission.rs:1-8`,
`acp-contract.md:69-74`): `allow_once|allow_session|allow_always ->
once|session|always`, `deny|deny_always -> deny`; anything else denies
(`permission.rs:70-95`). Note on "five": the fixture carries ONE
destructive tool call (`rm -rf /`, `perm-check-7`, `permission-denied.json:13-20`);
the five are the fail-closed deny verdicts:

| # | Verdict path | Code cite | Fixture cite | Test cite |
|---|---|---|---|---|
| 1 | client echoes `deny`/`deny_always` → `Deny` | `permission.rs:91` | `permission-denied.json:31-40` (step 1, deny → bubble `failed`, command not executed) | `permission.rs:158-168`; `mod.rs:842-880`; `server_core.rs:177-206` |
| 2 | cancelled/dismissed outcome → `Deny` | `permission.rs:76-78` | step 2 case 1 (`:46-49`) | `permission.rs:186-189`; `server_core.rs:209-217` |
| 3 | no reply (EOF/disconnect/transport/JSON-RPC error) → `Deny` | `permission.rs:72`, `PermissionReply::from_option` (`:58-63`) | step 2 case 2 (`:51-54`) | `permission.rs:203-208`; `server_core.rs:218-223` |
| 4 | unknown option id → `Deny` | `permission.rs:84-86,93` | step 2 case 4 (`:62-64`) | `permission.rs:192-200`; `server_core.rs:229-237` |
| 5 | timeout → `Timeout` (distinct verdict, still closed, never an allow) | `permission.rs:73`, `Decision::is_allow` (`:29-32`) | step 2 case 3 (`:55-60`, `PERMISSION_TIMEOUT_SECS` 60s) | `permission.rs:211-215`; `mod.rs:1110-1135`; `server_core.rs:225-227` |

Bubble rule: allow → `completed`, every deny/timeout path → `failed`
(`permission.rs:98-114`, `terminal_status_completed_on_allow_failed_on_deny`
at `permission.rs:218-230`, `server_core.rs:202-206`). Catalog anchors:
`acp-error-catalog.md:31-33,40-41`. Verdict: PASS (static).

## 385 — evidence-session replays map to committed replay tests

| Fixture | Committed replay test | Covers |
|---|---|---|
| `ide-client-session.json` | `ide_client_session_fixture_replays_through_the_state_machine` (`tests/server_core.rs:62-149`) | initialize + session/new + prompt steps through the real state machine, notification + response equality with minted-id substitution |
| `ide-client-session.json` | `ide_client_session_fixture_round_trips` (`tests/fixtures.rs:48-117`) | all 7 wire messages round-trip typed with exact wire names/order |
| `permission-denied.json` | `permission_denied_fixture_round_trip_and_fail_closed_defaults` (`tests/server_core.rs:177-246`) | request envelope byte-equality + all five §384 verdict paths + allow contrast |
| `permission-denied.json` | `permission_denied_fixture_round_trips` (`tests/fixtures.rs:120-160+`) | request/params/reply typed round trip, 5-option order, `allow_session` kind rule |

Transport-level replays (real localhost TCP, ephemeral ports):
`tcp_attach_and_exchange_over_real_sockets` (`server_core.rs:253+`,
per-connection isolation + oversized-line cap);
`cancel_during_turn_stops_stream_and_reports_cancelled`
(`server_core.rs:375-403`); `client_disconnect_with_open_session_ends_cleanly`
(`server_core.rs:436-498`). All static cites; execution deferred (§0.1,
`cargo test -p hermes-acp`, see §389).

## 386 — edge table

| Task | Edge | Verdict | Evidence |
|---|---|---|---|
| 381 | initialize with unknown client version | PERMISSIVE (finding, hardening BLOCKED) | echo `mod.rs:265-267`; no reject path; tests `mod.rs:610,999` assert echo only |
| 382 | session close releases resources, no leak | PASS (static) | `mod.rs:486-488,156-159`; tests `mod.rs:962,1040`; `server_core.rs:436` |
| 383 | cancel-mid-prompt stops streaming | PASS (static) | `mod.rs:393-455`; `turn.rs:47-79`; tests `mod.rs:893,1138`; `turn.rs:235`; `server_core.rs:375` |
| 384 | permission-denied defaults (five verdicts) | PASS (static) | `permission.rs:70-95`; fixture steps 1–2; tests `permission.rs:158-215`, `mod.rs:842,1110`, `server_core.rs:177` |
| 385 | evidence-session replays from fixtures | PASS (static mapping) | `server_core.rs:62,177`; `fixtures.rs:48,120`; execution deferred |
| 387 | no-mock scan | DEFERRED (§0.1) | h14 cites below |
| 388 | secret scan | DEFERRED (§0.1) | h14 cites below |
| 389 | publish | DONE here (commands deferred) | §389 |
| 390 | limits + risks | RECORDED | §390 |

## 387/388 — scans DEFERRED with h14 cites

Not run (§0.1: no `cargo`/xtask in agent sessions). Precedent commands
and last clean outputs: `cargo run -q -p xtask -- scan-no-mock` →
"no-mock scan: clean"; `cargo run -q -p xtask -- scan-secrets` →
"secret scan: clean" (`verification/h14-rollup.md:112-128`, raw outputs
`:211-216`; deferred-check policy `:50-52`; same-SHA reuse pattern
`verification/h15-gateway-probes.md:45-53`). New surface in this branch
is one prose evidence file (no code, no fixtures, no secrets); CI runs
both scans on the PR. This file adds no mock production code (no code
at all) and no credential material (ids `s1`/42 are the fixtures' own).

## 389 — publish (deferred commands)

Deliverable is this file only (`verification/h38-acp-edges.md`; no code
touched). Deferred to CI/runner — exact commands, not run here:

- `cargo test -p hermes-acp` (unit + `tests/server_core.rs` + `tests/fixtures.rs`)
- `cargo run -q -p xtask -- scan-no-mock`
- `cargo run -q -p xtask -- scan-secrets`
- `cargo run -q -p xtask -- docs` (checkbox-count gate; this branch flips no boxes)

## 390 — limits + risks

1. `session/resume`, `session/fork`, `session/list` are ADVERTISED
   (`agentCapabilities.sessionCapabilities: {fork, list, resume}`,
   `mod.rs:278-283`, echoed in re-init test `mod.rs:1010-1012`) but
   UNIMPLEMENTED: the dispatch table (`mod.rs:246-253`) handles only
   initialize/authenticate/session/new/load/prompt; everything else —
   including resume/fork/list — falls through to `-32601`
   (`unknown_method_is_32601_including_liveness_probes`, `mod.rs:661-668`).
   A client trusting the advertised capabilities gets METHOD_NOT_FOUND.
2. Session settings methods (`session/set_model`, `session/set_mode`,
   `set_config_option`: constants `lib.rs:54-59`, surface table
   `acp-contract.md:45-47`) are likewise constants-only; no handler.
   `session/cancel` arrives as a notification and every notification is
   accepted-and-ignored (`mod.rs:231-235`); cancel only works via a
   threaded transport holding a `TurnContext` clone (see §383).
3. Real-client session: no test here attaches a real ACP client process;
   all replay tests use scripted `TurnStream` doubles + fixture text
   (`server_core.rs:153-171`, `SlowStream` `:407-429`). Live-client
   evidence is H17's scope (open PR #187) — BLOCKED on a runtime + live
   client, same blocker as `acp-contract.md:64-65`.
4. Threaded cancel is asserted only through in-process clones standing in
   for the transport (`mod.rs:916-928`, `server_core.rs:390-398`); a
   real reader-thread race (cancel arriving mid-`handle_line`) is
   unprobed — H22 territory (open PR #202).

## Provenance

- Sources read: `crates/hermes-acp/src/server/mod.rs` (handle paths,
  tests), `server/turn.rs`, `server/permission.rs`, `types.rs`
  (init/permission types), `lib.rs` (method constants), `tests/server_core.rs`,
  `tests/fixtures.rs`, `verification/acp-contract.md`,
  `verification/acp-error-catalog.md`,
  `verification/fixtures/acp/{ide-client-session,permission-denied}.json`
  + `PROVENANCE.md`, `verification/h14-rollup.md` (scan precedent),
  `verification/h15-gateway-probes.md` (format precedent). Open PRs #187
  (files: `verification/h17-acp-evidence.md`) and #202 (files:
  `verification/h22-acp-probes.md` + 4 `verification/probes/acp_probe_22*.py`)
  confirmed via `gh pr view`.
- No code, fixture, or contract file modified. No test re-run. No secrets
  encountered.
