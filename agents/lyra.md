# Lyra — backend work order

> Historical: this is the client-only work order. It is superseded by
> [`ASSIGNMENTS.md`](ASSIGNMENTS.md). Lyra now owns foundation, config, and
> state, not the gateway client.

Owner: Lyra. Branch prefix: `agent/lyra/`.
Read [`RULES.md`](../RULES.md) and [`agents/README.md`](README.md) first.
Owned paths: `crates/hb-core/**`, `crates/hb-protocol/**`, `crates/hb-rpc/**`,
`research/**`, root `Cargo.toml`.

Source of truth: [`research/cli-rewrite-requirements.md`](../research/cli-rewrite-requirements.md).
No mock code. Real gateway calls in production; recorded frames in tests only.
Do not edit `TODO.md`, `SPEC.md`, `PLAN.md`, `CHANGELOG.md`, or Rowan's
crates. Buffy owns shared docs; report changelog text in the PR.

## L1 — Foundation, errors, exit codes

Branch: `agent/lyra/l1-foundation` · TODO 10

- [ ] `hb-core/src/error.rs`: typed `HbError` covering usage, config, attach,
      transport, protocol, auth, timeout, interrupted, and internal failures.
- [ ] Map errors to process exit codes from requirements §11: `0`, `1`, `2`,
      `75`, `130`. Reconcile TODO's `3` against the verified table; do not
      invent a meaning. Keep discovery exit codes separate from turn codes.
- [ ] Implement `Display` without leaking tickets, tokens, `.env` values, or
      command output that contains secrets.
- [ ] Add `hb-core` unit tests for every variant and mapping.
- [ ] Add rustdoc for the public error and exit API.
- [ ] Keep the workspace manifest valid; Rowan owns all other crate contents.

Acceptance: `cargo test -p hb-core` passes; no `unwrap()` on user input.

## L2 — Config and profile core

Branch: `agent/lyra/l2-config-core` · TODO 15, 16, 17, 20

- [ ] Resolve `HERMES_HOME`, named profile root, and sticky
      `<root>/active_profile` exactly as requirements §2 defines.
- [ ] Resolve CLI `--profile` first; a missing named profile is an error, never
      a silent fallback to default.
- [ ] Export the selected `HERMES_HOME` for every child process.
- [ ] Parse `config.yaml` with serde; mirror only the defaults the client
      needs; tolerate unknown keys.
- [ ] Load `.env` with substitution and preserve precedence:
      CLI → `config.yaml` → `.env` → defaults.
- [ ] Redact secret values in every debug/log path; expose credential presence
      by name only.
- [ ] Implement a write guard: timestamped backup, atomic replace, and explicit
      confirmation. Keep it unused in v1; no production write path.
- [ ] Tests: all precedence combinations, sticky profile, missing profile,
      malformed YAML, secret redaction.

Acceptance: `cargo test -p hb-core` covers each precedence row; no config write
is reachable from normal commands.

## L3 — Attach discovery and WebSocket transport

Branch: `agent/lyra/l3-attach-transport` · TODO 21, 22

- [ ] Run `hermes gateway attach --json [--start] [--recover]` with the
      selected `HERMES_HOME`; parse `url`, `protocols`, ticket, `state`, and
      `message`. Never invent or rebuild the URL.
- [ ] Use the returned `protocols` verbatim for the WebSocket handshake. Get a
      fresh single-use ticket on every connect; never reuse or log it.
- [ ] Parse `gateway.ready` (skin, replay epoch, heartbeat, authority) before
      sending anything else.
- [ ] Implement `gateway.ping` only when advertised: 15 s cadence, 45 s
      deadline, then treat the connection as dead.
- [ ] Treat attach `state != "ready"` or a missing ticket as a typed failure
      with the upstream message.
- [ ] Tests: attach JSON fixtures, non-ready state, missing ticket, protocol
      mismatch, ticket redaction.

Acceptance: `cargo test -p hb-rpc`; no ticket appears in `Debug` or errors.

## L4 — JSON-RPC, capabilities, errors

Branch: `agent/lyra/l4-jsonrpc` · TODO 23, 25, 26, 28

- [ ] Frame requests, responses, and notifications with monotonic ids and a
      pending map that tolerates out-of-order responses.
- [ ] Send `client.capabilities {server_requests:true}` after
      `gateway.ready` and before the first prompt.
- [ ] Call `runtime.describe`, type the capabilities, and feature-gate every
      optional field. Ignore unknown result fields.
- [ ] Reject unknown params locally where the contract is closed; the gateway
      rejects unknown keys with `4000`.
- [ ] Answer unknown server requests with `-32601` and handler failures with
      `-32603`; never leave the backend waiting.
- [ ] Map JSON-RPC errors to `HbError`, preserving `error.data.reason`.
- [ ] Tests: concurrent ids, out-of-order replies, timeout, unknown method,
      unknown result field, capability gate.

Acceptance: `cargo test -p hb-rpc`; every server request gets exactly one reply.

