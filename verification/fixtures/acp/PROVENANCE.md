# ACP fixture provenance

Fixtures: `verification/fixtures/acp/ide-client-session.json`,
`verification/fixtures/acp/permission-denied.json` (tasks 78–79), plus the
H27 probe fixtures `h27_cancel_close.json`, `h27_tool_notifications.json`, and
`h27_permission_matrix.json` (tasks 271–273). The H27 files are synthetic
contract fixtures read by `crates/hermes-acp/tests/h27_probe_edges.rs`; they
reuse the H27 option list from `permission-denied.json` and cite the same pin.
No process was run.

Pin: upstream `a6d60eda2aa6d0bf59189a79647ca8e35600a141`
(Hermes Agent v0.23.6), per `upstream/PINNED`; pin tree read-only at
`.upstream-pin/a6d60ed`. Base: `09c3003d752259d860d6c975c53c11e7b8f71021`.
ACP SDK contract: `agent-client-protocol==0.9.0` (`pyproject.toml:468` in
the pin); the SDK is not vendored in the pin tree, so every response field
below is extracted from the adapter's own construction sites or its tests,
never invented.

## Method

Static derivation, no execution (RULES §0.1: no oracle run, no fixture
server, no adapter process). Sources read in full:

| Pin file | Used for |
|---|---|
| `acp_adapter/server.py` | initialize/session-new/prompt handlers, response fields, stop reasons, usage |
| `acp_adapter/permissions.py` | option ids/kinds/names, deny mapping, timeout + fail-closed paths |
| `acp_adapter/events.py` | message-id allocation, update payload construction |
| `acp_adapter/content.py` | prompt block types, image handling |
| `acp_adapter/entry.py` | stdio transport, stderr logging |
| `acp_adapter/modes.py` | mode ids/names/descriptions |
| `evals/acp_empty_session_wire.py` | wire request shapes, fixture-model reply text and usage counts |
| `tests/acp_adapter/test_permissions.py` | option-list order, outcome shapes, deny/timeout mappings |
| `tests/acp_adapter/test_events.py` | messageId grouping, tool-call close shapes |

## Field provenance (fixture -> cite)

### ide-client-session.json

| Field | Value source |
|---|---|
| request envelope `{"jsonrpc":"2.0","id":N,"method":...,"params":...}` | `evals/acp_empty_session_wire.py:96-99` (`rpc()` builder) |
| initialize params (protocolVersion 1, empty clientCapabilities, clientInfo name/version) | `evals/acp_empty_session_wire.py:115-117` |
| initialize result `protocol_version` = `acp.PROTOCOL_VERSION` | `acp_adapter/server.py:586`; numeric value TBD (SDK constant, not in pin tree) |
| initialize result `agentInfo` name `"hermes-agent"` | `acp_adapter/server.py:587`; version string is the pinned release version |
| capabilities `{load_session: true, prompt_capabilities.image: true, session_capabilities.fork/list/resume}` | `acp_adapter/server.py:588-594` |
| `authMethods` | `acp_adapter/server.py:579,595` (`build_auth_methods()`); list contents TBD |
| session/new params `{cwd, mcpServers}` | `evals/acp_empty_session_wire.py:117` |
| `sessionId` value | fixture only; field is `state.session_id` at `acp_adapter/server.py:676` |
| `modes` current/default `default` + three mode rows | `acp_adapter/server.py:319-328`; ids/names/descriptions verbatim `acp_adapter/modes.py:8-16` |
| `models` | response field at `acp_adapter/server.py:660-664,676`; entry shapes TBD (`acp_adapter/model_catalog.py` not read) |
| prompt block list `{type: text}, {type: image, data, mimeType}` | `PromptBlock` union `acp_adapter/content.py:18-20`; `ImageContentBlock` data/uri handling `content.py:236-246`; image capability `server.py:590` |
| `session/update` notification `sessionUpdate: "agent_message_chunk"` + text content | send path `acp_adapter/server.py:303-310`, `events.py:55-67`; tag+shape observed `tests/acp_adapter/test_acp_client.py:34`, `test_gateway_reasoning.py:156` |
| streamed text `"Local fixture reply."` | fixture-model reply `evals/acp_empty_session_wire.py:45` |
| `messageId` on streamed chunks (UUID4) | `acp_adapter/events.py:185-236`; grouping observed `tests/acp_adapter/test_events.py:208-249` |
| PromptResponse `stopReason: "end_turn"` | `acp_adapter/server.py:1077`; alternatives `refusal` (`:874`) and `cancelled` (`:1077`) |
| `usage` `{input_tokens, output_tokens, total_tokens}` from result token keys | `acp_adapter/server.py:1069-1075`; counts 10/5/15 from the eval fixture server `evals/acp_empty_session_wire.py:56` |

### permission-denied.json

| Field | Value source |
|---|---|
| direction: agent -> client `request_permission(session_id, tool_call, options)` | `acp_adapter/permissions.py:89-90`; wired at `server.py:980` |
| option list order `allow_once, allow_session, allow_always, deny, deny_always` | `acp_adapter/permissions.py:42-51`; observed order `tests/acp_adapter/test_permissions.py:95-101` |
| `allow_session` kind `allow_always` | `acp_adapter/permissions.py:43-45` (ACP has no session-scoped kind) |
| deny kinds `reject_once` / `reject_always` | `acp_adapter/permissions.py:48-50` |
| ToolCallUpdate payload: id `perm-check-N`, kind `execute`, status `pending`, content text, `rawInput` | `acp_adapter/permissions.py:54-64`; `session_update == "tool_call_update"` observed `tests/acp_adapter/test_permissions.py:83-94` |
| client reply `AllowedOutcome(option_id, outcome="selected")` | `tests/acp_adapter/test_permissions.py:20-21,73` |
| deny mapping `deny`/`deny_always` -> `"deny"` | `acp_adapter/permissions.py:17-19,67-74` |
| unknown option_id -> deny | `acp_adapter/permissions.py:70-74` |
| non-AllowedOutcome / cancelled -> deny, bubble `failed` | `acp_adapter/permissions.py:67-70,103-113`; observed `tests/acp_adapter/test_permissions.py:227-233` |
| scheduler failure (response None) -> deny | `acp_adapter/permissions.py:149-150`; observed `tests/acp_adapter/test_permissions.py:177-199` |
| timeout -> `"timeout"` (fail-closed, distinct from deny; default = `approvals.timeout`) | `acp_adapter/permissions.py:94-99,117-125,145-148`; observed `tests/acp_adapter/test_permissions.py:141-164,266-274` |
| command not executed | approval result consumed by `approval.gate`; contract path `server.py:980` + `permissions.py:128-151` |

## Values fixed by this fixture (not observed)

- `sessionId` / request `id` numbers / `"s1"`: identifiers, fixture-chosen;
  format and handler use are cited above.
- `protocolVersion` numeric value and exact JSON key casing of SDK response
  objects (camelCase per SDK naming convention, observed in tests such as
  `tests/agent/test_acp_client.py:34`): TBD against
  `agent-client-protocol==0.9.0` source, not in the pin tree.
- `models` entry shapes: TBD (`acp_adapter/model_catalog.py` not read for
  this fixture).

## Secrets

None encountered in any cited source; the fixtures carry only synthetic
values (`rm -rf /` from the upstream test body, fixture-model strings). No
redaction applied, nothing to redact.
