# H53 ACP verification four — progress order, cancellation outcome (531–532)

Date: 2026-12-06. Lane: Hermes/Buffy. Branch:
`agent/buffy/h49-h53-483-532`. Source:
`crates/hermes-acp/src/server/{mod.rs,turn.rs}` and
`tests/server_core.rs`. Executed suite: `cargo test -p hermes-acp` is
**73/73**.

This wave covers only tasks 531–532; H53's remaining 533–540 are outside
the 50-task closeout and stay unchecked.

## 531 — progress notifications ordered: PASS

`task124_tool_call_notifications_stream_in_wire_order`
(`src/server/mod.rs:1053-1108`) feeds two interleaved tool calls and two
status updates, then asserts the emitted `session/update` sequence is
exactly:

```
tool_call:t1
tool_call:t2
tool_call_update:t1
tool_call_update:t2
```

`prompt_turn` pushes one notification per yielded `TurnEvent` in the
`while let Some(event) = ...` fan-out, before the prompt response
(`mod.rs:393-455`); it never groups by tool id or sorts. The final frame
is the prompt result with `stopReason: "end_turn"` (`mod.rs:1105`).

PASS for progress ordering. The stream is handler-yield order; a
handler that yields out of order is faithfully out of order, which is the
contract.

## 532 — cancellation races resolve to one outcome: PASS (single-threaded) / BLOCKED (true race)

The tested cancellation paths each produce exactly one prompt response:

- Cancel before the turn starts: no notifications, one
  `stopReason: "cancelled"` (`task77_cancel_stops_turn_with_cancelled_reason`,
  `mod.rs:893-935`).
- Cancel between message chunks: the handler polls
  `TurnContext::cancelled()` before each yield, stops at the poll, and
  returns one `cancelled` response (`mod.rs:924-935`).
- Cancel mid-tool-stream: only `tool_call` + `tool_call_update` are
  emitted before the poll, then one `cancelled` response
  (`task127_cancel_during_tool_call_stream_stops_cleanly`,
  `mod.rs:1138-1175`).

No path emits two prompt responses or an `end_turn` after cancel. The
cancel flag is idempotent (`TurnContext::cancel`, `turn.rs:62-65`), and
the server maps a cancelled turn to one response
(`mod.rs:441-445`).

LIMIT: a true multi-threaded race is not constructible. `TurnContext`
uses `Rc<Cell<bool>>` (`turn.rs:53-60`), so it is not `Send`; the server
and handler run on one thread, and cancel is observed at yield
boundaries. There is no simultaneous cancel/complete interleaving to
arbitrate. If a future transport moves the turn to another thread, this
needs a real race test with a `Send` cancellation primitive. Until then,
single-outcome-by-serialization is the honest verdict, not a claimed
thread-race proof.

## Limits and residual risks

1. No true concurrent cancel/complete race; the type model forbids it
   today.
2. No live ACP client; all replay uses scripted `TurnStream` handlers.
3. ACP batch prompts and bounded output remain H48 findings (481–482).
4. H53 533–540 (unknown capabilities, multi-session replay, scans,
   publish) are outside this 50-task wave and remain unchecked.

## Provenance

- Executed: `cargo test -p hermes-acp` (73/73).
- Read: `src/server/mod.rs` (`prompt_turn`, task 77/124/127 tests),
  `src/server/turn.rs` (`TurnContext`, `TurnStream`),
  `tests/server_core.rs`, `verification/h48-acp-verify3.md`.
- No live client, no provider turn, no credentials.
