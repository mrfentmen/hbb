# ACP fixture compatibility tests (tasks 78–79)

Date: 2026-12-05. Lane: Hermes (verification only). Branch:
`agent/hermes/h78-acp-fixture-tests`. Pin: upstream `a6d60ed`
(Hermes Agent v0.23.6), `.upstream-pin/a6d60ed` (gitignored, read-only).

Fixtures under test (`verification/fixtures/acp/`):

- `ide-client-session.json` — initialize → session/new → session/prompt
  (text+image blocks) → session/update notification shapes →
  PromptResponse; golden IDE-style client exchange.
- `permission-denied.json` — `session/request_permission` round trip with
  the option list from `acp_adapter/permissions.py:12-51`
  (`allow_once`/`allow_session` (kind `allow_always`)/`allow_always`/
  `deny`/`deny_always`), client reply deny, fail-closed expectations.

Provenance: `verification/fixtures/acp/PROVENANCE.md` (per-field cites).

## Test script

`verification/oracle/test_acp_fixtures.py` (pytest style, written, never
executed) asserts:

1. Fixture JSON validity and required message-family coverage
   (initialize/session-new/prompt/permission round trip).
2. Upstream-behavior consistency: capability struct matches
   `acp_adapter/server.py:585-596`; option ids/kinds match
   `permissions.py:12-51`; deny-default mapping (cancel, scheduler
   failure, timeout, unknown option_id → deny) matches the adapter's
   fail-closed rule.
3. Static pin-tree grep class (skips when `.upstream-pin/` absent):
   handler line numbers still resolve, proving the cites did not rot.

## Commands (deferred — agent execution disabled, RULES §0.1)

```bash
HBB_ORACLE_PYTHON=<scratch venv python> python -m pytest \
  verification/oracle/test_acp_fixtures.py -v
cargo run -q -p xtask -- oracle-scan   # fixture leak scan
```

## Verdicts

| Task | Surface | Verdict |
|---|---|---|
| 78 | IDE-style client fixture test | FIXTURE+SCRIPT READY — execution deferred; Rust-side half BLOCKED (`crates/hermes-acp` absent on `main`) |
| 79 | permission-denied test | FIXTURE+SCRIPT READY — execution deferred; same Rust-side blocker |

## Gaps / TBD

- `protocolVersion` numeric value: SDK not vendored in the pin tree;
  fixture uses `1` as observed in `evals/acp_empty_session_wire.py`
  (`initialize` params); confirm against `acp.PROTOCOL_VERSION` at test
  time.
- `models`/`modes` response shape: derived from
  `_session_response_fields` (`server.py:660-664`); exact
  `availableModels` field names TBD against the SDK schema.
- `session/request_permission` wire method string: SDK-derived; adapter
  calls `PermissionRequest` via `conn.*` (`permissions.py`); confirm the
  literal method name at test time.
- Rust-side compatibility test: blocked on the H7 crate; when
  `crates/hermes-acp` lands, add a client-double test asserting these
  same fixtures against the Rust server, and re-run this audit.
