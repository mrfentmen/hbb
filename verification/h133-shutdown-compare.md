# H133 — Shutdown / cleanup behavior compare: gateway / cron / ACP

Date: 2026-12-08. Branch: `agent/hermes/cross-131-133` (from `origin/main` @ `950a0df2670c1daa2b53d16c6f69d1d2678379a5`). Method: static read only (RULES §0.1 — nothing run). Worktree: `/Users/test/hbb/.worktrees/hermes/cross-131-133`.

## Verdict table

| Surface | On disconnect / cancel / delete | Drop / disconnect / cancel path | Cite |
|---|---|---|---|
| Gateway | TCP close or write failure ⇒ `drop_client`: pending approvals/clarifies denied fail-closed, then `close_on_disconnect` sessions reaped. `session.interrupt` stops a running turn in place | `deny_pending` (`mod.rs:663-676`), `drop_client` (`mod.rs:678-699`), call site `tcp.rs:106-111`; interrupt `mod.rs:564-576`; `close_on_disconnect` default true `:191-210`, opt-out `:439-440` | `gateway/server/mod.rs:20-21`, `:191-210`, `:410`, `:439-440`, `:564-576`, `:663-699`; `gateway/server/tcp.rs:13-18`, `:106-111` |
| Cron | No connection surface. Stuck-slot release: fire claim older than TTL (300 s) or future-dated beyond skew (60 s) is stale ⇒ slot releases; in-flight wedge released beyond `max(2×cadence, 30m)`. History rotation prunes oldest first | `fire_claim_is_stale` (`ticker.rs:39-48`), `inflight_is_stale` (`ticker.rs:50-65`), `rotate` (`history.rs:18-27`) | `cron/src/ticker.rs:7-16`, `:39-65`; `cron/src/history.rs:10-27`; `cron/src/lib.rs:65-68` |
| ACP | `session/cancel` is transport-owned: the transport flips the turn's `TurnContext`; the handler polls `cancelled()` between yields; nothing streams after the flag; the turn answers `stop_reason: "cancelled"`. `session/close` frees the registry entry (unknown id: no-op) | `TurnContext::{cancelled,cancel}` (`turn.rs:47-70`), fan-out cancel poll + cancelled response (`server/mod.rs:384-455`) | `acp/server/turn.rs:11-15`, `:47-80`; `acp/server/mod.rs:22-31`, `:384-488` |

## Gateway (detail)

- `deny_pending` (`gateway/server/mod.rs:663-676`) clears `pending_approval` and `pending_clarify` on a session (fail-closed, RULES §7); returns the resolved count.
- `drop_client` (`gateway/server/mod.rs:678-699`): for each session id on the dead connection, denies pending cards first, then removes the session only if `close_on_disconnect` is set (default true, `mod.rs:191-210`; per-session opt-out at `:439-440`).
- The transport calls `drop_client(&session_ids)` on every connection exit — clean EOF, write failure, or a slow consumer breaking the socket (`gateway/server/tcp.rs:106-111`).
- `session.interrupt` (`gateway/server/mod.rs:564-576`, dispatched at `:410`) stops the running turn and answers `interrupted: was_running`.
- `Listener` drop is best-effort: the accept thread ends when the listener fd closes on process exit; tests use short-lived servers on ephemeral ports (`gateway/server/tcp.rs:13-18`).

## Cron (detail)

- Stale-claim rule (`cron/src/ticker.rs:39-48`): a fire claim older than `FIRE_CLAIM_TTL_SECONDS` (300) is stale; a future-dated claim beyond `FIRE_CLAIM_SKEW_SECONDS` (60) is also stale — never eternally fresh (constants `ticker.rs:7-16`).
- Wedge recovery (`ticker.rs:50-65`): in-flight claims older than `max(2 × cadence, 30m floor)` are force-released.
- History rotation (`cron/src/history.rs:18-27`): keeps the newest `keep` entries of an oldest-first history; oldest rotate off first; `keep == 0` disables pruning. Caps: run-output keep 50, terminal ledger rows 1000 (`history.rs:10-16`), counted missed slots 1000 (`cron/src/lib.rs:65-68`).
- Timeout/termination predicates are pure (inactivity-based, never wall-clock) with a 600 s default; threads, interrupts, and process-tree kills belong to the later dispatch package (`cron/src/ticker.rs:67-80`).

## ACP (detail)

- Cancellation contract (`acp/server/turn.rs:11-15`, `:47-70`): the transport owns one `TurnContext` per running turn (shared `Rc<Cell<bool>>` flag); it flips the flag on `session/cancel` (or EOF/disconnect); `cancel()` is idempotent.
- `prompt_turn` (`acp/server/mod.rs:393-455`) polls `ctx.cancelled()` between yields — nothing streams after the flag flips — and answers `stop_reason: "cancelled"` instead of `end_turn`.
- Handler contract (`acp/server/turn.rs:76-80`): implementations MUST poll `cancelled()` between yields and return promptly; the poll is the whole cancel mechanism.
- `close_session` (`acp/server/mod.rs:483-488`) frees the registry entry; idempotent, unknown ids are no-ops (tests at `:969-973`, `:1044`).
- Synchronous-surface note (`acp/server/mod.rs:230-235`): no server method has notification semantics on the sync surface, so every notification is accepted and ignored — a threaded transport wires the cancel notification to its `TurnContext`. Live cancel-path timing against a real threaded transport is unprobed (see unknowns).

## Unknowns (marked explicitly)

- Gateway `drop_client` against a real connection (live disconnect with pending cards and `close_on_disconnect` reap) is implemented and unit-covered but has no live-connection probe this session.
- ACP cancel timing/ordering against a real threaded transport (cancel racing streamed updates) is unprobed; the sync surface maps the contract only.
- Cron slot-release and rotation predicates are pure functions; end-to-end scheduler behavior (live fire, dispatch, process kill) belongs to the later dispatch package.

## Deferred checks (RULES §0.1 — CI owns executables)

```bash
cargo test -p hermes-gateway --test server_core
cargo test -p hermes-acp
cargo test -p hermes-cron
```

Plus, once runtimes land: a live gateway disconnect-with-pending-cards probe, a live ACP cancel-mid-stream probe, and a live cron fire/cleanup cycle.
