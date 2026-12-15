# H17 ACP runtime evidence — replay map, coverage, failure matrix (tasks 171–180)

Date: 2026-12-06. Lane: Hermes. Branch: `agent/hermes/h17-acp-evidence`
(from `origin/main` @ `383ed62`). Worktree: `/Users/test/hbb-h17`.
Static evidence only — no process run, no test re-run (committed replay
tests are cited, not executed). One new file; no crate/code changes.

Method: read `verification/acp-contract.md`,
`verification/fixtures/acp/*.json` (+ `PROVENANCE.md`),
`crates/hermes-acp/tests/fixtures.rs`,
`crates/hermes-acp/tests/server_core.rs`,
`crates/hermes-acp/src/server/*.rs` + `src/lib.rs`,
`verification/acp-error-catalog.md`, `verification/acp-hardening.md`,
`verification/acp-hardening-transcript-audit.md`,
`verification/h8-acp-log-audit.md`,
`verification/h8-gateway-log-audit.md`,
`verification/probes/redaction-audit.py`, `verification/h14-rollup.md`.

## 171 — replay map: every fixture step → committed test

`ide-client-session.json` (3 steps) is replayed step-by-step through the
real state machine by
`ide_client_session_fixture_replays_through_the_state_machine`
(`crates/hermes-acp/tests/server_core.rs:62`), and each message family is
round-tripped through its typed form by
`ide_client_session_fixture_round_trips`
(`crates/hermes-acp/tests/fixtures.rs:48`). `permission-denied.json`
(2 steps) is replayed by `permission_denied_fixture_round_trip_and_fail_closed_defaults`
(`server_core.rs:177`) and round-tripped by
`permission_denied_fixture_round_trips` (`fixtures.rs:120`).

| Fixture file / step | Wire messages asserted | Committed test (file:line) |
|---|---|---|
| ide-client-session / `initialize` (req id 1, resp protocolVersion/agentInfo/capabilities/authMethods) | init request + response, byte-equal modulo minted `agentInfo.version` | `server_core.rs:62` (match arm `server_core.rs:75`); shape `fixtures.rs:48` (lines 52–68); unit `task72_initialize_negotiates_version_and_capabilities` (`server/mod.rs:610`) |
| ide-client-session / `session/new` (req cwd+mcpServers, resp sessionId/models/modes) | new request + response, byte-equal modulo minted `sessionId` | `server_core.rs:62` (arm `server_core.rs:86`); shape `fixtures.rs:48` (lines 71–84); unit `task73_session_new_registers_and_load_resolves` (`server/mod.rs:701`) |
| ide-client-session / `session/prompt` (text+image blocks → 1 `session/update` + `end_turn` + usage 10/5/15) | prompt request, `agent_message_chunk` notification, prompt response | `server_core.rs:62` (arm `server_core.rs:97`, asserts `actual.len() == 2` at `server_core.rs:127`); shape `fixtures.rs:48` (lines 88–114); units `task74_prompt_streams_update_then_end_turn` (`server/mod.rs:755`), `task75_tool_events_fan_out_with_status_transitions` (`server/mod.rs:782`) |
| permission-denied / `permission-request` (agent→client `session/request_permission` id 42, 5 options; client replies deny) | request envelope byte-equal, reply `deny` → `Decision::Deny`, terminal bubble `failed` | `server_core.rs:177` (envelope assert `server_core.rs:191`, deny `server_core.rs:199`, bubble `server_core.rs:203`); shape `fixtures.rs:120` (option order + `allow_session` kind `fixtures.rs:150`); unit `task76_permission_request_envelope_and_fail_closed_decisions` (`server/mod.rs:842`) |
| permission-denied / `fail-closed-defaults` (cancelled → deny, no-reply → deny, timeout → `Timeout`, unknown option → deny) | all four reply shapes decided without allowing | `server_core.rs:177` (lines 209–246); unit `task125_timeout_defaults_to_deny_terminal_failed` (`server/mod.rs:1110`); `permission.rs` unit `decide` cases (`server/permission.rs:205-214`) |

