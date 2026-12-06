# H27 second ACP probe wave — tasks 271-280 (Hermes lane)

Date: 2026-12-06. Lane: Hermes. Branch:
`agent/buffy/h26-h27-wave`, cut from `origin/main` `3f22082` (PR #237 base).
Machine: Darwin arm64 (macOS 27.0.1), rustc 1.99.1. Upstream pin:
`a6d60eda2aa6d0bf59189a79647ca8e35600a141` (Hermes Agent v0.23.6), per
`acp-contract.md` and `fixtures/acp/PROVENANCE.md`.

## Scope

Real ACP state machine (`crates/hermes-acp/src/server/mod.rs`) driven by
committed JSON lines and committed fixtures. No process, stdio client, or
model call. Tests are in `crates/hermes-acp/tests/h27_probe_edges.rs`.

## Task 271 — cancel and session-close

`cancel_and_close_paths_are_fixture_bounded` uses
`fixtures/acp/h27_cancel_close.json`:

- `session/cancel` notification produces no response (transport-owned flag).
- A mid-stream cancel after two of six chunks yields exactly two
  `session/update` notifications and `stopReason: "cancelled"`.
- `session/close` drops the registry entry, is idempotent, `session/load`
  afterwards returns `null`, and `session/prompt` returns
  `stopReason: "refusal"` rather than an error.

Verdict: PASS on the state-machine surface. PARTIAL overall: the cancel
notification itself is accepted-and-ignored by the synchronous
`handle_message` loop; a threaded transport must still wire it to the
`TurnContext` (existing task-77/127 tests cover that seam).

## Task 272 — tool-call notification shapes

`tool_call_notifications_have_fixture_shapes` uses
`fixtures/acp/h27_tool_notifications.json` and asserts one
`session/update` per event, in order:

| Event | `sessionUpdate` | Status | Fields asserted |
|---|---|---|---|
| open | `tool_call` | `pending` | `toolCallId=t1`, `title=read file`, `kind=read` |
| update | `tool_call_update` | `in_progress` | `toolCallId=t1` |
| close | `tool_call_update` | `completed` | `toolCallId=t1` |

Verdict: PASS. `agent_thought_chunk` and the tool-call open literal remain
contract-derived, not wire-observed; no new claim is made for them.

## Task 273 — permission-denial defaults matrix

`permission_denial_matrix_is_fixture_bounded` uses
`fixtures/acp/h27_permission_matrix.json` with the option list from
`permission-denied.json`:

| Case | Decision | Tool-call bubble |
|---|---|---|
| `deny`, `deny_always` | deny | failed |
| cancelled outcome | deny | failed |
| no reply / EOF | deny | failed |
| timeout | timeout (still closed) | failed |
| unknown option id | deny | failed |
| `allow_once`, `allow_session`, `allow_always` | allow once/session/always | completed |

All nine cases pass. Timeout is a distinct verdict but never an allow.

## Task 274 — ACP probe latency

Machine: Darwin arm64, macOS 27.0.1; date 2026-12-06. Debug build, single test
thread, 1,000 state-machine iterations per op. One sample; no threshold.

| Operation | Sample |
|---|---:|
| `initialize` | 27,617 ns/op |
| `session/new` | 72,843 ns/op |
| `session/prompt` (echo handler) | 18,752 ns/op |

Command:

```bash
cargo test -p hermes-acp --test h27_probe_edges acp_core_latency_is_recorded -- --nocapture --test-threads=1
```

This is in-process state-machine cost, not stdio or model latency.

## Task 275 — extended ACP coverage table

| Method/path | H27 probe | Existing evidence | Verdict |
|---|---|---|---|
| `initialize` | latency only | `fixtures.rs`, `server_core.rs`, task-72 tests | PASS (existing) |
| `authenticate` | — | fail-closed task-72 test | PASS (existing) |
| `session/new` | latency + cancel/close setup | `server_core.rs` | PASS |
| `session/load` | load-after-close null | `server_core.rs` | PASS |
| `session/prompt` | cancel + close refusal + latency | `server_core.rs` | PASS |
| `session/update` out | tool-call shapes (272) | `server_core.rs` | PASS |
| `session/request_permission` out | 9-case matrix (273) | `permission.rs`, `server_core.rs` | PASS |
| `session/cancel` | notification + mid-stream stop (271) | task-77/127 tests | PASS (state machine) |
| `session/close` | close/idempotent/load-null (271) | task-77 test | PASS |
| `session/resume` | — | no handler | BLOCKED |
| `session/fork` | — | no handler | BLOCKED |
| `session/list` | — | no handler | BLOCKED |
| `session/set_model` | — | no handler | BLOCKED |
| `session/set_mode` | — | no handler | BLOCKED |
| `set_config_option` | — | no handler | BLOCKED |
| liveness probes | — | `-32601` test | PASS (existing) |

## Task 276 — still-unprobed ACP paths blocked

1. `session/resume`, `session/fork`, `session/list` — constants exist but
   dispatch falls through to `-32601`.
2. `session/set_model`, `session/set_mode`, `set_config_option` — same.
3. Real ACP client process over stdio against the server — no live client.
4. Wire-level 60 s permission timeout — only in-process `Timeout` is tested.
5. Server-pushed cancellation race with a real threaded transport — the
   transport seam is not wired here.
6. Redacted command text in permission prompts — `permission.rs` redacts
   nothing; that is unimplemented behavior, not a passing property.
7. `agent_thought_chunk` and the tool-call open literal — contract-derived,
   not wire-observed.

## Task 277 — no-mock audit for ACP probe code

`python3 verification/probes/probe_no_mock_audit.py`: 19 probe scripts,
`clean mock framework`, `clean placeholder marker`, exit 0. The Rust probe
uses the real state machine, not a mock; `cargo run --locked -q -p xtask --
scan-no-mock` is clean.

## Task 278 — secret scan for ACP fixtures

`python3 verification/probes/redaction-audit.py`: 26 files scanned, every
hard class clean, exit 0. The soft `home_path` hit is the synthetic
`/home/dev/project` cwd in `ide-client-session.json`; the three new H27
fixtures carry only ids, statuses, and synthetic paths. `scan-secrets` is
clean.

## Task 279 — probe pin and upstream paths

Base: `3f22082`. Pin: `a6d60eda2aa6d0bf59189a79647ca8e35600a141`.

| Artifact | Contract | Upstream path |
|---|---|---|
| `crates/hermes-acp/tests/h27_probe_edges.rs` | ACP §71-77, 121-128 | `acp_adapter/permissions.py`, `server.py:698-723`, `events.py` |
| `fixtures/acp/h27_cancel_close.json` | §44 + task 77 | `acp_adapter/server.py:698-715`; `crates/hermes-acp/src/server/turn.rs` |
| `fixtures/acp/h27_tool_notifications.json` | §49-53 | `acp_adapter/events.py:78-133` |
| `fixtures/acp/h27_permission_matrix.json` | permission detail | `acp_adapter/permissions.py:12-151`; `tests/acp_adapter/test_permissions.py` |
| `fixtures/acp/PROVENANCE.md` | fixture provenance | updated with the H27 rows |

## Task 280 — second ACP probe rollup

| Task | Verdict | Evidence |
|---|---|---|
| 271 cancel/close | PASS (state machine) / PARTIAL (transport) | 2-chunk cancel, close lifecycle |
| 272 tool-call shapes | PASS | 3 ordered updates, exact fields |
| 273 permission matrix | PASS | 9/9 decisions and terminal statuses |
| 274 ACP latency | RECORDED | 27.6/72.8/18.8 µs per op |
| 275 coverage table | PASS | 14 methods + close classified |
| 276 unprobed blocked | PASS | 7 blocked paths named |
| 277 no-mock audit | PASS | 19 probe files clean; xtask clean |
| 278 secret scan | PASS | 26 fixtures, hard classes clean |
| 279 pin/paths | PASS | pin + five artifacts cited |
| 280 rollup | PASS | this table |

Package verdict: 10/10 tasks complete; 7 blocked paths remain uncounted.

## Test pins

- `crates/hermes-acp/tests/h27_probe_edges.rs::cancel_and_close_paths_are_fixture_bounded`
- `crates/hermes-acp/tests/h27_probe_edges.rs::tool_call_notifications_have_fixture_shapes`
- `crates/hermes-acp/tests/h27_probe_edges.rs::permission_denial_matrix_is_fixture_bounded`
- `crates/hermes-acp/tests/h27_probe_edges.rs::acp_core_latency_is_recorded`

## Exact commands

```bash
cargo fmt -p hermes-acp -- --check
cargo test -p hermes-acp --test h27_probe_edges -- --nocapture --test-threads=1
cargo test -p hermes-acp
cargo clippy -p hermes-acp --all-targets -- -D warnings
python3 verification/probes/probe_no_mock_audit.py
python3 verification/probes/redaction-audit.py
cargo run --locked -q -p xtask -- scan-no-mock
cargo run --locked -q -p xtask -- scan-secrets
```

Result: 4 probe tests, 72 ACP tests (61 unit + 2 fixture + 4 probe + 5 core),
clippy clean, docs/scans clean.

## Residual risks

- The cancel test drives a scripted `TurnStream`; it does not prove a real
  transport forwards `session/cancel` to the turn flag.
- The latency sample is debug-build state-machine cost, not a production
  stdio benchmark.
- The permission matrix covers decision mapping, not command execution: the
  "not executed" guarantee is in the approval consumer, outside this crate.
- Unimplemented session methods still advertise capabilities in `initialize`;
  clients that trust the table will receive `-32601`.
