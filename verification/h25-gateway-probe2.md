# H25 gateway probe wave two — tasks 251-260 (Hermes lane)

Date: 2026-12-06. Lane: Hermes. Branch:
`agent/buffy/h25-260-h26-261-262`, cut from `origin/main` `5c06c48`.
Machine: Darwin arm64 (macOS 27.0.1).
Upstream pin: `a6d60eda2aa6d0bf59189a79647ca8e35600a141` per
`gateway-contract.md` and the gateway fixtures.

## Scope

Real TCP against `hermes-gateway`'s server core, not the Python fixture
server. The test file is `crates/hermes-gateway/tests/h25_probe_edges.rs`;
the recorded reconnect expectation is
`verification/fixtures/gateway/h25_reconnect.json`.

## Task 251 — error-code paths

| Path | Probe | Result |
|---|---|---|
| `-32700` parse error | malformed JSON `{not json` | PASS |
| `-32600` invalid request | JSON number `42` | PASS |
| `-32601` unknown method | `fixture.missing`, exact fixture text | PASS |
| `4000` contract violation | `session.history` without `session_id` | PASS |
| `4001` session not found | `session.resume` unknown id | PASS |
| `-32001` unauthorized | wrong bearer at handshake | PASS |
| `4064` profile/config unavailable | recorded in `error.json` | BLOCKED — no profile/config backend at pin |
| `5035` backend retiring | recorded in `error.json` | BLOCKED — no retiring mode at pin |

`4064` and `5035` are asserted present in the committed fixture, but the
test does not claim the server emits them. That remains a named gap.

## Task 252 — reconnect ordering

One persistent session (`close_on_disconnect: false`) goes through
`session.create` + `prompt.submit`, producing four ordered frames:
`gateway.ready` (1), `message.start` (2), `message.delta` (3),
`message.complete` (4). After dropping the TCP connection and reconnecting:

- `session.events.since(last_seen=2)` returns exactly seq 3 then 4.
- No duplicate or backwards sequence appears.
- `latest_seq=4`, `truncated=false`, and `epoch` equals the create-time
  `replay_epoch`.
- Full replay from 0 returns seq 1, 2, 3, 4 in order.

## Task 253 — capability re-advertisement

The contract uses capability exchange rather than a version field. The
probe sends both `gateway.capabilities` and `client.capabilities` from
`handshake.json` on the first connection, then repeats both on a fresh
connection. The results are identical to the fixture and to each other.

Standing caveat: the server does not push unsolicited capability frames on
reconnect; the client reissues the two calls. That is the observable
contract behavior the probe pins.

## Task 254 — per-method latency

Machine: Darwin arm64, macOS 27.0.1, rustc 1.99.1 (Homebrew). Date:
2026-12-06. Loopback TCP, debug build, isolated test thread. One
request/response sample per method after auth + `session.create`; for
`prompt.submit` the receipt is timed and the three stream frames are drained
afterward. No threshold is asserted — network/scheduler noise is real and the
sample is a record, not a benchmark.

| Method | Latency |
|---|---:|
| `session.create` | 274 µs |
| `ping` | 150 µs |
| `gateway.capabilities` | 160 µs |
| `client.capabilities` | 200 µs |
| `session.list` | 200 µs |
| `session.history` | 153 µs |
| `session.resume` | 212 µs |
| `session.events.since` | 264 µs |
| `approval.pending` | 332 µs |
| `approval.respond` | 220 µs |
| `clarify.lock` | 249 µs |
| `session.interrupt` | 284 µs |
| `prompt.submit` | 259 µs |

Command:

```bash
cargo test -p hermes-gateway --test h25_probe_edges per_method_latency_is_recorded -- --nocapture --test-threads=1
```

A second run with the whole test binary (`--nocapture`, default parallel
threads) produced 231–431 µs except one 1,577 µs `ping` outlier while other
tests were compiling/scheduling. The isolated table above is the recorded
sample; the outlier is not hidden.

## Task 255 — extended probe coverage table

Every implemented method plus the two recorded-but-unwired codes. `H25` is
the result from this test file; `other` names existing evidence.