Transport-level replay (not fixture steps, same committed suite):
`tcp_attach_and_exchange_over_real_sockets` (`server_core.rs:253` —
initialize/new/prompt over real localhost TCP, second-client isolation,
oversized line → `-32600` at `server_core.rs:353-360`);
`cancel_during_turn_stops_stream_and_reports_cancelled`
(`server_core.rs:375`); `client_disconnect_with_open_session_ends_cleanly`
(`server_core.rs:436`).

## 172 — per-method coverage table (all 14 `METHODS`, `lib.rs:70`)

Dispatch handles exactly `initialize`, `authenticate`, `session/new`,
`session/load`, `session/prompt` (`server/mod.rs:246-252`); everything
else falls through to `-32601`.

| ACP method | Covered-by test or BLOCKED + why |
|---|---|
| `initialize` | COVERED — `server/mod.rs:610`, `server_core.rs:62` (step arm `:75`), `fixtures.rs:48` |
| `authenticate` | COVERED (fail-closed) — `task72_authenticate_fails_closed_with_no_advertised_methods` (`server/mod.rs:644`); pre-init gate `task72_session_methods_fail_closed_before_initialize` (`server/mod.rs:635`) |
| `session/new` | COVERED — `server/mod.rs:701`, `server_core.rs:62` (arm `:86`), `fixtures.rs:48` |
| `session/load` | COVERED — `server/mod.rs:701` (resolve), `:719` (unknown → null), `:1024` (missing id → `-32602`); `server_core.rs:253` (isolation null at `:348`) |
| `session/resume` | BLOCKED — no handler; advertised in capabilities (`server/mod.rs:279-281`, asserted `:1010`) but dispatch answers `-32601`. Owner: Hermes H7 runtime slice (task 80 lineage). |
| `session/fork` | BLOCKED — same as resume: advertised, unimplemented, `-32601`. Owner: Hermes H7 runtime slice. |
| `session/list` | BLOCKED — advertised, unimplemented, `-32601`. Owner: Hermes H7 runtime slice. |
| `session/prompt` | COVERED — `server/mod.rs:745` (unknown → refusal), `:755` (stream + end_turn), `:1040` (post-close refusal); `server_core.rs:62` (arm `:97`), `:253` (TCP), `:375` (cancel) |
| `session/cancel` | PARTIAL — notification path only: accepted+ignored on the sync surface (`server/mod.rs:22-29`, `handle_notification` `:231`); cancellation itself is transport-owned via `TurnContext` and covered by `server/mod.rs:893`, `:1138`, `server_core.rs:375`. No JSON-RPC-request-with-id cancel test — BLOCKED on threaded-transport evidence. Owner: Hermes H7. |
| `session/set_model` | BLOCKED — constant exists (`lib.rs:55`), no handler, `-32601`. Owner: Hermes H7 runtime slice. |
| `session/set_mode` | BLOCKED — same as set_model (`lib.rs:57`). Owner: Hermes H7 runtime slice. |
| `set_config_option` | BLOCKED — same (`lib.rs:59`). Owner: Hermes H7 runtime slice. |
| `session/update` (outgoing notif) | COVERED as emitted artifact — asserted in `server/mod.rs:755`, `:782`, `:1053`, `server_core.rs:62` (notification equality `:134`) |
| `session/request_permission` (outgoing req) | COVERED — `server/mod.rs:842`, `server_core.rs:177`, `fixtures.rs:120` |

## 173 — error-path table (codes + error-shaped outcomes)

Source: `verification/acp-error-catalog.md` snapshot (frozen PR #145
behavior); emitters re-verified against `server/mod.rs` + `lib.rs` below.

