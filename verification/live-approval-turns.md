# H3 approval-denied (task 33) and approval-allowed terminal (task 34) turns

Date: 2026-12-06. Machine: `tests-MBP.lan` (macOS 27.0.1, arm64). Worktree:
`/Users/test/hbb-live`, branch `agent/hermes/live-evidence`, base
`origin/main` @ `07c0288`. §0.1 (RULES.md:38-67) applies: no runs this
session; verdicts below are static code findings with file:line cites.

## Task 33 — approval-denied turn: BLOCKED

**Blocker: no tool executor is bound in the only reachable turn path, so no
approval flow is reachable from a live turn.** Cite:
`crates/hermes-agent/src/turn_handler.rs:274-288` — `run_turn` maps
`ChatEvent::ToolCall` to `emit(AgentEvent::ToolStart { … })` +
`emit(AgentEvent::ToolError { message: "tool execution not bound" })`, sets
`TurnOutcome::ToolFailed`, and returns
`TurnHandlerError::InvalidState("tool execution not bound")`
(turn_handler.rs:326-333). The same behavior is pinned by a merged test:
`run_turn_reports_unbound_tool_calls_as_tool_start_then_tool_error`
(crates/hermes-agent/tests/turn_handler.rs:351-383). The tool call never
executes and never reaches an approval decision.

Approval machinery exists but is unreachable from the turn loop:

- `crates/hermes-agent/src/approval.rs:57-103` — `ApprovalRequest`
  (redacted arguments), `ApprovalRequest::event()` →
  `AgentEvent::ApprovalRequested`.
- `approval.rs:106-134` — `ApprovalDecision` / `ApprovalInput` with
  fail-closed conversion (Timeout/Eof/Empty/Dismissed → `Deny`).
- `approval.rs:147-175` — `ApprovalState::resolve` emits
  `AgentEvent::ApprovalResolved` and records grants;
  `is_allowed` checks/consumes them.
- `TurnOutcome::ApprovalDenied` exists as a terminal outcome
  (crates/hermes-agent/src/turn.rs:148-149).

Search performed this session: `ApprovalRequested|ApprovalResolved|approval`
across `crates/hermes-agent/src` — the only producers of the approval events
are `approval.rs` itself and its unit tests; no caller in `run_agent.rs`,
`run_turn`, `hermes-cli/src/dispatch.rs`, or the gateway/ACP server glue
binds `ApprovalState` into the tool-call path. The gateway server still runs
on its `SimpleTurnHandler` trait with a deterministic echo default
(crates/hermes-gateway/src/server/mod.rs:157-165); the ACP server has its
own fail-closed `Decision`/`PermissionReply` state machine
(crates/hermes-acp/src/server/permission.rs:1-46) but no wired executor.

## Task 34 — approval-allowed terminal turn: BLOCKED

Same blocker, same cite: with no bound tool executor, no tool call can be
approved (`is_allowed`) and no allowed turn can reach a terminal tool
result. The `allow` half of the machinery (`AllowOnce` consumed by one call,
`AllowSession` grant, `TurnOutcome::ApprovalDenied` unused in the loop) is
in place at approval.rs:147-175 / turn.rs:148-149 but has no live caller.

Deferred real runs when the executor + approval wiring lands (per
verification/live-rerun-checklist.md:29-32): a dangerous-tool prompt with
EOF/deny at the approval prompt (expect denial recorded, fail-closed), then
the same prompt answered allow (expect the tool actually run and its output
recorded). Commands recorded there are the ones to run.