| Method/path | H25 probe | Other evidence | Verdict |
|---|---|---|---|
| `ping` | latency sample only | `server_core.rs::real_tcp_attach...`; `transport_edges.rs` | PASS (other) |
| `gateway.capabilities` | fixture equality on both connections (253) | `handshake.json` | PASS |
| `client.capabilities` | fixture equality on both connections (253) | `handshake.json` | PASS |
| `session.create` | stream + latency (252/254) | `server_core.rs` fixture shape | PASS |
| `session.resume` | success shape + unknown id `4001` (251/254) | `server_core.rs` | PASS |
| `session.list` | returned row id equals session (254) | none | PASS (H25) |
| `session.history` | empty transcript count (254) | `server_core.rs` | PARTIAL — non-empty transcript not probed |
| `prompt.submit` | started + 3 frames (252) | `server_core.rs`; H15 probe 153 | PASS |
| `session.interrupt` | not-running status (254) | `server_core.rs` fixture interrupt | PARTIAL — running interrupt blocked |
| `approval.pending` | populated card, 4 choices ending deny (254) | `server_core.rs` empty-after-deny | PASS |
| `approval.respond` | pending resolves 1 (254) | `server_core.rs` | PASS |
| `clarify.lock` | expired status (254) | `server_core.rs` active batch | PARTIAL — active batch is not on-wire H25 |
| `session.events.since` | watermark + full replay (252) | `server_core.rs` ring eviction | PASS (untruncated path) |
| `4064` profile/config unavailable | recorded in `error.json` | none — no backend | BLOCKED |
| `5035` backend retiring | recorded in `error.json` | none — no retiring mode | BLOCKED |

## Task 256 — still-unprobed paths are blocked

These are not passed by H25 and must not be counted as coverage:

1. `session.interrupt` while a turn is running — the echo handler is
   synchronous, so `running == true` is unobservable over the wire.
2. `session.history` after a completed turn — H25 only samples the empty
   transcript; no non-empty role/text rows are asserted on-wire.
3. Active `clarify.lock` batch on the wire — `server_core.rs` covers the
   state machine, but H25 only emits the expired status.
4. Live approval/clarify round trip — H15 task 154 remains unrun; no
   client timer or tool-bound approval path exists at this pin.
5. `4064` and `5035` — fixture-only codes with no Rust backend path.
6. Server-pushed capability frames on reconnect — the frozen contract is
   client-driven; H25 pins the client reissue, not a push.
7. Replay truncation over the wire — H25 exercises only the untruncated
   4-frame reconnect; the 512-frame eviction is covered in-process by
   `server_core.rs::replay_ring_evicts_fifo_and_reports_truncation`.

`prompt.submit` queued while busy is also not re-probed by H25; it is
covered by H15 probe 153, not claimed as new H25 coverage.

## Task 257 — no-mock audit for probe code

Added `verification/probes/probe_no_mock_audit.py` (stdlib only). It scans
every `verification/probes/*.py` except itself for mock frameworks
(`unittest.mock`, `MagicMock`, `monkeypatch`, `httpretty`, `requests_mock`,
`responses.*`, `mock.patch`) and placeholder markers (`TODO`, `FIXME`,
`NotImplementedError`). The fixture server is a contract-shaped test double,
not a mock of the Rust gateway; the Rust probe tests use real loopback TCP and
remain covered by `xtask scan-no-mock`.

```bash
python3 -m py_compile verification/probes/probe_no_mock_audit.py
python3 verification/probes/probe_no_mock_audit.py
```

Result: `clean mock framework`, `clean placeholder marker`,
`probe no-mock audit: 19 files scanned, exit 0`. Rust side:
`no-mock scan: clean`, `NO_MOCK_EXIT=0`.

## Task 258 — secret scan for probe fixtures

```bash
python3 verification/probes/redaction-audit.py
cargo run --locked -q -p xtask -- scan-secrets
```

Result: `redaction audit: 23 files scanned, exit 0`; all hard classes
(`api_key`, `bearer`, `jwt`, `cookie`, `query_cred`, `password`,
`private_key`) clean. Three soft path hits are the committed synthetic values:
`fixtures/gateway/session.json:20,34` (`/tmp/hbb-fixture`) and
`fixtures/acp/ide-client-session.json:38` (`/home/dev`); none are credentials.
`secret scan: clean`, `SECRETS_EXIT=0`.

## Task 259 — probe pin and upstream paths cited

