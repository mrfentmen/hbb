# H46 gateway verification three — burst/backpressure/expiry/oversize (tasks 461–470)

Date: 2026-12-06 (UTC). Lane: Hermes. Branch: `agent/hermes/h46-gw-verify3`,
worktree `/Users/test/hbb-h46`, cut from `origin/main` `383ed62` (PR #177 merge).
Static reads only — nothing executed; every run below is recorded deferred.

Sources (all on main tip `383ed62` unless noted):
- `crates/hermes-gateway/src/server/mod.rs` (880 lines) — state machine.
- `crates/hermes-gateway/src/server/tcp.rs` (100 lines) — transport.
- `crates/hermes-gateway/tests/server_core.rs` (396 lines, 17 tests).
- `verification/fixtures/gateway/*.json` (8 files).
- `verification/gateway-contract.md` (H4 frozen @ `a6d60ed`).
- `verification/h15-gateway-probes.md` + `verification/probes/out/*` (merged #177).
- `verification/h20-gw-probe-h2.md` — PR #203 OPEN, unmerged.
- `verification/h36-gateway-edges.md` — PR #211 OPEN, unmerged.
- `verification/h41-gw-verify2.md` — PR #216 OPEN, unmerged.

## 461 — burst submits queue without drop: BLOCKED (receipt-without-retention)

Advertised: `gateway.capabilities` returns `per_session_exclusive_submit: true`
(`mod.rs:382-385`; comment at `mod.rs:13-15` says "it queues").

Code path (`mod.rs:496-551`): `admission_seq` increments per submit
(`mod.rs:508`); if `sessions[&sid].running`, returns receipt with
`status: "queued"` (`mod.rs:509-514`); else runs the turn synchronously,
clears `running` before emitting frames (`mod.rs:515-527`).

Two findings, findings over passes:

1. **The `queued` branch is unreachable through the public path.** `running`
   is set `true` and cleared `false` inside the same synchronous
   `prompt_submit` call (`mod.rs:515,522`); `Session.running` is private with
   no other writer except `session_interrupt` (clears only, `mod.rs:561`).
   Serialized `handle_line` calls can never observe `running == true`. No
   committed test asserts a `queued` receipt — the only prompt test asserts
   `status: "started"` (`server_core.rs:155`). Fixture `prompt.json` case 1
   (`prompt.submit queued while busy`, expects `status: "queued"`) is loaded
   by NO test. Probe 153 shows a `queued` receipt on the wire
   (`probes/out/probe_153_prompt.out:3-4`) — but that is the fixture server
   (`gw_probe_server.py`), not `ServerCore`.
2. **Queued text is dropped, not retained — silent-drop risk, NOT
   unbounded-queue risk.** The `queued` branch returns the receipt and
   discards `text`; no queue `Vec`, no pending-turn slot, no later execution
   exists anywhere in `mod.rs`. If the branch ever becomes reachable (async
   `TurnHandler` follow-up), the follow-up prompt is silently lost while the
   client holds a receipt saying `queued`. There is no unbounded-growth
   hazard because there is no queue at all — the named risk is
   **silent drop of the queued follow-up**.

Verdict: BLOCKED — `per_session_exclusive_submit` is advertised but the
queue behind the `queued` receipt does not exist. Owner: Hermes gateway
follow-up (async turn binding, `mod.rs:151-158`).

## 462 — slow-consumer backpressure: BLOCKED (none exists)

Full read of `tcp.rs` (100 lines): one thread per connection (`tcp.rs:31`),
frames written with blocking `writeln!` per outbound line (`tcp.rs:87`), no
write timeout, no bounded buffer, no drop/coalesce policy, no waker or
flow-control signal anywhere in `server/` (grep for
`backpressure|waker|bounded|channel|drain` in `server/` → zero hits outside
the replay-ring bound, which is history retention, not consumer flow
control). Writes happen outside the `ServerCore` lock (`tcp.rs:81`), so a
slow consumer stalls only its own connection thread — but it stalls it
forever: no mechanism sheds load or disconnects a lagging reader.

Contract has no backpressure clause (no mention in `gateway-contract.md`
§§41–49). No test covers a slow reader (TCP tests use an eager
`BufReader`, `server_core.rs:308-312`).

Verdict: BLOCKED — no slow-consumer backpressure exists. Owner: Hermes
gateway follow-up (this is task-60 territory too).

## 463 — idle-session expiry with typed event: BLOCKED (no expiry exists)

`Session` (`mod.rs:171-192`) carries no timestamp: no `created_at`, no
`last_active`, no TTL. No sweep task, no timeout check, no expiry event type
exists in `dispatch` (`mod.rs:376-411`) or `Outbound` (`mod.rs:94-119`).
The only session lifecycle is disconnect reap: `drop_client` removes
`close_on_disconnect` sessions (`mod.rs:668-689`). `session_stall.rs`
(formatting/policy predicates) is exported from `lib.rs:18` but never
imported or called from `server/` — unwired to the server path, not expiry
enforcement.

Verdict: BLOCKED — no idle-session expiry and no typed expiry event exist;
sessions live until disconnect. Not invented here. Owner: Hermes gateway
follow-up.

## 464 — oversized prompts rejected before dispatch: PASS (with precise scope)

Enforcement is a **line-length cap, not a prompt-payload-size check**:
`MAX_LINE = 16 * 1024 * 1024` (`mod.rs:44-46`, "matches the ACP server's
cap"); `handle_line` rejects `line.len() > MAX_LINE` with `-32600`
`"frame exceeds maximum size; rejected before buffering"` (`mod.rs:331-337`)
before parse or dispatch. A `prompt.text` of any size passes with zero
payload validation as long as the whole JSON line stays under 16 MiB —
there is NO per-field prompt size limit, no truncation, no 4000 on large
text. Committed test `oversized_line_rejected_before_buffering`
(`server_core.rs:55-65`) asserts the `-32600` + message.

Verdict: PASS — oversized *lines* rejected before buffering; prompt-payload
size itself is uncapped (named scope limit, not a failure).

## 465 — fixture replay from committed files (deltas vs H41-415 only)

H41 §415 mapped all 8 fixtures (5 loaded, 3 gaps). Deltas observed from this
worktree's `server_core.rs` (unchanged surface, still 17 tests):

| Fixture | Delta vs H41-415 |
|---|---|
| `prompt.json` case 1 (`queued while busy`) | Still NO test dispatches a second submit against a running session; `queued` branch (§461) has zero committed coverage. Gap carries forward. |
| `error.json` (`error_frames`, `reconnect`, `epoch_mismatch`, `limits`) | Still loaded by NO test; `fixture_error_and_reconnect_shapes` (:216-242) hardcodes equivalents. The `limits` section (payload bounds) has no code counterpart at all — consistent with §464 (no payload limit to test). |
| `stream.json` (`frames`) | Still probe-only (probe 153 wire seqs); seq stamps asserted inline by the prompt test (:158-163). |
| `session.json` resume/list/history cases | Still create-case-only (`:107-130`); resume/list/history cases unloaded. |
| handshake / approval / clarify / unknown_method | No change — covered as in H41. |

No fixture file changed under this worktree (`git status` clean except this
file). Verdict: deltas recorded; 3 H41 gaps still open, none closed.

## 466 — verdict table

| Task | Claim | Verdict | Basis |
|---|---|---|---|
| 461 | burst submits queue without drop | BLOCKED | `queued` receipt exists (`mod.rs:509-514`) but branch unreachable via public path and text discarded — silent-drop risk, no queue |
| 462 | slow-consumer backpressure | BLOCKED | `tcp.rs` full read: blocking `writeln!`, no timeout/buffer/drop; owner Hermes gateway follow-up |
| 463 | idle-session expiry + typed event | BLOCKED | no timestamps/TTL/sweep in `server/`; `session_stall.rs` unwired; owner Hermes gateway follow-up |
| 464 | oversized rejected before dispatch | PASS (line-cap scope) | `MAX_LINE` 16 MiB + `-32600` (`mod.rs:44-46, 331-337`); test :55-65; no payload-size limit exists |
| 465 | fixture replay from committed files | deltas only, 3 gaps carry | §465 table above |
| 466 | this table | — | — |
| 467 | no-mock scan | DEFERRED | §467 |
| 468 | secret scan | DEFERRED | §468 |
| 469 | publish | DEFERRED commands | §469 |
| 470 | limits | recorded | §470 |

## 467/468 — scans DEFERRED

Both gates unrun — static reads only. Worktree adds one markdown file under
`verification/`, touches no `.rs`, so the no-mock surface is unchanged from
the last real run at `f5c2503` (recorded `verification/h14-rollup.md:106-135`):
`scan-no-mock` → `no-mock scan: clean`, `EXIT_NO_MOCK=0`; `scan-secrets` →
`secret scan: clean`. Deferred commands:

```
deferred — static reads only: cargo run -q -p xtask -- scan-no-mock
deferred — static reads only: cargo run -q -p xtask -- scan-secrets
```

## 469 — publish DEFERRED

Exact commands for CI/the integrator (unrun, static-reads-only session):

```
deferred — static reads only: cargo fmt --check
deferred — static reads only: cargo clippy --all-targets -- -D warnings
deferred — static reads only: cargo test -p hermes-gateway
deferred — static reads only: HBB_ORACLE_PYTHON=<venv>/bin/python -m pytest verification/oracle/test_gateway_fixtures.py -v
```

## 470 — limits

1. Replay-cap #186 still OPEN, unmerged: `REPLAY_BUFFER_MAX = 1024`
   (`mod.rs:51`) vs frozen contract §45 `_REPLAY_BUFFER_MAX = 512`.
   Verified live this session: `gh pr view 186` →
   `state: OPEN`, head `agent/hermes/gw-replay-cap`,
   `updated: 2026-12-06T04:36:52Z`, `mergedAt: null`; no merge commit in
   `git log --oneline --all`.
2. `4000`/`4001` still untested: `code::CONTRACT_VIOLATION` /
   `code::SESSION_NOT_FOUND` (`mod.rs:55-63`) returned on six paths
   (`mod.rs:450, 489, 504, 571, 581, 801`) with zero committed asserts
   (carries H41-420 item 2; H36-362 independently records the 4001 test gap).
3. Running-interrupt still unwitnessed: synchronous turn clears `running`
   before frames (`mod.rs:515-527`); only `not_interrupted` covered
   (`server_core.rs:166-176`). Needs the async `TurnHandler` follow-up.
4. In-flight dependencies OPEN at write time: PR #203 (H20 probes), PR #211
   (H36 edges), PR #216 (H41 verify2) — all `OPEN` per `gh pr list` this
   session. Claims resting on them stay provisional.
5. §461–463 BLOCKED items need owners, not more verification: queue
   retention + backpressure + expiry are all Hermes gateway follow-ups
   against the async turn binding (`mod.rs:151-158`).
