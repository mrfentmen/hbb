# H51 gateway verification four — reconnect/concurrency/requests/pagination (511–520)

Date: 2026-12-06. Lane: Hermes/Buffy. Branch:
`agent/buffy/h49-h53-483-532`. Source:
`crates/hermes-gateway/src/server/mod.rs` (882 lines),
`tests/server_core.rs`, `tests/h25_probe_edges.rs`, and
`verification/fixtures/gateway/*.json`.

Executed suite: `cargo test -p hermes-gateway` is **19/19** (the
`server_core` binary plus the parity tests). Findings below are code
facts, not invented behavior.

## 511 — capability renegotiation after reconnect: PASS in-process / live BLOCKED

`capabilities_are_identical_after_reconnect`
(`tests/h25_probe_edges.rs:320-344`) opens a second TCP connection to the
same `ServerCore`, re-authenticates, reissues `gateway.capabilities` and
`client.capabilities`, and asserts both results are identical to the
first connection. The capability surface is request-driven, not cached
in the transport (`server/mod.rs:384-399`), so a reconnect gets the same
table.

The test uses the same in-process core, not a restarted process. A live
socket drop, process restart, and re-attach with the wire client remains
BLOCKED (owner: gateway runtime). The replay epoch does change on restart
by design (`epoch_hex`, `mod.rs:295-310`), so a reconnecting client must
reset watermarks; that is contract behavior, not a capability change.

## 512 — concurrent prompts isolated per session: BLOCKED (serialized, no queue)

The server is a single synchronous state machine behind
`Arc<Mutex<ServerCore>>` in `tests/h25_probe_edges.rs:34-38` and
`tcp.rs`. `prompt_submit` (`server/mod.rs:513-580`) runs the
`TurnHandler` inline and clears `running` before emitting any frames. A
second connection cannot enter the core while the first turn is running;
cross-session prompts are serialized, not concurrent.

The same-session path is worse: `if self.sessions[&sid].running` returns
a `"queued"` receipt and **drops the prompt text** — there is no queue.
The branch is unreachable through serialized `handle_line` calls because
`running` is set and cleared inside one call. This is the H46 §461
finding; H51 confirms it at the wave-four boundary.

Verdict: BLOCKED. Cross-session isolation is trivially true only because
nothing runs concurrently; a real concurrent prompt test needs an async
turn seam. Owner: Hermes gateway async binding.

## 513 — server-initiated requests typed and logged: BLOCKED

`Outbound::ServerRequest { id, method, params }` exists and renders a
correct JSON-RPC request (`server/mod.rs:104-137`), and
`client.capabilities` advertises `approval.respond`, `clarify.lock`, and
`request.answer` (`mod.rs:391-398`). But the server never constructs a
`ServerRequest`:

- `raise_approval` only sets `session.pending_approval`
  (`mod.rs:610-622`); it returns `bool`, not an `Outbound`.
- `clarify_lock` resolves a lock but does not emit a request either.
- `rg 'ServerRequest' crates/hermes-gateway` finds only the enum, its
  `to_line` arm, and the capability string. No emitter, no transport
  send, no log line.

Verdict: BLOCKED. The type is ready; emission and logging are absent.
Owner: Hermes gateway binding.

## 514 — large history exports paginated: BLOCKED

`session_history` (`server/mod.rs:473-500`) walks the entire
`session.history` vector, builds one `messages` array, and returns
`{"count": n, "messages": [...]}`. There is no `cursor`, `limit`,
`offset`, or `has_more` parameter; a large transcript is returned whole.
The only retention bound is the replay ring (`REPLAY_BUFFER_MAX = 512`,
`mod.rs:53`), which is event replay, not history export.

Verdict: BLOCKED. Owner: Hermes gateway runtime; needs a cursor contract
and a bounded-page test before this can pass.

## 515 — gateway-4 fixtures replay from committed files: PASS

`python3 verification/parse_all_fixtures.py` parses all 26 JSON files.
All nine gateway fixtures have direct committed consumers:

| Fixture | Test reference |
|---|---|
| `approval.json` | `tests/server_core.rs:304` |
| `clarify.json` | `tests/server_core.rs:325` |
| `error.json` | `tests/server_core.rs:238`, `h25_probe_edges.rs:127` |
| `h25_reconnect.json` | `h25_probe_edges.rs:195` |
| `handshake.json` | `tests/server_core.rs:112`, `h25_probe_edges.rs:322` |
| `prompt.json` | `tests/server_core.rs:259,291` |
| `session.json` | `tests/server_core.rs:126,157` |
| `stream.json` | `tests/server_core.rs:227` |
| `unknown_method.json` | `tests/server_core.rs:70` |

`server_core` 19/19 covers the replay. There is no live-attach fixture;
that half stays BLOCKED.

## 516 — gateway-4 verification table

| Task | Surface | Verdict | Basis |
|---|---|---|---|
| 511 | capability renegotiation after reconnect | PASS in-process / BLOCKED live | `h25_probe_edges.rs:320` |
| 512 | concurrent prompts isolated per session | BLOCKED | synchronous core; queued text dropped |
| 513 | server-initiated requests typed/logged | BLOCKED | `ServerRequest` enum only; no emitter |
| 514 | large history exports paginated | BLOCKED | full array, no cursor/limit |
| 515 | fixtures replay from committed files | PASS | 9/9 referenced; 19/19 |
| 516 | this table | PUBLISHED | — |
| 517 | no-mock audit | PASS | clean, exit 0 |
| 518 | secret scan | PASS | clean, exit 0 |
| 519 | publish | PASS | commands below |
| 520 | limits | RECORDED | below |

## 517 — no-mock audit: PASS

```bash
cargo run -q -p xtask -- scan-no-mock
# no-mock scan: clean
```

No mock, stub, or fake-success path was added by this wave.

## 518 — secret scan: PASS

```bash
cargo run -q -p xtask -- scan-secrets
# secret scan: clean
cargo run -q -p xtask -- oracle-scan
# scan clean: no secrets in verification/fixtures
```

The gateway fixtures use synthetic sessions/tokens only; no credential
material is present.

## 519 — publish with exact commands: PASS

```bash
cargo test -p hermes-gateway        # 19/19
cargo run -q -p xtask -- scan-no-mock
cargo run -q -p xtask -- scan-secrets
cargo run -q -p xtask -- oracle-scan
python3 verification/parse_all_fixtures.py
```

Deliverable is this evidence file; no crate code or fixture bytes were
changed by H51.

## 520 — limits and residual risks

1. No live gateway process pairing or restart test; 511 is same-core
   only.
2. No async turn seam, so 512 cannot demonstrate true isolation or a
   retained queue. The `"queued"` receipt currently drops text.
3. No server-initiated request is ever emitted; approval/clarify cards
   exist as state, not as wire requests.
4. History export is unbounded; a large session will serialize one large
   frame. No page-size or byte cap exists.
5. The fixture replay is in-process; no second client process or live
   bearer handshake is part of this wave.
6. Existing H46 findings (backpressure, idle expiry) still stand; H51
   does not close them.

## Provenance

- Executed: gateway suite 19/19; scans; fixture parse 26/26.
- Read: `crates/hermes-gateway/src/server/mod.rs`,
  `tests/server_core.rs`, `tests/h25_probe_edges.rs`,
  `verification/h46-gw-verify3.md`, `verification/gateway-contract.md`.
- No live client, no second process, no credentials.
