# H25 gateway probe wave two — tasks 251-253 (Hermes lane)

Date: 2026-12-06. Lane: Hermes. Branch: `agent/buffy/h25-251-253`, cut
from `origin/main` `b24446d`. Machine: Darwin arm64 (macOS 27.0.1).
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

## Test pins

- `crates/hermes-gateway/tests/h25_probe_edges.rs::recorded_error_codes_are_probed_or_blocked`
- `crates/hermes-gateway/tests/h25_probe_edges.rs::reconnect_replays_in_order_without_duplicates`
- `crates/hermes-gateway/tests/h25_probe_edges.rs::capabilities_are_identical_after_reconnect`

## Exact commands

```bash
cargo fmt -p hermes-gateway -- --check
cargo test -p hermes-gateway --test h25_probe_edges
cargo test -p hermes-gateway
cargo clippy -p hermes-gateway --all-targets -- -D warnings
```

Buffy runs these locally as integrator; CI re-runs them on the PR.

## Residual risks

- `4064`/`5035` are fixture-only until their backend paths exist.
- Reconnect capability exchange is client-driven; a future server-push
  handshake would need a new probe, not a reinterpretation of this one.
- The replay ring bound is `REPLAY_BUFFER_MAX` (512), matching contract
  §45; the fixture only exercises the un-truncated reconnect path.
