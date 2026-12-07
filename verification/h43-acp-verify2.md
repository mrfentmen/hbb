# H43 ACP verification two — isolation/ordering/redaction/replay (tasks 431–440)

> **Executed confirmation (2026-12-06, task 433):** 431–435 pass.
> `cargo test -p hermes-acp` is 73/73 across the lib, fixture, probe, and
> server-core binaries after task 433 added command-argument and
> secret-shaped redaction to `session/request_permission`. Tasks 437/438
> ran clean: `scan-no-mock`, `scan-secrets`, and fixture parse 26/26.

Date: 2026-12-06. Lane: Hermes. Branch: `agent/hermes/h43-acp-verify2`
(from `origin/main` @ `383ed62`). Worktree: `/Users/test/hbb-h43`.
Static evidence only — no process run, no test re-run (committed tests are
cited with `file:line`, not executed; precedent `h17-acp-evidence.md` PR
#187, `h22-acp-probes.md` PR #202, both open). One new file; no crate code
touched.

Sources read: `crates/hermes-acp/src/server/mod.rs`, `permission.rs`,
`turn.rs`, `src/lib.rs`, `crates/hermes-acp/tests/server_core.rs`,
`fixtures.rs`, `verification/fixtures/acp/*.json` (+ `PROVENANCE.md`),
`verification/acp-contract.md`, `verification/acp-error-catalog.md`,
`verification/h14-rollup.md`, `verification/known-gaps.md`,
`verification/acp-fixture-tests.md`, plus PR #187 (`h17-acp-evidence.md`)
and PR #202 (`h22-acp-probes.md`) for already-mapped tables (re-cited, not
re-verified beyond the line numbers below, which were re-grepped on this
tree).

## 431 — session isolation per id: PASS

Registry keying: `Server.sessions: HashMap<String, Session>`
(`server/mod.rs:139`); `session/new` mints via `next_session_id` and
`insert`s under the minted id (`server/mod.rs:317-324`); `session/load`
resolves by exact `sessions.get` (`server/mod.rs:342`), unknown id answers
`Value::Null` (`server/mod.rs:352-356`); `close_session` removes the entry,
idempotent (`server/mod.rs:486-488`).

Per-client isolation is structural: each TCP connection gets a fresh
`Server::new()` (`server_core.rs:269`), so session ids never cross
`Server` boundaries (`server/mod.rs:108-110`).