## L5 — Reconnect, replay, events

Branch: `agent/lyra/l5-reconnect-replay` · TODO 24, 27 + requirements §8–§9

- [ ] Reconnect with exponential backoff 1–30 s plus jitter; re-run attach and
      get a new ticket every attempt.
- [ ] Treat close codes `4401`/`4403` as auth/profile failures, not transient
      errors. Bound recovery to 3 attempts in 60 s.
- [ ] Type the P0 event set: message, reasoning, tool, status, usage, title,
      info, error, notice, approval cancel, request cancel, reclaimed,
      sessions changed, skin changed, todo updated.
- [ ] Track `(session_id, seq)` watermarks. Buffer live frames during replay;
      dispatch buffered frames only when `seq > last_seen`.
- [ ] Handle `epoch` change and `truncated: true` by clearing watermarks and
      refetching `session.history`.
- [ ] Deduplicate `message.delta` by `(turn_id, segment, offset)` where offset
      is UTF-16 code units; `text: null` closes a segment.
- [ ] Mark an interrupted in-flight turn outcome as unknown; never silently
      resend the prompt.
- [ ] Tests: reconnect fixture, replay buffer, epoch reset, truncated replay,
      duplicate deltas.

Acceptance: replay tests prove no duplicate text and no lost event.

## L6 — Session, prompt, approval, clarify wire

Branch: `agent/lyra/l6-session-wire` · TODO 31, 32, 34, 35

- [ ] `session.create` with a client UUID `request_id`; reuse it on an
      ambiguous retry. Strip `cols` before create.
- [ ] Implement `session.resume`, `session.history`, `session.list`,
      `session.activate` to resume, `session.delete`, and `session.title`.
      Map `display_messages` to rendered messages and keep raw stored messages.
- [ ] Implement `session.export` only after capturing its real shape; do not
      invent params.
- [ ] Map `prompt.submit`, `session.steer`, `session.interrupt`, and queue
      behavior to the verified methods.
- [ ] Accept model, provider, reasoning effort, and toolset overrides and put
      them on the correct request; never add them to methods that reject them.
- [ ] Approvals: handle live `approval` requests, `approval.pending`,
      `approval.respond`, `approval.cancelled`, and `request.cancel`. Default
      to deny. Show redacted command, choices, and risk.
- [ ] Clarify: answer all questions or cancel-all; a null answer means skipped.
- [ ] `sudo`, `secret`, and vault prompts: no-echo input, or immediate
      `-32601`. Desktop-only requests always get `-32601`.
- [ ] Tests: create retry id, resume projection, approval deny default,
      clarify multi-question, cancel, unknown server request.

Acceptance: fixture test proves every server request is answered exactly once
and the default approval is deny.

## L7 — Golden contracts and fixtures

Branch: `agent/lyra/l7-contracts` · TODO 47

- [ ] Capture real, redacted frames for attach, `gateway.ready`,
      `runtime.describe`, each P0 event, approvals, and clarify.
- [ ] Store fixtures under `crates/hb-protocol/tests/fixtures/`.
- [ ] Round-trip every P0 params/result type; fail on unknown required fields,
      tolerate unknown result fields.
- [ ] Validate closed params and the `4000` unknown-key rule.
- [ ] Replay recorded frames through the event demux and assert final
      transcript, tool events, and usage.
- [ ] Assert no ticket, token, API key, or `.env` value exists in any fixture.
- [ ] Document the client API surface for Rowan in `crates/hb-rpc/src/lib.rs`.

Acceptance: `cargo test -p hb-protocol -p hb-rpc`; fixtures contain no secrets.

## L8 — Interface-agnostic API and switch research

Branch: `agent/lyra/l8-frontend-api` · TODO 66, 69

- [ ] Document the renderer-agnostic event/state API that both `hb-cli` and
      `hb-tui` consume; no frontend-specific types in `hb-rpc`.
- [ ] Define the session resume/switch contract: one session id, both
      interfaces, no option mutation.
- [ ] Decide `@` file reference semantics: local read vs gateway attachment,
      range syntax, size/binary/secret limits, path traversal rules.
- [ ] Assess remote/app-server attach from `hermes gateway attach` auth, ticket
      scope, TLS, and `start_context`; default to local-only if unproven.
- [ ] Define session-tab limits and lazy subscribe/unsubscribe behavior.
- [ ] Decide whether any frontend extension hooks are safe in v1; default none.
- [ ] Record decisions in `verification/decisions.md` and update
      `research/cli-rewrite-requirements.md` where the protocol is affected.

Acceptance: both frontends can implement against one documented API; no
remote or extension feature ships without a verified contract.

## Rules for every package

- One branch, one package. Commit only there. Push before opening the PR.
- Run the full gate once per package, not after every edit.
- Do not edit Rowan's crates or shared docs. Report needed changes in the PR.
- Stop and report if a verified contract is missing; do not guess wire shapes.
