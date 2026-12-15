# H41 gateway verification two — list/history/reconnect/malformed (tasks 411–420)

> **Executed confirmation (2026-12-06):**
> `verification/h39-h43-execution.md` supersedes the DEFERRED and test-gap
> rows below. Gateway `server_core` is 19/19; the 412 history-ordering and
> 415 stream/error/session fixture-load gaps are closed by committed
> tests; both scans are clean. The replay cap is 512 in this tree.

Date: 2026-12-06 (UTC). Lane: Hermes. Branch: `agent/hermes/h41-gw-verify2`,
worktree `/Users/test/hbb-h41`, cut from `origin/main` `383ed62` (PR #177 merge).
Machine: macOS 27.0.1, arm64. Static reads only — nothing executed (§0.1);
every run below is recorded deferred with its exact command.

Sources (all on main tip `383ed62` unless noted):
- `crates/hermes-gateway/src/server/mod.rs` (880 lines) — state machine.
- `crates/hermes-gateway/tests/server_core.rs` (396 lines, 17 tests).
- `verification/fixtures/gateway/*.json` (8 files).
- `verification/gateway-contract.md` (H4 frozen @ `a6d60ed`).
- `verification/h15-gateway-probes.md` + `verification/probes/out/*` (merged #177).
- `verification/h20-gw-probe-h2.md` + `verification/probes/gw2_*.py` — PR #203 OPEN, unmerged.
- `verification/h36-gateway-edges.md` — PR #211 OPEN, unmerged.

## 411 — session.list redacts prompts: PASS

`session.list` returns rows built by `Session::list_row` (`mod.rs:212-224`):

| Key | Value | Prompt content? |
|---|---|---|
| `id` | session id | no |
| `resolved_id` | null | no |
| `title` | session title | no (caller-supplied label, not turn text) |
| `preview` | last history entry text, or `""` (`mod.rs:217`) | see note |
| `started_at` | null | no |
| `message_count` | history length | no |
| `live_message_count` | null | no |
| `source` | `""` | no |
| `_lineage_root_id` | null | no |

No prompt field exists on the row. No per-message text array, no `text`,
no `messages`. `preview` carries only the LAST history entry verbatim —
in this implementation history always ends with the assistant reply
(`prompt.submit` pushes `("user", text)` then `("assistant", turn_text)`
atomically, `mod.rs:524-527`), so `preview` surfaces assistant text, as
witnessed on the wire by probe 152 post-turn list
(`preview: "fixture answer part one fixture answer part two"`,
`probes/out/probe_152_session.out`). The field itself is contract-sanctioned:
`CanonicalSessionListRow` optional `preview` / `last_reply`
(contract §42, `gateway-contract.md:124-128`). Divergence note: the code row
uses `id` but not the contract's `session_id` key (fixture `session.json`
list case carries both `id` and no `session_id` either — row keys are
`id, resolved_id, title, preview, started_at, message_count,
live_message_count, source, _lineage_root_id`; contract §42 requires
`[session_id, id, title, source, started_at, message_count, running]`).
The missing `session_id`/`running` keys are a shape gap, not a leak.
Verdict: PASS — no prompt content in list output.

## 412 — history export order

`session.history` (`mod.rs:471-491`) maps `session.history` in insertion
order and stamps `row_id: i + 1` (`mod.rs:477-481`), result
`{count, messages}` matching `SessionHistoryResult` required `[count,
messages]` (contract §42, `gateway-contract.md:129-132`).

- Fixture: `session.json` `session.history` case — `count: 2`, rows
  `[{role: user, text: "fixture question", row_id: 1, ...},
   {role: assistant, text: "fixture answer", row_id: 2, ...}]` (insertion
  order, row ids ascending).
- Wire witness: probe 152 `session.history` output returns row_id 1 (user)
  then row_id 2 (assistant) (`probes/out/probe_152_session.out`).
- Committed test gap: NO test in `server_core.rs` loads the history case or
  asserts history ordering (fixture loads in tests: `unknown_method.json:70`,
  `handshake.json:96`, `session.json:110` create-case only, `prompt.json:138,
  170`, `approval.json:183`, `clarify.json:204` — no history load, no
  `session.history` dispatch in any test). Ordering-adjacent coverage is
  `reconnect_replays_from_sequence_id` (`server_core.rs:248-269`), which
  asserts replay returns seq 4 alone for `last_seen: 3` and all four frames
  for `last_seen: 0` — seq-ascending by construction of the ring filter
  (`mod.rs:776-786`).

Verdict: PASS on implementation + probe wire evidence; committed-test
coverage of history ordering is a named gap (no test asserts it).

## 413 — reconnect replays frames, never re-fires tool calls: PASS

Mechanism (`mod.rs`):
- The replay ring stores stream frames only: `replay: VecDeque<(u64, String,
  Value)>` — `(seq, event_type, payload)` (`mod.rs:184-185`).
- `session_event` (`mod.rs:852-871`) stamps the per-session seq, pushes to
  the ring, evicts FIFO past `REPLAY_BUFFER_MAX`.
- `session.events.since` (`mod.rs:763-803`) filters the ring by
  `seq > last_seen`, returns `{events, latest_seq, truncated, count, epoch,
  open_requests}`. No handler invocation, no turn execution, no tool
  dispatch on this path — `open_requests` is always `[]` (`mod.rs:798`).
  `prompt.submit` runs the turn synchronously at submit time
  (`mod.rs:516-527`); replay only re-serves retained frames.

Witnesses:
- `reconnect_replays_from_sequence_id` (`server_core.rs:248-269`):
  watermark 3 returns exactly seq 4 (`message.complete`); `last_seen: 0`
  returns all four; `truncated: false`; epoch echoed.
- `replay_ring_evicts_fifo_and_reports_truncation` (`server_core.rs:271-284`).
- Probe 156 (`probes/out/probe_156_reconnect.out`): reconnect `last_seen=4`
  returns seq 5,6,7 (`tool.progress`, `reasoning.available`,
  `message.complete`) with `truncated: false`; epoch-mismatch case returns
  `count: 0, truncated: true`; eviction case (ring 8, 28 emitted) returns
  tail seqs 21–28 with `truncated: true`.

The replayed `tool.progress` frame is a retained notification payload, not a
re-executed tool call. Verdict: PASS.

## 414 — malformed frames rejected typed: PASS

Dispatch path (`mod.rs:330-411`):
- `line.len() > MAX_LINE` (16 MiB, `mod.rs:46`) → `-32600` `"frame exceeds
  maximum size; rejected before buffering"` (`mod.rs:332-337`).
- Unparseable JSON → `-32700` `"parse error"` (`mod.rs:339-347`).
- Non-object JSON → `-32600` `"invalid request: expected an object"`
  (`mod.rs:354-360`); missing/non-string method → `-32600`
  (`mod.rs:365-370`).
- Unknown method → `-32601` `"unknown method: {method} — not available on
  this Hermes backend"` (`mod.rs:405-409`), the exact contract §49 text
  (`gateway-contract.md:327-349`; upstream
  `contracts/registry.py:71-74`).

Committed tests (`server_core.rs`):
- `malformed_json_is_parse_error_32700` (:48-53).
- `oversized_line_rejected_before_buffering` (:55-65) — asserts `-32600`
  and `"rejected before buffering"`.
- `unknown_method_is_32601_with_contract_message` (:67-80) — loads
  `unknown_method.json`, asserts code `-32601`, message equality with the
  fixture response, and id survival.
- `non_object_message_is_invalid_request` (:82-87).
- `real_tcp_attach_handshake_prompt_and_disconnect_reap` (:314-384) asserts
  `-32601` over real TCP too (:369-376).

Probe 155 (`probes/out/probe_155_unknown_method.out`): unknown method →
`-32601` exact contract text (two method names); malformed JSON → `-32700
"parse error"`; `PROBE 155 PASS` (`h15-gateway-probes.md:26`). Verdict: PASS.

## 415 — fixture → test map (8/8)

| Fixture | Committed test asserting it (`server_core.rs`) | Status |
|---|---|---|
| `handshake.json` | `fixture_handshake_shapes_round_trip` (:93-105) — every case: id + result equality | covered |
| `session.json` | `fixture_session_create_shape_round_trips` (:107-130) — create case only (required fields, `message_count` 0, `messages` [], `gateway.ready` frame + epoch) | partial: resume/list/history cases loaded by NO test |
| `prompt.json` | `fixture_prompt_admission_shape_round_trips` (:132-164, case 0: receipt fields, `status: started`, `authority_epoch: 1`, seq 2,3 + `message.complete`) and `fixture_interrupt_shape` (:166-176, case 3: `not_interrupted`) | covered (cases 0, 3) |
| `stream.json` | NONE — no test loads it; seq-stamp shapes asserted inline by the prompt test (:158-163) and on the wire by probe 153 (`probe_153_prompt.out`: seq 1–7, `message.start/delta/interim/tool.progress/reasoning.available/message.complete`) | probe-only gap |
| `approval.json` | `fixture_approval_choices_end_with_deny` (:178-197) — choices end `deny`, respond `once` resolves 1 | covered |
| `clarify.json` | `fixture_clarify_lock_shapes` (:199-214) — lock → `remaining: ["q2"]`, resolve → `[]`, re-lock → `expired` | covered |
| `error.json` | NONE loads it — `fixture_error_and_reconnect_shapes` (:216-242) hardcodes the equivalent `-32601` text and `SessionEventsSinceResult` required fields (`events, latest_seq, truncated, count, epoch, open_requests`) without loading the file | test-adjacent gap |
| `unknown_method.json` | `unknown_method_is_32601_with_contract_message` (:67-80) — code, exact message, id survival | covered |

5 loaded by tests (handshake, session-create, prompt, approval, clarify,
unknown_method); `session.json` resume/list/history cases, `stream.json`,
and `error.json` have no direct committed-test load.

## 416 — verdict table

| Task | Claim | Verdict | Basis |
|---|---|---|---|
| 411 | list redacts prompts | PASS | `mod.rs:212-224`; row carries metadata + last-message `preview` only; no prompt field; probe 152 wire preview is assistant text |
| 412 | history export order | PASS (test gap noted) | `mod.rs:471-491` insertion order + `row_id`; fixture `session.json` history case; probe 152 wire order; no committed history-ordering test |
| 413 | reconnect replays, no tool re-fire | PASS | ring holds frames (`mod.rs:184-185, 852-871`); `since` filters only (`mod.rs:763-803`); tests :248-284; probe 156 output |
| 414 | malformed rejected typed | PASS | `mod.rs:330-411`; tests :48-87 + TCP :369-376; probe 155 output; contract §49 |
| 415 | fixture replay from committed files | 5/8 loaded, 3 gaps named | §415 table above |
| 416 | this table | — | — |
| 417 | no-mock scan | DEFERRED | §417 |
| 418 | secret scan | DEFERRED | §418 |
| 419 | publish | DEFERRED commands | §419 |
| 420 | limits | recorded | §420 |

## 417/418 — scans DEFERRED

Both gates unrun — agent execution disabled (§0.1). Static state: the
worktree adds one markdown file under `verification/` and touches no
`.rs`, so the no-mock surface (`crates/**/*.rs` patterns
`todo!\(|unimplemented!\(`, `panic!("(not implemented|unimplemented|todo)"`)
is unchanged from the last real run. Reference runs on identical tree
content at `f5c2503` (recorded `verification/h14-rollup.md:106-135`):
`scan-no-mock` → `no-mock scan: clean`, `EXIT_NO_MOCK=0`; `scan-secrets` →
`secret scan: clean`. Deferred commands:

```
deferred — agent execution disabled: cargo run -q -p xtask -- scan-no-mock
deferred — agent execution disabled: cargo run -q -p xtask -- scan-secrets
```

## 419 — publish DEFERRED

Exact commands for CI/the integrator (unrun, §0.1):

```
deferred — agent execution disabled: cargo fmt --check
deferred — agent execution disabled: cargo clippy --all-targets -- -D warnings
deferred — agent execution disabled: cargo test -p hermes-gateway
deferred — agent execution disabled: HBB_ORACLE_PYTHON=<venv>/bin/python -m pytest verification/oracle/test_gateway_fixtures.py -v
```

## 420 — limits

1. Replay-cap DIVERGE, fix unmerged: `REPLAY_BUFFER_MAX = 1024`
   (`mod.rs:51`) vs frozen contract §45 `_REPLAY_BUFFER_MAX = 512`
   (`gateway-contract.md:253`, `event_replay.py:29-37`). Fix PR #186
   (`agent/hermes/gw-replay-cap`, "replay ring 512 frames to match frozen
   contract §45") is OPEN, unmerged — verified live via `gh pr view 186`
   (`state: OPEN`, head `agent/hermes/gw-replay-cap`,
   `updated: 2026-12-06T04:36:52Z`); no merge commit in `git log
   --oneline --all`. H15 already records the deviation
   (`h15-gateway-probes.md:68-70`), and H20's open branch confirms
   `DIVERGE` against main tip `383ed62` in its PR body. Both FIFO tests
   (:271-284) and probe 156 pass against either bound; the bound value
   itself is the open item.
2. `4000`/`4001` untested: `code::CONTRACT_VIOLATION` (4000) and
   `code::SESSION_NOT_FOUND` (4001) defined (`mod.rs:60-62`) and returned
   on missing `session_id` / unknown session (`mod.rs:449-454, 489,
   557, 580-581, 634, 764-801`), but NO test in `server_core.rs` asserts
   either code (grep over `tests/` hits only an unrelated qqbot constant).
3. Running-interrupt unwitnessed: `prompt.submit` runs the turn
   synchronously and clears `running` before emitting frames
   (`mod.rs:515-527`), so `running == true` is unreachable through the
   public path; the only interrupt test (`fixture_interrupt_shape`,
   :166-176) covers the `not_interrupted` branch. A true mid-turn
   interrupt needs the async `TurnHandler` follow-up (`mod.rs:151-158`).
4. In-flight dependencies, both OPEN and unmerged at write time (verified
   via `gh pr view`): PR #203 (`agent/hermes/h20-gw-probes`,
   `verification/h20-gw-probe-h2.md` + `verification/probes/gw2_*.py`)
   and PR #211 (`agent/hermes/h36-gw-edges`,
   `verification/h36-gateway-edges.md`). Claims resting on them stay
   provisional until they merge.
5. `stream.json`, `error.json`, and the `session.json`
   resume/list/history cases have no direct committed-test load (§415) —
   covered by probe wire outputs, not by `cargo test`.