Two-client TCP test:
`tcp_attach_and_exchange_over_real_sockets` (`server_core.rs:253`) —
client A initializes/news/prompts over real localhost sockets; client B
attaching to the same listener loads A's session id and gets `null`
(`server_core.rs:341-352`, assert `:348-351` with the comment "registry is
isolated per connection"). Oversized line on the same wire → `-32600`
(`server_core.rs:353-360`).

## 432 — tool-call results stream in order: PASS

Fan-out preserves yield order: `Server::prompt_turn`
(`server/mod.rs:393-455`) pushes one `session/update` notification per
yielded `TurnEvent` in arrival order (`server/mod.rs:400-429`), then the
prompt response; the only filter is the cancel poll (`server/mod.rs:402`),
covered by task 77/127 tests.

Ordering test: `task124_tool_call_notifications_stream_in_wire_order`
(`server/mod.rs:1053`) — two interleaved tool calls assert wire order
`tool_call:t1, tool_call:t2, tool_call_update:t1, tool_call_update:t2`
(assert `server/mod.rs:1097-1106`), response `end_turn` (`:1106`).
Companion: `task75_tool_events_fan_out_with_status_transitions`
(`server/mod.rs:782`) — pending → in_progress → completed
(`:813-816`).

## 433 — permission prompts include the REDACTED command: PASS (implemented)

Task 433 required new behavior, not a verification-only pass, so the
surface was changed:

- `permission::redact_permission_params` (`server/permission.rs:104`)
  serializes the request, rewrites every occurrence of `rawInput.command`
  to `program (N args)` (`redact_command`, `:123`), redacts secret-shaped
  values (`redact_secrets`, `:160`), and `Server::permission_request`
  (`server/mod.rs:470`) sends that redacted value.
- Tests: `permission_prompt_redacts_command_args_and_secrets`
  (`server/permission.rs:307`) proves a `curl` command carrying a bearer
  token and `token=` value never reaches the wire; the fixture replay
  (`tests/server_core.rs:177`) asserts `rm -rf /` becomes `rm (2 args)`
  and that the full command is absent.
- The upstream fixture remains unchanged (`permission-denied.json:19-20`);
  the replay test computes the expected redaction through the real
  function (`server_core.rs:191`).

Remaining limitation: argument counting is whitespace-based, so quoted
arguments inflate the count, and the secret patterns are the same
common-shape set used by terminal approval metadata — not arbitrary
high-entropy detection.

## 434 — fixtures replay from committed files: PASS

`verification/fixtures/acp/` holds exactly 2 JSON fixtures
(`h14-rollup.md:96`: `c62ffbb75c7aa131`, `70970bf79f1170b6`):

| Fixture | Steps | Committed replay test | Shape test |
|---|---|---|---|
| `ide-client-session.json` (initialize → session/new → session/prompt + 1 notification + usage 10/5/15) | 3 | `ide_client_session_fixture_replays_through_the_state_machine` (`server_core.rs:62`; arms `:75`, `:86`, `:97`; update+response count assert `:127`) | `ide_client_session_fixture_round_trips` (`fixtures.rs:48`, `:116` asserts 7 messages) |
| `permission-denied.json` (request envelope id 42 + `client_reply` deny + `fail-closed-defaults` 4 cases) | 2 | `permission_denied_fixture_round_trip_and_fail_closed_defaults` (`server_core.rs:177`; envelope `:191`, deny `:199`, bubble `:203`, timeout `:225-227`, unknown option `:229-237`) | `permission_denied_fixture_round_trips` (`fixtures.rs:120`, `:178` asserts 2 messages) |

Unit pins behind the same steps: `task72_initialize_negotiates_version_and_capabilities`
(`server/mod.rs:610`), `task73_session_new_registers_and_load_resolves`
(`:701`), `task74_prompt_streams_update_then_end_turn` (`:755`),
`task76_permission_request_envelope_and_fail_closed_decisions` (`:842`).

## 435 — unknown methods typed: PASS (with a correction)

Correction: there is **no** `unknown_method.json` in
`verification/fixtures/acp/` (that file belongs to the gateway surface,
`fixtures/gateway/unknown_method.json`, `h14-rollup.md:98` — different
contract, not cited here). ACP unknown-method behavior is typed `-32601`
without a fixture: `unknown_method_is_32601_including_liveness_probes`
(`server/mod.rs:661`, assert `:666`) covers `ping`/`health`/`healthcheck`/
`no/such`; dispatch fallthrough is `server/mod.rs:246-254`
(`method_not_found`); catalog row `acp-error-catalog.md:14`; module doc
`server/mod.rs:13-14`; unimplemented `session/resume|fork|list`,
`session/set_model|set_mode`, `set_config_option` (constants
`lib.rs:45-59`) likewise fall through to `-32601` (h17 §172 table).

## 436 — ACP-2 verification table

| Task | Verdict |
|---|---|
| 431 session isolation per id | PASS — keying `server/mod.rs:139,317-324,342`; two-client TCP `server_core.rs:253` (`:348`) |
| 432 tool-call results in order | PASS — fan-out `server/mod.rs:393-431`; order asserts `server/mod.rs:1053` (`:1097-1106`), `:782` |
| 433 permission prompt redacted command | PASS — `redact_permission_params` (`permission.rs:104`) + `permission_request` (`server/mod.rs:470`); tests `permission.rs:307`, `server_core.rs:177` |
| 434 fixtures replay from committed files | PASS — `server_core.rs:62`, `:177`; `fixtures.rs:48`, `:120` |
| 435 unknown methods typed | PASS — `-32601` test `server/mod.rs:661`; no ACP `unknown_method.json` exists (gateway file, not cited) |
| 436 snapshot table | PUBLISHED (this section) |
| 437/438 scans | PASS — `scan-no-mock` and `scan-secrets` both exit 0; fixture parse 26/26 |
| 439 publish commands | PUBLISHED (below; commands run on this tree) |
| 440 limits | PUBLISHED (below) |

## 437/438 — scans PASS

Executed on this tree (2026-12-06):

```bash
cargo run -q -p xtask -- scan-no-mock             # no-mock scan: clean, exit 0
cargo run -q -p xtask -- scan-secrets             # secret scan: clean, exit 0
python3 verification/parse_all_fixtures.py        # 26 JSON files, all parse OK, exit 0
```

No fixture bytes were added or changed. The new test's planted
`sk-live-SECRETVALUE…` / `token=…` values are synthetic and the secret
scanner remains clean; no credential material was introduced.

## 439 — publish with executed commands

Evidence file: `verification/h43-acp-verify2.md` plus the task-433
implementation in `crates/hermes-acp`.

```bash
cargo fmt --all
cargo test -p hermes-acp                          # 73/73, exit 0
cargo run -q -p xtask -- scan-no-mock              # clean, exit 0
cargo run -q -p xtask -- scan-secrets             # clean, exit 0
python3 verification/parse_all_fixtures.py        # 26/26, exit 0
```

## 440 — limits and residual risks

1. `session/resume`, `session/fork`, `session/list`, `session/set_model`,
   `session/set_mode`, `set_config_option`: constants exist
   (`lib.rs:45-59`, `METHODS :75-77`) but dispatch handles only
   initialize/authenticate/session-new/session-load/session-prompt
   (`server/mod.rs:246-252`) — all answer `-32601`, while capabilities
   still advertise fork/list/resume (`server/mod.rs:279-281`, asserted
   `:1010`). Owner: Hermes H7 runtime slice (h17 §172/§176.2-3, h22 §226).
2. `session/cancel` is PARTIAL: notification accepted+ignored on the sync
   surface (`server/mod.rs:231-235`); cancellation itself is
   transport-owned `TurnContext` (covered `server/mod.rs:893`, `:1138`,
   `server_core.rs:375`). No JSON-RPC-request-with-id cancel test.
3. Real-client session evidence (lane task 80 lineage) still open: no live
   ACP client process against `hermes-acp`; `FixtureTurn`/`SlowStream`
   doubles stand in (`h14-rollup.md:66`, h17 §176.1).
4. Init-version is permissive, not rejecting: `handle_initialize` echoes
   `parsed.protocol_version` with no version gate (`server/mod.rs:259-289`);
   lane H38 task 381 ("initialize rejects an unknown client version
   typed") does not hold on this surface. Owner: Hermes H38/H7 to either
   gate or amend the task.
5. 433 redaction is best-effort: command token counting is whitespace-based
   (quoted arguments inflate the count), and secret masking covers common
   shaped values, not arbitrary high-entropy text. The command name and
   argument count are retained for approval; argument bytes are not.
6. Wire-level permission timeout (60 s `PERMISSION_TIMEOUT_SECS`,
   `server/mod.rs:74`) is only covered in-process (`decide(Timeout)`,
   `server/mod.rs:1110`); no 60 s pending-request run exists (h17 §176.4).
7. SDK wire-casing TBDs (`protocolVersion` numeric value, `models` shapes)
   stand (`PROVENANCE.md:75-80` inside `fixtures/acp/`); dynamic log-leak
   run for the Rust crate deferred (no logging surface to emit, h17 §176.7).
