# H36 gateway edge verification — tasks 361–370 (Hermes lane)

> **Executed confirmation (2026-12-06):**
> `verification/h33-h38-execution.md` supersedes every DEFERRED and
> test-gap verdict below with real run output. The 4000/4001 test gap is
> closed by `typed_contract_violation_and_session_not_found_codes`.

Date: 2026-12-06. Branch: `agent/hermes/h36-gw-edges`, worktree
`/Users/test/hbb-h36`, cut from `origin/main` `383ed62` (PR #177 merge).
Static reads only — no test rerun (per brief). All `file:line` cites resolve
against this worktree tip.

Sources: `crates/hermes-gateway/src/server/mod.rs` (880 lines),
`crates/hermes-gateway/src/server/tcp.rs` (100 lines),
`crates/hermes-gateway/tests/server_core.rs` (396 lines, 16 tests),
`verification/gateway-contract.md` §41–49, `verification/h15-gateway-probes.md`,
`verification/probes/gw_probe_server.py` + `probes/out/*`,
`verification/h20-gw-probe-h2.md` via PR #203 (OPEN, see §370/task 369 note).

## Task 361 — unknown-protocol-version rejection

Verdict: GAP by design (frozen, contract §46).

- Contract §46 (FROZEN): the OpenRPC JSON has **no method or field named
  `version`**, no protocol version field in any handshake schema, no
  `initialize`-style negotiation (grep over 265 methods: `version` → 0).
  Mechanism is capability exchange, not version negotiation.
- Rust side: `grep -n version crates/hermes-gateway/src/server/` → zero hits.
  There is **no handshake code path that reads, compares, or rejects a
  protocol version** — `dispatch` (mod.rs:376-411) matches `ping`,
  `gateway.capabilities`, `client.capabilities`, `session.*`,
  `prompt.submit`, `approval.*`, `clarify.lock`, `session.events.since`,
  else `-32601`. A `params.version` or `client.capabilities.client.version`
  value is accepted and ignored (attribution only, contract §41).
- So "unknown-protocol-version rejection" is unhandled because there is
  nothing to handle: no version is ever sent or checked. If upstream later
  adds a version field it must come from the OpenRPC JSON (contract §46
  re-check rule). No committed test covers a version field (nothing to send).

## Task 362 — resume-unknown-id typed 4001

Verdict: CODE WIRED, TEST GAP (no committed test asserts 4001).

- Source path: `session_resume` (mod.rs:448-459); unknown sid returns
  `self.err(id, code::SESSION_NOT_FOUND, "session not found")` (mod.rs:452-453).
  Same typed path in `session_history` (mod.rs:489), `prompt_submit`
  (mod.rs:504), `session_interrupt` (mod.rs:571), `approval_pending`
  (mod.rs:581), `approval_respond` (mod.rs:634), `session_events_since`
  (mod.rs:801). Constant: `code::SESSION_NOT_FOUND = 4001` (mod.rs:62,
  citing `session_registry.py:329` via mod.rs:61 comment).
- Test cite: **none** — `grep -n "4001\|resume" tests/server_core.rs` returns
  zero matches. No committed test sends `session.resume` (or any
  session-scoped method) with an unknown sid and asserts `4001`.
  Closest existing: `fixture_error_and_reconnect_shapes` (server_core.rs:217)
  asserts `-32601` shape + `session.events.since` result keys, never a 4001.
- Untestable-in-this-package = BLOCKED on a test owner (Hermes, follow-up):
  one-line test (`session.resume` unknown sid → `4001` + `"session not found"`)
  would close it. Not added here (brief: static reads, no new code).

## Task 363 — interrupt-mid-stream no-orphan

Verdict: PARTIAL (idle + disconnect-reap tested; running-turn interrupt untested).

- Orphan definition (this file): after `session.interrupt` or client
  disconnect, none of (a) a session row surviving disconnect despite
  `close_on_disconnect`, (b) a `running` flag stuck `true`, (c) a pending
  approval/clarify left open unresolved.
- Interrupt path: `session_interrupt` (mod.rs:554-573) — sets
  `running = false`, returns `interrupted`/`not_interrupted` +
  `turn_isolation: false`; unknown sid → `4001` (mod.rs:571).
- Disconnect-reap path: `tcp.rs:90-92` calls `drop_client(&session_ids)` on
  EOF; `drop_client` (mod.rs:669-689) fail-closes via `deny_pending` then
  removes `close_on_disconnect` sessions.
- Test cites: `fixture_interrupt_shape` (server_core.rs:167) — idle session
  only (`status: not_interrupted`); `real_tcp_attach_handshake_prompt_and_disconnect_reap`
  (server_core.rs:315) — disconnect reaps the session
  (`session_count == 0`, server_core.rs:382-383).
- Gap: no committed test interrupts a RUNNING turn. `prompt_submit`
  (mod.rs:496-551) runs the turn synchronously (`running = true` at :515,
  `false` at :523 within one `handle_line`), so `running == true` is never
  observable from the test side — `interrupted: true` has no committed
  witness. BLOCKED on a handler that blocks mid-turn (part of the
  TurnHandler binding follow-up, task 364).

## Task 364 — approval-denied never reaches provider

Verdict: PASS for the echo backend (structurally true); real-provider binding
is a named follow-up.

- Deny path: `approval_respond` (mod.rs:614-636) resolves only the offered
  choices (`once|session|always|deny`); `deny_pending` (mod.rs:655-666)
  clears pending approval + clarify (returns count); transport calls it on
  timeout/EOF/disconnect (`tcp.rs:90-92` via `drop_client`, mod.rs:676).
- Never-reaches-provider cite: `EchoTurnHandler::run_turn` (mod.rs:164-167)
  returns `prompt.to_string()` — it takes no provider handle, opens no
  connection, and `prompt_submit` (mod.rs:516-520) calls only
  `self.turn_handler`. There is no provider call site anywhere in the crate
  for a denial (or an approval) to reach.
- Test cites: `approval_eof_deny_is_fail_closed` (server_core.rs:291 —
  `deny_pending` resolves 1, `approval.pending` then `[]`);
  `fixture_approval_choices_end_with_deny` (server_core.rs:179 — choices end
  with `deny`, respond `once` resolves 1).
- Follow-up (not in this package): binding the `TurnHandler` seam
  (mod.rs:151-158) to hermes-agent's real `AgentEvent` stream — then
  "denied never dispatches" needs a provider-spy test. Recorded, not claimed.

## Task 365 — five error modes vs frozen contract §45

Contract §45 typed codes (`rpc_dispatch.py:10-45`): `-32601`, `4000`,
`4064`, `5035`. Rust `code` module (mod.rs:55-63): `-32700`, `-32600`,
`-32601`, `4000`, `4001`. `-32602` exists in neither.

| Code | Meaning | Rust site | Committed test (file:line) |
|---|---|---|---|
| `-32700` | parse error (malformed JSON) | mod.rs:339-347 (`handle_line`) | `malformed_json_is_parse_error_32700` (server_core.rs:49) |
| `-32600` | invalid request (oversize / non-object / bad method field) | mod.rs:332-337 (oversize), :354-371 (non-object, missing method) | `oversized_line_rejected_before_buffering` (:56), `non_object_message_is_invalid_request` (:83) |
| `-32601` | unknown method, exact contract text | mod.rs:405-409 (`dispatch` fallback) | `unknown_method_is_32601_with_contract_message` (:68), `fixture_error_and_reconnect_shapes` (:217), wire leg in `real_tcp_attach…` (:369-376) |
| `4000` | params fail contract schema (`CONTRACT_VIOLATION`) | mod.rs:450,473,498,501,556,578,616,700,721,765 (`session_id`/`text`/`request_id` required) | NONE — no committed test asserts `4000` |
| `4001` | unknown session id (`SESSION_NOT_FOUND`) | mod.rs:453,489,504,571,581,634,801 | NONE — no committed test asserts `4001` (task 362) |

Not in the Rust dispatch (contract/fixture only): `4064` and `5035`
(`error.json` frames 4064/5035 cite `rpc_dispatch.py:33-40/:15`; H20 task 202
notes the fixture server cannot emit them either). `-32602` (invalid params
in vanilla JSON-RPC) is deliberately unused — Rust maps schema violations to
typed `4000` per contract §45/§49. H15 probe 155 covers `-32601` + `-32700`
over the wire (`probe_155_unknown_method.out`); H15 probe 151 covers `-32001`
fail-closed (`probe_151_handshake.out`).

## Task 366 — edge table snapshot

| Edge | Task | Verdict | Basis |
|---|---|---|---|
| unknown protocol version | 361 | GAP by design | §46 frozen: no version field; no Rust path reads one |
| resume unknown id → 4001 | 362 | CODE WIRED, TEST GAP | mod.rs:452-453; zero test hits for 4001/resume |
| interrupt mid-stream, no orphan | 363 | PARTIAL | idle + reap tested (:167, :315); running-interrupt unwitnessed |
| approval-denied never reaches provider | 364 | PASS (echo) + follow-up | EchoTurnHandler mod.rs:164-167; real binding owed |
| `-32700` parse error | 365 | PASS | mod.rs:339-347; test :49 |
| `-32600` invalid request | 365 | PASS | mod.rs:332-337,:354-371; tests :56, :83 |
| `-32601` unknown method | 365 | PASS | mod.rs:405-409; tests :68, :217, :369-376 |
| `4000` contract violation | 365 | CODE WIRED, TEST GAP | 10 sites; no asserting test |
| `4001` session not found | 365 | CODE WIRED, TEST GAP | 7 sites; no asserting test |
| `-32602` | 365 | N/A | in neither contract nor Rust (4000 covers it) |
| `4064` / `5035` | 365 | CONTRACT-ONLY | error.json frames; unwired in Rust dispatch |

## Task 367/368 — scan commands (DEFERRED)

DEFERRED, not run in this package (static-reads brief; same convention as
H20 §0.1). Commands and last-known-clean cites (h14-rollup.md):

- `cargo run -q -p xtask -- scan-no-mock` → `no-mock scan: clean`, `EXIT=0`
  (h14-rollup.md:108-113 run block; task 146 scope + verdict at :146 and
  :211-216 quoted from the `f5c2503` run).
- `cargo run -q -p xtask -- scan-secrets` → `secret scan: clean`, `EXIT=0`
  (h14-rollup.md:122-128; clean at `f5c2503`, h14-rollup.md:134).

No Rust code is touched by this package (new file under `verification/` only),
so the scans' inputs on the Rust side are unchanged since H14/H15. Owner for
the actual rerun: CI (or the merging agent with a runnable toolchain).

## Task 369 — publish

This file (`verification/h36-gateway-edges.md`) is the publication. Deferred
commands it records (not executed here):

```
# deferred — needs loopback TCP + toolchain (H20 §0.1 convention):
python3 verification/probes/gw2_201_families.py
python3 verification/probes/gw2_202_rejections.py
python3 verification/probes/gw2_203_approval.py
python3 verification/probes/gw2_204_restart.py
# deferred — CI:
HBB_ORACLE_PYTHON=<venv>/bin/python -m pytest verification/oracle/test_gateway_fixtures.py -v
# deferred — rerun on merge (see task 367/368):
cargo run -q -p xtask -- scan-no-mock
cargo run -q -p xtask -- scan-secrets
```

H20 state (cite, not merged): PR #203
(`agent/hermes/h20-gw-probes` → `main`) is OPEN; its doc
`verification/h20-gw-probe-h2.md` exists only on that branch (not in
`origin/main` — `ls verification/h20*` empty here). Its four probes are
committed UNRUN (compile-checked only) with the same deferred-run convention
(H20 §0.1). Coverage delta vs H15: family probes (201), rejections incl.
`4001` pin (202), approval redaction + gap pin (203), restart/epoch (204).

## Task 370 — limits + risks

1. Replay-cap #186: OPEN, unmerged — verified in this worktree:
   `git merge-base --is-ancestor 73c192d origin/main` → false (UNMERGED).
   `REPLAY_BUFFER_MAX = 1024` (mod.rs:51) vs frozen contract §45
   `_REPLAY_BUFFER_MAX = 512`: DIVERGE stands. Module doc (mod.rs:20-22)
   still claims "same truncation semantics as upstream's 512-frame ring".
   Fix lives only on `origin/agent/hermes/gw-replay-cap` (commit `73c192d`,
   PR #186). Probe-side: FixtureServer keeps 512 (`gw_probe_server.py:32`,
   per H20), so a 1024-vs-512 conformance run stays BLOCKED on #186 merging
   (or a 1024-aware probe) — H20 task 206 item 4, unchanged.
2. `4000`/`4001` typed paths have zero committed test coverage (tasks 362,
   365) — a dispatch regression there is silent until CI or a new test.
3. `session_interrupt` on a running turn is unwitnessed (task 363) — the
   synchronous echo handler makes `running == true` unobservable; the risk
   transfers to the TurnHandler-binding PR (needs a blocking handler +
   concurrent interrupt test).
4. Approval/clarify live round trip still needs the Rust-server probe harness
   (H15 gap 1, H20 task 206 item 1 — both stand; FixtureServer wires no
   `approval.*`, H20 task 203).
5. Protocol-version risk: none at pin (no field exists), but any future
   upstream version field silently passes through today (accepted + ignored)
   — re-check §46 against each new pin (contract's own rule).
6. Nothing in this file was executed: no test rerun, no probe run, no scan
   rerun — all verdicts rest on the cited static lines. Re-resolve
   `file:line` cites against the tree at merge time (H14 provenance rule).
