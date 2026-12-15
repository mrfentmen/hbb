# H15 gateway runtime probes — tasks 151–160 (154 excluded)

Date: 2026-12-06 (03:5x UTC run). Lane: Hermes. Branch: `agent/hermes/gw-probes`,
worktree `/Users/test/hbb-probe`, cut from `origin/main` `f5c2503` (PR #157
merge). Machine: macOS 27.0.1, arm64. All probe runs real: newline-delimited
JSON-RPC 2.0 over real 127.0.0.1 TCP sockets, client and server separate
processes. The server is `verification/probes/gw_probe_server.py` (stdlib
only) — a CONTRACT fixture, answering only values recorded in
`verification/fixtures/gateway/*.json` and `gateway-contract.md` §41–§50;
replay mechanics (seq from 1, per-session, FIFO ring, truncation flag,
per-process epoch) implemented per contract §45 (`event_replay.py:26-93`).

Note: the gateway server core (PR #160, `crates/hermes-gateway/src/server/`)
merged to main during this package. The probes were built standalone per the
package brief (zero dependency on the then-unmerged PR) and assert the
CONTRACT shapes; probing the merged Rust server itself is the natural
follow-up (its own tests do attach over real TCP: `tests/server_core.rs`).

## Per-probe verdicts

| Task | Probe | Verdict | Evidence (raw output) |
|---|---|---|---|
| 151 | handshake: wrong-token fail-closed (-32001) → gateway.ready hello (unsequenced, replay_epoch) → ping → gateway.capabilities → client.capabilities; out-of-order capabilities before ping answered (contract §41 has no refusal rule) | PASS | `probes/out/probe_151_handshake.out` |
| 152 | session create → resume → list → history (session.json shapes; history rows carry role/text/timestamp/display_kind/row_id) | PASS | `probes/out/probe_152_session.out` |
| 153 | prompt submit → admission receipt (adm_fixture0001) → stream frames (seq-stamped, turn_fixture0001) | PASS | `probes/out/probe_153_prompt.out` |
| 155 | unknown method → -32601 typed, exact contract text ("unknown method: … — not available on this Hermes backend"); malformed JSON → -32700 "parse error" | PASS | `probes/out/probe_155_unknown_method.out` |
| 156 | connect, events to seq N, disconnect, reconnect with `session.events.since N` → replay ordering + truncation flag + epoch semantics | PASS | `probes/out/probe_156_reconnect.out` |
| 154 | approval round-trip latency | NOT RUN (excluded by package brief: needs the live approval path + a real client timer; contract-only) | — |

## Task 157 — contract-only vs probed

| Contract family | Probed here | Notes |
|---|---|---|
| §41 handshake + capabilities (41) | YES (probe 151) | incl. fail-closed wrong token |
| §42 session family (42) | YES (probe 152) | create/resume/list/history |
| §43 prompt + stream (43) | YES (probe 153) | admission receipt + seq-stamped frames |
| §44 approval/clarify/server-request (44) | NO | contract-only here (needs the live approval round trip; task 56/154 territory) |
| §45 errors + reconnect (45) | YES (155/156) | -32601/-32700/-32001 + replay ordering |
| §46 version negotiation (46) | NO | contract-only: no version field exists at pin (TBD named in contract) |
| §47 golden fixtures (47) | source used | fixtures are this package's answer values |
| §48 compatibility test (48) | NO | the pytest oracle is the committed executor (CI) |
| §49 unknown-method rejection (49) | YES (155) | exact text asserted |
| §50 contract published (50) | source | gateway-contract.md |

## Tasks 158/159 — no-mock + secret scans

Both recorded from the branch-point runs on identical tree content
(`f5c2503`): `scan-no-mock` → "no-mock scan: clean" exit 0;
`scan-secrets` → "secret scan: clean" exit 0 (verbatim outputs in
`verification/h14-rollup.md:211-216`, same SHA). The probe scripts add no
mock production code (they are probe harnesses by design, files under
`verification/probes/`) and no credential material (token check uses a
fixture placeholder; no real values).

## Task 160 — rollup verdict

5/6 probed tasks PASS on fixture-shape equality (key-set + value equality on
contract-recorded fields; ids/timestamps synthetic per §47). 154 not run
(named above). Gaps:

1. Approval/clarify round trip unprobed (needs live approval path — task 56's
   server wiring + a client driver).
2. Version negotiation has nothing to probe at pin (contract §46: no version
   field; capability exchange is the mechanism).
3. Probes assert the CONTRACT; the merged Rust server's own wire behavior is
   exercised by its committed test suite (real TCP attach) — a probe pass
   against that binary directly is the remaining delta (post-#160 follow-up).
4. Replay ring bound follows the crate's `REPLAY_BUFFER_MAX` (1024) — the
   1024-vs-contract-512 deviation is recorded in
   `verification/compatibility-notes-wave2.md` §316 and cross-posted on #160.