Base for this package: `c7491f7` (PR #235 merge). Upstream pin:
`a6d60eda2aa6d0bf59189a79647ca8e35600a141` (same pin as
`gateway-contract.md` and `fixtures/gateway/PROVENANCE.md`).

| Artifact | Path | Upstream/contract cite |
|---|---|---|
| H25 wire tests | `crates/hermes-gateway/tests/h25_probe_edges.rs` | contract §41–§45, §49; `rpc_dispatch.py:15,23,27-40`; `event_replay.py:26-53`; `server.py:575-578` |
| Reconnect fixture | `verification/fixtures/gateway/h25_reconnect.json` | contract §41/§45; `event_replay.py:26-53`; `handshake.json`, `error.json` |
| Probe no-mock audit | `verification/probes/probe_no_mock_audit.py` | RULES §0.1; H20 §0.1 deferred-run convention |
| Fixture redaction audit | `verification/probes/redaction-audit.py` | H30 §301–§308; RULES §8 |
| Rust probe path under test | `crates/hermes-gateway/src/server/{mod.rs,tcp.rs}` | contract §45; `tui_gateway/event_replay.py`, `tui_gateway/server.py` |
| Python contract reference | `verification/probes/gw_probe_server.py` | contract §41–§49; `REPLAY_BUFFER_MAX = 512` |

## Task 260 — second gateway probe rollup

| Task | Verdict | Evidence |
|---|---|---|
| 251 error-code paths | PASS with blocks | 5 wire paths probed (`-32700`, `-32600`, `-32601`, `4000`, `4001`, `-32001`); `4064`/`5035` fixture-only |
| 252 reconnect ordering | PASS | watermark replay 3→4, no duplicates/backwards seq, stable epoch, full 1–4 replay |
| 253 capability re-advertisement | PASS | fixture equality on first connection and after reconnect |
| 254 per-method latency | PASS (recorded sample) | 13 implemented methods, isolated loopback 150–332 µs, machine/date recorded |
| 255 extended coverage table | PASS | every method/path classified PASS/PARTIAL/BLOCKED with other evidence named |
| 256 still-unprobed blocked | PASS | 7 blocked paths named, not counted as coverage |
| 257 probe no-mock audit | PASS | `probe_no_mock_audit.py`, 19 files, clean; xtask Rust scan clean |
| 258 probe-fixture secret scan | PASS | redaction audit 23 files, hard classes clean; `scan-secrets` clean |
| 259 pin and paths | PASS | upstream pin + six artifact/path citations recorded |
| 260 rollup | PASS | this table |

Package verdict: 10/10 tasks complete; 7 named BLOCKED paths remain
(`4064`, `5035`, running interrupt, non-empty history, active clarify on-wire,
live approval round trip, server-pushed capabilities, wire replay truncation).
The first PR (#234) covered 251–253, #235 covered 254–256, #236 covered
257–259, and this PR closes 260.

## Test pins

- `crates/hermes-gateway/tests/h25_probe_edges.rs::recorded_error_codes_are_probed_or_blocked`
- `crates/hermes-gateway/tests/h25_probe_edges.rs::reconnect_replays_in_order_without_duplicates`
- `crates/hermes-gateway/tests/h25_probe_edges.rs::capabilities_are_identical_after_reconnect`
- `crates/hermes-gateway/tests/h25_probe_edges.rs::per_method_latency_is_recorded`

## Exact commands

```bash
cargo fmt -p hermes-gateway -- --check
cargo test -p hermes-gateway --test h25_probe_edges
cargo test -p hermes-gateway --test h25_probe_edges per_method_latency_is_recorded -- --nocapture --test-threads=1
cargo test -p hermes-gateway
cargo clippy -p hermes-gateway --all-targets -- -D warnings
python3 verification/probes/probe_no_mock_audit.py
python3 verification/probes/redaction-audit.py
cargo run --locked -q -p xtask -- scan-no-mock
cargo run --locked -q -p xtask -- scan-secrets
```

Buffy runs these locally as integrator; CI re-runs them on the PR.

## Adjacent test-isolation fix

The full `cargo test -p hermes-gateway` run exposed a pre-existing race in
`tests/parity_code_skew.rs`: five tests mutate the same process-wide boot
fingerprint / override globals while cargo runs them in parallel, so
`no_boot_fingerprint_means_no_skew` and `unchanged_fingerprint_is_not_skew`
intermittently saw another test's fingerprint. The file now serializes those
tests behind a static mutex. This is not H25 task coverage; it is a test-only
fix needed for the package gate to be deterministic.

## Residual risks

- `4064`/`5035` are fixture-only until their backend paths exist.
- Reconnect capability exchange is client-driven; a future server-push
  handshake would need a new probe, not a reinterpretation of this one.
- The replay ring bound is `REPLAY_BUFFER_MAX` (512), matching contract
  §45; the fixture only exercises the un-truncated reconnect path.
- Latency is one loopback sample on a debug build, not a performance target;
  the parallel-run outlier is recorded rather than discarded.
- The coverage table's PARTIAL and BLOCKED rows are deliberately not counted
  as passes (task 256).
- The no-mock audit is a static text scan of probe scripts; it cannot prove a
  script has no hidden mock behavior, only that it names no mock framework or
  placeholder marker.
- Fixture redaction audits the committed synthetic values; soft path hits are
  classified, not removed.