| Code | Emitted when | Test / fixture cite |
|---|---|---|
| `-32700` PARSE_ERROR | line is not valid JSON (`server/mod.rs:handle_line`, `lib.rs:199`) | `malformed_envelope_32600_and_invalid_json_32700` (`server/mod.rs:671`, assert `:682`) |
| `-32600` INVALID_REQUEST | non-object; malformed envelope (missing `jsonrpc`, wrong version, fractional id, response-like, neither method nor id); line > `MAX_LINE` (16 MiB, `server/mod.rs:70,168`); any `session/*` before `initialize` (`server/mod.rs:238`) | `server/mod.rs:671` (envelope asserts `:679`), `:686` (oversized, assert `:690`), `:635` (pre-init assert `:640`), `:986` (pre-init load); `server_core.rs:253` (oversized on the wire `:360`) |
| `-32601` METHOD_NOT_FOUND | any method outside the 5-arm dispatch, incl. liveness probes `ping`/`health`/`healthcheck` and unimplemented `session/resume|fork|list`, `session/set_model|set_mode`, `set_config_option` | `unknown_method_is_32601_including_liveness_probes` (`server/mod.rs:661`, assert `:666`) |
| `-32602` INVALID_PARAMS | params fail typed deserialization: `initialize`, `authenticate`, `session/new` (missing `cwd`), `session/load` (missing `sessionId`), `session/prompt` (missing/malformed) | `task73_malformed_session_params_are_32602` (`server/mod.rs:729`, assert `:740`); `task122_session_load_missing_session_id_is_32602` (`server/mod.rs:1024`, assert `:1032`) |
| `-32603` INTERNAL_ERROR | defined (`lib.rs:166`), no emitter on the server surface (runtime-slice reserve) | none — honestly untested by construction; error-catalog § `-32603` |
| `-32001` AUTH_FAILED | `authenticate` with no advertised-method match — today: always (fail-closed, empty capability table) | `task72_authenticate_fails_closed_with_no_advertised_methods` (`server/mod.rs:644`, assert `:657`) |
| `session/load` → `null` | unknown (or empty / other-client) session id — frozen contract (acp-contract.md:39) | `task73_load_unknown_session_answers_null_result` (`server/mod.rs:719`); `server_core.rs:253` (`:348`) |
| `session/prompt` → `refusal` | unknown/closed session id | `task74_prompt_unknown_session_refuses` (`server/mod.rs:745`); `task123_prompt_after_session_close_refuses` (`server/mod.rs:1040`) |
| `session/prompt` → `cancelled` | turn cancelled via transport-owned `TurnContext` (poll at `server/mod.rs:402,432`) | `task77_cancel_stops_turn_with_cancelled_reason` (`server/mod.rs:893`); `task127_cancel_during_tool_call_stream_stops_cleanly` (`server/mod.rs:1138`); `server_core.rs:375` |
| Permission `Deny` | deny/deny_always echo, cancelled/dismissed outcome, unknown option id, no reply (EOF/error) — `server/permission.rs:70-73` | `server/mod.rs:842`; `server_core.rs:177` (`:209-237`); `permission.rs:205-214` |
| Permission `Timeout` | no answer within `PERMISSION_TIMEOUT_SECS` (60 s); closed, never an allow (`permission.rs:72-73,101`) | `task125_timeout_defaults_to_deny_terminal_failed` (`server/mod.rs:1110`); `server_core.rs:177` (`:225-227`) |
| Tool-call bubble `failed` | every deny/timeout path (`terminal_tool_update`, `permission.rs:101`) | `server_core.rs:177` (`:203-206`); `server/mod.rs:1110` |

## 174 — redaction compare: ACP vs gateway

