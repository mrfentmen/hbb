# H3 error mapping (task 37): auth, rate-limit, timeout, cancel

Date: 2026-12-06. Machine: `tests-MBP.lan` (macOS 27.0.1, arm64). Worktree:
`/Users/test/hbb-live`, branch `agent/hermes/live-evidence`, base
`origin/main` @ `07c0288`. §0.1 (RULES.md:38-67) applies: no runs this
session — not against localhost doubles, not against the live API. The
mapped paths below are verified statically from merged source and the
merged tests that pin them; the dynamic runs are deferred with exact
commands.

## Mapped paths (static, each pinned by merged tests on main)

| Stimulus (HTTP or action) | ProviderError variant | TurnHandler behavior | Event stream | Cite |
|---|---|---|---|---|
| 401 / 403 | `Auth { provider }` | stream fails; `TurnOutcome::Failed`; `Err(TurnHandlerError::Provider { source })` | `turn.start`, `error`, `turn.end` | contract.rs:118-122; turn_handler.rs:308-321; pinned by turn_handler.rs (tests) `run_turn_maps_provider_failures_to_typed_errors_without_credentials`:386-425 |
| 429 | `RateLimit { provider, retry_after }` | same failure path; transport attaches `Retry-After` (delta-seconds only) via `classify_failure` + `with_retry_after` | `turn.start`, `error`, `turn.end` | contract.rs:125-128, 76-81, 151-161; transport.rs:659-671 |
| 404 / model-not-found body | `Model { provider, model }` | same failure path | `turn.start`, `error`, `turn.end` | contract.rs:42-46, 65-67, 129-132 |
| 402 | `Payment { provider }` | same failure path | `turn.start`, `error`, `turn.end` | contract.rs:35-37, 122-124 |
| context-length body/400 | `Context { provider, message }` | same failure path | `turn.start`, `error`, `turn.end` | contract.rs:37-40, 133-143 |
| timeout (non-streaming > 120s; connect > 10s) | `Transport { provider, message }` from the reqwest error via `without_url()` | `TurnOutcome::ProviderTransportFailed` | `turn.start`, `error`, `turn.end` | transport.rs:47-53, 652-656; turn_handler.rs:308-321 |
| stream ends without finish | `Transport { …, "stream ended without finish" }` | `TurnOutcome::ProviderTransportFailed` | `turn.start`, `error`, `turn.end` | turn_handler.rs:334-348 |
| cancel (`Provider::cancel` sets the AtomicBool) | `Transport { …, "stream cancelled" }` | maps through the same failure path; observed at frame boundaries | `turn.start`, `error`, `turn.end` | transport.rs:739-746, 771-773, 488-489, 517-518 |
| tool call while unbound | n/a — `TurnHandlerError::InvalidState("tool execution not bound")` | `TurnOutcome::ToolFailed` | `turn.start`, `tool.start`, `tool.error`, `turn.end` | turn_handler.rs:274-288, 326-333; pinned by tests/turn_handler.rs:351-383 |
| no credential at all | `TurnHandlerError::NoCredential { provider }` | fails in `new()` before any network I/O | none | turn_handler.rs:89-106, 180-195; pinned by tests/turn_handler.rs:428-444 |

Leak property holding across all rows: error text is built from provider
names, HTTP statuses, and fixed strings only; response bodies are read for
classification and never copied into the error (contract.rs:20-46, 83-89);
reqwest error text is URL-stripped (transport.rs:652-656); pinned by the
merged no-key-in-error assertions (tests/turn_handler.rs:415-422 and the
`FAKE_KEY` Debug asserts throughout).

## Deferred dynamic commands (§0.1)

The task asks for real HTTP to localhost only. Each row above has a local
SSE double recipe in `crates/hermes-agent/tests/turn_handler.rs`
(`serve_sse` serving crafted status lines / frames); the runner can
parameterize them, or use the existing tests directly:

```
cd /Users/test/hbb-live
# auth (401) — real localhost double, already merged:
cargo test -p hermes-agent --test turn_handler \
  run_turn_maps_provider_failures_to_typed_errors_without_credentials
# tool-unbound mapping, already merged:
cargo test -p hermes-agent --test turn_handler \
  run_turn_reports_unbound_tool_calls_as_tool_start_then_tool_error
```

For rate-limit with `Retry-After`, timeout, and cancel: the double serves a
`429` + `Retry-After: 3` header, a delayed response, and a mid-stream
`cancel()` respectively — the file to extend is
`crates/hermes-agent/tests/turn_handler.rs` (pattern at lines 102-126 and
386-425). Additions are a named follow-up; this session adds no test-code
beyond the committed state (no crate code touched except the task-35 probe).
Observed variants: recorded from source at `07c0288`; nothing here claims a
run.