| Surface | Static verdict | Source |
|---|---|---|
| Gateway logging (`crates/hermes-gateway`, 14 files) | CLEAN — 4 `log::` calls (approval-request path, `keyboards.rs:719,731,749,758`, platform ids only); crypto errors carry positions/lengths, never secret bytes; no `println!/eprintln!/dbg!/tracing` | `verification/h8-gateway-log-audit.md:13-33`, verdict `:37` |
| Upstream ACP adapter (`acp_adapter/**` @ pin) | CLEAN for credentials; ONE accepted prompt-snippet site: `server.py:903` logs 100-char prompt prefix at INFO, bounded by `RedactingFormatter` (`entry.py:131-145`); porting recommendation: log length + block count instead | `verification/h8-acp-log-audit.md:16,24-35`, verdict `:51` |
| Rust ACP crate (post-#145) | CLEAN — zero log macros in `src/**`; no credential type exists (only `Usage` token *counts*); registry is `HashMap` dropped with the connection; prompt text rides `session/update` payloads in memory only (caveat 1: protocol purpose, ends at the connection) | `verification/acp-hardening-transcript-audit.md:17-32`, verdict `:46` |
| Redaction-wave2 matrix (existing) | `h9-audit.md` mimic: every scanner hit benign (OAuth endpoint URL prose, `decrypt_secret` signature, invented test secrets, `<REDACTED>` placeholder shapes in `fixtures/provider.json:35`, redacted prompt blobs); `h9-gates-rerun.md`: `redact` gate prompt 2 / provider 0 / tool 3 — matches h0-h1 | `verification/h9-audit.md:40-56`, `verification/h9-gates-rerun.md:91-97` |
| ACP fixtures vs `redaction-audit.py` classes | Static classification against the scanner's hard classes (`api_key, bearer, jwt, cookie, query_cred, password, private_key`, `redaction-audit.py:46`): both ACP JSONs carry only synthetic values (`rm -rf /`, `fixture-model`, `<BASE64>`, UUID/session ids) — no hard-class hit by construction. Expected soft hits: `home_path` (`/home/dev/project`, `ide-client-session.json:38`) and prose words (`description`, `command`) — synthetic, same class PROVENANCE.md already records as "nothing to redact" | `verification/probes/redaction-audit.py:23-46`, `verification/fixtures/acp/PROVENANCE.md:82-86` |

Scanner run of `redaction-audit.py` over fixtures: DEFERRED to CI (same-tree
precedent: wave2 matrix above); static classification recorded here instead.

## 175 — freshness: dates + pin per ACP fixture file

| File | Last commit (date) | SHA-256 | Pin |
|---|---|---|---|
| `verification/fixtures/acp/ide-client-session.json` | `8af6f8f` 2026-12-05 "Add ACP IDE-client and permission-denied golden fixtures (tasks 78-79)" | `c62ffbb75c7aa131f389be7af9b703c5fe6266c56e785dbb835558b95aa274ca` | upstream `a6d60eda2aa6d0bf59189a79647ca8e35600a141` (Hermes Agent v0.23.6, 2026-12-01), base `09c3003d752259d860d6c975c53c11e7b8f71021` per `upstream/PINNED`, `pin_date = 2026-12-05` |
| `verification/fixtures/acp/permission-denied.json` | `8af6f8f` 2026-12-05 (same commit) | `70970bf79f1170b6cc6134ef21a5f89f691776b13efd6a57e3126b8ee6e98f54` | same pin (prefixes match `h14-rollup.md:96`: `c62ffbb75c7aa131`, `70970bf79f1170b6`) |
| `verification/fixtures/acp/PROVENANCE.md` | `8af6f8f` 2026-12-05 (same commit) | n/a (prose) | SDK contract `agent-client-protocol==0.9.0` (`pyproject.toml:468` in pin; not vendored — response-field TBDs recorded in PROVENANCE.md:75-80) |

## 176 — untested / BLOCKED list (honest)

1. Real-client session evidence (task 80): no live ACP client process run
   against `hermes-acp`; the `FixtureTurn`/`SlowStream` doubles stand in.
   Owner: Hermes H7; unblock = live ACP client + provider turn handler
   (turn-handler seam gap, `h14-rollup.md:74` / PR #164).
2. `session/resume` + `session/fork` edges: no handler, no tests beyond the
   `-32601` fallthrough. Owner: Hermes H7 runtime slice.
3. `session/list`, `session/set_model`, `session/set_mode`,
   `set_config_option`: same — constants only. Owner: Hermes H7 runtime slice.
4. Wire-level permission timeout (60 s `PERMISSION_TIMEOUT_SECS` over a real
   pending request): only the in-process `decide(Timeout)` unit is covered.
   Owner: Hermes H7.
5. `session/cancel` as a JSON-RPC request with `id` (vs notification):
   answered by the generic dispatch path — no dedicated test.
   Owner: Hermes H7.
6. SDK wire-casing TBDs (`protocolVersion` numeric value, `models` entry
   shapes) — recorded in `PROVENANCE.md:75-80`, need
   `agent-client-protocol==0.9.0` source read. Owner: Hermes H7.
7. Dynamic log-leak confirmation for the Rust crate (planted-credential
   stderr run): deferred, no logging surface exists yet to emit.
   Owner: Hermes H8 (H5-server precedent).

## 177/178 — deferred xtask scans (NOT run)

Per task instructions these two gates are recorded DEFERRED; the
branch-point clean results are cited from `h14-rollup.md` (same-tree
precedent, commit `f5c2503`, macOS arm64):

```bash
cargo run -q -p xtask -- scan-no-mock   # DEFERRED — clean at branch point (h14-rollup.md:111-115, EXIT_NO_MOCK=0)
cargo run -q -p xtask -- scan-secrets   # DEFERRED — clean at branch point (h14-rollup.md:126-130, EXIT_SECRETS=0)
```

Same commands also clean on a clean clone per `h9-gates-rerun.md:83-87`
(exit 0 both). No Rust changes in this evidence file, so no new scan
surface is introduced.

## 179 — failure-mode matrix (behavior cited from server source)

| Mode | Behavior | Source cite |
|---|---|---|
| timeout-deny | `PermissionReply::Timeout → Decision::Timeout`; `is_allow()` false; terminal tool bubble `failed` (same rule as deny) — fail-closed, distinct verdict | `server/permission.rs:25,30-32,72-73,101`; test `server/mod.rs:1110` |
| cancel-mid-stream | handler polls `ctx.cancelled()` between yields; already-yielded events stream, turn ends, response `stop_reason: "cancelled"`, nothing after the poll | `server/mod.rs:387-389,402,432-441`; tests `server/mod.rs:893,1138`, `server_core.rs:375` (2 chunks then stop, `:400`) |
| disconnect-open-session | per-connection reader loop exits on EOF; whole `Server` + registry drops with the connection; racing prompt still answers before EOF; no panic, clean thread join | `server_core.rs:436` (`:460-462` loop/EOF/drop, `:494-497` clean exit); registry lifetime `acp-hardening-transcript-audit.md:21` |
| malformed | invalid JSON → `-32700` id 0; non-object / bad envelope / response-like / missing method+id → `-32600`; pre-init `session/*` → `-32600` "not initialized" | `server/mod.rs:handle_line` (`:166-188`), `handle_message` (`:190-228`), `handle_request` gate (`:238-245`); tests `server/mod.rs:671,635` |
| oversized | line > `MAX_LINE` (16 MiB) rejected before buffering/parse → `-32600` id 0 "payload exceeds maximum line size" | `server/mod.rs:70,166-176`; tests `server/mod.rs:686` (assert `:690`), `server_core.rs:253` (wire assert `:360`) |
| unknown-method | dispatch fallthrough → `-32601` with method echo; covers `ping`/`health`/`healthcheck` (no silent path on the Rust surface — adapter silences only tracebacks, `acp-contract.md:55-57`) | `server/mod.rs:246-256` fallthrough (`method_not_found`); test `server/mod.rs:661` (assert `:666`) |

## 180 — rollup verdict table + gaps

| Task | Verdict |
|---|---|
| 171 replay analysis | PASS — 5 fixture steps + fail-closed cases mapped to committed tests (table above), real `file:line` cites via grep |
| 172 per-method coverage | PARTIAL — 7/14 covered, 1 partial (`session/cancel`), 6 BLOCKED (resume/fork/list/set_model/set_mode/set_config_option unimplemented) |
| 173 error-path table | PASS — all 5 JSON-RPC codes + `-32001` + 5 error-shaped outcomes mapped; `-32603` honestly has no emitter |
| 174 redaction compare | PASS — gateway CLEAN / upstream ACP one accepted snippet / Rust ACP CLEAN / wave2 matrix cited / ACP fixtures statically classified (no hard-class material) |
| 175 freshness | PASS — both fixtures `8af6f8f` 2026-12-05, full SHA-256 + pin recorded, h14 prefixes match |
| 176 BLOCKED list | PUBLISHED — 7 items, each with named owner |
| 177/178 scans | DEFERRED — branch-point clean results cited (h14-rollup.md:107-135), not re-run |
| 179 failure matrix | PASS — 6 modes, each with server-source cite |
| 180 rollup | PUBLISHED (this file) |

Gaps carried forward: task 80 real-session evidence (needs live ACP client
+ turn-handler binding, H7); resume/fork/list/settings methods
unimplemented (server advertises the capabilities — `server/mod.rs:628`
— without handlers); SDK-source TBDs (protocolVersion value, models
shapes); dynamic log-leak run for the Rust crate. Nothing above invents a
value: every ungroundable item is marked BLOCKED with an owner.
